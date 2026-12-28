<h1 align="center">fast-pdf-extractor</h1>

<p align="center"><b>Very fast PDF text extraction for Python, Node.js and Rust. Written from scratch, zero dependencies.</b></p>

<p align="center">
  <a href="https://github.com/astranthic/fast-pdf-extractor/actions/workflows/ci.yml"><img src="https://github.com/astranthic/fast-pdf-extractor/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-black" alt="MIT license"></a>
  <img src="https://img.shields.io/badge/dependencies-0-black" alt="Zero dependencies">
</p>

<p align="center">
  <a href="#quick-start">Quick start</a> ·
  <a href="#use-it-in-your-code">Use it in your code</a> ·
  <a href="#benchmarks">Benchmarks</a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="#limits">Limits</a> ·
  <a href="CONTRIBUTING.md">Contributing</a>
</p>

---

A 1,617-page PDF in **8 ms** on all cores, or 51 ms on one. No PDFium, no MuPDF, no C libraries and no crates: the
decompressor, decryption, font decoder and page reader are all in this repository.

> [!WARNING]
> **Early software.** Do not use it on PDFs from people you do not trust yet: specially made files can still crash or hang it.

## Quick start

### Python

```bash
pip install fast-pdf-extractor --find-links https://github.com/astranthic/fast-pdf-extractor/releases/expanded_assets/v0.4.0
```

```python
import fast_pdf_extractor
doc = fast_pdf_extractor.extract("paper.pdf")          # a path, bytes, or an open file
print(doc.page_count, doc.text)
results = fast_pdf_extractor.extract_many(["a.pdf", "b.pdf"])   # many files, all cores
```

Ready for Linux (x86-64 and ARM), macOS and Windows, Python 3.9 or newer. More in [bindings/python](bindings/python/README.md).

### Node.js, Next.js and the browser

```bash
npm install https://github.com/astranthic/fast-pdf-extractor/releases/download/v0.4.0/fast-pdf-extractor-0.4.0.tgz
```

```js
import { extract } from "fast-pdf-extractor";
const { text, pages } = await extract(await readFile("paper.pdf"));   // or a File from a form
```

It is WebAssembly: nothing to compile, and it runs in route handlers and in client components. More, with a complete Next.js example,
in [bindings/npm](bindings/npm/README.md).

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

### In the browser

```bash
cargo run --release --bin serve             # then open http://localhost:4100
```

Drop in one PDF or a whole folder, read the text, and compare speed and text with PDFium. It only listens on your own computer.

<img src="docs/images/test-page.png" alt="The test page: two PDFs read in 2 ms, 27 times faster than PDFium, with 99.98% matching characters" width="720">

## Use it in your code

Install it first: see [Quick start](#quick-start).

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

# 6. Tables that have a caption such as "Table 3"
for table in fast_pdf_extractor.tables("paper.pdf"):
    print(table.page, table.caption, table.rows)
```

From a terminal, without writing code: `python -m fast_pdf_extractor paper.pdf > paper.txt`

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
| Scanned PDFs | No text comes out. That needs OCR, which is not planned |
| Files that need a password | Not supported: they give a clear error |
| Arabic and Hebrew | Put in reading order. Right in most files we know the text of, but vowel marks and Nastaliq script (Urdu) still have errors. Arabic stored as ready-shaped letters keeps those letter forms |
| Tables | Only those with a caption ("Table 3 ..."), in English |
| Headings, Markdown | Not produced |
| ARM, macOS, Windows | Tested on every change, but not as fast on ARM, which has no hand-written vector code yet |

See [ROADMAP.md](ROADMAP.md) for what comes next.

## Contributing

Bug reports, odd PDFs and pull requests are welcome. Start with [CONTRIBUTING.md](CONTRIBUTING.md). Report crashes that could be a
security problem [in private](SECURITY.md).

## License

[MIT](LICENSE). Encoding tables come from Adobe and Unicode data: see [THIRD_PARTY.md](THIRD_PARTY.md).
