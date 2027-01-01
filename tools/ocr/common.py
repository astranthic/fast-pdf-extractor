import json, os, re, subprocess, sys, unicodedata
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
# OCRWORK: where made scans and downloaded models go (not in git). OCRPDFS: the folder of test PDFs.
W = Path(os.environ.get("OCRWORK", REPO.parent / "ocr-work"))
PDFS = Path(os.environ.get("OCRPDFS", REPO.parent / "pdfs"))
sys.path[:0] = [str(REPO / "bindings" / "python"), str(REPO / "bindings" / "python-ocr")]

# (name, file, pages from 1). Tune and exam never share a document.
TUNE = [("attention", "academic/attention-1706-03762.pdf", [2, 4, 8]), ("bert", "academic/bert-1810-04805.pdf", [3, 7]),
        ("scotus", "legal/scotus-loper-bright-22-451.pdf", [8, 15]), ("w9", "forms/irs-fw9.pdf", [1, 4]),
        ("bash", "manuals/gnu-bash-manual.pdf", [20, 31]), ("ipcc", "reports/ipcc-ar6-syr-spm.pdf", [6, 9])]
EXAM = [("resnet", "academic/resnet-1512-03385.pdf", [1, 5, 7]), ("adam", "academic/adam-1412-6980.pdf", [2, 6]),
        ("consumer", "legal/uk-consumer-rights-2015.pdf", [15, 40]), ("f1040", "forms/irs-f1040.pdf", [1, 2]),
        ("nist", "reports/nist-sp800-53r5.pdf", [40, 101]), ("coreutils", "manuals/gnu-coreutils-manual.pdf", [30, 101])]


def render(pdf, page, dpi):
    from PIL import Image
    (W / "made").mkdir(parents=True, exist_ok=True)
    out = W / "made" / f"{Path(pdf).stem}-{page}-{dpi}"
    if not out.with_suffix(".png").exists():
        subprocess.run(["pdftoppm", "-gray", "-cropbox", "-r", str(dpi), "-f", str(page), "-l", str(page), "-png", "-singlefile", str(PDFS / pdf), str(out)], check=True)
    return Image.open(out.with_suffix(".png")).convert("L")


def norm(s):
    s = unicodedata.normalize("NFKC", s)
    for a, b in (("’", "'"), ("‘", "'"), ("“", '"'), ("”", '"'), ("−", "-"), ("–", "-"), ("—", "-"), ("‐", "-"), ("…", "..."), ("∗", "*")):
        s = s.replace(a, b)
    return " ".join(s.split())


def lev(a, b):
    from rapidfuzz.distance import Levenshtein
    return Levenshtein.distance(a, b)


def words(s):
    return re.findall(r"\w+(?:[.,'’-]\w+)*", norm(s).lower())


def bag(truth, got):
    """(found words of the truth, words of the truth, words read)"""
    from collections import Counter
    t, g = Counter(words(truth)), Counter(words(got))
    return sum((t & g).values()), sum(t.values()), sum(g.values())


def lines_of(pdf, page):
    """Lines of print of a born-digital page: (x0, y0, x1, y1, text) in points."""
    import fast_pdf_extractor as f
    blocks = json.loads(f._read(str(PDFS / pdf), f._BLOCKS, 0)[0])["blocks"]
    return [(*b["bbox"], b["text"]) for b in blocks if b["page"] == page - 1 and b["text"].strip()]


def load_keys(model):
    import yaml
    d = yaml.safe_load(open(W / "models" / model / "inference.yml"))
    return [str(c) for c in d["PostProcess"]["character_dict"]]
