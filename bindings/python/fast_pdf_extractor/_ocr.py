"""Reads pages that are only pictures of text (scans), on the processor.

    read(data, threads) -> (lines, pages)

`lines` is one line of print per row, `page \\t x0 \\t y0 \\t x1 \\t y1 \\t text`
(pages from 0, points from the top left corner), in reading order; `pages` are
those that were read.

The library says which pages need it and takes their pictures out of the file
(`src/scan.rs`). Here they are decoded, put where the page has them, and read by
PaddleOCR's small line detector and recogniser.
"""
from __future__ import annotations

import ctypes
import io
import math
import os
import struct
import threading
from concurrent.futures import ThreadPoolExecutor
from typing import List, NamedTuple, Optional, Tuple

import numpy as np
import onnxruntime as ort
from PIL import Image

import fast_pdf_extractor_ocr as _models

from . import _lib

# The picture of a page is made at its own resolution, within these (dots per inch).
_DPI = (110.0, 220.0)
_LARGEST = 1 << 26  # pixels of one picture
_CANVAS = 6000  # pixels of a page's longer side
_DETECT = 960  # longer side of what the detector sees
_HEIGHT = 48  # of a line, as the recogniser takes it
_WIDEST = 3200
_SQUEEZE = 1.0  # of a line's width, before it is read
_SURE = 0.65  # lines read with less confidence are noise, not print
# Below this the page is tried turned round, or with another script's model.
_DOUBT = 0.80


class Line(NamedTuple):
    x0: float
    y0: float
    x1: float
    y1: float
    text: str


def _bind() -> None:
    ptr, size = ctypes.c_void_p, ctypes.c_size_t
    out = ctypes.POINTER(size)
    for name, back, args in (
        ("scan_open", ptr, (ptr, size)),
        ("scan_plan", ptr, (ptr, size, out)),
        ("scan_picture", ptr, (ptr, ctypes.c_uint32, out)),
        ("scan_close", None, (ptr,)),
        ("release", None, (ptr, size)),
    ):
        f = getattr(_lib, "fast_pdf_extractor_" + name)
        f.restype, f.argtypes = back, args


_bind()


class _Scan:
    """The file, opened by the library; `data` must stay alive as long."""

    def __init__(self, data: bytes):
        self.data = data
        self.handle = _lib.fast_pdf_extractor_scan_open(ctypes.cast(ctypes.c_char_p(data), ctypes.c_void_p), len(data))

    def _take(self, call, arg) -> bytes:
        n = ctypes.c_size_t()
        p = call(self.handle, arg, ctypes.byref(n))
        if not p:
            return b""
        try:
            return ctypes.string_at(p, n.value)
        finally:
            _lib.fast_pdf_extractor_release(p, n.value)

    def plan(self, threads: int) -> str:
        return self._take(_lib.fast_pdf_extractor_scan_plan, threads).decode("utf-8", "replace")

    def picture(self, number: int) -> bytes:
        return self._take(_lib.fast_pdf_extractor_scan_picture, number)

    def close(self) -> None:
        _lib.fast_pdf_extractor_scan_close(self.handle)
        self.handle = None


class _Plan:
    def __init__(self, number: int, width: float, height: float):
        self.number, self.width, self.height = number, width, height
        self.pictures: List[Tuple[int, Tuple[float, ...], Tuple[float, ...], int]] = []
        self.own: List[Line] = []


def _plans(text: str) -> List[_Plan]:
    out: List[_Plan] = []
    for row in text.split("\n"):
        f = row.split("\t")
        if f[0] == "P":
            out.append(_Plan(int(f[1]), float(f[2]), float(f[3])))
        elif f[0] == "I":
            v = [float(x) for x in f[2:12]]
            out[-1].pictures.append((int(f[1]), tuple(v[:6]), tuple(v[6:]), int(f[12])))
        elif f[0] == "T":
            out[-1].own.append(Line(float(f[1]), float(f[2]), float(f[3]), float(f[4]), f[5]))
    return out


# --- the picture of a page ----------------------------------------------------


