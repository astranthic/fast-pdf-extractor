"""A JSON Schema becomes the fields that are asked; the places found become clean typed values.

Nothing is made up: a value is copied from the text, or it is None. The same steps as in training; change both together.
"""

import datetime, re

# a defined term is not a name
ROLE = re.compile(
    r"^(the )?(company|seller|buyer|executive|consultant|client|customer|supplier|vendor|distributor|licensor|licensee|lender|borrower|agent|party|parties|employer|employee|recipient|owner|affiliates?|you|we|us)s?$",
    re.I,
)
MONTH = {m: i + 1 for i, m in enumerate("jan feb mar apr may jun jul aug sep oct nov dec".split())}


def plain(s, root):
    """references, anyOf [x, null] and type lists out of the way"""
    for _ in range(20):
        if "$ref" in s:
            t = root
            for k in s["$ref"].lstrip("#/").split("/"):
                t = t[k]
            s = {**t, **{k: v for k, v in s.items() if k != "$ref"}}
        elif "allOf" in s and len(s["allOf"]) == 1:
            s = {**s["allOf"][0], **{k: v for k, v in s.items() if k != "allOf"}}
        elif "anyOf" in s or "oneOf" in s:
            k = "anyOf" if "anyOf" in s else "oneOf"
            real = [t for t in s[k] if t.get("type") != "null"]
            if not real:
                return {"type": "string"}
            s = {**real[0], **{a: b for a, b in s.items() if a != k}}
        else:
            break
    t = s.get("type")
    if isinstance(t, list):
        s = {**s, "type": next((x for x in t if x != "null"), "string")}
    if "type" not in s:
        s = {**s, "type": "object" if "properties" in s else "array" if "items" in s else "string"}
    return s


SAYS = re.compile(
    r"\b(sentences?|findings?|limitations?|conclusions?|summary|clauses?|provisions?|reasons?|statement|explanation|paragraph|obligations?|terms and conditions|key points?)\b",
    re.I,
)


LONG = re.compile(r"\b(narrative|verbatim|full text|in full|sentences?|paragraph|in the words of|describe what)\b", re.I)
THERE = re.compile(
    r"\b(has|have|contains?|includes?|is there|are there|any|exists?|present|mentions?|provides? for|allowed|permitted|required|must)\b",
    re.I,
)
MONEY = {
    "$": "USD",
    "£": "GBP",
    "€": "EUR",
    "¥": "JPY",
    "₹": "INR",
    "RM": "MYR",
    "US$": "USD",
    "A$": "AUD",
    "C$": "CAD",
    "S$": "SGD",
    "HK$": "HKD",
    "R$": "BRL",
    "₩": "KRW",
    "₦": "NGN",
    "CHF": "CHF",
}
CODES = "USD EUR GBP JPY CNY INR AUD CAD SGD MYR CHF HKD NZD ZAR SEK NOK DKK PLN CZK AED SAR NGN KES BRL MXN KRW THB IDR PHP TRY ILS HUF NAD GHS EGP PKR VND TWD".split()


