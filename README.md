<p align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/logo-white.png">
  <img src="docs/images/logo.png" alt="Astranthic" width="260">
</picture>
</p>

<h1 align="center">fast-pdf-extractor</h1>

<p align="center">Gets the text out of PDF files, fast, in Python, Node.js and Rust. Written from scratch, with zero dependencies.</p>

<p align="center"><a href="https://astranthic.github.io/fast-pdf-extractor/"><b>Website</b></a></p>

<p align="center">
  <a href="https://github.com/astranthic/fast-pdf-extractor/actions/workflows/ci.yml"><img src="https://github.com/astranthic/fast-pdf-extractor/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-7c7062" alt="MIT license"></a>
  <img src="https://img.shields.io/badge/dependencies-0-7c7062" alt="Zero dependencies">
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#use-it-in-your-code">Use it in your code</a> ·
  <a href="#benchmarks">Benchmarks</a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="#limits">Limits</a> ·
  <a href="CONTRIBUTING.md">Contributing</a>
</p>

> [!WARNING]
> **Early software.** Do not use it on PDFs from people you do not trust yet: specially made files can still crash or hang it.

## Install

```bash
npm install fast-pdf-extractor    # Node.js, Next.js, browser
pnpm add fast-pdf-extractor
pip install fast-pdf-extractor    # Python 3.9 or newer
```

| Package | Runs on | Cores |
|---|---|---|
| npm / pnpm | Linux, macOS, Windows and browsers (WebAssembly, nothing to compile) | One |
| pip | Linux (x86-64 and ARM) and Windows. **No macOS package yet** | All |

