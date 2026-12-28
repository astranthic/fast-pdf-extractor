"""Very fast PDF text extraction.

    import fast_pdf_extractor
    doc = fast_pdf_extractor.extract("paper.pdf")     # a path, bytes, or an open file
    doc.text                                # all text
    for page in doc: print(page)            # page by page

More than text, one or several at once:

    extract("paper.pdf", markdown=True).markdown
    extract("scan.pdf", ocr=True).text                          # needs fast-pdf-extractor[ocr]
    extract("paper.pdf", structured=True).structure             # needs fast-pdf-extractor[structured]
    extract("paper.pdf", questions=["Who paid?"]).answers       # needs fast-pdf-extractor[questions]
"""
from __future__ import annotations

import ctypes
import importlib
import json
import os
import sys
import threading
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, BinaryIO, Dict, Iterable, Iterator, List, Optional, Sequence, Tuple, Union

__version__ = "0.4.0"
__all__ = ["Answer", "Document", "Found", "PDFError", "Table", "extract", "extract_many", "tables"]

Source = Union[str, "os.PathLike[str]", bytes, bytearray, memoryview, BinaryIO]


class PDFError(ValueError):
    """The PDF could not be read."""


@dataclass(frozen=True)
class Found:
    """A sentence (or a row of a table) of the document."""

    text: str
    page: int
    """Page number, from 1."""
    bbox: Tuple[float, float, float, float]
    """x0, y0, x1, y1 in points, from the top left corner of the page."""
    score: float
    """From 0 to 1: how surely it answers the question."""


@dataclass(frozen=True)
class Answer:
    question: str
    found: List[Found]
    """The best first; empty if nothing in the document answers."""


@dataclass(frozen=True)
class Document:
    """The text of a PDF. Behaves like a list of pages."""

    text: str = field(repr=False)
    """All text; pages are separated by form feeds."""
    page_count: int
    markdown: Optional[str] = field(default=None, repr=False)
    """With `markdown=True`: headings, lists and tables as Markdown."""
    structure: Optional[Dict[str, Any]] = field(default=None, repr=False)
    """With `structured=True`: title, authors, sections, references and so on."""
    answers: Optional[List[Answer]] = field(default=None, repr=False)
    """With `questions=[...]`: one answer for each, in the same order."""
    ocr_pages: Tuple[int, ...] = ()
    """With `ocr=True`: the pages (from 1) that were read from their picture."""

    @property
    def pages(self) -> List[str]:
        return self.text.split("\f") if self.page_count else []

    def __len__(self) -> int:
        return self.page_count

    def __iter__(self) -> Iterator[str]:
        return iter(self.pages)

    def __getitem__(self, k):
        return self.pages[k]

    def __bool__(self) -> bool:
        return True

    def __str__(self) -> str:
        return self.text


@dataclass(frozen=True)
class Table:
    page: int
    """Page number, from 1."""
    label: str
    caption: str
    bbox: Tuple[float, float, float, float]
    header: int
    """How many rows at the top are headings."""
    rows: List[List[str]]


_Done = ctypes.CFUNCTYPE(None, ctypes.c_size_t, ctypes.c_void_p)


def _load() -> ctypes.CDLL:
    here = Path(__file__).parent
    end = {"win32": ".dll", "darwin": ".dylib"}.get(sys.platform, ".so")
    lib = _open(here / f"_fast_pdf_extractor{end}")
    fast = here / f"_fast_pdf_extractor_v3{end}"
    if fast.exists() and lib.fast_pdf_extractor_fast() and not os.environ.get("FAST_PDF_EXTRACTOR_PLAIN"):
        return _open(fast)
    return lib


