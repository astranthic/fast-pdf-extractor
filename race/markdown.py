"""Markdown against hand-made truth, and next to other tools.

  markdown.py run TOOL TRUTH PDFS OUT       per truth page: what TOOL gives, and the time per document
  markdown.py score TRUTH OUT...            scores of one or more runs
  markdown.py page PDFS DOC N OUTDIR        picture of page N and what we give for it, to look at
  markdown.py time TOOL PDFS SPLIT          seconds and pages over a split of PDFS/index.tsv
  markdown.py share PDFS SPLIT              pages whose blocks hold less (or much more) than the plain text: lost words
  markdown.py pmc DIR N SEED                headings and paragraphs against the XML of PMC articles (one per folder)

TOOL is ours, pymupdf4llm or markitdown (the last two only for comparison).

Truth, one page after "== path page":
  H1 A heading (its level counts only against the other headings of the page)
  P The first words ... the last words          a paragraph, in reading order
  L The first words ... the last words          a list item
  T cell | cell | cell                          a table row; rows that follow each other are one table
  X text of a running header, footer or page number: must not appear
  # a remark"""
import collections
import json
import os
import re
import subprocess
import sys
import time
import unicodedata


def norm(s):
    s = unicodedata.normalize("NFKC", s).lower()
    return "".join(c for c in s if c.isalnum())


def cellnorm(s):
    s = unicodedata.normalize("NFKC", s).lower()
    for a in "‐‑‒–—−­":
        s = s.replace(a, "-")
    return re.sub(r"<br>|[\s​*_`\\]+", "", s)


def truth(path):
    pages = []
    for line in open(path, encoding="utf-8"):
        line = line.rstrip("\n")
        if line.startswith("== "):
            doc, n = line[3:].rsplit(" ", 1)
            pages.append({"doc": doc, "page": int(n), "items": [], "tables": [], "absent": []})
            table = False
            continue
        if not line or line.startswith("#"):
            continue
        kind, _, rest = line.partition(" ")
        if kind == "T":
            row = [cellnorm(c) for c in rest.split("|")]
            if not table:
                pages[-1]["tables"].append([])
            pages[-1]["tables"][-1].append(row)
            table = True
            continue
        table = False
        if kind == "X":
            pages[-1]["absent"].append(rest)
        elif kind[0] == "H":
            pages[-1]["items"].append(("H", int(kind[1:] or 1), rest))
        else:
            pages[-1]["items"].append((kind, 0, rest))
    return pages


def from_markdown(md):
    """Blocks of a Markdown text: (kind, level, text) and tables."""
    items, tables, para, fence = [], [], [], False

    def flush():
        if para:
            items.append(("P", 0, " ".join(para)))
            para.clear()

    table = []
    for line in md.split("\n"):
        s = line.strip()
        if s.startswith("```"):
            flush()
            fence = not fence
            continue
        if fence:
            items.append(("P", 0, s))
            continue
        if s.startswith("|") and s.endswith("|"):
            flush()
            cells = [c.strip() for c in re.split(r"(?<!\\)\|", s[1:-1])]
            if not all(re.fullmatch(r":?-{2,}:?", c) for c in cells if c):
                table.append([cellnorm(c) for c in cells])
            continue
        if table:
            tables.append(table)
            table = []
        m = re.match(r"(#{1,6})\s+(.*)", s)
        if m:
            flush()
            items.append(("H", len(m.group(1)), re.sub(r"[*_`]", "", m.group(2))))
            continue
        m = re.match(r"(?:[-*+•]|\d{1,3}[.)])\s+(.*)", s)
        if m:
            flush()
            para.append(m.group(1))
            continue
        if not s or re.fullmatch(r"-{3,}|\*{3,}", s):
            flush()
            continue
        para.append(s)
    flush()
    if table:
        tables.append(table)
    clean = lambda t: re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", t).replace("**", "").replace("\\", "")
    return [(k, l, clean(t)) for k, l, t in items], tables


