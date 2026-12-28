"""The model that points at values: an ONNX file, run on the processor by onnxruntime.

A model folder holds `model.onnx`, `tokenizer.json`, `export.json` and, if they
were tuned, the thresholds in `floors.json` or `tune.json`. Its place is given
by `model=` or by the environment variable FAST_PDF_EXTRACTOR_MODEL. Nothing is
downloaded.

Fields and text are read together. `Reader` writes that input exactly as it was
written in training (the question in front, what a reader knows about the page,
the row and column of every token in a Markdown table).
"""

from __future__ import annotations

import json
import os
import re
import threading
from typing import Any, Dict, List, Optional, Tuple

import numpy as np
import onnxruntime as ort
from tokenizers import Tokenizer

ENV = "FAST_PDF_EXTRACTOR_MODEL"
_TYPES = ["text", "number", "date", "bool", "enum", "record", "passage"]
_OPTIONS = 24  # of a choice field
_BATCH = 4096  # tokens read at once; more is faster and takes more memory
# Where in a table a token stands, as far as the model tells apart.
_ROWS, _COLS = 64, 32
_HEADING = re.compile(r"^(?:(#{1,5}) (.+)|((?:\d+(?:\.\d+)*\.? )?[A-Z][^\n.|:]{2,70}))$", re.M)


def cells(text: str, off: List[Tuple[int, int]]) -> Tuple[List[int], List[int]]:
    """Row and column in a Markdown table for every token (row 1 is the head); 0, 0 outside."""
    rows, cols, at, n = [0] * len(off), [0] * len(off), 0, 0
    if "|" not in text:
        return rows, cols
    k = 0
    for line in text.split("\n"):
        end = at + len(line)
        if line.startswith("|"):
            n += 1
            c, p = 0, at
            bars = [at + i for i, x in enumerate(line) if x == "|" and (i == 0 or line[i - 1] != "\\")]
            while k < len(off) and off[k][0] < at:
                k += 1
            j = 0
            while k < len(off) and off[k][0] < end:
                while j < len(bars) and bars[j] <= off[k][0]:
                    j += 1
                if n != 2 or set(line) - set("|-: "):
                    rows[k], cols[k] = min(n, _ROWS - 1), min(max(1, j), _COLS - 1)
                k += 1
        else:
            n = 0
        at = end + 1
    return rows, cols


class Reader:
    """Text to token ids, and what stands in front of them."""

    def __init__(self, tok: Tokenizer):
        self.tok = tok
        marks = {t: f"[unused{i}]" for i, t in enumerate(_TYPES)}
        marks.update(option="[unused10]", child="[unused11]", list="[unused12]", before="[unused13]")
        self.id = {k: tok.token_to_id(v) for k, v in marks.items()}
        self.cls, self.sep = tok.token_to_id("[CLS]"), tok.token_to_id("[SEP]")
        if self.cls is None or self.sep is None or None in self.id.values():
            raise ValueError("this tokenizer.json is not the one of a structure model")

    def words(self, s: str) -> List[int]:
        return self.tok.encode(s, add_special_tokens=False).ids

    def text(self, s: str) -> Tuple[List[int], List[Tuple[int, int]]]:
        e = self.tok.encode(s, add_special_tokens=False)
        return e.ids, e.offsets

    def head(self, title: str, fields: List[Dict[str, Any]]) -> Tuple[List[int], List[int], List[List[int]]]:
        """[CLS] title [SEP], then every field: its mark, "name: description", its options."""
        ids, at, opts = [self.cls] + self.words(title)[:48] + [self.sep], [], []
        for f in fields:
            at.append(len(ids))
            ids.append(self.id[f["type"]])
            if f.get("list"):
                ids.append(self.id["list"])
            if f.get("of"):
                ids += [self.id["child"]] + self.words(f["of"])[:10] + self.words(" >")
            ids += self.words(f["name"])[:24] + (self.words(": " + f["desc"])[:56] if f.get("desc") else [])
            options = []
            for x in f.get("options", []) if f["type"] == "enum" else []:
                options.append(len(ids))
                ids += [self.id["option"]] + self.words(x)[:12]
            opts.append(options)
        return ids + [self.sep], at, opts

    def before(self, text: str, a: int) -> List[int]:
        """What a reader knows who opens the document at place `a`: how it begins, the headings above, the head of a cut table."""
        if a <= 0:
            return []
        ids = [self.id["before"]] + self.words(" ".join(text[:260].split()))[:36]
        heads: List[str] = []
        seen = 9
        for m in reversed(list(_HEADING.finditer(text, max(0, a - 30000), a))):
            level = len(m[1]) if m[1] else 5
            if level < seen:
                heads.append((m[2] or m[3]).strip()[:90])
                seen = level
            if seen == 1 or len(heads) == 3:
                break
        for h in reversed(heads):
            ids += self.words(" > " + h)[:20]
        line = text.rfind("\n", 0, a) + 1
        if text[line : line + 1] == "|":
            top = line
            while top > 0 and text[text.rfind("\n", 0, top - 1) + 1] == "|":
                top = text.rfind("\n", 0, top - 1) + 1
            if top < line:
                ids += self.words("\n" + text[top : text.find("\n", top)])[:80]
        return ids + [self.sep]


