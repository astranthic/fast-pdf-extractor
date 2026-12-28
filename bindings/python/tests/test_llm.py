"""structure= with a language model behind a server; the server here is a stand-in that answers what a test tells it to."""

import datetime
import decimal
import importlib.util
import json
import os
import threading
import unittest
import warnings
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from typing import List, Literal, Optional
from unittest import mock

import fast_pdf_extractor
from fast_pdf_extractor import _llm
from test_markdown import pdf

HAVE = importlib.util.find_spec("pydantic") is not None

if HAVE:
    from pydantic import BaseModel, Field

    class Line(BaseModel):
        item: str
        qty: Optional[int] = None
        price: Optional[decimal.Decimal] = None

    class Invoice(BaseModel):
        """An invoice"""

        invoice_number: str = Field(description="Number of the invoice")
        date: Optional[datetime.date] = None
        total: Optional[decimal.Decimal] = None
        currency: Literal["USD", "EUR"] = "USD"
        paid: Optional[bool] = None
        buyer: Optional[str] = None
        notes: List[str] = Field(default_factory=list)
        lines: List[Line] = Field(default_factory=list)


INVOICE = pdf(
    [
        ("B", 18, 72, 80, "Invoice INV-77"),
        ("F", 10, 72, 120, "Seller: Acme Supplies Ltd"),
        ("F", 10, 72, 134, "Date: 3 May 2025"),
        ("F", 10, 72, 180, "Blue pen 2 4.00"),
        ("F", 10, 72, 194, "Black ink 5 9.50"),
        ("F", 10, 72, 240, "Total due: 1,055.50 EUR"),
    ],
)
ANSWER = {
    "invoice_number": "INV-77",
    "date": "2025-05-03",
    "total": 1055.5,
    "currency": "EUR",
    "paid": False,
    "buyer": "Globex Corporation",  # not in the document
    "notes": ["Total due: 1,055.50 EUR", "Thank you for your business"],
    "lines": [
        {"item": "Blue pen", "qty": 2, "price": 4.0},
        {"item": "Black ink", "qty": 7, "price": 9.5},  # 7 is made up
        {"item": "Red stapler", "qty": None, "price": None},  # the whole row is made up
    ],
}


class Stand:
    """What the stand-in server does, and what it was sent."""

    def __init__(self):
        self.answer, self.finish, self.models = json.dumps(ANSWER), "stop", [{"id": "numind/NuExtract3"}]
        self.refuse = []  # (code, message) for the next requests
        self.ollama, self.redirect = False, ""
        self.sent, self.keys = [], []


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, code, body, headers=()):
        data = body.encode() if isinstance(body, str) else json.dumps(body).encode()
        self.send_response(code)
        for name, value in headers:
            self.send_header(name, value)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        stand = self.server.stand
        if stand.ollama and self.path == "/":
            self.reply(200, "Ollama is running")
        elif self.path == "/v1/models":
            self.reply(200, {"data": stand.models})
        else:
            self.reply(404, {"error": "no such page"})

    def do_POST(self):
        stand = self.server.stand
        stand.sent.append((self.path, json.loads(self.rfile.read(int(self.headers["Content-Length"])))))
        stand.keys.append(self.headers.get("Authorization"))
        if stand.redirect:
            self.reply(307, "", [("Location", stand.redirect)])
        elif stand.refuse:
            code, message = stand.refuse.pop(0)
            self.reply(code, {"error": {"message": message}})
        elif self.path == "/api/generate":
            self.reply(200, {"response": stand.answer, "done_reason": stand.finish, "prompt_eval_count": 100})
        else:
            self.reply(200, {"choices": [{"message": {"content": stand.answer}, "finish_reason": stand.finish}]})