class _Raster(NamedTuple):
    kind: bytes
    invert: bool
    stencil: bool
    width: int
    height: int
    data: memoryview
    mask: Optional["_Raster"]


def _unpack(b: memoryview) -> _Raster:
    flags = b[1]
    width, height, n = struct.unpack_from("<III", b, 2)
    mask = _unpack(b[14 + n :]) if flags & 4 else None
    return _Raster(bytes(b[:1]), bool(flags & 1), bool(flags & 2), width, height, b[14 : 14 + n], mask)


def _decode(r: _Raster, want: Tuple[int, int]) -> Image.Image:
    """The samples as an 8-bit grey picture, no smaller than about `want`."""
    if r.kind == b"g":
        im = Image.frombuffer("L", (r.width, r.height), r.data, "raw", "L", 0, 1)
    else:
        im = Image.open(io.BytesIO(r.data))
        if im.width * im.height > _LARGEST:
            raise ValueError("picture too large")
        if r.kind == b"j":
            # JPEG can be decoded at a half, a quarter or an eighth: much faster.
            im.draft("L", want)
        elif r.kind == b"k" and min(im.width // max(want[0], 1), im.height // max(want[1], 1)) >= 2:
            im.reduce = int(math.log2(min(im.width // max(want[0], 1), im.height // max(want[1], 1))))
        if im.mode in ("CMYK", "YCCK", "P"):
            im = im.convert("RGB")
        im = im.convert("L")
    if r.invert:
        im = im.point(_NEGATIVE)
    return im


_NEGATIVE = [255 - v for v in range(256)]

# How the picture's right and down stand on the page -> what makes it upright.
_TURNS = {
    ((1, 0), (0, 1)): None,
    ((-1, 0), (0, 1)): Image.Transpose.FLIP_LEFT_RIGHT,
    ((1, 0), (0, -1)): Image.Transpose.FLIP_TOP_BOTTOM,
    ((-1, 0), (0, -1)): Image.Transpose.ROTATE_180,
    ((0, 1), (1, 0)): Image.Transpose.TRANSPOSE,
    ((0, 1), (-1, 0)): Image.Transpose.ROTATE_270,
    ((0, -1), (1, 0)): Image.Transpose.ROTATE_90,
    ((0, -1), (-1, 0)): Image.Transpose.TRANSVERSE,
}


def _place(canvas: Image.Image, r: _Raster, m: Tuple[float, ...], clip: Tuple[float, ...], color: int, scale: float) -> None:
    """Puts a picture on the canvas where the page has it."""
    a, b, c, d, e, f = (v * scale for v in m)
    xs = (e, e + a, e + c, e + a + c)
    ys = (f, f + b, f + d, f + b + d)
    box = (round(min(xs)), round(min(ys)), round(max(xs)), round(max(ys)))
    cut = (
        max(box[0], int(clip[0] * scale + 0.5), 0),
        max(box[1], int(clip[1] * scale + 0.5), 0),
        min(box[2], int(clip[2] * scale + 0.5), canvas.width),
        min(box[3], int(clip[3] * scale + 0.5), canvas.height),
    )
    if cut[0] >= cut[2] or cut[1] >= cut[3]:
        return
    size = (box[2] - box[0], box[3] - box[1])
    if size[0] > 2 * _CANVAS or size[1] > 2 * _CANVAS:
        return
    # The picture's x axis is (a, b) on the page, its rows go along (-c, -d).
    right, down = (a, b), (-c, -d)
    upright = abs(b) <= 0.02 * abs(a) and abs(c) <= 0.02 * abs(d)
    sideways = abs(a) <= 0.02 * abs(b) and abs(d) <= 0.02 * abs(c)

    def on_page(q: _Raster) -> Image.Image:
        if upright or sideways:
            want = size if upright else (size[1], size[0])
            im = _decode(q, want)
            turn = _TURNS[
                ((int(math.copysign(1, a)), 0), (0, int(math.copysign(1, -d))))
                if upright
                else ((0, int(math.copysign(1, b))), (int(math.copysign(1, -c)), 0))
            ]
            if im.size != want:
                im = im.resize(want, Image.Resampling.BILINEAR, reducing_gap=2.0)
            if turn is not None:
                im = im.transpose(turn)
            return im.crop((cut[0] - box[0], cut[1] - box[1], cut[2] - box[0], cut[3] - box[1]))
        # At any other angle: each pixel of the canvas looks up its sample.
        im = _decode(q, (int(math.hypot(a, b)), int(math.hypot(c, d))))
        det = right[0] * down[1] - right[1] * down[0]
        if abs(det) < 1e-6:
            raise ValueError("picture without area")
        ox, oy = e + c, f + d  # where the first sample is
        ix, iy = down[1] / det * im.width, -down[0] / det * im.width
        jx, jy = -right[1] / det * im.height, right[0] / det * im.height
        dx, dy = cut[0] - ox, cut[1] - oy
        data = (ix, iy, ix * dx + iy * dy, jx, jy, jx * dx + jy * dy)
        return im.transform((cut[2] - cut[0], cut[3] - cut[1]), Image.Transform.AFFINE, data, Image.Resampling.BILINEAR, fillcolor=255)

    def alpha(q: _Raster) -> Image.Image:
        im = on_page(q)
        return im.point(_NEGATIVE) if q.stencil else im

    if r.stencil:
        gray = (77 * (color >> 16 & 255) + 150 * (color >> 8 & 255) + 29 * (color & 255)) >> 8
        canvas.paste(gray, cut, alpha(r))
    elif r.mask is not None:
        canvas.paste(on_page(r), cut, alpha(r.mask))
    elif upright or sideways:
        canvas.paste(on_page(r), cut)
    else:
        solid = _Raster(b"g", False, False, r.width, r.height, memoryview(bytes([255]) * (r.width * r.height)), None)
        canvas.paste(on_page(r), cut, on_page(solid).point(lambda v: 255 if v > 127 else 0))


def _picture_of(scan: _Scan, plan: _Plan) -> Tuple[Optional[Image.Image], float]:
    """The page as a grey picture, and its pixels per point."""
    rasters = {}
    for number, *_ in plan.pictures:
        if number not in rasters:
            b = scan.picture(number)
            rasters[number] = _unpack(memoryview(b)) if b else None
    # The resolution of the pictures, weighted by the room they take.
    weight = total = 0.0
    for number, m, *_ in plan.pictures:
        r = rasters[number]
        if r is None:
            continue
        finest = max((r, r.mask or r), key=lambda q: q.width * q.height)
        w, h = math.hypot(m[0], m[1]), math.hypot(m[2], m[3])
        if w < 1 or h < 1:
            continue
        area = w * h
        weight += area * min(72.0 * math.sqrt(finest.width * finest.height / area), 600.0)
        total += area
    if total == 0:
        return None, 0.0
    scale = min(max(weight / total, _DPI[0]), _DPI[1]) / 72.0
    scale = min(scale, _CANVAS / max(plan.width, plan.height, 1.0))
    canvas = Image.new("L", (max(1, round(plan.width * scale)), max(1, round(plan.height * scale))), 255)
    for number, m, clip, color in plan.pictures:
        r = rasters[number]
        if r is None:
            continue
        try:
            _place(canvas, r, m, clip, color, scale)
        except Exception:  # one broken picture does not lose the others
            pass
    return canvas, scale


# --- the networks -------------------------------------------------------------


def _session(name: str, threads: int) -> ort.InferenceSession:
    o = ort.SessionOptions()
    o.intra_op_num_threads = threads
    o.inter_op_num_threads = 1
    o.log_severity_level = 3
    # Threads that wait by spinning take the processor from those that work.
    o.add_session_config_entry("session.intra_op.allow_spinning", "0")
    # Pictures differ in size: the arena would keep the largest of everything.
    o.enable_cpu_mem_arena = False
    o.enable_mem_pattern = False
    return ort.InferenceSession(os.path.join(_models.FOLDER, name), o, providers=["CPUExecutionProvider"])


class _Reader:
    """A recogniser and its characters."""

    def __init__(self, name: str):
        with open(os.path.join(_models.FOLDER, name + ".txt"), encoding="utf-8") as f:
            self.keys = [""] + f.read().split("\n")[:-1] + [" "]
        self.session = _session(name + ".onnx", 1)
        self.cjk = np.array([len(k) == 1 and ("\u2e80" <= k <= "\u9fff" or "\uff00" <= k <= "\uffef") for k in self.keys])

    def __call__(self, line: Image.Image) -> Tuple[str, float]:
        width = min(max(16, round(_HEIGHT * _SQUEEZE * line.width / line.height)), _WIDEST)
        width = (width + 7) // 8 * 8
        a = np.asarray(line.resize((width, _HEIGHT), Image.Resampling.BILINEAR, reducing_gap=2.0), np.float32)
        x = np.empty((1, 3, _HEIGHT, width), np.float32)
        x[0] = a * (1 / 127.5) - 1
        y = self.session.run(None, {"x": x})[0][0]
        text, sure = self._text(y, y.argmax(1))
        # The multilingual model slips Chinese characters into doubtful Latin
        # words: a line that is mostly Latin is read again without them.
        latin = sum(c.isascii() and c.isalpha() for c in text)
        if latin and any("\u2e80" <= c <= "\uffef" for c in text) and latin > 2 * sum("\u2e80" <= c <= "\u9fff" for c in text):
            n = min(y.shape[1], len(self.cjk))
            y = y.copy()
            y[:, :n][:, self.cjk[:n]] = 0
            text, sure = self._text(y, y.argmax(1))
        return text, sure

    def _text(self, y: np.ndarray, best: np.ndarray) -> Tuple[str, float]:
        """Greedy CTC: repeats count once, class 0 is "nothing"."""
        kept = np.flatnonzero((best != 0) & np.concatenate(([True], best[1:] != best[:-1])))
        if not len(kept):
            return "", 0.0
        keys = self.keys
        text = "".join(keys[c] for c in best[kept].tolist() if c < len(keys))
        return text, float(y[kept, best[kept]].mean())


_cache: dict = {}
_lock = threading.Lock()


def _cached(key, make):
    with _lock:
        if key not in _cache:
            _cache[key] = make()
        return _cache[key]


def _reader(name: str) -> _Reader:
    return _cached(name, lambda: _Reader(name))


_MEAN = np.array([0.485, 0.456, 0.406], np.float32)[:, None, None]
_STD = np.array([0.229, 0.224, 0.225], np.float32)[:, None, None]


class _Found(NamedTuple):
    """The pixels the detector takes for lines of print, as runs within rows:
    of which line each is, and where it begins and ends on the page."""

    line: np.ndarray
    begin: np.ndarray  # x, y
    end: np.ndarray


# A detection takes some 150 MB while it runs: one at a time, on all threads.
_detecting = threading.Lock()


def _detect(page: Image.Image, threads: int) -> _Found:
    session = _cached(("det", threads), lambda: _session("det.onnx", threads))
    k = min(1.0, _DETECT / max(page.size))
    w, h = (max(32, round(v * k / 32) * 32) for v in page.size)
    with _detecting:
        a = np.asarray(page.resize((w, h), Image.Resampling.BILINEAR, reducing_gap=2.0), np.float32) * (1 / 255)
        chance = session.run(None, {"x": ((a[None] - _MEAN) / _STD)[None]})[0][0, 0]
    return _runs(chance, page.width / w, page.height / h)


def _runs(chance: np.ndarray, fx: float, fy: float, ink: float = 0.2, sure: float = 0.4) -> _Found:
    """The connected areas of the detector's map."""
    on = chance > ink
    edge = np.zeros((on.shape[0], on.shape[1] + 2), np.int8)
    edge[:, 1:-1] = on
    step = np.diff(edge, axis=1)
    rows, starts = np.nonzero(step == 1)
    ends = np.nonzero(step == -1)[1]
    total = np.zeros((on.shape[0], on.shape[1] + 1), np.float32)
    np.cumsum(chance, axis=1, out=total[:, 1:])
    sums = total[rows, ends] - total[rows, starts]
    r, s, e = rows.tolist(), starts.tolist(), ends.tolist()
    # Runs of one row that touch runs of the row above belong together.
    parent = list(range(len(r)))

    def root(i: int) -> int:
        while parent[i] != i:
            parent[i] = parent[parent[i]]
            i = parent[i]
        return i

    above, here = 0, 0
    for i in range(len(r)):
        if r[i] != r[here]:
            above, here = here, i
        while above < here and (r[above] < r[i] - 1 or e[above] <= s[i]):
            above += 1
        k = above
        while k < here and s[k] < e[i]:
            parent[root(k)] = root(i)
            k += 1
    label = np.unique(np.array([root(i) for i in range(len(r))], np.intp), return_inverse=True)[1]
    # Areas the detector is not sure of are dropped.
    good = np.bincount(label, sums) >= sure * np.bincount(label, ends - starts)
    keep = good[label]
    label = (np.cumsum(good) - 1)[label[keep]]
    y = (rows[keep] + 0.5) * fy
    return _Found(label, np.stack([starts[keep] * fx, y], 1), np.stack([ends[keep] * fx, y], 1))


def _angle(f: _Found) -> float:
    """The direction of the lines of print, in degrees; positive: they fall to
    the right. From the long axis of every line's pixels."""
    if not len(f.line):
        return 0.0
    n = f.end[:, 0] - f.begin[:, 0]
    x, y = (f.begin[:, 0] + f.end[:, 0]) / 2, f.begin[:, 1]
    count = np.bincount(f.line, n)
    mx, my = np.bincount(f.line, n * x) / count, np.bincount(f.line, n * y) / count
    dx, dy = x - mx[f.line], y - my[f.line]
    xx = np.bincount(f.line, n * (dx * dx + n * n / 12)) / count
    yy = np.bincount(f.line, n * dy * dy) / count
    xy = np.bincount(f.line, n * dx * dy) / count
    spread = np.hypot(xx - yy, 2 * xy)
    long, short = (xx + yy + spread) / 2, (xx + yy - spread) / 2
    telling = long > 16 * short + 1
    if not telling.any():
        return 0.0
    angle = np.degrees(0.5 * np.arctan2(2 * xy, xx - yy))[telling]
    weight = np.sqrt(long[telling])
    # Upright lines count as +90 or -90: the middle is taken of one kind only.
    upright = np.abs(angle) > 45
    if weight[upright].sum() > weight[~upright].sum():
        angle, weight = np.where(angle[upright] < 0, angle[upright] + 180, angle[upright]), weight[upright]
    else:
        angle, weight = angle[~upright], weight[~upright]
    order = np.argsort(angle)
    total = np.cumsum(weight[order])
    return float(angle[order][np.searchsorted(total, total[-1] / 2)])


def _turn(image: Image.Image, f: _Found, angle: float) -> Tuple[Image.Image, _Found]:
    """The page and its lines turned by `angle` degrees, counterclockwise."""
    if angle == 90:
        turned = image.transpose(Image.Transpose.ROTATE_90)
    else:
        turned = image.rotate(angle, Image.Resampling.BILINEAR, fillcolor=255)
    c, s = math.cos(math.radians(angle)), math.sin(math.radians(angle))
    m = np.array([[c, -s], [s, c]])
    old, new = np.array(image.size) / 2, np.array(turned.size) / 2
    return turned, _Found(f.line, (f.begin - old) @ m + new, (f.end - old) @ m + new)


def _boxes(f: _Found, width: int, height: int, grow: float = 1.4) -> List[Tuple[int, int, int, int]]:
    """A box around each line's area, grown to the line's full height."""
    if not len(f.line):
        return []
    n = int(f.line.max()) + 1
    low, high = np.full((n, 2), np.inf), np.full((n, 2), -np.inf)
    # A run is one row of the map high.
    for p in (f.begin, f.end):
        np.minimum.at(low, f.line, p)
        np.maximum.at(high, f.line, p)
    rows = np.sort(np.unique(f.begin[:, 1].round(1)))
    half = float(np.median(np.diff(rows))) / 2 if len(rows) > 1 else 1.0
    low[:, 1] -= half
    high[:, 1] += half
    w, h = (high - low).T
    d = w * h * grow / np.maximum(2 * (w + h), 1)
    good = (w >= 6) & (h >= 4)
    low, high = low - d[:, None], high + d[:, None]
    out = []
    for (x0, y0), (x1, y1) in zip(low[good].tolist(), high[good].tolist()):
        b = (max(0, int(x0)), max(0, int(y0)), min(width, math.ceil(x1)), min(height, math.ceil(y1)))
        if b[2] - b[0] >= 4 and b[3] - b[1] >= 4:
            out.append(b)
    return out


# --- one page -------------------------------------------------------------------


class _Page:
    """A page on its way: its picture, the lines found, what was read in them."""

    def __init__(self, plan: _Plan):
        self.plan = plan
        self.image: Optional[Image.Image] = None
        self.scale = 1.0
        self.boxes: List[Tuple[int, int, int, int]] = []
        self.read: List[Tuple[str, float]] = []
        self.reader = "rec"
        self.turned = 0

    def prepare(self, scan: _Scan, threads: int) -> None:
        image, scale = _picture_of(scan, self.plan)
        if image is None or image.getextrema()[0] == image.getextrema()[1]:
            return
        found = _detect(image, threads)
        angle = _angle(found)
        if angle > 45:  # the page lies on its side
            image, found = _turn(image, found, 90)
            angle -= 90
            self.turned = 90
        if abs(angle) >= 0.3:
            image, found = _turn(image, found, angle)
        self.image, self.scale, self.boxes = image, scale, _boxes(found, *image.size)

    def line(self, k: int) -> Image.Image:
        return self.image.crop(self.boxes[k])

    def check(self) -> None:
        """A page read with little confidence: is it upside down, or in another script?"""
        sample = sorted(range(len(self.boxes)), key=lambda k: self.boxes[k][0] - self.boxes[k][2])[:6]
        if not sample:
            return
        score = lambda got: sum(c * min(len(t), 30) for t, c in got) / max(1, sum(min(len(t), 30) or 1 for t, _ in got))
        first = [self.read[k] for k in sample]
        best = (score(first), "rec", False)
        if best[0] >= _DOUBT:
            return
        for name in ["rec"] + list(_models.SCRIPTS):
            for turn in (False, True):
                if (name, turn) == ("rec", False):
                    continue
                reader = _reader(name)
                lines = [self.line(k) for k in sample]
                got = [reader(l.transpose(Image.Transpose.ROTATE_180) if turn else l) for l in lines]
                # The other script's model also reads Latin: it must find its own.
                if name in _models.RIGHT_TO_LEFT and not _mostly_arabic("".join(t for t, _ in got)):
                    continue
                if score(got) > best[0] + 0.08:
                    best = (score(got), name, turn)
        _, name, turn = best
        if (name, turn) == ("rec", False):
            return
        if turn:
            self.turned = (self.turned + 180) % 360
            w, h = self.image.size
            self.image = self.image.transpose(Image.Transpose.ROTATE_180)
            self.boxes = [(w - x1, h - y1, w - x0, h - y0) for x0, y0, x1, y1 in self.boxes]
        self.reader = name
        reader = _reader(name)
        self.read = [reader(self.line(k)) for k in range(len(self.boxes))]

    def lines(self) -> List[Line]:
        p = self.plan
        # A page on its side has its width and height swapped: fitted onto the page.
        s = 1 / self.scale
        if self.turned in (90, 270):
            s *= min(p.width / p.height, p.height / p.width)
        out = []
        for (x0, y0, x1, y1), (text, sure) in zip(self.boxes, self.read):
            text = " ".join(text.split())
            if not text or sure < _SURE:
                continue
            if self.reader in _models.RIGHT_TO_LEFT and any(map(_arabic, text)):
                text = _logical(text)
            line = Line(x0 * s, y0 * s, x1 * s, y1 * s, text)
            cx, cy = (line.x0 + line.x1) / 2, (line.y0 + line.y1) / 2
            if any(o.x0 <= cx <= o.x1 and o.y0 <= cy <= o.y1 for o in p.own):
                continue
            out.append(line)
        return out


def _arabic(c: str) -> bool:
    return "\u0600" <= c <= "\u06ff" or "\u0750" <= c <= "\u077f" or "\ufb50" <= c <= "\ufdff" or "\ufe70" <= c <= "\ufefc"


def _mostly_arabic(text: str) -> bool:
    letters = [c for c in text if c.isalpha()]
    return 2 * sum(map(_arabic, letters)) > len(letters) > 0


def _logical(text: str) -> str:
    """A right-to-left line as the recogniser sees it, left to right, turned
    into the order in which it is read. Numbers and Latin words keep theirs."""
    parts: List[str] = []
    run = ""
    for c in text:
        if c.isascii() and c.isalnum() or run and c in ".,:/-%":
            run += c
        else:
            tail = run[len(run.rstrip(".,:/-")) :]
            parts.extend([run[: len(run) - len(tail)], *tail, c] if run else [c])
            run = ""
    parts.append(run)
    mirror = str.maketrans("()[]{}<>«»", ")(][}{><»«")
    return "".join(p if p[:1].isascii() and p[:1].isalnum() else p.translate(mirror) for p in reversed(parts) if p)


# --- reading order --------------------------------------------------------------


def _order(lines: List[Line], width: float, rtl: bool = False) -> List[Line]:
    """As people read: column by column, then line by line."""
    if len(lines) < 2:
        return lines
    cut = _gutter(lines)
    if cut is None:
        return _rows(lines, rtl)
    out: List[Line] = []
    left: List[Line] = []
    right: List[Line] = []

    def flush() -> None:
        first, second = (right, left) if rtl else (left, right)
        out.extend(_order(first, width, rtl) + _order(second, width, rtl))
        left.clear()
        right.clear()

    across: List[Line] = []
    for l in sorted(lines, key=lambda l: (l.y0 + l.y1) / 2):
        if l.x0 < cut - 2 and l.x1 > cut + 2:  # a title over both columns ends them
            flush()
            across.append(l)
            continue
        if across:
            out.extend(_rows(across, rtl))
            across = []
        (left if (l.x0 + l.x1) / 2 < cut else right).append(l)
    out.extend(_rows(across, rtl))
    flush()
    return out


def _gutter(lines: List[Line]) -> Optional[float]:
    """Where a white strip parts two columns of text, if there is one."""
    x0 = min(l.x0 for l in lines)
    x1 = max(l.x1 for l in lines)
    span = x1 - x0
    if span <= 0 or len(lines) < 8:
        return None
    best: Optional[Tuple[float, float]] = None
    for edge in sorted({l.x1 for l in lines}):
        x = edge + 1.0
        if not x0 + 0.2 * span < x < x0 + 0.8 * span:
            continue
        left = [l for l in lines if l.x1 <= x]
        right = [l for l in lines if l.x0 >= x]
        across = len(lines) - len(left) - len(right)
        if min(len(left), len(right)) < 4 or across > 0.2 * len(lines):
            continue
        # Columns of running text have long lines; the columns of a table do not.
        if not all(_prose(side) for side in (left, right)):
            continue
        gap = min(l.x0 for l in right) - edge
        score = gap - 100.0 * across
        if gap > 0 and (best is None or score > best[0]):
            best = (score, edge + gap / 2)
    return None if best is None else best[1]


def _prose(side: List[Line]) -> bool:
    """Running text: enough lines that fill the column, among whatever tables
    and figures it also holds."""
    across = max(l.x1 for l in side) - min(l.x0 for l in side)
    long = sum(l.x1 - l.x0 >= 0.6 * across and len(l.text) >= 18 for l in side)
    return long >= 5 and 4 * long >= len(side)


def _rows(lines: List[Line], rtl: bool) -> List[Line]:
    """Line by line; pieces of one line from left to right, joined if close."""
    out: List[Line] = []
    row: List[Line] = []
    middle = 0.0

    def flush() -> None:
        row.sort(key=lambda l: l.x0)
        joined: List[Line] = []
        for l in row:
            last = joined[-1] if joined else None
            if last and l.x0 - last.x1 < 0.6 * min(l.y1 - l.y0, last.y1 - last.y0):
                text = l.text + " " + last.text if rtl else last.text + " " + l.text
                joined[-1] = Line(last.x0, min(last.y0, l.y0), max(last.x1, l.x1), max(last.y1, l.y1), text)
            else:
                joined.append(l)
        out.extend(reversed(joined) if rtl else joined)
        row.clear()

    for l in sorted(lines, key=lambda l: (l.y0 + l.y1) / 2):
        c = (l.y0 + l.y1) / 2
        if row and c - middle > 0.5 * min(l.y1 - l.y0, row[-1].y1 - row[-1].y0):
            flush()
        if not row:
            middle = c
        row.append(l)
        middle = sum((m.y0 + m.y1) / 2 for m in row) / len(row)
    flush()
    return out


# --- the document ---------------------------------------------------------------


def read(data: bytes, threads: int = 0) -> Tuple[str, List[int]]:
    """The lines of the pages that are pictures of text, and which those were."""
    scan = _Scan(data)
    if not scan.handle:
        return "", []
    try:
        plans = _plans(scan.plan(threads))
        if not plans:
            return "", []
        return _read(scan, plans, threads or _cores())
    finally:
        scan.close()
        _give_back()


def _cores() -> int:
    """The threads that pay: real cores, at most eight."""
    try:
        n = len(os.sched_getaffinity(0))
    except AttributeError:
        n = os.cpu_count() or 1
    return max(1, min(n if n <= 4 else n // 2, 8))


def _give_back() -> None:
    """Hands freed memory back to the system (glibc keeps it for itself)."""
    try:
        ctypes.CDLL(None).malloc_trim(0)
    except (OSError, AttributeError, TypeError):  # not glibc
        pass


def _read(scan: _Scan, plans: List[_Plan], threads: int) -> Tuple[str, List[int]]:
    out: List[str] = []
    done: List[int] = []
    reader = _reader("rec")

    def safely(f, *a):
        try:
            f(*a)
            return True
        except Exception:  # a page that cannot be read is left as it was
            return False

    with ThreadPoolExecutor(threads) as pool:
        # A few pages at a time, so that their pictures do not pile up.
        step = max(1, threads)
        for start in range(0, len(plans), step):
            pages = [_Page(p) for p in plans[start : start + step]]
            fine = list(pool.map(lambda p: safely(p.prepare, scan, threads), pages))
            pages = [p for p, ok in zip(pages, fine) if ok and p.image is not None]
            # The lines of all of them are shared out among the threads.
            work = [(p, k) for p in pages for k in range(len(p.boxes))]
            work.sort(key=lambda w: (w[0].boxes[w[1]][0] - w[0].boxes[w[1]][2]) / (w[0].boxes[w[1]][3] - w[0].boxes[w[1]][1]))
            for p in pages:
                p.read = [("", 0.0)] * len(p.boxes)

            def one(job):
                p, k = job
                try:
                    p.read[k] = reader(p.line(k))
                except Exception:
                    pass

            list(pool.map(one, work))
            for p in pages:
                if not safely(p.check):
                    continue
                found = p.lines()
                if not found:
                    continue
                rtl = p.reader in _models.RIGHT_TO_LEFT
                number = p.plan.number
                for l in _order(found + p.plan.own, p.plan.width, rtl):
                    out.append(f"{number}\t{l.x0:.1f}\t{l.y0:.1f}\t{l.x1:.1f}\t{l.y1:.1f}\t{l.text}\n")
                done.append(number)
    return "".join(out), done