def fields_of(schema):
    """flat list of fields; `path` says where the value goes. Objects are opened, lists of objects are records."""
    root, out, later = schema, [], {}

    def must(owner, k, v):  # required and not allowed to be empty
        t = v.get("type")
        none = (
            isinstance(t, list)
            and "null" in t
            or v.get("nullable")
            or any(x.get("type") == "null" for x in v.get("anyOf", v.get("oneOf", [])))
        )
        return k in owner.get("required", []) and not none

    def leaf(name, s, path, parent, lst, up, need=False):
        kind, f = s["type"], {
            "name": name,
            "desc": (s.get("description") or "").strip()[:300],
            "parent": parent,
            "path": path,
            "schema": s,
            "need": need,
        }
        if up:
            f["name"] = (
                f"{up} {name}"
                if name.lower()
                in ("name", "date", "amount", "value", "id", "number", "address", "type", "title", "total", "code")
                else name
            )
        if up and not f["desc"]:
            f["desc"] = f"of the {up.replace('_', ' ')}"
        if lst:
            f["list"] = True
        if s.get("enum") and all(isinstance(x, (str, int, float)) for x in s["enum"]):
            f.update(type="enum", options=[str(x).replace("_", " ") for x in s["enum"]], values=s["enum"])
        elif "const" in s:
            return
        elif kind == "boolean":
            f["type"] = "bool"
        elif kind in ("number", "integer"):
            f["type"] = "number"
        elif s.get("format") in ("date", "date-time"):
            f["type"] = "date"
        else:
            f["type"] = (
                "passage"
                if s.get("x-kind") == "passage"
                or SAYS.search(name + " " + f["desc"])
                and lst
                and parent < 0
                or not lst
                and parent < 0
                and LONG.search(f["desc"])
                else "text"
            )
        out.append(f)

    def walk(name, s, path, parent, up, depth, need=False):
        s = plain(s, root)
        if depth > 6 or len(out) > 400:
            return
        if s["type"] == "object":
            for k, v in (s.get("properties") or {}).items():
                walk(k, v, path + [k], parent, name if depth else "", depth + 1, must(s, k, v))
        elif s["type"] == "array":
            it = plain(s.get("items") or {"type": "string"}, root)
            if it["type"] == "object":
                if parent >= 0:  # a list inside a row: a record of its own, asked after the row's columns; deeper ones not
                    if "outer" not in out[parent]:
                        later.setdefault(parent, []).append((name, s, it, path, depth))
                    return
                p = len(out)
                out.append(
                    {
                        "name": name,
                        "desc": (s.get("description") or it.get("description") or "").strip()[:300],
                        "type": "record",
                        "list": True,
                        "parent": -1,
                        "path": path,
                        "schema": s,
                    }
                )
                for k, v in (it.get("properties") or {}).items():
                    walk(k, v, [k], p, "", depth + 1, must(it, k, v))
                for inner, s2, it2, path2, deep in later.pop(p, []):
                    own = (s2.get("description") or it2.get("description") or "").strip()
                    q = len(out)
                    out.append(
                        {
                            "name": inner,
                            "desc": (f"for each of the {name.replace('_', ' ')}" + (": " + own if own else ""))[:300],
                            "type": "record",
                            "list": True,
                            "parent": -1,
                            "path": path2,
                            "schema": s2,
                            "outer": p,
                        }
                    )
                    for k, v in (it2.get("properties") or {}).items():
                        walk(k, v, [k], q, "", deep + 1, must(it2, k, v))
            else:
                leaf(name, {**it, "description": s.get("description") or it.get("description")}, path, parent, True, up, need)
        else:
            leaf(name, s, path, parent, False, up, need)

    walk("", schema, [], -1, "", 0)
    return out, (schema.get("description") or schema.get("title") or "").strip()[:300]


NUM = re.compile(
    r"[-−–(]?\s*(?:[$£€¥₹]|RM|USD|EUR|GBP)?\s*(\d[\d.,' \u00a0]*\d|\d)\s*(%|thousand|million|billion|bn\b|mn\b|[kKmM]\b)?"
)


def number(s, whole=False):
    m = NUM.search(s)
    if not m:
        return None
    t = m[1]
    parts = t.split()  # "1 100,945" is a line number and an amount, not one number
    if len(parts) > 1 and not all(re.fullmatch(r"\d{3}([.,]\d{1,2})?", p) for p in parts[1:]):
        t = max(parts, key=len)
    t = re.sub(r"[ '\u00a0]", "", t)
    neg = m[0].lstrip()[:1] in "-−–(" and (m[0].lstrip()[:1] != "(" or ")" in s[m.end() : m.end() + 3])
    if "," in t and "." in t:
        t = t.replace(",", "") if t.rfind(".") > t.rfind(",") else t.replace(".", "").replace(",", ".")
    elif "," in t:
        t = t.replace(",", "") if re.fullmatch(r"\d{1,3}(,\d{2,3})*,\d{3}", t) else t.replace(",", ".")
    elif t.count(".") > 1:
        t = t.replace(".", "")
    try:
        v = float(t)
    except ValueError:
        return None
    if abs(v) > 1e300:
        return None  # a run of digits, no number
    v *= {"thousand": 1e3, "k": 1e3, "million": 1e6, "m": 1e6, "mn": 1e6, "billion": 1e9, "bn": 1e9}.get((m[2] or "").lower(), 1)
    v = -v if neg else v
    if whole and v != int(v):
        return None  # "3.1" is not a count
    return int(v) if v == int(v) and (whole or abs(v) < 1e15) else round(v, 10)