def ours(pdf, pages):
    import fast_pdf_extractor as f

    data = open(pdf, "rb").read()
    t = time.time()
    f._read(data, f._MARKDOWN, 0)
    took = time.time() - t
    blocks = json.loads(f._read(data, f._BLOCKS, 0)[0])["blocks"]
    out = {}
    for n in pages:
        items, tables = [], []
        for b in blocks:
            if b["page"] != n - 1 or b["kind"] in ("header", "footer"):
                continue
            if b["kind"] == "table":
                tables.append([[cellnorm(c) for c in r] for r in b["rows"]])
            elif b["kind"] in ("title", "heading"):
                items.append(("H", 0 if b["kind"] == "title" else b["level"], b["text"]))
            else:
                # As the Markdown shows it: "- (a) ...".
                m = b.get("marker", "")
                keep = m and m != "•" and not re.fullmatch(r"\d{1,3}[.)]", m)
                items.append(("P", 0, f"{m} {b['text']}" if keep else b["text"]))
        out[n] = (items, tables)
    return out, took


def pymupdf4llm(pdf, pages):
    import pymupdf4llm as m

    t = time.time()
    chunks = m.to_markdown(pdf, page_chunks=True, show_progress=False)
    took = time.time() - t
    return {n: from_markdown(chunks[n - 1]["text"]) for n in pages}, took


def markitdown(pdf, pages):
    import tempfile

    from markitdown import MarkItDown

    md = MarkItDown()
    t = time.time()
    md.convert(pdf)
    took = time.time() - t
    out = {}
    with tempfile.TemporaryDirectory() as d:
        for n in pages:
            one = f"{d}/{n}.pdf"
            subprocess.run(["pdfseparate", "-f", str(n), "-l", str(n), pdf, one], check=True)
            out[n] = from_markdown(md.convert(one).text_content)
    return out, took


TOOLS = {"ours": ours, "pymupdf4llm": pymupdf4llm, "markitdown": markitdown}


def run(tool, truthfile, pdfs, out):
    want = collections.defaultdict(list)
    for p in truth(truthfile):
        want[p["doc"]].append(p["page"])
    result = {}
    for doc, pages in want.items():
        try:
            got, took = TOOLS[tool](os.path.join(pdfs, doc), pages)
        except Exception as e:
            print(f"{doc}: {e!r}"[:200])
            continue
        print(f"{took:8.2f}s  {doc}", flush=True)
        for n, (items, tables) in got.items():
            result[f"{doc} {n}"] = {"items": items, "tables": tables, "time": took}
    json.dump(result, open(out, "w"))


def same(want, got):
    """How much of `want` (a heading) is `got`."""
    a, b = norm(want), norm(got)
    if not a or not b:
        return False
    return a == b or (a in b or b in a) and min(len(a), len(b)) >= 0.7 * max(len(a), len(b))


def ends(text):
    a, sep, b = text.partition(" ... ")
    return norm(a), norm(b) if sep else norm(text)[-24:]


def parts(g):
    cells = collections.Counter(c for r in g for c in r if c)
    pairs = collections.Counter()
    for i, r in enumerate(g):
        filled = [c for c in r if c]
        for a, b in zip(filled, filled[1:]):
            pairs["r", a, b] += 1
        for j, c in enumerate(r):
            if c:
                for q in g[i + 1:]:
                    if j < len(q) and q[j]:
                        pairs["d", c, q[j]] += 1
                        break
    return cells, pairs


