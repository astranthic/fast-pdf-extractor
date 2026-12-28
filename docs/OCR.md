# OCR (`ocr=True`)

State: 28 December 2026, stopped by the owner to be continued. It works; the memory goal is not met, several things are
unmeasured, and no other OCR engine was compared. All numbers below come from a shared laptop (AMD Ryzen 7 4800H, no
graphics card used) under a load of 16 to 30, so **times are too high and vary**; take them as rough.

## How it works

1. `src/scan.rs` picks the pages. A file whose pages name no large picture ends there: nothing is decoded. Otherwise
   the page is interpreted and read if pictures cover it and it has hardly any words of its own:
   - under 10 characters of text and pictures over 15% of the page, or
   - pictures over half the page, under 200 visible characters, and no usable hidden text layer (under 20 characters,
     or sure garbage from a poor earlier reading), or
   - pictures over 80% of the page and the visible text is garbage.

   So a page with a good text layer is not read again, and a page with 200 or more characters of its own is not read
   even if a picture on it holds words. Visible text of a page that is read (a stamp) is kept and merged in.
2. The engine does not draw. The page's pictures are taken from the file (JPEG, JPEG 2000, fax, raw, JBIG2; soft
   masks, stencils, MRC layers) and put at their places in `_ocr.py` (rotation, mirroring, any angle), at the pictures'
   resolution within 110 to 220 dpi. Inline pictures and text drawn as vector outlines are not read.
3. `src/jbig2.rs` decodes JBIG2 (Pillow cannot): generic, refinement, symbol, text, halftone and table segments,
   arithmetic, Huffman and MMR, globals. Sizes, symbol and instance counts and total work are bounded.
4. PaddleOCR's line detector finds the lines. The page's tilt and whether it lies on its side come from the shape of
   the found areas; upside down is tried when the recogniser is unsure. Lines are read one per thread.
5. Lines read with confidence under 0.65 are dropped. Chinese characters on a mostly Latin line are suppressed. Where
   reading is doubtful, the Arabic model is tried and only taken if its output is mostly Arabic letters.
6. Lines are ordered by columns (a gutter with running text on both sides), then row by row.

Coordinates are those of the straightened page: a tilt is taken out. A page on its side is given upright, scaled to
fit the page.

## Models and licences

| file | model | size | licence |
|---|---|---|---|
| `det.onnx` | PP-OCRv6 tiny detector | 1.8 MB | Apache 2.0 |
| `rec.onnx` | PP-OCRv6 tiny recogniser (Latin, Chinese, Japanese) | 4.5 MB | Apache 2.0 |
| `arabic.onnx` | PP-OCRv5 mobile Arabic recogniser | 8.0 MB | Apache 2.0 |

They are in git in `bindings/python-ocr` (package `fast-pdf-extractor-ocr`, which the extra `[ocr]` depends on), with
sources, revisions and sha256 in its `NOTICE`. Nothing is downloaded at run time. **The wheel of that package was
never built or installed**; tests use `PYTHONPATH=bindings/python:bindings/python-ocr`. Other dependencies: numpy,
onnxruntime, Pillow.

Test files in `src/jbig2_tests` come from SerenityOS (BSD 2-Clause, see `SOURCE` there).

## Measured

### Choosing the models

Recognisers on 678 lines cut at exact places from born-digital pages at 200 dpi (tuning documents), one thread:

| recogniser | characters wrong | words right | ms per line |
|---|---|---|---|
| PP-OCRv6 tiny (chosen) | 1.0% | 96.9% | 22 |
| PP-OCRv6 small | 0.8% | 98.1% | 108 |
| PP-OCRv5 mobile | 1.2% | 97.9% | 145 |
| English PP-OCRv5 mobile | 3.1 to 4.2% | 93 to 95% | 157 |
| Latin PP-OCRv5 mobile | 4.0 to 5.0% | 91 to 93% | 130 |

Detectors on 13 such pages, one thread (a line counts as found if one box holds 95% of it):

| detector, longer side | ms per page | lines found |
|---|---|---|
| v6 tiny, 736 / 960 / 1280 | 99 / 136 / 263 | 89.6 / 89.7 / 89.0% |
| v6 small, 960 | 292 | 89.4% |
| v5 mobile, 960 | 255 | 90.2% |

The recogniser only takes lines 48 pixels high. Squeezing lines narrower cost accuracy (0.8 of the width: 6.9% to 7.6%
characters wrong). int8 gave nothing here: static (convolutions, per tensor) broke the model (85% wrong) and was no
faster; dynamic (matrix products only) kept the accuracy and was slower.

### Made scans (exact truth)

Born-digital pages rendered, spoiled and wrapped in a PDF again; six **tuning** documents, 13 pages per kind, 4
threads. Characters wrong are counted in reading order, so wrong order counts too.