def _open(path: Path) -> ctypes.CDLL:
    try:
        lib = ctypes.CDLL(str(path))
    except OSError as e:
        raise ImportError(f"fast-pdf-extractor has no library for this system: {e}") from e
    size, ptr = ctypes.c_size_t, ctypes.c_void_p
    for name, back, args in (
        ("read", ptr, (ptr, size, ctypes.c_uint32, size)),
        ("read_with", ptr, (ptr, size, ctypes.c_uint32, size, ctypes.c_char_p, size)),
        ("ok", ctypes.c_uint32, (ptr,)),
        ("data", ptr, (ptr,)),
        ("len", size, (ptr,)),
        ("pages", size, (ptr,)),
        ("free", None, (ptr,)),
        ("many", None, (ctypes.c_char_p, size, size, _Done)),
        ("fast", ctypes.c_uint32, ()),
    ):
        f = getattr(lib, "fast_pdf_extractor_" + name)
        f.restype, f.argtypes = back, args
    return lib


_lib = _load()


def _take(reply: int) -> Tuple[str, int]:
    """The text and pages of a reply, or its error."""
    text = ctypes.string_at(_lib.fast_pdf_extractor_data(reply), _lib.fast_pdf_extractor_len(reply)).decode("utf-8")
    if not _lib.fast_pdf_extractor_ok(reply):
        raise PDFError(text)
    return text, _lib.fast_pdf_extractor_pages(reply)


def _bytes(source: Source):
    if isinstance(source, (str, os.PathLike)):
        with open(source, "rb") as f:
            return f.read()
    if hasattr(source, "read"):
        source = source.read()  # type: ignore[union-attr]
        if isinstance(source, str):
            raise TypeError("the file must be opened in binary mode")
    if isinstance(source, bytes):
        return source
    if isinstance(source, (bytearray, memoryview)):
        return bytes(source)
    raise TypeError(f"expected a path, bytes or a binary file, not {type(source).__name__}")


_TEXT, _TABLES, _MARKDOWN, _BLOCKS = range(4)


def _read(source: Source, what: int, threads: int, lines: str = "") -> Tuple[str, int]:
    if threads < 0:
        raise ValueError("threads must not be negative")
    data, extra = _bytes(source), lines.encode("utf-8", "replace")
    # `data` stays alive during the call, and other Python threads run on.
    at = ctypes.cast(ctypes.c_char_p(data), ctypes.c_void_p)
    reply = _lib.fast_pdf_extractor_read_with(at, len(data), what, threads, extra, len(extra))
    try:
        return _take(reply)
    finally:
        _lib.fast_pdf_extractor_free(reply)


def _part(name: str, extra: str):
    """A part that is installed only by those who use it."""
    try:
        return importlib.import_module(name, __name__)
    except ImportError as e:
        raise ImportError(f'this needs more packages: pip install "fast-pdf-extractor[{extra}]" ({e})') from e


def extract(
    source: Source,
    *,
    markdown: bool = False,
    ocr: bool = False,
    structured: bool = False,
    questions: Optional[Sequence[str]] = None,
    threads: int = 0,
) -> Document:
    """Reads the text of a PDF: a path, its bytes, or a file opened in binary mode.

    `markdown`: also as Markdown, with headings, lists and tables.
    `ocr`: pages that are only a picture (scans) are read too.
    `structured`: also title, authors, sections, references and so on.
    `questions`: also the sentences that answer each of them.
    `threads=0` picks a number that fits the size of the document. Raises
    `PDFError` if it is not a readable PDF, `OSError` if the file cannot be
    opened, `ImportError` if an option needs a part that is not installed.
    """
    if isinstance(questions, str):
        raise TypeError("questions must be a list of questions")
    if not (markdown or ocr or structured or questions is not None):
        return Document(*_read(source, _TEXT, threads))
    # Before any work: is everything there?
    reader = _part("._ocr", "ocr") if ocr else None
    parser = _part("romaparse", "structured") if structured else None
    finder = _part("romaskim", "questions") if questions else None

    data = _bytes(source)
    text, count = _read(data, _TEXT, threads)
    lines, ocr_pages = reader.read(data, threads) if reader else ("", ())
    if lines:
        pages = text.split("\f")
        for page, own in _by_page(lines).items():
            pages[page] = "\n".join(own) + "\n"
        text = "\f".join(pages)
    blocks = _read(data, _BLOCKS, threads, lines)[0] if parser or finder else ""
    return Document(
        text,
        count,
        markdown=_read(data, _MARKDOWN, threads, lines)[0] if markdown else None,
        structure=parser.parse(data, lines=lines or None, blocks=blocks, threads=threads) if parser else None,
        answers=_answers(finder, list(questions), json.loads(blocks), threads) if finder else [] if questions is not None else None,
        ocr_pages=tuple(p + 1 for p in ocr_pages),
    )


