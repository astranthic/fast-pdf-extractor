"""Made scans with exact truth: born-digital pages rendered, spoiled and wrapped in a PDF again.
made/<split>/<document>-<variant>.pdf and .txt (the truth, pages separated by form feeds)."""
import io
import random
import struct
import sys
from common import *
import numpy as np
from PIL import Image, ImageFilter
import fast_pdf_extractor as f


def fax(im):
    """The raw T.6 data of a black and white picture (1 = black in the coding)."""
    b = io.BytesIO()
    im.convert("1").save(b, "TIFF", compression="group4", tiffinfo={278: im.height})
    t = Image.open(io.BytesIO(b.getvalue()))
    at, n = t.tag_v2[273], t.tag_v2[279]
    assert len(at) == 1
    return b.getvalue()[at[0] : at[0] + n[0]], t.tag_v2[262] == 1


def jbig2_mmr(im):
    """A JBIG2 page of one generic region coded with MMR."""
    data, black_is_1 = fax(im)
    if black_is_1:  # the runs have to be black where the page is black
        data = fax(im.convert("L").point(lambda v: 255 - v))[0]
    w, h = im.size

    def seg(number, kind, body):
        return struct.pack(">IBBBI", number, kind, 0, 1, len(body)) + body

    info = struct.pack(">IIIIBH", w, h, 0, 0, 0, 0)
    region = struct.pack(">IIIIBB", w, h, 0, 0, 0, 1) + data
    return seg(0, 48, info) + seg(1, 39, region)


def pdf(pages):
    """pages: (width pt, height pt, image dict entries, data)"""
    objects = [b"<</Type/Catalog/Pages 2 0 R>>", None]
    kids = []
    for pw, ph, entries, data in pages:
        n = len(objects) + 1
        kids.append(n)
        draw = b"q %f 0 0 %f 0 0 cm /I Do Q" % (pw, ph)
        objects.append(b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 %f %f]/Contents %d 0 R/Resources<</XObject<</I %d 0 R>>>>>>" % (pw, ph, n + 1, n + 2))
        objects.append(b"<</Length %d>>stream\n%s\nendstream" % (len(draw), draw))
        objects.append(b"<</Type/XObject/Subtype/Image%s/Length %d>>stream\n%s\nendstream" % (entries, len(data), data))
    objects[1] = b"<</Type/Pages/Count %d/Kids[%s]>>" % (len(kids), b" ".join(b"%d 0 R" % k for k in kids))
    out = bytearray(b"%PDF-1.5\n")
    offsets = []
    for k, o in enumerate(objects):
        offsets.append(len(out))
        out += b"%d 0 obj\n%s\nendobj\n" % (k + 1, o)
    x = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objects) + 1)
    out += b"".join(b"%010d 00000 n \n" % o for o in offsets)
    out += b"trailer<</Size %d/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF\n" % (len(objects) + 1, x)
    return bytes(out)


def spoil(im, rnd, tilt, blur, noise):
    if tilt:
        im = im.rotate(rnd.uniform(-tilt, tilt), Image.BICUBIC, fillcolor=255)
    if blur:
        im = im.filter(ImageFilter.GaussianBlur(blur))
    if noise:
        g = np.random.default_rng(rnd.randrange(1 << 30))
        a = np.asarray(im, np.float32) + g.normal(0, noise, (im.height, im.width))
        a[g.random(a.shape) < 0.0005] = 0
        im = Image.fromarray(a.clip(0, 255).astype(np.uint8))
    return im


def image(kind, im):
    w, h = im.size
    if kind == "jpeg":
        b = io.BytesIO()
        im.save(b, "JPEG", quality=image.quality)
        return b"/Width %d/Height %d/ColorSpace/DeviceGray/BitsPerComponent 8/Filter/DCTDecode" % (w, h), b.getvalue()
    bw = im.point(lambda v: 255 if v > 150 else 0).convert("1", dither=Image.Dither.NONE)
    if kind == "fax":
        data, black_is_1 = fax(bw)
        parms = b"/DecodeParms<</K -1/Columns %d%s>>" % (w, b"/BlackIs1 true" if black_is_1 else b"")
        return b"/Width %d/Height %d/ColorSpace/DeviceGray/BitsPerComponent 1/Filter/CCITTFaxDecode" % (w, h) + parms, data
    return b"/Width %d/Height %d/ColorSpace/DeviceGray/BitsPerComponent 1/Filter/JBIG2Decode" % (w, h), jbig2_mmr(bw)


VARIANTS = {
    # dpi, kind, tilt (degrees), blur, noise, JPEG quality
    "fax300": (300, "fax", 0.6, 0, 6, 0),
    "jbig2-200": (200, "jbig2", 0.4, 0, 0, 0),
    "jpeg200": (200, "jpeg", 1.5, 0.6, 10, 70),
    "poor150": (150, "jpeg", 2.0, 0.8, 18, 45),
}

for split, docs in (("tune", TUNE), ("exam", EXAM)):
    out = W / "made" / split
    out.mkdir(parents=True, exist_ok=True)
    for name, path, pages in docs:
        text = f.extract(PDFS / path).pages
        for v, (dpi, kind, tilt, blur, noise, quality) in VARIANTS.items():
            rnd = random.Random(f"{name}-{v}")
            image.quality = quality
            made = []
            for p in pages:
                im = render(path, p, dpi)
                entries, data = image(kind, spoil(im, rnd, tilt, blur, noise))
                made.append((im.width * 72 / dpi, im.height * 72 / dpi, entries, data))
            (out / f"{name}-{v}.pdf").write_bytes(pdf(made))
            (out / f"{name}-{v}.txt").write_text("\f".join(text[p - 1] for p in pages))
    print(split, sum(len(d[2]) for d in docs) * len(VARIANTS), "pages")
