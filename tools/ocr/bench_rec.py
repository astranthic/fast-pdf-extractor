"""Recognisers on exact line crops of rendered born-digital pages."""
import time
from common import *
import numpy as np
import onnxruntime as ort
from PIL import Image

DPI = int(os.environ.get("DPI", 200))
crops = []
for name, pdf, pages in TUNE:
    for p in pages:
        im = render(pdf, p, DPI)
        k = DPI / 72
        for x0, y0, x1, y1, text in lines_of(pdf, p):
            h = y1 - y0
            if h < 3 or (x1 - x0) < h * 0.5:
                continue
            box = (max(0, int((x0 - 0.15 * h) * k)), max(0, int((y0 - 0.12 * h) * k)), min(im.width, int((x1 + 0.15 * h) * k) + 1), min(im.height, int((y1 + 0.3 * h) * k) + 1))
            if box[2] - box[0] < 4 or box[3] - box[1] < 4:
                continue
            crops.append((im.crop(box), text))
print(len(crops), "lines at", DPI, "dpi")

for model in sys.argv[1:]:
    keys = [""] + load_keys(model) + [" "]
    o = ort.SessionOptions()
    o.intra_op_num_threads = 1
    t = time.time()
    s = ort.InferenceSession(str(W / "models" / model / "inference.onnx"), o, providers=["CPUExecutionProvider"])
    load = time.time() - t
    for batch in (1, 8):
        arr = []
        for im, text in crops:
            w = max(16, round(48 * im.width / im.height))
            arr.append(np.asarray(im.resize((w, 48), Image.BILINEAR), np.float32) / 127.5 - 1)
        order = sorted(range(len(arr)), key=lambda i: arr[i].shape[1])
        out = [""] * len(arr)
        t = time.time()
        for f in range(0, len(order), batch):
            ids = order[f : f + batch]
            w = (arr[ids[-1]].shape[1] + 7) // 8 * 8
            x = np.zeros((len(ids), 3, 48, w), np.float32)
            for n, i in enumerate(ids):
                x[n, :, :, : arr[i].shape[1]] = arr[i]
            y = s.run(None, {s.get_inputs()[0].name: x})[0]
            best = y.argmax(2)
            for n, i in enumerate(ids):
                seq = best[n]
                keep = (seq != 0) & np.concatenate(([True], seq[1:] != seq[:-1]))
                out[i] = "".join(keys[c] for c in seq[keep])
        took = time.time() - t
        errs = chars = found = total = 0
        cer_sp = 0
        for (im, text), got in zip(crops, out):
            a, b = norm(text), norm(got)
            errs += lev(a, b)
            chars += len(a)
            f_, t_, _ = bag(a, b)
            found += f_
            total += t_
        print(f"{model:32} batch {batch}: CER {100*errs/chars:5.2f}%  words {100*found/total:5.1f}%  {1000*took/len(crops):6.1f} ms/line  load {load:.2f}s")
    if os.environ.get("SHOW"):
        bad = [(norm(t), norm(g)) for (_, t), g in zip(crops, out) if norm(t) != norm(g)]
        for a, b in bad[:: max(1, len(bad) // 25)]:
            print(" T", a, "\n G", b)
