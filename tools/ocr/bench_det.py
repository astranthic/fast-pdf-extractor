"""Detectors: time per page and lines found, at several input sizes."""
import time
from common import *
import numpy as np
import onnxruntime as ort
from PIL import Image


def boxes(prob, thresh=0.2, box_thresh=0.4, unclip=1.4):
    import cv2
    m = (prob > thresh).astype(np.uint8)
    n, lab, stats, _ = cv2.connectedComponentsWithStats(m, connectivity=4)
    sums = np.bincount(lab.ravel(), prob.ravel(), n)
    out = []
    for i in range(1, n):
        x, y, w, h, area = stats[i]
        if w < 3 or h < 3 or sums[i] / area < box_thresh:
            continue
        d = w * h * unclip / (2 * (w + h))
        out.append((x - d, y - d, x + w + d, y + h + d))
    return out


MEAN, STD = np.float32([0.485, 0.456, 0.406]), np.float32([0.229, 0.224, 0.225])
pages = [(n, pdf, p) for n, pdf, ps in TUNE for p in ps]
ims = [render(pdf, p, 200) for _, pdf, p in pages]
truth = [lines_of(pdf, p) for _, pdf, p in pages]

for model in ("PP-OCRv6_tiny_det", "PP-OCRv6_small_det", "PP-OCRv5_mobile_det"):
    o = ort.SessionOptions()
    o.intra_op_num_threads = 1
    o.log_severity_level = 3
    s = ort.InferenceSession(str(W / "models" / model / "inference.onnx"), o, providers=["CPUExecutionProvider"])
    for long in (736, 960, 1280):
        t = time.time()
        covered = total = found = 0
        for im, lines in zip(ims, truth):
            k = long / max(im.size)
            w, h = round(im.width * k / 32) * 32, round(im.height * k / 32) * 32
            a = np.asarray(im.resize((w, h), Image.BILINEAR), np.float32) / 255
            x = ((a[None] - MEAN[:, None, None]) / STD[:, None, None])[None].astype(np.float32)
            prob = s.run(None, {s.get_inputs()[0].name: x})[0][0, 0]
            fx, fy = 72 / 200 * im.width / w, 72 / 200 * im.height / h
            got = [(a * fx, b * fy, c * fx, d * fy) for a, b, c, d in boxes(prob)]
            found += len(got)
            # A line of the truth is found if one box holds its middle line almost entirely.
            for x0, y0, x1, y1, _ in lines:
                cy = (y0 + y1) / 2
                inside = [max(0, min(x1, g[2]) - max(x0, g[0])) for g in got if g[1] <= cy <= g[3]]
                total += 1
                covered += sum(inside) >= 0.95 * (x1 - x0)
        print(f"{model:22} {long:5}: {1000*(time.time()-t)/len(ims):6.0f} ms/page  lines covered {100*covered/total:5.1f}%  boxes {found} for {total} lines")