More: [Python](bindings/python/README.md) · [Node.js and Next.js](bindings/npm/README.md) · [the program and the Rust library](#program-and-rust-library)

## Use it in your code

Install it first: see [Install](#install).

### Python

```python
import fast_pdf_extractor

# 1. All the text of one file
doc = fast_pdf_extractor.extract("paper.pdf")
print(doc.page_count)
print(doc.text)

# 2. Page by page, for example to split it up for search or an AI model
for number, page in enumerate(doc, 1):
    print(number, page[:100])

# 3. A file you hold in memory, such as an upload or a download
with open("paper.pdf", "rb") as f:
    data = f.read()
print(fast_pdf_extractor.extract(data).page_count)

# 4. A file that is not a readable PDF raises PDFError
try:
    fast_pdf_extractor.extract(b"not a pdf")
except fast_pdf_extractor.PDFError as e:
    print("could not read:", e)

# 5. Many files at once, on all cores. A broken file does not stop the others.
paths = ["paper.pdf", "other.pdf"]
for path, result in zip(paths, fast_pdf_extractor.extract_many(paths)):
    if isinstance(result, fast_pdf_extractor.PDFError):
        print(path, "failed:", result)
    else:
        print(path, result.page_count)

# 6. Tables, with or without a caption
for table in fast_pdf_extractor.tables("paper.pdf"):
    print(table.page, table.caption, table.rows)

# 7. Markdown: headings, lists, code and tables
doc = fast_pdf_extractor.extract("paper.pdf", markdown=True)
print(doc.markdown)

# 8. Pages that are only a picture (needs: pip install "fast-pdf-extractor[ocr]")
print(fast_pdf_extractor.extract("scan.pdf", ocr=True).text)
```

From a terminal, without writing code: `python -m fast_pdf_extractor paper.pdf > paper.txt`

**Fill a structure:** `extract("invoice.pdf", structure=Invoice)` takes a Pydantic class or a JSON Schema and returns it filled
with values copied from the PDF. It needs a model of your own: [how](bindings/python/README.md#fill-a-structure).

### Node.js

Save as `read.mjs` and run `node read.mjs`.

```js
import { readFile } from "node:fs/promises";
import { extract, tables, PDFError } from "fast-pdf-extractor";

const data = await readFile("paper.pdf");

try {
  const { text, pages, pageCount } = await extract(data);
  console.log(pageCount, text.length);
  pages.forEach((page, i) => console.log(i + 1, page.slice(0, 100)));

  for (const table of await tables(data)) console.log(table.page, table.caption, table.rows);
} catch (e) {
  if (!(e instanceof PDFError)) throw e;
  console.error("could not read:", e.message);
}
```

For Next.js and the browser, see [bindings/npm](bindings/npm/README.md).

### Rust

```rust
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let data = std::fs::read("paper.pdf")?;
    let doc = fast_pdf_extractor::extract(&data, 0)?; // 0 = pick the number of threads
    println!("{} pages", doc.pages);
    for (number, page) in doc.text.split('\x0c').enumerate() {
        println!("{}: {} characters", number + 1, page.chars().count());
    }
    Ok(())
}
```

## Benchmarks

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/bench-one-file-dark.png">
  <img src="docs/images/bench-one-file.png" alt="One PDF of 1,617 pages: PDFium 2,120 ms, fast-pdf-extractor 51.4 ms on one core and 8.2 ms on 8 cores" width="720">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/bench-batch-dark.png">
  <img src="docs/images/bench-batch.png" alt="9,800 PDFs, 192,392 pages on 8 cores: fast-pdf-extractor 7.3 s, pdfboss 84.2 s, PDFium 119.9 s, MuPDF 126.7 s, Poppler 206.7 s" width="720">
</picture>

The second chart is a separate batch test: 9,800 academic PDFs on an 8-core Ryzen 7 4800H laptop, all cores, files in memory.

### Single files

AMD Ryzen 7 4800H (8 cores), Linux, against PDFium 5.15.2. Times in ms, lower is better.

| PDF | Pages | PDFium | fast-pdf-extractor, 1 core | | fast-pdf-extractor, all cores | |
|---|--:|--:|--:|--:|--:|--:|
| LaTeX source book | 1,617 | 2,120 | **51.4** | 41× | **8.2** | 259× |
| PDF specification (encrypted) | 756 | 1,089 | **42.6** | 26× | **5.6** | 196× |
| Paper with heavy drawings | 22 | 355 | **9.3** | 38× | **3.7** | 97× |
| German maths book | 117 | 172 | **9.3** | 18× | **3.3** | 52× |
| Short paper | 8 | 14.8 | **0.46** | 33× | **0.26** | 56× |

**Is the text right?** On 100 PDFs (mostly research papers), 99.85% of the characters match PDFium, in the same order.

Please read these numbers fairly:
- **One core is the engine comparison.** PDFium cannot use several threads on one document.
- PDFium was called from Python through its C functions. Times are taken inside a running process, so they leave out program start.
- The computer was running other work. Differences of a few percent mean nothing.
- Most test files are research papers and manuals. Other kinds of PDF may behave differently.

Method, memory use and more: [docs/RESULTS.md](docs/RESULTS.md). To repeat it: [CONTRIBUTING.md](CONTRIBUTING.md#measuring).

## Program and Rust library

### The program

You need [Rust](https://rustup.rs) and an x86-64 CPU with AVX2 (most since 2013). For other processors see below.

```bash
git clone https://github.com/astranthic/fast-pdf-extractor
cd fast-pdf-extractor
cargo build --release

target/release/fast-pdf-extractor file.pdf > file.txt     # pages are separated by form feeds
target/release/fast-pdf-extractor file.pdf -t 1           # use one thread
target/release/fast-pdf-extractor file.pdf --bench 20     # best and median time in ms
target/release/fast-pdf-extractor file.pdf --tables       # tables, tab-separated, with their captions
target/release/fast-pdf-extractor file.pdf --images out/  # pictures as JPEG, JPEG 2000, PNG or TIFF files
target/release/fast-pdf-extractor --batch out/ *.pdf       # many files at once, one .txt each
```

On an older x86-64 CPU, build with `RUSTFLAGS="-C target-cpu=x86-64" cargo build --release`; on ARM, with `RUSTFLAGS= cargo build
--release`. It works, but takes about 2 to 3 times as long.

### As a Rust library

```toml
[dependencies]
fast-pdf-extractor = { git = "https://github.com/astranthic/fast-pdf-extractor" }
```

```rust
let pdf = std::fs::read("file.pdf")?;
let doc = fast_pdf_extractor::extract(&pdf, 0)?;      // 0 = pick the number of threads
for page in doc.text.split('\x0c') {
    println!("{page}");
}
```

For more than the text, `fast_pdf_extractor::layout::layout` gives every character with its place, size, font and colour, and the lines,
boxes, pictures, links, bookmarks and structure tags of each page. `fast_pdf_extractor::table::all` turns that into tables with rows and cells.

Your own project must switch on the fast code, or it runs 2 to 3 times slower: put this into its `.cargo/config.toml`.

```toml
[build]
rustflags = ["-C", "target-cpu=x86-64-v3"]
```

### Test page

```bash
cargo run --release --bin serve             # then open http://localhost:4100
```

Drop in one PDF or a whole folder, read the text, and compare speed and text with PDFium. It only listens on your own computer.

## How it works

Most PDF engines are built to *draw* pages. This one only wants the text, so it does as little as possible:

- **Jump, do not read.** SIMD code leaps to the next command that can affect text. Colours and shapes are never looked at.
- **Read backwards.** In a PDF the numbers come before the command, so they are read only once the command turns out to matter.
- **Bet first.** Text is written out before the command that shows it has been seen, and taken back if the bet was wrong.
- **Decompress and read together.** Data is used while it is still in the CPU's cache.
- **Compile fonts.** Each font becomes one flat table from character code to text and width.

The full tour is in [docs/DESIGN.md](docs/DESIGN.md). Ideas that failed, with numbers, are in [docs/EXPERIMENTS.md](docs/EXPERIMENTS.md).

## Limits

| | |
|---|---|
| Scanned PDFs | Read them with `ocr=True` (needs the `ocr` extra). Handwriting and scripts other than English, Chinese, Japanese and some Arabic come out poorly |
| Files that need a password | Not supported: they give a clear error |
| Arabic and Hebrew | Put in reading order. Right in most files we know the text of, but vowel marks and Nastaliq script (Urdu) still have errors. Arabic stored as ready-shaped letters keeps those letter forms |
| Tables | Captioned or found by their grid and alignment, mostly in English |
| Headings, Markdown | With `markdown=True`, or `extract(source, { markdown: true })` in Node.js |
| macOS with Python | There is no macOS pip package yet. npm and pnpm work on macOS |
| ARM, macOS, Windows | Tested on every change, but not as fast on ARM, which has no hand-written vector code yet |

See [ROADMAP.md](ROADMAP.md) for what comes next.

## Contributing

Bug reports, odd PDFs and pull requests are welcome. Start with [CONTRIBUTING.md](CONTRIBUTING.md). Report crashes that could be a
security problem [in private](SECURITY.md).

## License

[MIT](LICENSE). Encoding tables come from Adobe and Unicode data: see [THIRD_PARTY.md](THIRD_PARTY.md).