def score_page(t, got, c):
    items, tables = got["items"], got["tables"]
    # Headings
    want = [x for x in t["items"] if x[0] == "H"]
    have = [x for x in items if x[0] == "H"]
    used, matched = set(), []
    for h in want:
        for k, g in enumerate(have):
            if k not in used and same(h[2], g[2]):
                used.add(k)
                matched.append((h[1], g[1]))
                break
    c["h_want"] += len(want)
    c["h_have"] += len(have)
    c["h_hit"] += len(matched)
    for i, a in enumerate(matched):
        for b in matched[i + 1:]:
            c["level_all"] += 1
            c["level_ok"] += (a[0] > b[0]) - (a[0] < b[0]) == (a[1] > b[1]) - (a[1] < b[1])
    # Paragraphs: found where they start, and ending where they end.
    paras = [ends(x[2]) for x in t["items"] if x[0] in "PL"]
    blocks = [norm(x[2]) for x in items]
    stream = "".join(blocks)
    places = []
    used = set()
    for start, end in paras:
        head = start[:24]
        hit = next((k for k, b in enumerate(blocks) if k not in used and (b.startswith(head) or b[:8].endswith(head) or head in b[:len(head) + 8])), None)
        c["p_want"] += 1
        if hit is not None:
            used.add(hit)
            c["p_start"] += 1
            tail = end[-20:]
            c["p_whole"] += blocks[hit].endswith(tail) or tail in blocks[hit][-len(tail) - 6:]
        c["p_found"] += head in stream
        at = stream.find(head)
        if at >= 0:
            places.append(at)
    for a, b in zip(places, places[1:]):
        c["o_all"] += 1
        c["o_ok"] += a < b
    c["p_have"] += sum(1 for x in items if x[0] == "P" and len(norm(x[2])) > 3)
    # Tables
    a_cells, a_pairs, b_cells, b_pairs = collections.Counter(), collections.Counter(), collections.Counter(), collections.Counter()
    for g in t["tables"]:
        x, y = parts(g)
        a_cells += x
        a_pairs += y
    for g in tables:
        x, y = parts(g)
        b_cells += x
        b_pairs += y
    c["t_want"] += len(t["tables"])
    c["t_have"] += len(tables)
    c["t_false"] += len(tables) if not t["tables"] else 0
    c["t_pages"] += bool(t["tables"])
    c["cells_hit"] += sum((a_cells & b_cells).values())
    c["cells_want"] += sum(a_cells.values())
    c["cells_have"] += sum(b_cells.values())
    c["pairs_hit"] += sum((a_pairs & b_pairs).values())
    c["pairs_want"] += sum(a_pairs.values())
    c["pairs_have"] += sum(b_pairs.values())
    # Running headers and footers that came through.
    for x in t["absent"]:
        c["x_all"] += 1
        key = norm(x)
        c["x_leak"] += any(b == key or len(key) > 8 and key in b for b in blocks)


def f1(hit, want, have):
    return 200 * hit / max(1, want + have)


def score(truthfile, runs, verbose):
    pages = truth(truthfile)
    print(f"{len(pages)} pages")
    print(f"{'run':24} {'head F1':>7} {'level':>6} {'para start':>10} {'whole':>6} {'text':>5} {'order':>6} {'cell F1':>7} {'pair F1':>7} {'false tab':>9} {'leaks':>6}")
    for path in runs:
        got = json.load(open(path))
        c = collections.Counter()
        for t in pages:
            key = f"{t['doc']} {t['page']}"
            one = collections.Counter()
            score_page(t, got.get(key, {"items": [], "tables": []}), one)
            c += one
            if verbose:
                print(f"    {key:60} head {one['h_hit']}/{one['h_want']}/{one['h_have']}  para {one['p_whole']}/{one['p_start']}/{one['p_want']}  cells {one['cells_hit']}/{one['cells_want']}/{one['cells_have']}  leak {one['x_leak']}")
        pct = lambda a, b: 100 * c[a] / max(1, c[b])
        print(
            f"{os.path.basename(path)[:24]:24} {f1(c['h_hit'], c['h_want'], c['h_have']):7.1f} {pct('level_ok', 'level_all'):6.1f} {pct('p_start', 'p_want'):10.1f} {pct('p_whole', 'p_want'):6.1f} {pct('p_found', 'p_want'):5.1f} {pct('o_ok', 'o_all'):6.1f} "
            f"{f1(c['cells_hit'], c['cells_want'], c['cells_have']):7.1f} {f1(c['pairs_hit'], c['pairs_want'], c['pairs_have']):7.1f} {c['t_false']:9} {c['x_leak']:3}/{c['x_all']}"
        )