def date(s, day_first=None):
    """ISO date, or None if the text does not give a full one"""
    t = s.lower()
    y4 = lambda y: int(y) + (0 if len(y) == 4 else 2000 if int(y) < 50 else 1900)
    m = re.search(r"(\d{4})[-/.](\d{1,2})[-/.](\d{1,2})", t)
    if m:
        p = int(m[1]), int(m[2]), int(m[3])
    else:
        m = re.search(
            r"(\d{1,2})(?:st|nd|rd|th)?(?:\s+day)?(?:\s+of)?[\s.\-/,]*(jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*[\s.,\-/']*(\d{4}|\d{2})\b",
            t,
        )
        if m:
            p = y4(m[3]), MONTH[m[2]], int(m[1])
        else:
            m = re.search(
                r"(jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*[\s.\-]*(\d{1,2})(?:st|nd|rd|th)?[\s,.\-/']+(\d{4}|\d{2})\b",
                t,
            )
            if m:
                p = y4(m[3]), MONTH[m[1]], int(m[2])
            else:
                m = re.search(r"\b(\d{1,2})[-/.](\d{1,2})[-/.](\d{4}|\d{2})\b", t)
                if not m:
                    return None
                a, b = int(m[1]), int(m[2])
                d1 = a > 12 or (b <= 12 and (day_first if day_first is not None else "." in m[0]))
                p = (y4(m[3]), b, a) if d1 else (y4(m[3]), a, b)
    try:
        return datetime.date(*p).isoformat()
    except ValueError:
        return None


def day_first(text):
    """does this document write 25/12 or 12/25? None if it does not show"""
    v = [0, 0]
    for a, b in re.findall(r"\b(\d{1,2})[/\-.](\d{1,2})[/\-.](?:\d{4}|\d{2})\b", text):
        v[0] += int(a) > 12 >= int(b)
        v[1] += int(b) > 12 >= int(a)
    return None if v[0] == v[1] else v[0] > v[1]


def currency(text, near=None):
    """the ISO code of the money in a text: a printed code first, then the sign that is used most"""
    codes = [(len(re.findall(rf"\b{c}\b", text)), c) for c in CODES]
    best = max(codes)
    if best[0]:
        return best[1]
    signs = {}
    for m in re.finditer(r"(US\$|A\$|C\$|S\$|HK\$|R\$|[$£€¥₹₩₦]|\bRM(?=\s?\d))", text):
        signs[m[1]] = signs.get(m[1], 0) + 1
    return MONEY[max(signs, key=signs.get)] if signs else None


def bare(v, f):
    """without the printed label in front ("Invoice No: 77" for the invoice number) and without tags; a name that only begins like its field ("Bank Negara") stays"""
    v = re.sub(r"</?[A-Za-z][\w:-]*>?", " ", v) if "</" in v or "/>" in v else v
    words = [w for w in re.split(r"[\W_]+", re.sub(r"(?<=[a-z])(?=[A-Z])", " ", f["name"])) if len(w) > 2]
    while words and words[-1].lower() in ("number", "num", "name", "code"):
        words.pop()
    if words:
        lab = r"\s+".join(map(re.escape, words))
        m = re.match(rf"\s*{lab}\s*(?:(?:no\.?|num(?:ber)?|name|code|id)\s*)?[:#][:#\s]*(?=\S)", v, re.I) or re.match(
            rf"\s*{lab}\s+(?:no\.?|number)\s+(?=\S*\d)", v, re.I
        )
        if m:
            v = v[m.end() :]
    return v.strip()


def clean(s):
    return " ".join(s.replace("\\_", "_").replace("**", "").replace("\\", "").split()).strip(" |*").strip()


