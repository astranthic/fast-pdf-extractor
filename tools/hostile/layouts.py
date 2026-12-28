"""layouts.py PACK N [SEED] : N PDFs with pages of text and lines thrown about, for the `fuzz` example. Where mutate.py breaks
files, this makes whole ones that no program would: columns that cross, grids that do not close, words on top of each other,
sizes and places far out. It is what reading order, paragraphs and tables have to survive."""
import random
import struct
import sys

WORDS = ["a", "the", "Table", "1.", "(a)", "-", "12.50", "$", "%", "....", "self-", "ing", "CHAPTER", "IV", "Fig.", "3:", "§", "word.", "End!", "?", "_____", "|", "*", "#", "e.g.", "Dr.", "[1]", "\\(", "\\)", "\\\\", "<a>", "&amp;"]
ODD = [0, 1, -1, 0.001, 5, 9.99, 10, 100, 611, 612, 700, 791, 1e6, -1e6, 1e30]


def number(r, top):
    return r.choice(ODD) if r.random() < 0.03 else round(r.uniform(-20, top + 20), r.choice([0, 1]))


def page(r):
    out = []
    kind = r.random()
    if r.random() < 0.5:  # ruled lines, whole and broken grids
        x = sorted(number(r, 600) for _ in range(r.randint(1, 8)))
        y = sorted(number(r, 780) for _ in range(r.randint(1, 12)))
        for v in y:
            out.append("%s %s %s 0.5 re f" % (x[0], v, x[-1] - x[0] if r.random() < 0.9 else r.choice(ODD)))
        for v in x:
            if r.random() < 0.7:
                out.append("%s %s 0.5 %s re f" % (v, y[0], y[-1] - y[0]))
    columns = [number(r, 500) for _ in range(r.randint(1, 5))]
    size = r.choice([8, 10, 12])
    for k in range(int(r.choice([3, 30, 200, 900]) * r.random()) + 1):
        font = r.choice(["F", "F", "B", "C"])
        s = size if r.random() < 0.9 else r.choice([0, 0.1, 3, 24, 200, 1e5])
        x = r.choice(columns) + (r.random() * 30 if r.random() < 0.2 else 0)
        y = 780 - (k % 60) * size * 1.2 if kind < 0.7 else number(r, 780)
        text = " ".join(r.choice(WORDS) if r.random() < 0.6 else "".join(r.choice("abcdefghij XYZ0123456789.,:;-") for _ in range(r.randint(1, 9))) for _ in range(r.randint(1, 12)))
        if r.random() < 0.02:  # turned, mirrored or squashed
            a = r.choice(["0 1 -1 0", "0 -1 1 0", "-1 0 0 -1", "1 0 0 0", "1 0.5 0 1"])
            out.append("BT /%s %s Tf %s %s %s Tm (%s) Tj ET" % (font, s, a, x, y, text))
        else:
            out.append("BT /%s %s Tf %s Tr %s %s Td (%s) Tj ET" % (font, s, 3 if r.random() < 0.02 else 0, x, y, text))
    r.shuffle(out) if r.random() < 0.2 else None
    return "\n".join(out)


def pdf(seed):
    r = random.Random(seed)
    n = r.choice([1, 1, 2, 3, 6, 9])
    fonts = ["Helvetica", "Helvetica-Bold", "Courier"]
    kids = " ".join("%d 0 R" % (6 + 2 * k) for k in range(n))
    objects = ["<</Type/Catalog/Pages 2 0 R>>", "<</Type/Pages/Count %d/Kids[%s]>>" % (n, kids)]
    objects += ["<</Type/Font/Subtype/Type1/BaseFont/%s/Encoding/WinAnsiEncoding>>" % f for f in fonts]
    again = page(r)
    for k in range(n):
        content = again if r.random() < 0.3 else page(r)
        turn = r.choice([0, 0, 0, 90, 180, 270])
        box = r.choice(["0 0 612 792"] * 6 + ["0 0 3 3", "0 0 14400 14400", "-500 -500 100 100"])
        objects.append("<</Type/Page/Parent 2 0 R/Rotate %d/MediaBox[%s]/Contents %d 0 R/Resources<</Font<</F 3 0 R/B 4 0 R/C 5 0 R>>>>>>" % (turn, box, 7 + 2 * k))
        objects.append("<</Length %d>>stream\n%s\nendstream" % (len(content), content))
    out = "%PDF-1.4\n" + "".join("%d 0 obj%s endobj\n" % (i, o) for i, o in enumerate(objects, 1))
    return (out + "trailer<</Root 1 0 R>>\n").encode("latin-1")


if __name__ == "__main__":
    first = int(sys.argv[3]) if len(sys.argv) > 3 else 0
    with open(sys.argv[1], "wb") as out:
        for k in range(int(sys.argv[2])):
            f = pdf(first + k)
            out.write(struct.pack("<I", len(f)) + f)
