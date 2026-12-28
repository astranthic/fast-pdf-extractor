"""structure=: the steps around the model, with a stand-in that points at chosen words; no weights needed.

The last test runs the real model if FAST_PDF_EXTRACTOR_MODEL names its folder.
"""

import datetime
import decimal
import importlib.util
import os
import re
import unittest
from typing import List, Literal, Optional

import fast_pdf_extractor
from test_markdown import pdf

HAVE = all(importlib.util.find_spec(m) for m in ("numpy", "onnxruntime", "tokenizers", "pydantic"))
MODEL = os.environ.get("FAST_PDF_EXTRACTOR_MODEL")

if HAVE:
    import numpy as np
    from pydantic import BaseModel, Field

    from fast_pdf_extractor import _fill, _model
    from fast_pdf_extractor.fields import Table

    class Seller(BaseModel):
        name: Optional[str] = None
        phone: Optional[str] = None

    class Line(BaseModel):
        item: str
        qty: Optional[int] = None
        price: Optional[decimal.Decimal] = None

    class Invoice(BaseModel):
        """Invoice"""

        invoice_number: str
        date: Optional[datetime.date] = None
        due_date: Optional[datetime.date] = None
        total: decimal.Decimal
        currency: Literal["USD", "EUR"] = "USD"
        paid: Optional[bool] = None
        seller: Optional[Seller] = None
        lines: List[Line] = Field(default_factory=list)


INVOICE = pdf(
    [
        ("B", 18, 72, 80, "Invoice INV-77"),
        ("F", 10, 72, 120, "Seller: Acme Supplies Ltd"),
        ("F", 10, 72, 134, "Date: 3 May 2025"),
        ("F", 10, 72, 180, "Blue pen 2 4.00"),
        ("F", 10, 72, 194, "Black ink 5 9.50"),
        ("F", 10, 72, 240, "Total due: 55.50 EUR"),
    ],
)
ANSWERS = {
    "invoice_number": ["INV-77"],
    "date": ["3 May 2025"],
    "total": ["55.50"],
    "seller name": ["Acme Supplies Ltd"],
    "lines": ["Blue pen 2 4.00", "Black ink 5 9.50"],
    "item": ["Blue pen", "Black ink"],
    "qty": ["2", "5"],
    "price": ["4.00", "9.50"],
}


class Words:
    """A stand-in for the tokenizer: one token for every word or sign."""

    sep = 0

    def __init__(self):
        self.of, self.known = [""], {}

    def number(self, word):
        if word not in self.known:
            self.known[word] = len(self.of)
            self.of.append(word)
        return self.known[word]

    def text(self, s):
        found = [(m[0], m.span()) for m in re.finditer(r"\w+|[^\w\s]", s)]
        return [self.number(w) for w, _ in found], [o for _, o in found]

    def head(self, title, fields):
        ids, at = [], []
        for f in fields:
            at.append(len(ids))
            ids.append(self.number("field:" + f["name"]))
        return ids, at, [[0] * len(f.get("options", [])) for f in fields]

    def before(self, text, a):
        return []


class Pointing:
    """A stand-in for the model: sure of the words it was told, and of nothing else."""

    room, floors = 1024, 0.5

    def __init__(self, answers, labels=None):
        self.reader, self.answers, self.labels = Words(), answers, labels or {}

    def run(self, rows):
        out = []
        for row in rows:
            a, z = row["text"]
            words = [self.reader.of[i] for i in row["ids"][a:z]]
            names = [self.reader.of[row["ids"][p]][6:] for p in row["at"]]
            points = np.full((len(names), 3, z - a), -12.0, np.float32)
            none, kind = np.zeros((len(names), 2), np.float32), np.zeros((len(names), 3), np.float32)
            pick = np.zeros((len(names), 25), np.float32)
            for j, name in enumerate(names):
                for value in self.answers.get(name, []):
                    want = re.findall(r"\w+|[^\w\s]", value)
                    for k in range(len(words) - len(want) + 1):
                        if words[k : k + len(want)] == want:
                            points[j, 0, k] = points[j, 1, k + len(want) - 1] = 12.0
                            points[j, 2, k : k + len(want)] = 12.0
                if name in self.labels:
                    kind[j, self.labels[name]] = pick[j, self.labels[name]] = 12.0
                else:
                    kind[j, 0] = pick[j, 0] = 12.0
            out.append((points, none, kind, pick))
        return out