def typed(f, s, first):
    s = clean(s)
    if f["type"] == "number":
        return number(s, f["schema"].get("type") == "integer")
    if f["type"] == "date":
        return date(s, first) or (s if not f["schema"].get("format") else None)
    s = bare(s, f)
    return s or None


def shorter(names):
    """a list of names without the short forms of names that are in it ("E2open" beside "E2open, Inc.")"""
    key = lambda x: re.sub(r"[\W_]+", " ", x).strip().lower()
    keys = [key(n) for n in names]
    return [
        n
        for i, n in enumerate(names)
        if not any(
            j != i and len(keys[j]) > len(keys[i]) and (keys[j] + " ").startswith(keys[i] + " ") for j in range(len(names))
        )
    ]


def filled(v):
    return any(filled(x) for x in v.values()) if isinstance(v, dict) else v not in (None, [], "")


def hang(fields, rows, text):
    """every row of a list inside rows goes to an outer row: the one whose region holds it; in a later section, the one whose
    number was named last; else the nearest one before it"""

    def put(obj, path, v):
        for k in path[:-1]:
            obj = obj.setdefault(k, {})
        obj[path[-1]] = v

    def strings(v):
        if isinstance(v, dict):
            return [y for x in v.values() for y in strings(x)]
        return (
            [v] if isinstance(v, str) and len(v) >= 4 and re.search(r"\d", v) and not re.fullmatch(r"\d{4}-\d\d-\d\d", v) else []
        )

    for i, f in enumerate(fields):
        if f["type"] != "record" or "outer" not in f:
            continue
        outer = sorted(rows.get(f["outer"], []), key=lambda r: r[0])
        mine = [[] for _ in outer]
        if not outer:
            continue
        keys = [strings(r[2]) for r in outer]
        keys = [[k for k in ks if sum(k in other for other in keys) == 1] for ks in keys]  # numbers only one row has
        end = max(r[1] for r in outer)
        for a, b, row in sorted(rows[i], key=lambda r: r[0]):
            if not filled(row):
                continue
            j = next((n for n, (x, y, _) in enumerate(outer) if x <= a < y), None)
            if j is None and a >= end:
                named = [(text.rfind(k, end, a), n) for n, ks in enumerate(keys) for k in ks]
                if named and max(named)[0] >= 0:
                    j = max(named)[1]
            if j is None:
                j = max((n for n, r in enumerate(outer) if r[0] <= a), default=0 if len(outer) == 1 else None)
            if j is not None:
                mine[j].append(row)
        for (_, _, row), got in zip(outer, mine):
            put(row, f["path"], got)


# ---- a row's value printed outside the row: by the number or letter that joins them, by order, or from the heading above
LEAD = r"^[ \t>*#•–—-]*"
HEADS = [
    re.compile(p) for p in (LEAD + r"[\[(]\s*([A-Z]|\d{1,3})\s*[\])]", LEAD + r"([A-Z]|\d{1,3})[.)](?=\s)", r"^\|\s*([A-Z])\s*\|")
]
NAMED = re.compile(
    LEAD
    + r"(?:[Rr][Ee]:?\s+)?([A-Za-z]{3,})\.?\s+(?:(?:[Nn]o\.?|#)\s*)?([A-Z]|\d{1,4}|(?=[\w./-]*\d)[A-Z0-9][\w./-]{2,}?)(?=\s*(?:[:()\[\]\-—–|,*]|\.(?!\d)|$))"
)
REFS = re.compile(
    r"\b((?i:insurer|company|insr|carrier|underwriter|note|item|ref))\b\.?(?:[ \t]+(?i:ltr|letter|no\.?|code))?[ \t]*[:#]?[ \t\n]+([A-Z]|\d{1,3})\b(?![./,-]?\d)"
)
INSURERS = {"insurer", "company", "insr", "carrier", "underwriter"}
POINTERS = {"note", "notes", "ref", "see"}  # words that only point ("Note 2" speaks of whatever is number 2)