@unittest.skipUnless(HAVE, "needs pydantic")
class ModelServerTest(unittest.TestCase):
    def setUp(self):
        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.stand = self.server.stand = Stand()
        threading.Thread(target=self.server.serve_forever, args=(0.05,), daemon=True).start()
        self.url = f"http://127.0.0.1:{self.server.server_port}/v1"
        self.env = mock.patch.dict(os.environ)
        self.env.start()
        os.environ.pop("FAST_PDF_EXTRACTOR_API_KEY", None)
        os.environ.pop("FAST_PDF_EXTRACTOR_MODEL", None)

    def tearDown(self):
        self.env.stop()
        self.server.shutdown()
        self.server.server_close()

    def read(self, structure=None, url=None, **kw):
        return fast_pdf_extractor.extract(INVOICE, structure=structure or Invoice, model=url or self.url, **kw)

    def test_only_what_is_in_the_text_is_data(self):
        doc = self.read(markdown=True)
        self.assertEqual(doc.data.invoice_number, "INV-77")
        self.assertEqual(doc.data.date, datetime.date(2025, 5, 3))
        self.assertEqual(doc.data.total, decimal.Decimal("1055.5"))
        self.assertEqual((doc.data.currency, doc.data.paid), ("EUR", False))
        self.assertIsNone(doc.data.buyer)
        self.assertEqual(doc.data.notes, ["Total due: 1,055.50 EUR"])
        self.assertEqual([(x.item, x.qty) for x in doc.data.lines], [("Blue pen", 2), ("Black ink", None)])
        self.assertEqual(
            doc.unproven,
            {
                "buyer": "Globex Corporation",
                "notes": ["Thank you for your business"],
                "lines[1].qty": 7,
                "lines": [{"item": "Red stapler", "qty": None, "price": None}],
            },
        )
        self.assertEqual(sorted(doc.missing), ["buyer", "lines[1].qty"])
        self.assertTrue(doc.valid)
        self.assertIn("# An invoice" if doc.data_markdown.startswith("# An") else "# Invoice", doc.data_markdown)
        self.assertNotIn("Globex", doc.data_markdown)

    def test_sources(self):
        doc = self.read()
        for path, words in [
            ("invoice_number", "INV-77"),
            ("date", "3 May 2025"),
            ("total", "1,055.50"),
            ("lines[1].price", "9.50"),
        ]:
            source = doc.sources[path]
            self.assertEqual((source.page, source.text, doc.text[source.start : source.end]), (1, words, words))
        self.assertEqual(doc.sources["lines[0].qty"].text, "2")
        self.assertIn("Blue pen", doc.sources["lines[0]"].text)
        self.assertNotIn("buyer", doc.sources)
        self.assertNotIn("paid", doc.sources)

    def test_what_is_sent(self):
        self.read()
        path, body = self.stand.sent[0]
        self.assertEqual(path, "/v1/chat/completions")
        self.assertEqual((body["model"], body["temperature"]), ("numind/NuExtract3", 0))
        self.assertIn("INV-77", body["messages"][0]["content"])
        self.assertNotIn("Fill the structure", body["messages"][0]["content"])
        how = body["chat_template_kwargs"]
        self.assertIs(how["enable_thinking"], False)
        shape = json.loads(how["template"])
        self.assertEqual(shape["date"], "date")
        self.assertEqual(shape["currency"], ["USD", "EUR"])
        self.assertEqual(shape["lines"], [{"item": "verbatim-string", "qty": "integer", "price": "number"}])
        self.assertEqual(how["instructions"].split("\n")[:2], ["An invoice", "invoice_number: Number of the invoice"])
        guide = body["response_format"]["json_schema"]["schema"]
        self.assertEqual(guide["properties"]["buyer"], {"anyOf": [{"type": "string"}, {"type": "null"}]})
        self.assertIn("buyer", guide["required"])
        self.assertEqual(self.stand.keys, [None])

    def test_the_key_is_sent_when_set(self):
        os.environ["FAST_PDF_EXTRACTOR_API_KEY"] = "s3cret"
        self.read()
        self.assertEqual(self.stand.keys, ["Bearer s3cret"])

    def test_address_from_the_environment(self):
        os.environ["FAST_PDF_EXTRACTOR_MODEL"] = self.url
        doc = fast_pdf_extractor.extract(INVOICE, structure=Invoice)
        self.assertEqual(doc.data.invoice_number, "INV-77")

    def test_another_model_is_asked_in_plain_words(self):
        self.stand.models = [{"id": "qwen"}]
        self.read()
        body = self.stand.sent[0][1]
        self.assertTrue(body["messages"][0]["content"].startswith("Fill the structure from the document."))
        self.assertEqual(body["chat_template_kwargs"], {"enable_thinking": False})

    def test_which_model(self):
        self.stand.models = [{"id": "qwen"}, {"id": "mine", "parent": "numind/NuExtract3"}]
        with self.assertRaisesRegex(ValueError, "#name"):
            self.read()
        self.assertEqual(self.stand.sent, [])
        self.read(url=self.url + "#mine")  # an adapter of NuExtract is asked like NuExtract
        body = self.stand.sent[0][1]
        self.assertEqual(body["model"], "mine")
        self.assertIn("template", body["chat_template_kwargs"])

    def test_too_long_for_the_model(self):
        self.stand.refuse = [(400, "This model's maximum context length is 20 tokens")]
        with warnings.catch_warnings(record=True) as said:
            warnings.simplefilter("always")
            self.read()
        first, second = (body["messages"][0]["content"] for _, body in self.stand.sent)
        self.assertLess(len(second), len(first))
        self.assertIn("[...]", second)
        self.assertTrue(any("left out" in str(w.message) for w in said))

    def test_a_schema_the_server_does_not_take(self):
        self.stand.refuse = [(400, "response_format: unsupported json_schema")]
        self.assertEqual(self.read().data.invoice_number, "INV-77")
        self.assertNotIn("response_format", self.stand.sent[1][1])

    def test_an_answer_cut_off(self):
        self.stand.answer, self.stand.finish = '{"invoice_number": "INV-77", "total": 1055.5, "lines": [{"item": "Blu', "length"
        with warnings.catch_warnings(record=True) as said:
            warnings.simplefilter("always")
            doc = self.read()
        self.assertEqual((doc.data.invoice_number, doc.data.total), ("INV-77", decimal.Decimal("1055.5")))
        self.assertTrue(any("cut off" in str(w.message) for w in said))

    def test_no_answer_to_read(self):
        self.stand.answer = "I cannot help with that."
        with self.assertRaisesRegex(OSError, "not the JSON object"):
            self.read()

    def test_server_errors(self):
        self.stand.refuse = [(500, "out of memory")]
        with self.assertRaisesRegex(OSError, "500.*out of memory"):
            self.read()
        with self.assertRaises(OSError):
            self.read(url="http://127.0.0.1:9/v1")
        with self.assertRaisesRegex(ValueError, "FAST_PDF_EXTRACTOR_API_KEY"):
            self.read(url="http://me:pw@127.0.0.1:9/v1")

    def test_a_redirect_is_not_followed(self):
        os.environ["FAST_PDF_EXTRACTOR_API_KEY"] = "s3cret"
        self.stand.redirect = "http://127.0.0.1:9/elsewhere"
        with self.assertRaisesRegex(OSError, "307"):
            self.read()
        self.assertEqual(len(self.stand.sent), 1)

    def test_ollama_gets_the_rendered_prompt(self):
        self.stand.ollama, self.stand.models = True, [{"id": "llama3:8b"}, {"id": "nuextract3:latest"}]
        self.assertEqual(self.read().data.invoice_number, "INV-77")
        path, body = self.stand.sent[0]
        self.assertEqual((path, body["model"], body["raw"]), ("/api/generate", "nuextract3:latest", True))
        self.assertTrue(body["prompt"].startswith("<|im_start|>user\n【task】structured\n【template_start】{"))
        self.assertTrue(body["prompt"].endswith("<|im_start|>assistant\n<think>\n\n</think>\n\n"))
        self.assertIn("INV-77", body["prompt"])
        self.assertIn("invoice_number", body["format"]["properties"])

    def test_json_schema_and_a_table(self):
        schema = {
            "type": "object",
            "properties": {"invoice_number": {"type": "string"}, "lines": {"type": "object", "x-kind": "table"}},
        }
        self.stand.answer = '{"invoice_number": "INV-77"}'
        doc = self.read(schema)
        self.assertEqual(doc.data["invoice_number"], "INV-77")
        self.assertEqual(list(doc.data), ["invoice_number", "lines"])
        self.assertNotIn("lines", json.loads(self.stand.sent[0][1]["chat_template_kwargs"]["template"]))


class ProofTest(unittest.TestCase):
    def test_numbers_dates_and_words(self):
        doc = _llm.Text("Paid 1,055.50 on 3 May 2025, about 2 million; ref AB-2043. **Acme** Ltd")
        self.assertTrue(doc.proof(1055.5, "number"))
        self.assertTrue(doc.proof(2000000, "number"))
        self.assertFalse(doc.proof(43, "number"))
        self.assertTrue(doc.proof("2025-05-03", "date"))
        self.assertFalse(doc.proof("2025-05-04", "date"))
        self.assertTrue(doc.proof("acme ltd", "text"))
        self.assertFalse(doc.proof("Globex", "text"))
        self.assertIsNone(doc.proof("MYR", "text", "currency"))
        a, b = doc.places("Acme Ltd", "text")[0]
        self.assertEqual(doc.text[a:b], "Acme** Ltd")


if __name__ == "__main__":
    unittest.main()
