"""Scans made here from drawn text, read back. Needs numpy, onnxruntime, Pillow
and the models (PYTHONPATH=bindings/python:bindings/python-ocr)."""
import io
import unittest

try:
    from PIL import Image, ImageDraw, ImageFont

    import fast_pdf_extractor
    import fast_pdf_extractor._ocr as ocr
except ImportError as e:
    raise unittest.SkipTest(f"OCR is not installed: {e}")

LINES = [
    "The invoice of 12 March 2026 is due within thirty days.",
    "Please quote the reference AB-4471 with your payment.",
    "Questions are answered by the accounts office on weekdays.",
]


def page(lines=LINES, size=(1240, 1754)):
    """A4 at 150 dpi with a few lines of print."""
    im = Image.new("L", size, 255)
    draw = ImageDraw.Draw(im)
    font = ImageFont.load_default(size=28)
    for k, line in enumerate(lines):
        draw.text((110, 150 + 60 * k), line, fill=0, font=font)
    return im


def pdf(images, content=None, rotate=0):
    """A file whose pages are these (JPEG stream, width, height, extra entries) pictures."""
    objects = [b"<</Type/Catalog/Pages 2 0 R>>", None]
    kids = []
    for data, w, h, extra in images:
        n = len(objects) + 1
        kids.append(n)
        pw, ph = (595, 842) if h > w else (842, 595)
        draw = (content or "q %d 0 0 %d 0 0 cm /I Do Q" % (pw, ph)).encode()
        objects.append(
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 %d %d]/Rotate %d/Contents %d 0 R/Resources<</XObject<</I %d 0 R>>>>>>"
            % (pw, ph, rotate, n + 1, n + 2)
        )
        objects.append(b"<</Length %d>>stream\n%s\nendstream" % (len(draw), draw))
        objects.append(
            b"<</Type/XObject/Subtype/Image/Width %d/Height %d%s/Length %d>>stream\n%s\nendstream" % (w, h, extra, len(data), data)
        )
    objects[1] = b"<</Type/Pages/Count %d/Kids[%s]>>" % (len(kids), b" ".join(b"%d 0 R" % k for k in kids))
    out = b"%PDF-1.5\n" + b"".join(b"%d 0 obj%s endobj\n" % (k + 1, o) for k, o in enumerate(objects))
    return out + b"trailer<</Root 1 0 R>>\n"


def jpeg(im, extra=b"/ColorSpace/DeviceGray/BitsPerComponent 8/Filter/DCTDecode"):
    b = io.BytesIO()
    im.save(b, "JPEG", quality=85)
    return b.getvalue(), im.width, im.height, extra


class Ocr(unittest.TestCase):
    def check(self, doc, pages=(1,)):
        self.assertEqual(doc.ocr_pages, pages)
        for line in LINES:
            self.assertIn(line, doc.text)

    def test_a_scan_is_read(self):
        doc = fast_pdf_extractor.extract(pdf([jpeg(page())]), ocr=True)
        self.check(doc)
        lines, read = ocr.read(pdf([jpeg(page())]))
        self.assertEqual(read, [0])
        number, x0, y0, x1, y1, text = lines.splitlines()[0].split("\t")
        self.assertEqual((number, text), ("0", LINES[0]))
        # 150 dpi: the line starts 110 pixels from the left, 150 from the top.
        self.assertAlmostEqual(float(x0), 110 * 595 / 1240, delta=8)
        self.assertAlmostEqual(float(y0), 150 * 842 / 1754, delta=8)

    def test_tilted_turned_and_upside_down(self):
        for turn in (2.0, -1.5, 90, 180, 270):
            im = page().rotate(turn, Image.Resampling.BICUBIC, expand=turn in (90, 270), fillcolor=255)
            with self.subTest(turn=turn):
                self.check(fast_pdf_extractor.extract(pdf([jpeg(im)]), ocr=True))

    def test_the_picture_is_put_where_the_page_has_it(self):
        # Stored upside down and mirrored, turned right again by the matrix.
        flipped = jpeg(page().transpose(Image.Transpose.FLIP_TOP_BOTTOM))
        self.check(fast_pdf_extractor.extract(pdf([flipped], "q 595 0 0 -842 0 842 cm /I Do Q"), ocr=True))
        mirrored = jpeg(page().transpose(Image.Transpose.FLIP_LEFT_RIGHT))
        self.check(fast_pdf_extractor.extract(pdf([mirrored], "q -595 0 0 842 595 0 cm /I Do Q"), ocr=True))

    def test_one_bit_fax_and_stencil(self):
        im = page().point(lambda v: 255 if v > 128 else 0).convert("1")
        b = io.BytesIO()
        im.save(b, "TIFF", compression="group4")
        t = Image.open(io.BytesIO(b.getvalue()))
        at, n = t.tag_v2[273][0], t.tag_v2[279][0]
        black_is_1 = b"false" if t.tag_v2[262] == 0 else b"true"
        data = b.getvalue()[at : at + n]
        fax = b"/BitsPerComponent 1/Filter/CCITTFaxDecode/DecodeParms<</K -1/Columns %d/BlackIs1 %s>>" % (im.width, black_is_1)
        for extra in (b"/ColorSpace/DeviceGray" + fax, b"/ImageMask true" + fax):
            with self.subTest(extra=extra):
                self.check(fast_pdf_extractor.extract(pdf([(data, im.width, im.height, extra)]), ocr=True))

    def test_born_digital_and_broken_files_are_left_alone(self):
        text = b"%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj 2 0 obj<</Type/Pages/Count 1/Kids[3 0 R]>>endobj " \
               b"3 0 obj<</Type/Page/Parent 2 0 R>>endobj trailer<</Root 1 0 R>>"
        self.assertEqual(ocr.read(text), ("", []))
        broken = (b"not a picture at all" * 100, 1240, 1754, b"/ColorSpace/DeviceGray/BitsPerComponent 8/Filter/DCTDecode")
        doc = fast_pdf_extractor.extract(pdf([broken, jpeg(page())]), ocr=True)
        self.check(doc, pages=(2,))
        huge = (b"\xff\xd8\xff", 100000, 100000, b"/ColorSpace/DeviceGray/BitsPerComponent 8/Filter/DCTDecode")
        self.assertEqual(ocr.read(pdf([huge])), ("", []))


if __name__ == "__main__":
    unittest.main()