def kind_word(w):
    w = w.lower()
    if w in POINTERS:
        return ""
    return "insurer" if w.rstrip("s") in INSURERS or w in INSURERS else w[:-1] if w.endswith("s") and len(w) > 4 else w


def head_key(line):
    """(word, number or letter) that stands at the head of a line: "[3]", "B)", "INSURER A:", "Re consignment 3:", "Sample D" """
    for p in HEADS:
        m = p.match(line)
        if m:
            return "", m[1]
    m = NAMED.match(line)
    if not m or re.fullmatch(r"\d{1,4}[-/.]\d{1,2}[-/.]\d{1,4}", m[2]):
        return None
    return kind_word(m[1]), m[2]


def line_at(text, a):
    s = text.rfind("\n", 0, a) + 1
    e = text.find("\n", a)
    return s, text[s : len(text) if e < 0 else e]


def block_key(text, a, b):
    """the key of the line a value stands on, else of the head of its block (no blank line between, at most five lines up);
    a number that is the value itself is no label"""
    s, line = line_at(text, a)
    for _ in range(6):
        if not line.strip():
            return None
        k = head_key(line)
        if k:
            at = s + line.find(k[1])
            if at + len(k[1]) <= a or at >= b:
                return k
        if s == 0:
            return None
        s, line = line_at(text, s - 1)
    return None


def row_keys(text, a, b):
    """what a record can be joined by: the label at its head (or on the line above, if it starts below its label) and "insurer B", "INSR LTR: B" in it"""
    s, line = line_at(text, a)
    head = head_key(line)
    if not head and s:
        head = head_key(line_at(text, s - 1)[1])
    return head, {(kind_word(w), k) for w, k in REFS.findall(text[s:b])}


def joins(key, head, refs):
    word, k = key
    same = [r for r in refs if not word or r[0] == word]
    if same:
        return any(r[1] == k for r in same)
    return bool(head) and head[1] == k and (not word or not head[0] or head[0] == word)


def in_order(keys):
    k = [x[1] for x in keys]
    if all(x.isdigit() for x in k):
        return [int(x) for x in k] == list(range(int(k[0]), int(k[0]) + len(k)))
    if all(len(x) == 1 and x.isalpha() for x in k):
        return [ord(x) for x in k] == list(range(ord(k[0]), ord(k[0]) + len(k)))
    return False


def heading(text, a, b):
    """is [a,b) alone on its line, but for a short label: "## Stores", "Department: Stores", "Order PO-1187" """
    s, line = line_at(text, a)
    return (
        not line.lstrip().startswith("|")
        and bool(
            re.fullmatch(
                r"[\s#*_>-]*(?:[A-Za-z]+(?:\s+[Nn]o\.?)?(?:\s*[:#])?\s+|[A-Za-z][A-Za-z .]{0,30}?\s*[:#]\s*)?", line[: a - s]
            )
        )
        and bool(re.fullmatch(r"[\s*_:#]*", line[b - s :]))
    )


def over(text, b, a, rows):
    """nothing but the other rows (and one title line at most) between a heading that ends at b and the row at a"""
    gap, last = [], b
    for u, v, _ in rows:
        if b <= u < a:
            gap.append(text[last:u])
            last = max(last, v)
    gap.append(text[last:a])
    return (
        sum(
            bool(x.strip()) and not x.lstrip().startswith("|") and not re.fullmatch(r"[\s\-=_*]+", x)
            for x in "".join(gap).split("\n")
        )
        <= 1
    )