| kind | characters wrong | words found | words right |
|---|---|---|---|
| fax, 300 dpi | 6.7% | 96.9% | 98.1% |
| JBIG2, 200 dpi | 6.7% | 97.3% | 98.3% |
| JPEG, 200 dpi, tilt, blur, noise | 6.9% | 96.1% | 97.5% |
| poor JPEG, 150 dpi | 7.3% | 94.3% | 96.1% |
| all | 6.9% | 96.1% | 97.5% |

About 1.3 s per page wall, 4.3 CPU seconds per page at that load. Much of the character error is order: one form page
(IRS W-9) is at 16%, the other five documents are between 0.3 and 6%.

The settings were chosen on these documents. **The exam documents were made but never scored.**

One thread (CPU and wall equal): 2.2, 3.9 and 1.2 s per page on a two-column paper, a dense form and a court filing.
Two pages of a paper with 8 threads, models loading included: 1.9 s.

### Memory (peak of the whole Python process)

| | peak |
|---|---|
| one thread, three documents | 226 MB |
| four threads, three documents | 485 MB |
| default threads, four documents in one process (the lead's measurement) | 592 MB |
| before detections were run one at a time, eight documents | 1320 MB |

The goal was about 300 MB. A detection takes about 150 MB while it runs; recognition on 8 threads adds about 80 MB.

### Other checks

- JBIG2: all 119 conformance files that hold the same picture decode to it exactly; damaged and random streams end
  without a panic. Two JBIG2 masks of a real scan equal what poppler extracts. `annex-h.jbig2` (another picture) was
  not compared with anything.
- Tests: `bindings/python/tests/test_ocr.py` (scan, tilt 2 and -1.5 degrees, 90/180/270 degrees, flipped and mirrored
  matrices, fax and stencil, born-digital and broken files), `scan::tests`, `jbig2::tests`.

## Not measured

- Tesseract and RapidOCR: no comparison at all (speed, memory or accuracy). `tools/ocr/eval.py` has the hooks.
- Real scans: looked at by eye only; no truth was written, no error rates.
- Arabic: **never run on Arabic text**, so neither the model's choice nor the right-to-left reordering is verified.
  Chinese and Japanese were not tested either.
- Time on an idle machine; 1, 4 and 8 threads side by side; model load time on its own.
- Hostile files beyond the unit tests; there is no time limit per document.

## Known faults

- Peak memory is well above the goal with more than one thread.
- Handwriting still gives garbage lines: much of it is "read" with confidence 0.7 to 0.8, the same as hard print, so
  the 0.65 limit cannot tell them apart.
- Reading order: forms, and pages where a column has few long lines, can come out interleaved or split; a wide table on
  a two-column page may be read column by column.
- A page with its own text and a picture full of words is not read (see the rules above).
- Whether `markdown`/`structured` show the text of a page whose good hidden layer was kept depends on the block
  builder keeping hidden characters; not checked here.
- Cyrillic, Greek, Korean, Thai and Indic scripts have no model.

## Test material and scripts

Outside git, next to the worktrees (`worktrees/four-modes/`): `pdfs/` (corpus, `pdfs/scans` real scans with
`index.tsv`, split tune/exam), `ocr-work/jbig2-tests/` (the full SerenityOS set). `tools/ocr/` reads `OCRPDFS` (default
`../pdfs` beside the repository) and `OCRWORK` (default `../ocr-work`). The scripts need `pdftoppm` and rapidfuzz;
`bench_*.py` also need PyYAML, `bench_det.py` OpenCV, and the models under `$OCRWORK/models/<name>/` from
`huggingface.co/PaddlePaddle/<name>_onnx` (`inference.onnx`, `inference.yml`).

```sh
build-py .                                   # or: cargo build --release in bindings/ffi, copy the library
export PYTHONPATH=bindings/python:bindings/python-ocr
python3 tools/ocr/make_scans.py              # $OCRWORK/made/{tune,exam}/*.pdf and truth
T=4 EACH=1 python3 tools/ocr/eval.py $OCRWORK/made/tune/*.pdf
T=8 python3 tools/ocr/mem.py FILE.pdf ...    # peak memory and time over several files
OCR__DETECT=736 python3 tools/ocr/eval.py ...   # try a setting of _ocr.py (OCR_ + its name)
JBIG2_TESTS=$OCRWORK/jbig2-tests cargo test --lib jbig2
python3 -m unittest bindings/python/tests/test_ocr.py
```

`make_scans.py` once crashed Python because the library was rebuilt (copied over in place) while it ran: build first.

## Next steps, in order

1. Memory: decode large pictures smaller and free them before recognition; smaller detector input (736 was as
   accurate in one run); fewer default threads; measure with `mem.py`.
2. Score the exam documents; write truth for some real scans of `pdfs/scans` and score those.
3. Compare with Tesseract and RapidOCR (`eval.py --engine`; Tesseract unpacked under `$OCRWORK/tesseract`).
4. Test Arabic on real Arabic pages (and Chinese); fix what shows.
5. Handwriting: a better sign than mean confidence (per word, or a page-wide judgement).
6. Build and install both wheels in a clean environment; time on an idle machine with 1, 4 and 8 threads.
7. Reading order on forms and tables; a time limit and fuzzing for hostile files.