def show(pdfs, doc, n, out):
    import fast_pdf_extractor as f

    os.makedirs(out, exist_ok=True)
    path = os.path.join(pdfs, doc)
    stem = f"{out}/{os.path.basename(doc)[:-4]}-{n}"
    subprocess.run(["pdftoppm", "-f", str(n), "-l", str(n), "-r", "60", "-png", "-singlefile", path, stem], check=True)
    blocks = json.loads(f._read(open(path, "rb").read(), f._BLOCKS, 0)[0])["blocks"]
    print(stem + ".png")
    for b in blocks:
        if b["page"] != n - 1:
            continue
        tag = b["kind"] + (str(b["level"]) if b["level"] else "")
        print(f"[{tag}{' ' + b['marker'] if b.get('marker') else ''}] {b['text']}")
        for r in b.get("rows", []):
            print("    | " + " | ".join(r))


def timing(tool, pdfs, split):
    rows = [l.rstrip("\n").split("\t") for l in open(os.path.join(pdfs, "index.tsv"))][1:]
    total, pages, failed = 0.0, 0, 0
    for r in rows:
        if r[6] != split:
            continue
        try:
            if tool == "ours":
                import fast_pdf_extractor as f

                data = open(os.path.join(pdfs, r[0]), "rb").read()
                t = time.time()
                f._read(data, f._MARKDOWN, 0)
                took = time.time() - t
            else:
                took = TOOLS[tool](os.path.join(pdfs, r[0]), [])[1]
        except Exception as e:
            print(f"{r[0]}: {e!r}"[:200])
            failed += 1
            continue
        print(f"{took:8.3f}s {r[2]:>5} pages  {r[0]}", flush=True)
        total += took
        pages += int(r[2])
    print(f"{tool} {split}: {pages} pages in {total:.2f} s ({pages / max(total, 1e-9):.0f} pages/s), {failed} failed")


def share(pdfs, split):
    """Letters of all blocks, headers and footers too, against those of the
    plain text, page by page."""
    import fast_pdf_extractor as f

    letters = lambda t: sum(c.isalnum() for c in t)
    total, lost, worst = 0, 0, []
    for r in [l.rstrip("\n").split("\t") for l in open(os.path.join(pdfs, "index.tsv"))][1:]:
        if split not in (r[6], "all"):
            continue
        data = open(os.path.join(pdfs, r[0]), "rb").read()
        plain = [letters(p) for p in f._read(data, f._TEXT, 0)[0].split("\f")]
        have = collections.Counter()
        for b in json.loads(f._read(data, f._BLOCKS, 0)[0])["blocks"]:
            # A paragraph or table that goes on counts where it starts: so sum up over pages.
            have[b["page"]] += letters(b["text"]) + letters(b.get("marker", "")) + sum(letters(c) for row in b.get("rows", []) for c in row)
        whole, got = sum(plain), sum(have.values())
        total += whole
        lost += max(0, whole - got)
        if whole > 200 and not 0.9 <= got / whole <= 1.1:
            # The pages that are short even with what their neighbours hold.
            pages = [k + 1 for k, n in enumerate(plain) if n > 200 and sum(have[j] for j in (k - 1, k)) < 0.7 * n]
            worst.append((got / whole, r[0], pages[:8]))
    print(f"{split}: {100 * lost / max(total, 1):.2f}% of letters lost")
    for share_, name, pages in sorted(worst):
        print(f"{share_:6.2f} {name} pages {pages}")


def article(xml):
    """Headings and paragraphs of the body of a JATS article, and every title
    it has anywhere (to tell a false heading)."""
    import xml.etree.ElementTree as E

    t = open(xml, encoding="utf8", errors="ignore").read()
    t = re.sub(r"<!DOCTYPE[^>]*(\[[^\]]*\])?[^>]*>", "", t, count=1)
    t = re.sub(r"&(?!#|amp;|lt;|gt;|quot;|apos;)\w+;", " ", t)
    root = E.fromstring(t.encode())
    body = root.find("body")
    heads, paras = [], []
    titles = ["".join(e.itertext()) for e in root.iter() if e.tag in ("title", "article-title", "subtitle")]
    titles += ["abstract", "references", "acknowledgements", "acknowledgments", "keywords", "introduction", "footnotes"]
    if body is None:
        return heads, paras, titles
    skip = {"table-wrap", "fig", "disp-formula", "supplementary-material", "boxed-text", "fn", "table"}

    def text(e):
        return (e.text or "") + "".join(("" if c.tag in skip else text(c)) + (c.tail or "") for c in e)

    def walk(e, depth):
        for c in e:
            if c.tag in skip:
                continue
            if c.tag == "title" and e.tag == "sec":
                heads.append((depth, text(c)))
            elif c.tag == "p":
                paras.append(text(c))
                walk(c, depth)
            else:
                walk(c, depth + (c.tag == "sec"))

    walk(body, 0)
    return heads, paras, titles