class Model:
    def __init__(self, folder: str, threads: int):
        for name in ("model.onnx", "tokenizer.json", "export.json"):
            if not os.path.isfile(os.path.join(folder, name)):
                raise FileNotFoundError(f"the model folder {folder} has no {name}")
        info = _json(os.path.join(folder, "export.json"))
        self.pad, self.room = info["pad"], info["room"]
        self.floors: Any = 0.5
        for name in ("floors.json", "tune.json"):
            if os.path.isfile(os.path.join(folder, name)):
                self.floors = _json(os.path.join(folder, name))
                break
        tok = Tokenizer.from_file(os.path.join(folder, "tokenizer.json"))
        tok.no_truncation()
        tok.no_padding()
        self.reader = Reader(tok)
        options = ort.SessionOptions()
        options.intra_op_num_threads = threads or min(4, os.cpu_count() or 1)
        options.inter_op_num_threads = 1
        self.session = ort.InferenceSession(os.path.join(folder, "model.onnx"), options, providers=["CPUExecutionProvider"])

    def run(self, rows: List[Dict[str, Any]]) -> List[Tuple[np.ndarray, np.ndarray, np.ndarray, np.ndarray]]:
        """For every row: points (fields x 3 x tokens of its text), none, kind, pick."""
        out: List[Any] = [None] * len(rows)
        order = sorted(range(len(rows)), key=lambda i: len(rows[i]["ids"]))
        i = 0
        while i < len(order):
            n = 1
            while i + n < len(order) and len(rows[order[i + n]]["ids"]) * (n + 1) <= _BATCH:
                n += 1
            pick = order[i : i + n]
            i += n
            results = self.session.run(["points", "none", "kind", "pick"], self._batch([rows[k] for k in pick]))
            points, none, kind, choice = (x.astype(np.float32) for x in results)
            for j, k in enumerate(pick):
                a, z = rows[k]["text"]
                m = len(rows[k]["at"])
                out[k] = (points[j, :m, :, a:z], none[j, :m], kind[j, :m], choice[j, :m])
        return out

    def _batch(self, rows: List[Dict[str, Any]]) -> Dict[str, np.ndarray]:
        size, length, fields = len(rows), max(len(x["ids"]) for x in rows), max(len(x["at"]) for x in rows)
        length = (length + 31) // 32 * 32
        b = {
            "ids": np.full((size, length), self.pad, np.int64),
            "mask": np.zeros((size, length), np.int64),
            "at": np.zeros((size, fields), np.int64),
            "opts": np.zeros((size, fields, _OPTIONS), np.int64),
            "rows": np.zeros((size, length), np.int64),
            "cols": np.zeros((size, length), np.int64),
        }
        for i, x in enumerate(rows):
            n = len(x["ids"])
            a, z = x["text"]
            b["ids"][i, :n] = x["ids"]
            b["mask"][i, :n] = 1
            b["rows"][i, a:z] = x["rows"]
            b["cols"][i, a:z] = x["cols"]
            for j, place in enumerate(x["at"]):
                b["at"][i, j] = place
                for k, p in enumerate(x["opts"][j][:_OPTIONS]):
                    b["opts"][i, j, k] = p
        return b


def _json(path: str) -> Any:
    with open(path, encoding="utf-8") as f:
        return json.load(f)


_loaded: Dict[Tuple[str, int], Model] = {}
_lock = threading.Lock()


def folder_of(model: Optional["os.PathLike[str] | str"]) -> str:
    folder = os.fspath(model) if model is not None else os.environ.get(ENV, "")
    if not folder:
        raise ValueError(f"structure= needs a model folder: give model=... or set {ENV}")
    if not os.path.isdir(folder):
        raise FileNotFoundError(f"no model folder at {folder}")
    return os.path.abspath(folder)


def load(model: Optional["os.PathLike[str] | str"], threads: int = 0) -> Model:
    """The model of a folder; read once and kept."""
    key = folder_of(model), threads
    with _lock:
        if key not in _loaded:
            _loaded[key] = Model(*key)
        return _loaded[key]