def _by_page(lines: str) -> Dict[int, List[str]]:
    out: Dict[int, List[str]] = {}
    for row in lines.splitlines():
        page, _, _, _, _, text = row.split("\t", 5)
        out.setdefault(int(page), []).append(text)
    return out


def _answers(finder: Any, questions: List[str], blocks: Dict[str, Any], threads: int) -> List[Answer]:
    units: List[Tuple[str, int, Tuple[float, float, float, float]]] = []
    for b in blocks["blocks"]:
        if b["kind"] in ("header", "footer"):
            continue
        if b["kind"] == "table":
            # A row alone says little: it is read with the headings of its columns.
            top = b["rows"][b["header"] - 1] if b["header"] else []
            for row in b["rows"][b["header"]:]:
                cells = [f"{h}: {c}" if h and k else c for k, (h, c) in enumerate(zip(top or [""] * len(row), row)) if c]
                if cells:
                    units.append(("; ".join(cells), b["page"], tuple(b["bbox"])))
            continue
        for s in b.get("sentences") or [b]:
            units.append((s["text"], b["page"], tuple(s["bbox"])))
    # Scraps of formulas answer nothing.
    units = [u for u in units if sum(c.isalnum() for c in u[0]) > 3]
    found = finder.find(questions, [u[0] for u in units], threads=threads) if units else [[] for _ in questions]
    return [
        Answer(q, [Found(units[k][0], units[k][1] + 1, units[k][2], score) for k, score in best]) for q, best in zip(questions, found)
    ]


def tables(source: Source, *, threads: int = 0) -> List[Table]:
    """Finds the tables that have a caption such as "Table 3"."""
    return [Table(**{**t, "bbox": tuple(t["bbox"])}) for t in json.loads(_read(source, _TABLES, threads)[0])]


def extract_many(paths: Iterable[Union[str, "os.PathLike[str]"]], *, threads: int = 0) -> List[Union[Document, PDFError]]:
    """Reads many files on all cores. The results are in the order of `paths`.

    A file that cannot be read does not stop the others: its place holds a
    `PDFError` instead of a `Document`.
    """
    if isinstance(paths, (str, bytes, os.PathLike)):
        raise TypeError("expected a list of paths; use extract() for one file")
    if threads < 0:
        raise ValueError("threads must not be negative")
    names: Sequence[str] = [os.fspath(p) for p in paths]
    if any("\0" in n for n in names):
        raise ValueError("embedded null character in a path")
    out: List[Union[Document, PDFError]] = [PDFError("not read")] * len(names)

    def done(k: int, reply: int) -> None:
        try:
            out[k] = Document(*_take(reply))
        except PDFError as e:
            out[k] = e
        except BaseException as e:  # an exception cannot cross into the library
            out[k] = PDFError(repr(e))

    if names:
        joined = b"".join(n.encode("utf-8", "surrogateescape") + b"\0" for n in names)
        # In a thread of its own, so that Ctrl+C is not held up by a long batch.
        t = threading.Thread(target=_lib.fast_pdf_extractor_many, args=(joined, len(joined), threads, _Done(done)), daemon=True)
        t.start()
        t.join()
    return out
