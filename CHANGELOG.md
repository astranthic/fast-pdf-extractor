# Changelog

What changes for people who use romapdf. The newest is on top; [semver](https://semver.org) applies.

## 0.5.0 - 2027-01-02

### Markdown, blocks and tables
- `extract(pdf, markdown=True)` (Python) gives `.markdown`: headings with levels, lists, code, captions and GitHub-style tables, also for
  tables without a caption. Node.js: `extract(source, { markdown: true })`.
- `tables()` returns tables found by their grid, rules or alignment as well as captioned ones.

### OCR (`ocr=True`)
- Pages that are only a picture are read with PP-OCR models (English, Chinese and Japanese; Arabic tried when the reading is doubtful).
  JBIG2, fax, JPEG 2000 and stencils around the text are decoded from the PDF itself. Needs the `fast-pdf-extractor-ocr` package:
  `pip install "fast-pdf-extractor[ocr]"`.
- Handwriting gives poor lines; Cyrillic, Greek, Korean, Thai and Indic scripts have no model.

### Better pages
- A narrow sidebar (article history, keywords) beside the text is a column of its own; its lines no longer run into the sentences beside it.
- A title block framed by rules is no longer taken for a table.
- Table rows whose cells are centred against a wrapped cell are put back on one row; no text is lost when two cells meet in one place or when
  notes are taken out of a table.

### Fill a structure (Python)
- `extract(pdf, structure=X)`: `X` is a Pydantic model class or a JSON Schema; the result has `.data`, `.missing`, `.sources`
  and, with `markdown=True`, `.data_markdown`. Values are copied from the document. The model is a folder you give
  (`model=` or `FAST_PDF_EXTRACTOR_MODEL`); it runs on the processor with onnxruntime.
- `fast_pdf_extractor.fields.Table` for a table as printed; `pdf_tool(structure=X)` for LangChain.
- `structure=` takes the place of `questions=`, which was never released.
- `model=` also takes the address of a language model's server (OpenAI-compatible or Ollama). The document's text is sent
  there. Values that are not in the text are left out of `.data` and listed in `.unproven`.

## 0.4.0 - 2026-12-28

### New name
- The project is now called fast-pdf-extractor, a name that says what it does. It was romapdf in 0.3.0. Old: `import romapdf`,
  `require("romapdf")`, `romapdf::extract`, the program `romapdf`. New: `import fast_pdf_extractor`, `require("fast-pdf-extractor")`,
  `fast_pdf_extractor::extract`, the program `fast-pdf-extractor`. Nothing else about them has changed.

### Documentation
- A tutorial on using it from Python, Node.js and Rust, in the README.

## 0.3.0 - 2026-12-27

### New name
- The project is now called romapdf. It was blitzpdf until 0.2.0, a name that several other programs have. Old: `import blitzpdf`,
  `require("blitzpdf")`, `blitzpdf::extract`. New: the same with `romapdf`. Nothing else about them has changed.

### Better text
- Arabic, Hebrew, Persian and Urdu: lines are put together from the place of every letter. Vowel marks stay on their letters, words are
  no longer split at a zero width non-joiner, and brackets, numbers, percent signs and e-mail addresses inside such lines are in the right
  order. Reading such a page takes about four times as long as before.
- Web addresses in files made with InDesign no longer come out letter by letter ("h t t p s").
- Headings set with room between all letters come out as words ("ANNUAL REPORT", not "A N N U A L  R E P O R T").
- No false blanks inside Hindi, Bengali and Tamil words, or after an index printed under another.

### Fixed
- Text could depend on the number of threads: a blank too many at the start of a page whose first glyphs have no meaning.
- The Python package for Macs with an Apple processor was marked as one for all Macs.

## 0.2.0 - 2026-12-26

### Security
- Small files made for it could keep a core busy for minutes or hours, or fill the memory. The work and the memory for a document now
  have a limit everywhere, also for layout, tables and pictures. See [SECURITY.md](SECURITY.md).
- A damaged Type 1 font could make `layout` panic.
- Output files are written under another name first and then moved. A link in the output folder is replaced, no longer followed.
- A form feed inside the text of a PDF comes out as a blank, so that a file cannot invent page breaks.
- The test page limits how much it does at once, and sends a content security policy.

### Added
- A Python package and an npm package (WebAssembly), see [bindings](bindings).
- It builds and is tested on Windows, macOS and ARM.
- Predefined Chinese, Japanese and Korean encodings, vertical text, Arabic and Hebrew in reading order.

## 0.1.0

The first version: text on one or all cores, layout, tables, pictures, encrypted files with an empty password, batches.