def look_up(rows, f, far, text, taken, first):
    """fills the empty cells of one column from values printed outside all rows; what cannot be joined for sure stays empty"""

    def get(r):
        for k in f["path"]:
            r = r.get(k) if isinstance(r, dict) else None
        return r

    def put(r, v):
        for k in f["path"][:-1]:
            r = r.setdefault(k, {})
        r[f["path"][-1]] = v

    rows = sorted((r for r in rows if filled(r[2])), key=lambda r: r[0])  # never a row out of a heading alone
    empty = [r for r in rows if get(r[2]) in (None, [])]
    vals = [(s, a, b, x) for s, a, b in sorted(far, key=lambda z: z[1]) for x in [typed(f, text[a:b], first)] if x is not None]
    if not empty or not vals:
        return
    keys = [block_key(text, a, b) for _, a, b, _ in vals]
    later = False
    for a, b, r in empty:  # 1: by key
        head, refs = row_keys(text, a, b)
        hit = [v for v, k in zip(vals, keys) if k and joins(k, head, refs)]
        if hit and (f.get("list") or len({str(v[3]).lower() for v in hit}) == 1):  # two different values under one key: neither
            best = max(hit)
            put(r, [v[3] for v in hit] if f.get("list") else best[3])
            later = later or best[1] > a  # a later section or a list: not a heading over a group
    if later or len(empty) != len(rows):
        return
    empty = [r for r in rows if get(r[2]) in (None, [])]
    if len(empty) < len(rows) and any(kind == "insurer" for kind, _ in filter(None, keys)):
        return
    if (
        len(empty) == len(rows)
        and len(vals) == len(rows)
        and all(keys)
        and len({k[0] for k in keys}) == 1
        and keys[0][0] != "insurer"
        and in_order(keys)
        and not any(row_keys(text, a, b)[0] for a, b, _ in rows)
    ):
        for (a, b, r), v in zip(rows, vals):
            put(r, [v[3]] if f.get("list") else v[3])  # 2: by order
        return
    if f["type"] not in ("text", "date"):
        return  # 3: one value above a group of rows
    above = []
    for s, a, b, x in vals:
        k = head_key(line_at(text, a)[1])
        if heading(text, a, b) and not (k and k[0] == "insurer") and not any(a < v and u < b for u, v in taken):
            above.append((a, b, x))
    for a, b, r in empty:
        before = [v for v in above if v[1] <= a]
        if before and over(text, before[-1][1], a, rows):
            put(r, [before[-1][2]] if f.get("list") else before[-1][2])


NUMBERED = re.compile(r"number|num\b|_no\b|No\b|\bid\b|_id\b|Id\b|code|ref|policy_?no", re.I)


def same_list(text, rows, x, a):
    """are the rows that start at x and at a lines of one table or list: nothing between them but other rows and table lines"""
    gap, last = [], x
    for u, v, _ in sorted(rows, key=lambda r: r[0]):
        if x <= u <= a:
            gap.append(text[last : max(last, u)])
            last = max(last, v)
    gap.append(text[last : max(last, a)])
    return not any(
        y.strip() and not y.lstrip().startswith("|") and not re.fullmatch(r"[\s\-=_*]+", y) for y in "".join(gap).split("\n")
    )


def merge(fields, i, rows, text=""):
    """one record read twice (a summary line and a detail heading with the same policy number): one row again.
    Same number in the same numbering column, no cell that disagrees, and not two identical rows."""
    keys = [f["path"] for f in fields if f.get("parent") == i and f["type"] == "text" and NUMBERED.search(f["name"])]
    if not keys:
        return rows

    def get(r, path):
        for k in path:
            r = r.get(k) if isinstance(r, dict) else None
        return r

    def flat(r, pre=()):
        out = {}
        for k, v in r.items():
            if isinstance(v, dict):
                out.update(flat(v, pre + (k,)))
            elif v not in (None, "", []):
                out[pre + (k,)] = v
        return out

    out = []
    every = list(rows)
    for a, b, r in rows:
        mine = flat(r)
        for n, (x, y, o) in enumerate(out):
            theirs = flat(o)
            if (
                mine != theirs
                and not same_list(text, every, x, a)
                and any(re.search(r"\d", str(get(r, k) or "")) and str(get(r, k)).lower() == str(get(o, k)).lower() for k in keys)
                and all(
                    isinstance(v, list) or isinstance(theirs[k], list) or theirs[k] == v for k, v in mine.items() if k in theirs
                )
            ):
                for path, v in mine.items():
                    t = o
                    for k in path[:-1]:
                        t = t.setdefault(k, {})
                    if isinstance(v, list):
                        t[path[-1]] = (t.get(path[-1]) or []) + [z for z in v if z not in (t.get(path[-1]) or [])]
                    elif t.get(path[-1]) is None:
                        t[path[-1]] = v
                break
        else:
            out.append((a, b, r))
    return out


