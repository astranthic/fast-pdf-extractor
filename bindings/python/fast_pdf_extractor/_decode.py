"""Scores to places: the best places over all windows of a document. numpy only.

The same steps as in training, so that the thresholds tuned there hold here; change both together.
"""

import re
import unicodedata
import numpy as np

ROOM, FIELDS = 1024, 12
FAR = 0.65  # a row's value printed outside every row of its list: taken from this score on (tune.json "far")
SOLO = 0  # one printed value for one field only: 1 = amounts in the rows of a table, 2 = also the dates and amounts outside tables (required fields keep theirs)


def windows(text, off, room=ROOM):
    """stretches of the text that end at a line (or a sentence) and overlap by a quarter"""
    n, out, a = len(off), [], 0
    while True:
        b = min(n, a + room)
        if b < n:
            for k in range(b, max(a + room // 2, b - 200), -1):
                if "\n" in text[off[k - 1][1] : off[k][0]] or text[off[k][0] - 1 : off[k][0]] == "\n":
                    b = k
                    break
        out.append((a, b))
        if b >= n:
            return out
        a2 = max(a + 1, b - room // 4)
        for k in range(a2, min(b, a2 + 120)):
            if "\n" in text[off[k - 1][1] : off[k][0]] or text[off[k][0] - 1 : off[k][0]] == "\n":
                a2 = k
                break
        a = a2


def soft(x):
    return 1 / (1 + np.exp(-x))


def spans(p, none, kind, many, top=6, most=None):
    """p: 3 x tokens. Candidates (score 0..1, start, end) of one window."""
    most = most or {"number": 14, "date": 16, "text": 60, "record": 600, "passage": 220}[kind]
    s, e, i = p
    n = len(s)
    if n == 0:
        return []
    inside = np.concatenate([[0], np.cumsum(i)])
    starts = [k for k in np.argsort(-s, kind="stable")[: 64 if many else top] if s[k] > (-1.5 if many else -8)]
    out = []
    for a in starts:
        b = np.arange(a, min(n, a + most))
        if many:  # not over the start of the next one
            nxt = np.nonzero(s[a + 1 : a + most] > max(0.0, s[a] - 2))[0]
            if len(nxt):
                b = b[: nxt[0] + 1]
        v = e[b] + 0.5 * (inside[b + 1] - inside[a]) / (b - a + 1)
        k = int(np.argmax(v))
        b = int(b[k])
        out.append((float(s[a]), float(e[b]), float((inside[b + 1] - inside[a]) / (b - a + 1)), int(a), b))
    if many:
        return [(float(soft((x[0] + x[1] + x[2]) / 3)), x[3], x[4]) for x in out]
    # against "not here", as in reading tests: what beats it by most
    z = lambda x, nul: x - np.logaddexp(np.logaddexp.reduce(s if x is s else e), nul)
    ls, le = s - np.logaddexp(np.logaddexp.reduce(s), none[0]), e - np.logaddexp(np.logaddexp.reduce(e), none[1])
    return [(float(np.exp((ls[x[3]] + le[x[4]]) / 2)), x[3], x[4]) for x in out]


def inside(raw, zone, kind, floor):
    """the best value for one record: only tokens of its region count"""
    best = None
    for a, p in raw:
        u, v = zone[0] - a, zone[1] - a
        if u < 0 or v >= p.shape[1]:
            continue
        s, e, i = p[:, u : v + 1]
        k = int(np.argmax(s))
        most = {"number": 14, "date": 16}.get(kind, 80)
        for k in np.argsort(-s, kind="stable")[:3]:
            w = e[k : k + most] + 0.5 * np.cumsum(i[k : k + most]) / np.arange(1, len(e[k : k + most]) + 1)
            m = int(np.argmax(w))
            sc = float(soft((s[k] + e[k + m] + np.mean(i[k : k + m + 1])) / 3))
            if sc >= floor and (best is None or sc > best[0]):
                best = (sc, int(k) + zone[0], int(k) + m + zone[0])
    return best


def separate(found, floor):
    """best first, no overlaps"""
    keep = []
    for x in sorted(found, reverse=True):
        if x[0] >= floor and all(x[2] < y[1] or x[1] > y[2] for y in keep):
            keep.append(x)
    return sorted(keep, key=lambda x: x[1])


IDENT = re.compile(r"(?<![\w-])(?=[\w./-]*\d)[A-Za-z0-9][\w./-]{3,}\w(?![\w-])")


def scope(text, desc):
    """(start, end) of the part a field asks about when its description names one thing of many ("the items of order B-1017"
    in an export of 200 orders), else None. The part runs from that name to the next name of the same shape."""
    for m in IDENT.finditer(desc or ""):
        w = m[0]
        if re.search(r"(e\.?g\.?|example|like|such as|format|i\.e\.)[^.;]{0,30}$", desc[: m.start()], re.I) or not re.search(
            r"\d{2}", w
        ):
            continue
        if re.fullmatch(r"(19|20)\d\d([-/.]\d+)*|\d{1,4}[-/.]\d{1,2}[-/.]\d{1,4}|[\d.]+", w):
            continue  # a date or a plain number is no name
        same = re.compile(r"(?<![\w-])" + "".join(r"\d" if c.isdigit() else re.escape(c) for c in w) + r"(?![\w-])")
        all_ = [(x.start(), x[0]) for x in same.finditer(text)]
        mine = [i for i, (_, v) in enumerate(all_) if v == w]
        if not mine or len({v for _, v in all_}) < 3:
            continue
        best = None
        for i in mine:  # named more than once: the longest part is the thing itself
            a = all_[i][0]
            b = next((q for q, v in all_[i + 1 :] if v != w), len(text))
            lo = all_[i - 1][0] + len(w) if i and all_[i - 1][1] != w else 0
            back = max(text.rfind("\n\n", lo, a), text.rfind("{", lo, a), text.rfind("\n", lo, a))
            a = back if back >= 0 else a
            if best is None or b - a > best[1] - best[0]:
                best = (a, b)
        return best
    return None


def read(run, reader, text, fields, title="", floor=0.5, room=ROOM):
    """run(rows) -> list of (points fields x 3 x tokens of the text, none, kind, pick) per row. Returns per field {"spans": [(score, a, b)]} or {"label": .., "score": ..}."""
    from ._model import cells

    ids, off = reader.text(text)
    rw, cl = cells(text, off)
    cut = windows(text, off, room) if off else []
    rows, where = [], []
    for g in range(0, len(fields), FIELDS):
        fs = [{**f, "of": fields[f["parent"]]["name"] if f.get("parent", -1) >= 0 else ""} for f in fields[g : g + FIELDS]]
        head, at, opts = reader.head(title, fs)
        for a, b in cut:
            h = head + (reader.before(text, off[a][0]) if a else [])
            rows.append(
                {
                    "ids": h + ids[a:b] + [reader.sep],
                    "text": (len(h), len(h) + b - a),
                    "at": at,
                    "opts": opts,
                    "rows": rw[a:b],
                    "cols": cl[a:b],
                }
            )
            where.append((g, a))
    got = [{"spans": [], "vote": []} for _ in fields]
    only = []
    for f in fields:
        z = scope(text, f.get("desc", "")) if f.get("parent", -1) < 0 else None
        only.append(
            z
            and (
                next((k for k, o in enumerate(off) if o[1] > z[0]), 0),
                next((k for k, o in enumerate(off) if o[0] >= z[1]), len(off)),
            )
        )
    for (g, a), (points, none, kind, pick) in zip(where, run(rows)):
        for j in range(points.shape[0]):
            f = fields[g + j]
            x = got[g + j]
            z = only[g + j]
            if z:  # nothing outside the part that is asked about
                u, v = max(0, z[0] - a), min(points.shape[2], z[1] - a)
                if u >= v:
                    continue
                if f["type"] not in ("bool", "enum"):
                    points = points.copy()
                    points[j, :, :u] = -30
                    points[j, :, v:] = -30
            if f["type"] == "bool" or f["type"] == "enum":
                v = kind[j] if f["type"] == "bool" else pick[j][: len(f["options"]) + 1]
                v = np.exp(v - np.logaddexp.reduce(v))
                x["vote"].append(v)
            else:
                x["spans"] += [
                    (s, u + a, v + a)
                    for s, u, v in spans(points[j], none[j], f["type"], f.get("list") or f.get("parent", -1) >= 0)
                ]
                if f.get("parent", -1) >= 0:
                    x.setdefault("raw", []).append((a, points[j]))
    regions = {}
    out = []

    def fl(t, f):
        return floor.get(t + ("!" if f.get("need") else ""), floor.get(t, 0.5)) if isinstance(floor, dict) else floor

    for f, x in zip(fields, got):
        if (
            x["vote"] and f["type"] == "bool"
        ):  # yes needs its own proof: the best place over all parts must reach the floor for yes
            y, n = float(max(v[2] for v in x["vote"])), float(max(v[1] for v in x["vote"]))
            yes = y >= fl("yes", f)
            out.append({"label": 1 if yes else 0 if n >= fl("bool", f) else -1, "score": y if yes else n, "yes": y, "no": n})
        elif x["vote"]:
            best = max(x["vote"], key=lambda v: v[1:].max())
            k = int(best[1:].argmax())
            out.append({"label": k if best[k + 1] >= fl(f["type"], f) else -1, "score": float(best[k + 1])})
        else:
            many = f.get("list") or f.get("parent", -1) >= 0
            if f.get("parent", -1) >= 0 and f["parent"] in regions:  # one value in each record, looked for inside it
                keep = [k for k in (inside(x.get("raw", []), z, f["type"], fl("row", f)) for z in regions[f["parent"]]) if k]
                away = [s for s in x["spans"] if all(s[2] < u or s[1] > v for u, v in regions[f["parent"]])]
                far = separate(away, floor.get("far", FAR) if isinstance(floor, dict) else max(floor, FAR))
            else:
                keep = separate(
                    x["spans"], fl(f["type"], f) if not many else fl("record" if f["type"] == "record" else "list", f)
                )
                keep = keep if many else sorted(keep, reverse=True)[:1]
            if f["type"] == "record":
                regions[len(out)] = [(u, v) for _, u, v in keep]
            out.append({"spans": [(s, *trim(text, off[u][0], off[v][1])) for s, u, v in keep]})
            if f.get("parent", -1) >= 0 and f["parent"] in regions and far:
                out[-1]["far"] = [(s, *trim(text, off[u][0], off[v][1])) for s, u, v in far]
    return solo(fields, out, floor.get("solo", SOLO) if isinstance(floor, dict) else SOLO)


def solo(fields, out, level):
    """the same place given to two fields (an amount as debit and as credit): only the surer one keeps it"""
    if not level:
        return out
    best = {}

    def mine(f, o):
        return (
            "spans" in o
            and f["type"] in ("number", "date")
            and (
                f.get("parent", -1) >= 0 and f["type"] == "number" or level > 1 and f.get("parent", -1) < 0 and not f.get("list")
            )
        )

    for f, o in zip(fields, out):
        if mine(f, o):
            for sc, a, b in o["spans"]:
                best[f.get("parent", -1), a, b] = max(best.get((f.get("parent", -1), a, b), 0), sc)
    for f, o in zip(fields, out):
        if mine(f, o) and (f.get("parent", -1) >= 0 or not f.get("need")):
            o["spans"] = [x for x in o["spans"] if x[0] >= best[f.get("parent", -1), x[1], x[2]]]
    return out


def trim(t, a, b):
    while a < b and t[a].isspace():
        a += 1
    while b > a and (t[b - 1].isspace() or t[b - 1] in ",;:"):
        b -= 1
    while b < len(t) and unicodedata.combining(t[b]):
        b += 1  # an accent written as a sign of its own belongs to its letter
    return a, b
