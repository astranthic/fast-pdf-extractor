"""A LangChain tool that reads a PDF into a structure."""

from __future__ import annotations

import os
from typing import Any, Dict, Optional

from . import PDFError, extract

try:
    from langchain_core.tools import StructuredTool
except ImportError as e:  # pragma: no cover - only without langchain
    raise ImportError('pdf_tool needs LangChain: pip install "fast-pdf-extractor[langchain]"') from e


def pdf_tool(
    structure: Any,
    *,
    model: Any = None,
    name: str = "read_pdf",
    description: Optional[str] = None,
    root: Optional["os.PathLike[str] | str"] = None,
    ocr: bool = False,
    threads: int = 0,
) -> "StructuredTool":
    """A tool with one argument, the path of a PDF. It returns `data`, `missing` and `valid` (or `error`).

    A language model chooses the path. `root` keeps it inside one folder; without
    it the tool can read every PDF this program can. With the address of a model
    server as `model`, the text of the PDF is sent to that address.
    """
    base = os.path.realpath(root) if root is not None else None
    what = structure.get("title") if isinstance(structure, dict) else getattr(structure, "__name__", None)

    def read_pdf(path: str) -> Dict[str, Any]:
        file = os.path.realpath(os.path.join(base, path) if base else path)
        if base and os.path.commonpath([base, file]) != base:
            return {"error": "that path is outside the allowed folder"}
        try:
            doc = extract(file, structure=structure, model=model, ocr=ocr, threads=threads)
        except (OSError, PDFError) as e:
            return {"error": f"could not read the file: {e}"}
        return {"data": doc.values, "missing": doc.missing, "valid": doc.valid}

    text = (
        description
        or f"Reads a PDF file and returns its {what or 'fields'} as data. Values are copied from the document; "
        "what is not in it is listed in `missing`. Argument: the path of the PDF."
    )
    return StructuredTool.from_function(func=read_pdf, name=name, description=text)
