"""Field types for a structure. Needs pydantic.

    from fast_pdf_extractor.fields import Table

    class Report(BaseModel):
        results: Table = Field(Table(), description="Results by method")

(This is not `fast_pdf_extractor.Table`, which `tables()` returns.)
"""

from __future__ import annotations

from typing import Dict, List

try:
    from pydantic import BaseModel, ConfigDict, Field
except ImportError as e:  # pragma: no cover - only without pydantic
    raise ImportError('fast_pdf_extractor.fields needs pydantic: pip install "fast-pdf-extractor[pydantic]"') from e


class Table(BaseModel):
    """A table of the document, as it is printed: its column titles and its rows.

    It is found by the words in the field's name and description (column titles,
    the heading above), and copied; no model is needed for it.
    """

    model_config = ConfigDict(json_schema_extra={"x-kind": "table"})

    columns: List[str] = Field(default_factory=list)
    rows: List[List[str]] = Field(default_factory=list)

    def records(self) -> List[Dict[str, str]]:
        """The rows as dicts, column title to value."""
        return [dict(zip(self.columns, row)) for row in self.rows]