def pmc_one(folder):
    import glob

    import fast_pdf_extractor as f

    xml, pdf = glob.glob(folder + "/*.nxml") + glob.glob(folder + "/*.xml"), glob.glob(folder + "/*.pdf")
    c = collections.Counter()
    if not xml or not pdf:
        return c
    try:
        heads, paras, titles = article(xml[0])
        blocks = json.loads(f._read(open(pdf[0], "rb").read(), f._BLOCKS, 0)[0])["blocks"]
    except Exception:
        return c
    have = [b for b in blocks if b["kind"] in ("heading", "title")]
    body = [norm(b["text"]) for b in blocks if b["kind"] in ("paragraph", "list_item")]
    used, matched = set(), []
    for depth, h in heads:
        for k, b in enumerate(have):
            if k not in used and (same(h, b["text"]) or same(h, re.sub(r"^[\d.]+\s*", "", b["text"]))):
                used.add(k)
                matched.append((depth, b["level"]))
                break
    c["h_want"] = len(heads)
    plain = {norm(t) for t in titles} | {norm(re.sub(r"^[\d.]+\s*", "", t)) for t in titles}
    for b in have:
        if b["kind"] == "heading":
            c["h_have"] += 1
            t = norm(b["text"])
            c["h_right"] += t in plain or norm(re.sub(r"^[\d.]+\s*", "", b["text"])) in plain
    c["h_hit"] = len(matched)
    for i, a in enumerate(matched):
        for b in matched[i + 1:]:
            c["level_all"] += 1
            c["level_ok"] += (a[0] > b[0]) - (a[0] < b[0]) == (a[1] > b[1]) - (a[1] < b[1])
    stream = "".join(body)
    places = []
    for p in paras:
        n = norm(p)
        if len(n) < 60:
            continue
        c["p_want"] += 1
        hit = next((b for b in body if b.startswith(n[:30])), None)
        c["p_start"] += hit is not None
        c["p_whole"] += hit is not None and n[-30:] in hit and len(hit) < len(n) * 1.15 + 20
        at = stream.find(n[:30])
        c["p_found"] += at >= 0
        if at >= 0:
            places.append(at)
    for a, b in zip(places, places[1:]):
        c["o_all"] += 1
        c["o_ok"] += a < b
    c["files"] = 1
    return c


def pmc(root, n, seed):
    import random

    folders = sorted(os.path.join(root, x) for x in os.listdir(root))
    random.Random(int(seed)).shuffle(folders)
    c = collections.Counter()
    for folder in folders[:int(n)]:
        c += pmc_one(folder)
    pct = lambda a, b: 100 * c[a] / max(1, c[b])
    print(f"{c['files']} articles: headings found {pct('h_hit', 'h_want'):.1f}% (right {pct('h_right', 'h_have'):.1f}%)  level order {pct('level_ok', 'level_all'):.1f}%  paragraphs start {pct('p_start', 'p_want'):.1f}%  whole {pct('p_whole', 'p_want'):.1f}%  text {pct('p_found', 'p_want'):.1f}%  order {pct('o_ok', 'o_all'):.1f}%")


if __name__ == "__main__":
    what, a = sys.argv[1], [x for x in sys.argv[2:] if x != "-v"]
    if what == "run":
        run(*a)
    elif what == "score":
        score(a[0], a[1:], "-v" in sys.argv)
    elif what == "page":
        show(a[0], a[1], int(a[2]), a[3])
    elif what == "time":
        timing(*a)
    elif what == "pmc":
        pmc(*a)
    elif what == "share":
        share(*a)
    else:
        sys.exit(__doc__)