@unittest.skipUnless(HAVE, "needs numpy, onnxruntime, tokenizers and pydantic")
class Structure(unittest.TestCase):
    def read(self, structure, data=INVOICE, answers=ANSWERS, labels=None, **options):
        fake, real = Pointing(answers, labels), _model.load
        _model.load = lambda model, threads=0: fake
        try:
            return fast_pdf_extractor.extract(data, structure=structure, **options)
        finally:
            _model.load = real

    def test_class(self):
        doc = self.read(Invoice, labels={"currency": 2, "paid": 0})  # the second option: EUR
        self.assertTrue(doc.valid, doc.errors)
        x = doc.data
        self.assertEqual((x.invoice_number, x.date, x.total), ("INV-77", datetime.date(2025, 5, 3), decimal.Decimal("55.5")))
        self.assertEqual((x.currency, x.seller.name, x.seller.phone, x.paid), ("EUR", "Acme Supplies Ltd", None, None))
        self.assertEqual(
            [(l.item, l.qty, l.price) for l in x.lines],
            [("Blue pen", 2, decimal.Decimal("4")), ("Black ink", 5, decimal.Decimal("9.5"))],
        )
        self.assertEqual(set(doc.missing), {"due_date", "paid", "seller.phone"})
        for path, words in (
            ("invoice_number", "INV-77"),
            ("total", "55.50"),
            ("lines[1].item", "Black ink"),
            ("seller.name", "Acme Supplies Ltd"),
        ):
            s = doc.sources[path]
            self.assertEqual((s.page, doc.text[s.start : s.end], s.text), (1, words, words), path)
        self.assertNotIn("currency", doc.sources)  # decided, not copied
        self.assertIsNone(doc.data_markdown)

    def test_markdown(self):
        doc = self.read(Invoice, markdown=True)
        out = doc.data_markdown
        self.assertTrue(out.startswith("# Invoice\n\n- **Invoice number:** INV-77\n"), out)
        self.assertIn("- **Due date:** *not found*", out)
        self.assertIn("## Seller\n\n- **Name:** Acme Supplies Ltd", out)
        self.assertIn("## Lines\n\n| Item | Qty | Price |\n| --- | --- | --- |\n| Blue pen | 2 | 4 |", out)
        self.assertIn("INV-77", doc.markdown)  # the document's own Markdown is still there

    def test_required_field_not_found(self):
        answers = {k: v for k, v in ANSWERS.items() if k != "total"}
        doc = self.read(Invoice, answers=answers)
        self.assertFalse(doc.valid)
        self.assertIsInstance(doc.data, Invoice)  # built without validation, nothing made up
        self.assertIsNone(doc.data.total)
        self.assertEqual(doc.data.invoice_number, "INV-77")
        self.assertIsInstance(doc.data.seller, Seller)
        self.assertEqual(doc.data.lines[0].item, "Blue pen")
        self.assertIn("total", doc.missing)
        self.assertTrue(any(e.startswith("total") for e in doc.errors), doc.errors)

    def test_json_schema(self):
        schema = {
            "title": "Order",
            "type": "object",
            "required": ["invoice_number", "po"],
            "properties": {"invoice_number": {"type": "string"}, "po": {"type": "string"}},
        }
        doc = self.read(schema)
        self.assertEqual(doc.data, {"invoice_number": "INV-77", "po": None})
        self.assertEqual((doc.missing, doc.valid, doc.errors), (["po"], False, ["po: required, not found"]))

    def test_nothing_is_there(self):
        doc = self.read(Invoice, answers={})
        self.assertEqual((doc.data.lines, doc.data.seller, doc.data.invoice_number), ([], None, None))
        self.assertEqual(doc.sources, {})

    def test_a_table_as_it_is_printed(self):
        data = pdf(
            [("B", 12, 72, 80, "Results by method")]
            + [
                ("F", 10, x, 110 + 16 * r, c)
                for r, row in enumerate(
                    [["Method", "Score", "Time"], ["Alpha", "0.71", "12"], ["Beta", "0.64", "9"], ["Gamma", "0.80", "31"]]
                )
                for x, c in zip((72, 220, 360), row)
            ]
        )

        class Paper(BaseModel):
            results: Table = Field(default_factory=Table, description="Results by method: score and time")

        doc = self.read(Paper, data=data, answers={}, markdown=True)
        self.assertEqual(doc.data.results.columns, ["Method", "Score", "Time"], doc.markdown)
        self.assertEqual(doc.data.results.records()[0], {"Method": "Alpha", "Score": "0.71", "Time": "12"})
        self.assertIn("results", doc.sources)
        self.assertIn("| Alpha | 0.71 | 12 |", doc.data_markdown)

    def test_the_same_code_twice_stays_two_rows(self):
        schema = {
            "type": "object",
            "properties": {
                "lines": {
                    "type": "array",
                    "items": {"type": "object", "properties": {"product_code": {"type": "string"}, "qty": {"type": "integer"}}},
                }
            },
        }
        doc = self.read(
            schema,
            data=pdf([("F", 10, 72, 100, "AB-100 qty 2"), ("F", 10, 72, 130, "AB-100 again")]),
            answers={"lines": ["AB-100 qty 2", "AB-100 again"], "product_code": ["AB-100"], "qty": ["2"]},
        )
        self.assertEqual(len(doc.data["lines"]), 2, doc.data)

    def test_wrong_calls(self):
        self.assertRaises(TypeError, fast_pdf_extractor.extract, INVOICE, model="x")
        self.assertRaises(FileNotFoundError, fast_pdf_extractor.extract, INVOICE, structure=Invoice, model="/no/such/folder")
        old = os.environ.pop("FAST_PDF_EXTRACTOR_MODEL", None)
        try:
            with self.assertRaisesRegex(ValueError, "FAST_PDF_EXTRACTOR_MODEL"):
                fast_pdf_extractor.extract(INVOICE, structure=Invoice)
        finally:
            if old is not None:
                os.environ["FAST_PDF_EXTRACTOR_MODEL"] = old
        self.assertRaises(TypeError, self.read, "Invoice")

    @unittest.skipUnless(importlib.util.find_spec("langchain_core"), "needs langchain-core")
    def test_langchain_tool(self):
        fake, real = Pointing(ANSWERS), _model.load
        _model.load = lambda model, threads=0: fake
        here = os.path.dirname(os.path.abspath(__file__))
        path = os.path.join(here, "_invoice.pdf")
        try:
            with open(path, "wb") as f:
                f.write(INVOICE)
            tool = fast_pdf_extractor.pdf_tool(Invoice, root=here)
            self.assertEqual(tool.name, "read_pdf")
            out = tool.invoke({"path": "_invoice.pdf"})
            self.assertEqual(out["data"]["invoice_number"], "INV-77")
            self.assertIn("due_date", out["missing"])
            self.assertIn("error", tool.invoke({"path": "../setup.py"}))
        finally:
            _model.load = real
            if os.path.exists(path):
                os.remove(path)

    @unittest.skipUnless(MODEL, "FAST_PDF_EXTRACTOR_MODEL is not set")
    def test_real_model_runs(self):
        doc = fast_pdf_extractor.extract(INVOICE, structure=Invoice, markdown=True)
        self.assertIsInstance(doc.data, Invoice)
        for path, s in doc.sources.items():
            if s.start is not None:
                self.assertEqual(doc.text[s.start : s.end].split(), s.text.split(), path)
        self.assertTrue(doc.data_markdown.startswith("# Invoice"))


if __name__ == "__main__":
    unittest.main()
