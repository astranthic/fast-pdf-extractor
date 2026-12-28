import json
import unittest

import fast_pdf_extractor
from fast_pdf_extractor import _BLOCKS, _read

FONTS = {"F": "Helvetica", "B": "Helvetica-Bold", "I": "Helvetica-Oblique", "C": "Courier"}


def pdf(*pages, extra: str = "") -> bytes:
    """A PDF from pages of (font, size, x, y from the top, text)."""
    n = len(pages)
    first = 3 + len(FONTS)
    kids = " ".join(f"{first + 2 * k} 0 R" for k in range(n))
    objects = ["<</Type/Catalog/Pages 2 0 R>>", f"<</Type/Pages/Count {n}/Kids[{kids}]>>"]
    objects += [f"<</Type/Font/Subtype/Type1/BaseFont/{v}/Encoding/WinAnsiEncoding>>" for v in FONTS.values()]
    fonts = " ".join(f"/{k} {3 + i} 0 R" for i, k in enumerate(FONTS))
    for k, page in enumerate(pages):
        content = "\n".join(
            "BT /%s %s Tf %s %s Td (%s) Tj ET" % (item[0], item[1], item[2], 792 - item[3], item[4].replace("(", "\\(").replace(")", "\\)")) for item in page
        )
        objects.append(f"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents {first + 1 + 2 * k} 0 R/Resources<</Font<<{fonts}>>>>>>")
        objects.append(f"<</Length {len(content)}>>stream\n{content}\nendstream")
    out = "%PDF-1.4\n" + "".join(f"{i} 0 obj{o}endobj\n" for i, o in enumerate(objects, 1))
    return (out + "trailer<</Root 1 0 R>>\n").encode("latin-1")


def paragraph(x, y, lines, font="F", size=10):
    return [(font, size, x, y + 12 * k, t) for k, t in enumerate(lines)]


BODY = [
    "The quick brown fox jumps over the lazy dog and runs",
    "into the wide green forest where nobody can find it any-",
    "more, not even the hunter who has been looking for it since",
    "the early morning. Then it rains.",
]


def markdown(data: bytes) -> str:
    return fast_pdf_extractor.extract(data, markdown=True).markdown


def blocks(data: bytes) -> list:
    return json.loads(_read(data, _BLOCKS, 0)[0])["blocks"]


class Markdown(unittest.TestCase):
    def test_heading_paragraph_hyphen(self):
        data = pdf([("B", 18, 72, 90, "A Title of the Report"), ("B", 12, 72, 130, "1 Introduction"), *paragraph(72, 150, BODY)])
        out = markdown(data)
        self.assertTrue(out.startswith("# A Title of the Report\n\n## 1 Introduction\n\nThe quick"), out)
        self.assertIn("find it anymore, not even", out)
        kinds = [b["kind"] for b in blocks(data)]
        self.assertEqual(kinds, ["title", "heading", "paragraph"])

    def test_two_columns(self):
        left = ["left column line number %d goes here" % k for k in range(8)]
        right = ["right column line number %d is there" % k for k in range(8)]
        out = markdown(pdf(paragraph(50, 100, left) + paragraph(330, 100, right)))
        self.assertLess(out.index("left column line number 7"), out.index("right column line number 0"), out)

    def test_running_header_and_page_number(self):
        pages = [[("F", 9, 72, 30, "Annual Report of the Company"), *paragraph(72, 100, BODY), ("F", 9, 300, 760, str(k + 1))] for k in range(4)]
        data = pdf(*pages)
        out = markdown(data)
        self.assertNotIn("Annual Report", out)
        self.assertNotIn("\n3\n", out)
        kinds = {b["kind"] for b in blocks(data)}
        self.assertTrue({"header", "footer"} <= kinds)

    def test_lists(self):
        data = pdf(
            paragraph(72, 100, ["Things to bring:"])
            + [("F", 10, 80, 130, "1."), ("F", 10, 95, 130, "A tent"), ("F", 10, 80, 144, "2."), ("F", 10, 95, 144, "Water")]
            + [("F", 10, 80, 170, "a)"), ("F", 10, 95, 170, "Matches"), ("F", 10, 100, 184, "b)"), ("F", 10, 115, 184, "Dry wood")]
        )
        out = markdown(data)
        self.assertIn("1. A tent\n2. Water", out)
        items = [b for b in blocks(data) if b["kind"] == "list_item"]
        self.assertEqual([(b["marker"], b["level"], b["text"]) for b in items][:2], [("1.", 1, "A tent"), ("2.", 1, "Water")])
        self.assertEqual(items[-1]["level"], 2)

    def test_code_bold_and_escapes(self):
        data = pdf(
            paragraph(72, 100, ["Run it like this, with care for *stars* and a_b names:"])
            + [("C", 9, 90, 130, "def f(x):"), ("C", 9, 90, 141, "    return x")]
            + [("F", 10, 72, 180, "This is"), ("B", 10, 108, 180, "very important"), ("F", 10, 185, 180, "to know.")]
        )
        out = markdown(data)
        self.assertIn("```\ndef f(x):\n    return x\n```", out)
        self.assertIn("\\*stars\\* and a_b", out)
        self.assertIn("**very important**", out)

    def test_sentences_and_boxes(self):
        b = blocks(pdf(paragraph(72, 100, BODY)))[0]
        self.assertEqual(len(b["sentences"]), 2)
        self.assertEqual(b["sentences"][1]["text"], "Then it rains.")
        x0, y0, x1, y1 = b["sentences"][1]["bbox"]
        self.assertTrue(72 < x0 < x1 < 400 and 100 < y0 < y1 < 145, b["sentences"][1])

    def test_ocr_lines(self):
        data = pdf([("F", 10, 72, 100, "x")])
        lines = "0\t72\t80\t400\t98\tA SCANNED HEADING\n0\t72\t120\t500\t132\tThis line was read from a picture of the page and\n0\t72\t133\t300\t145\tit goes on here.\n"
        out = _read(data, 2, 0, lines)[0]
        self.assertIn("This line was read from a picture of the page and it goes on here.", out)
        self.assertIn("# A SCANNED HEADING", out)

    def test_tables_without_captions_and_over_pages(self):
        def rows(y, items):
            return [("F", 10, x, y + 16 * k, c) for k, row in enumerate(items) for x, c in zip((72, 250, 350), row)]

        head = ("Item", "Qty", "Price")
        first = [head] + [("Part number %d" % k, str(k), "%d.50" % (k * 3)) for k in range(1, 8)]
        second = [head] + [("Part number %d" % k, str(k), "%d.50" % (k * 3)) for k in range(8, 12)]
        data = pdf(rows(560, first), rows(80, second))
        tables = [b for b in blocks(data) if b["kind"] == "table"]
        self.assertEqual(len(tables), 1, tables)
        self.assertEqual(len(tables[0]["rows"]), 12)
        self.assertEqual(tables[0]["header"], 1)
        self.assertIn("| Item | Qty | Price |\n| --- | --- | --- |\n| Part number 1 | 1 | 3.50 |", markdown(data))
        found = fast_pdf_extractor.tables(data)
        self.assertEqual([(t.page, t.label, t.caption) for t in found], [(1, "", ""), (2, "", "")])

    def test_nothing_breaks(self):
        self.assertEqual(markdown(pdf([])), "\n")
        self.assertIsNone(fast_pdf_extractor.extract(pdf([])).markdown)


if __name__ == "__main__":
    unittest.main()