def first_of(text):
    """day first or month first: what the dates show, else what the currency does"""
    first = day_first(text)
    if first is None and re.search(r"[£€₹]|\bRM\s?\d", text):
        first = True
    return first


def fill(schema, fields, got, text, spots=None):
    """(values in the shape of the schema, sources by path). `spots` gets the place (start, end) of every row, by id()."""
    first, out, sources = first_of(text), {}, {}

    def put(obj, path, v):
        for k in path[:-1]:
            obj = obj.setdefault(k, {})
        obj[path[-1]] = v

    rows, away = {}, []
    for i, (f, g) in enumerate(zip(fields, got)):
        if f["type"] == "record":
            rows[i] = [(a, b, {}) for _, a, b in g["spans"]]
            if "outer" not in f:
                put(out, f["path"], [r[2] for r in rows[i]])
            sources[".".join((fields[f["outer"]]["path"] if "outer" in f else []) + f["path"])] = [
                (a, b, round(s, 3)) for s, a, b in g["spans"]
            ]
            continue
        if f["parent"] >= 0:
            for a, b, r in rows[f["parent"]]:
                hit = [x for x in g.get("spans", []) if x[1] >= a and x[2] <= b]
                v = [typed(f, text[x[1] : x[2]], first) for x in hit]
                v = [x for x in v if x is not None]
                put(r, f["path"], (v if f.get("list") else v[0] if v else None) if f["type"] not in ("bool", "enum") else None)
            if g.get("far"):
                away.append((f, g["far"]))
            continue
        key = ".".join(f["path"])
        if f["type"] == "bool":
            v = None if g["label"] < 0 else bool(g["label"])
            if v is None and f.get("need") and THERE.search(f["name"].replace("_", " ") + " " + f["desc"]):
                v = False  # asked whether something is there: it is nowhere
        elif f["type"] == "enum":
            v = None if g["label"] < 0 else f["values"][g["label"]]
            v = ([v] if v is not None else []) if f.get("list") else v
        else:
            v, seen = [], set()
            for s, a, b in g["spans"]:
                x = typed(f, text[a:b], first)
                if x is not None and f.get("list") and f["type"] == "text" and ROLE.match(str(x)):
                    continue
                # in a list of numbers or dates every place counts (equal amounts on several lines); names are told apart by their words
                mark = (a, b) if f.get("list") and f["type"] in ("number", "date") else str(x).lower()
                if x is not None and mark not in seen:
                    seen.add(mark)
                    v.append(x)
                    sources.setdefault(key, []).append((a, b, round(s, 3)))
            if f.get("list") and v and isinstance(v[0], str):
                v = shorter(v)
            v = v if f.get("list") else v[0] if v else None
            if (
                re.search(r"\bcurrency\b", f["name"].replace("_", " "), re.I)
                and not f.get("list")
                and f["type"] == "text"
                and (v is None or not re.fullmatch(r"[A-Z]{3}", str(v)))
            ):
                v = MONEY.get(str(v)) or currency(text) or v
        put(out, f["path"], v)
    taken = [
        (a, b)
        for k, v in sources.items()
        for a, b, _ in v
        if not any(
            k == ".".join(x["path"]) or "outer" in x and k.endswith("." + ".".join(x["path"]))
            for x in fields
            if x["type"] == "record"
        )
    ]
    for f, far in away:
        look_up(rows[f["parent"]], f, far, text, taken, first)
    hang(fields, rows, text)
    for i in rows:  # a record in which nothing was found is none
        if "outer" in fields[i]:
            continue
        path = fields[i]["path"]
        obj = out
        for k in path[:-1]:
            obj = obj[k]
        obj[path[-1]] = [r[2] for r in merge(fields, i, [r for r in rows[i] if filled(r[2])], text)]
    if spots is not None:
        spots.update({id(r): (a, b) for i in rows for a, b, r in rows[i]})
    return out, sources
