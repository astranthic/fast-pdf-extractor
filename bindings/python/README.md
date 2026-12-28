# fast-pdf-extractor for Python

Very fast PDF text extraction. Written in Rust, no other packages needed.

```bash
pip install fast-pdf-extractor --find-links https://github.com/astranthic/fast-pdf-extractor/releases/expanded_assets/v0.4.0
```

```python
import fast_pdf_extractor

doc = fast_pdf_extractor.extract("paper.pdf")      # a path, bytes, or a file opened with "rb"
print(doc.text)                          # all text
for number, page in enumerate(doc, 1):   # page by page
    print(number, page)

# Many files, on all cores. A broken file gives a PDFError in its place.
for result in fast_pdf_extractor.extract_many(["a.pdf", "b.pdf"]):
    if isinstance(result, fast_pdf_extractor.PDFError):
        print("could not read:", result)
    else:
        print(result.page_count)

# Tables that have a caption such as "Table 3".
for table in fast_pdf_extractor.tables("paper.pdf"):
    print(table.page, table.caption, table.rows)
```

Other Python threads keep running while a PDF is read. Scanned pages give no text (there is no OCR), and files that need a password
raise `PDFError`.

Before you use it on files from strangers, read the
[limits](https://github.com/astranthic/fast-pdf-extractor#limits). MIT license.
