# Blocks, tables and Markdown

State on 28 December 2026, branch `feat/markdown`.

## How it works

The text path is untouched. Blocks are built from `layout` (every character with its place).

1. **Page** (`src/blocks/page.rs`, all cores): words; a page set sideways is turned; scans with an invisible text layer are read;
   drop caps; captioned and ruled tables are cut out; lines; gutters (strips of white with long lines, or a bulleted list, on both
   sides); reading order by cutting at gutters; then tables shown only by words standing under each other.
2. **Document** (`src/blocks.rs`): usual size and line distance; running heads and page numbers by repetition and place; title,
   headings (size, weight, face, numbering, room above, bookmarks, structure tags) and their levels; lists; code; captions;
   footnotes; paragraphs joined across columns and pages; hyphens judged by the document's own words; sentences with boxes
   (`src/blocks/text.rs`).
3. **Tables** (`src/table.rs`): as before for captioned ones; without caption from grids, rules of one width, and alignment.
   `tables()` returns both (label and caption empty for the new ones).
4. **Markdown** (`src/markdown.rs`): GitHub tables, fences, `**`/`*`, links, escapes only where needed.

`add_lines` puts OCR lines in as characters. npm: `extract(source, { markdown: true })`.

## Sidebars, framed titles, wrapped cells

- A **sidebar** (article history, keywords) has its own baselines, off those of the text beside it, and often short lines.
  Such a strip counts as a gutter when the prose begins at it; the sidebar is read first, from where it starts to where it ends.
  It needs at least one line where both sides stand together: without one no strip is looked for.
- Rules of one width around a **title block** are no table: too many of its lines are single, wide and in the middle.
- **Cells centred** in their rows: every line with several cells has as many lines above its middle as below.
  Only then are lines joined, and only then do labels that have lines of their own make a column.
- Lines dropped from a table as notes stay in the text, and two cells that start at one place are joined, not overwritten.

## Scores

Truth: 25 tune and 25 exam pages written by hand from page pictures (`race/truth/`). **The exam pages were not scored.**
One exam file (hmrc-sa100) was looked at afterwards for lost text; no code was changed for it.

Tune pages (we tuned on these, so they flatter us):

| | head F1 | level | para start | para whole | order | cell F1 | pair F1 | false tables | leaked heads |
|---|---|---|---|---|---|---|---|---|---|
| ours | 87.1 | 90.3 | 96.5 | 87.5 | 93.7 | 82.8 | 78.4 | 1 | 1/36 |
| pymupdf4llm | 80.0 | 70.5 | 84.3 | 73.7 | 94.3 | 62.3 | 60.5 | 4 | 33/36 |
| markitdown | 0.0 | 0.0 | 74.5 | 45.5 | 92.8 | 27.9 | 21.6 | 55 | 26/36 |

A few truth lines were corrected after seeing output (paragraphs that run over a column; a term and its definition as one row).

150 PMC articles against their XML (seed 1; also tuned on): headings found 74.7% (83.7% of ours right), level order 87.0%,
paragraphs starting right 91.8%, whole 74.9%, text found 98.2%, order 97.3%.

Captioned tables, `race/tables.py` on 250 PMC papers (455 tables), before and after, identical: found 96.0%, cells F1 78.7,
pairs F1 75.1.

## Plain text

Byte for byte as before on 111 files (corpus and test PDFs, 0 and 1 threads). Since that check only blocks, Markdown, tests
and tools changed; the only edits to the text path's files are two visibility keywords. Speed was not compared side by side.

## Speed and memory

Measured on a 16-core laptop at load 20 or more, so only rough:

- source2e (1,617 pages): 1.24 to 1.37 s on all cores, 2.2 to 2.6 s on one; 2.9 s user CPU. An early, simpler version took
  0.61 s. **"Well under a second" is not shown for the current code.** Plain text: 0.045 s.
- Peak memory for that file about 430 to 490 MB above the start (measured before and at the last change).
- cs224n lecture17 0.06 to 0.10 s; uk-human-rights-act (pictures only) 2 to 4 ms. Reports of 1.85 s and 9.8 s did not
  reproduce, also not with the lead's build (user CPU 0.15 s and 0.002 s).

## Robustness and tests

Fuzzing with overflow checks: 6,000 generated layouts (`tools/hostile/layouts.py`) and 15,600 damaged files, 0 bad, slowest
0.19 s. Run before the last three commits (column rule, heading rules, parallel assembly). Rust library tests 50 pass, both
Python test files pass, npm 12 of 12 (built before those commits).

## Known faults

- Forms (IRS 1040): garbled top lines, false headings, a checkbox block read as a table.
- Run-in headings ("2.1. Patients. Patients were ...") stay bold text inside the paragraph, not headings.
- Headings are still missed: italic or regular-face ones without much room, small ones without a bold font name.
- A term and its definition side by side become one paragraph.
- Figures: axis labels and diagram text come out as short paragraphs.
- Multi-row or unruled table headings are sometimes merged or left outside the table.
- Cells wrapped at the top of their rows, or in two columns at once, still come out as a row per line.
- Where a file has text clipped away or under 1.6 points it is left out, though plain text has it (hmrc-sa100 page 1: whole
  form pages as thumbnails; pages 2 to 10 lose nothing).

## Running the scorer

    ../bin/build-py .        # takes the shared cpu lock itself: do not wrap it in `heavy`
    export PYTHONPATH=bindings/python
    python3 race/markdown.py run ours race/truth/tune.txt PDFS out.json
    python3 race/markdown.py score race/truth/tune.txt out.json -v
    python3 race/markdown.py page PDFS DOC N OUTDIR     # picture of a page and our blocks
    python3 race/markdown.py share PDFS tune            # pages that lose words
    python3 race/markdown.py pmc DIR 150 1
    python3 race/markdown.py time ours PDFS tune

`pymupdf4llm` and `markitdown` are run by the same script from a throwaway venv.

## Next steps, in order

1. Freeze, then score the exam pages once, ours and both other tools.
2. Time source2e on an idle machine; if over a second, profile the block step (per-word strings are the likely cost).
3. Fuzz again and rebuild npm on the final commit; compare plain text speed side by side.
4. Forms: no headings and no tables from checkbox blocks.
5. Run-in headings; headings without a bold font name.
6. Lower memory (`Draft` keeps a link string for every word).
