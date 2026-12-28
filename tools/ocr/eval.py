"""Scores on made scans: character errors (in reading order), words found and words right, seconds per page.
usage: eval.py [--engine ours|rapidocr|tesseract] FILE.pdf ... (truth beside each as .txt)"""
import os, sys, time, json, subprocess, tempfile
from collections import defaultdict
from common import *
import fast_pdf_extractor._ocr as o
for k, v in os.environ.items():
    if k.startswith("OCR_"):
        setattr(o, k[4:], type(getattr(o, k[4:]))(float(v)))
import fast_pdf_extractor as f

engine = "ours"
args = sys.argv[1:]
if args[0] == "--engine":
    engine, args = args[1], args[2:]
threads = int(os.environ.get("T", 4))


def pictures(path):
    d = tempfile.mkdtemp()
    subprocess.run(["pdftoppm", "-r", "200", "-gray", "-png", path, d + "/p"], check=True)
    return [f"{d}/{n}" for n in sorted(os.listdir(d))]


def rapid(path):
    from rapidocr_onnxruntime import RapidOCR
    global engine_object
    if "engine_object" not in globals():
        engine_object = RapidOCR(intra_op_num_threads=threads)
    out = []
    for p in pictures(path):
        res, _ = engine_object(p)
        out.append("\n".join(r[1] for r in (res or [])))
    return out


def tesseract(path):
    T = W / "tesseract"
    env = {**os.environ, "LD_LIBRARY_PATH": str(T / "usr/lib/x86_64-linux-gnu"), "TESSDATA_PREFIX": str(T / "usr/share/tesseract-ocr/4.00/tessdata"), "OMP_THREAD_LIMIT": "1"}
    return [subprocess.run([str(T / "usr/bin/tesseract"), p, "-", "-l", "eng"], env=env, capture_output=True, text=True).stdout for p in pictures(path)]


sums = defaultdict(lambda: [0] * 6)
times = defaultdict(lambda: [0.0, 0.0, 0])
for path in args:
    variant = Path(path).stem.split("-", 1)[1]
    truth = open(path[:-4] + ".txt").read().split("\f")
    t, c = time.time(), time.process_time()
    if engine == "ours":
        got = f.extract(path, ocr=True, threads=threads).pages
    else:
        got = globals()[{"rapidocr": "rapid", "tesseract": "tesseract"}[engine]](path)
    times[variant][0] += time.time() - t
    times[variant][1] += time.process_time() - c
    times[variant][2] += len(truth)
    for a, b in zip(truth, got + [""] * len(truth)):
        a, b = norm(a), norm(b)
        found, total, read = bag(a, b)
        s = sums[variant]
        for i, v in enumerate((lev(a, b), len(a), found, total, read)):
            s[i] += v
    if os.environ.get("EACH"):
        a, b = norm(" ".join(truth)), norm(" ".join(got))
        found, total, read = bag(a, b)
        print(f"  {Path(path).stem:30} CER {100*lev(a,b)/max(1,len(a)):5.1f}  found {100*found/max(1,total):5.1f}")
total = [0] * 6
tt = [0.0, 0.0, 0]
for v in sorted(sums):
    s, (wall, cpu, n) = sums[v], times[v]
    total = [x + y for x, y in zip(total, s)]
    tt = [x + y for x, y in zip(tt, times[v])]
    print(f"{engine:9} {v:12} CER {100*s[0]/s[1]:5.2f}%  words found {100*s[2]/s[3]:5.1f}%  right {100*s[2]/max(1,s[4]):5.1f}%  {wall/n:5.2f} s/page wall  {cpu/n:5.2f} CPU  ({n} pages)")
s = total
print(f"{engine:9} {'ALL':12} CER {100*s[0]/s[1]:5.2f}%  words found {100*s[2]/s[3]:5.1f}%  right {100*s[2]/max(1,s[4]):5.1f}%  {tt[0]/tt[2]:5.2f} s/page wall  {tt[1]/tt[2]:5.2f} CPU")
