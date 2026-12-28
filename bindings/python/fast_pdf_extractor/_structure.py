"""Fills a structure (a Pydantic class or a JSON Schema) with values copied from a document.

    fill(structure, text, markdown, model) -> Filled

`text` is the plain text (pages separated by form feeds), `markdown` what the
model reads. A value that the document does not have is left out and named in
`missing`; nothing is made up.
"""

from __future__ import annotations

import copy
import re
from dataclasses import dataclass, field
from typing import Any, Dict, List, Optional, Tuple, Union, get_args, get_origin

from . import Source
from ._fill import clean, fields_of, fill as place_values, first_of, plain, typed


@dataclass
class Filled:
    data: Any
    values: Dict[str, Any]
    missing: List[str]
    sources: Dict[str, Source]
    errors: List[str]
    title: str
    schema: Dict[str, Any]
    unproven: Dict[str, Any] = field(default_factory=dict)


def fill(structure: Any, text: str, markdown: str, model: Any, run: Any = None) -> Filled:
    schema, cls = _schema(structure)
    asked, table_fields = _take_tables(schema)
    fields, title = fields_of(asked)
    if not fields and not table_fields:
        raise ValueError("the structure has no fields to fill")
    values: Dict[str, Any] = {}
    places: Dict[str, List[Tuple[int, int, float]]] = {}
    got: List[Dict[str, Any]] = []
    spots: Dict[int, Tuple[int, int]] = {}
    if fields:
        if markdown.strip():
            from ._decode import read

            got = read(run or model.run, model.reader, markdown, fields, title, model.floors, model.room)
        else:  # a scan without OCR, or an empty file: nothing can be found
            got = [{"label": -1} if f["type"] in ("bool", "enum") else {"spans": []} for f in fields]
        values, places = place_values(asked, fields, got, markdown, spots)
    where = _Locator(text, markdown)
    sources: Dict[str, Source] = {}
    missing: List[str] = []
    _trace(fields, got, markdown, values, spots, where, sources, missing)
    return _finish(schema, cls, table_fields, values, markdown, where, sources, missing)


def fill_by_server(structure: Any, text: str, markdown: str, server: Any) -> Filled:
    """The same, asked of a language model behind a server (`_llm.Server`): the document's text is sent there."""
    from . import _llm

    schema, cls = _schema(structure)
    asked, table_fields = _take_tables(schema)
    asked = _llm.whole(asked)
    if not asked.get("properties") and not table_fields:
        raise ValueError("the structure has no fields to fill")
    doc = _llm.Text(markdown)
    said: Dict[str, Any] = {}
    if asked.get("properties") and markdown.strip():  # an empty document: nothing to ask about
        answer = server.ask(asked, markdown)
        parsed = _llm.parse(answer)
        if parsed is None:
            raise OSError(f"the model server's answer is not the JSON object asked for: {answer[:200]!r}")
        said = parsed
    gate = _llm.Gate(doc)
    values = gate.value(asked, said, "", "")
    where = _Locator(text, markdown)
    sources: Dict[str, Source] = {}
    missing: List[str] = []

    def found(path: str, a: int, b: int) -> None:
        sources[path] = where.source(a, b, 1.0)  # the model gives no score: the value stands in the text

    _llm.trace(asked, values, "", doc, None, found, missing)
    filled = _finish(schema, cls, table_fields, values, markdown, where, sources, missing)
    filled.unproven = gate.unproven
    return filled


def _finish(schema, cls, table_fields, values, markdown, where, sources, missing) -> Filled:
    """Table fields from the document's own tables, then the instance of the class."""
    for path, name, description, many in table_fields:
        found = _find_tables(markdown, name + " " + description, many)
        dotted = ".".join(path)
        if not found:
            missing.append(dotted)
        for k, (table, a, b) in enumerate(found):
            end = markdown.find("\n", a, b)  # the column titles stand for the table
            sources[f"{dotted}[{k}]" if many else dotted] = where.source(a, end if end > 0 else b, 1.0)
        tables = [t for t, _, _ in found]
        _put(values, path, tables if many else tables[0] if tables else None)
    values = _tidy(values, schema, schema)
    errors: List[str] = []
    data: Any = values
    if cls is not None:
        data, errors = _instance(cls, values)
    else:
        errors = [f"{p}: required, not found" for p in _required_missing(schema, missing)]
    heading = schema.get("title") or "Result"
    return Filled(data, values, missing, sources, errors, heading, schema)


# ---------------------------------------------------------------- the structure


def _schema(structure: Any) -> Tuple[Dict[str, Any], Optional[type]]:
    if isinstance(structure, dict):
        schema, cls = structure, None
    elif isinstance(structure, type) and hasattr(structure, "model_json_schema"):
        schema, cls = structure.model_json_schema(), structure
    elif isinstance(structure, type) and hasattr(structure, "schema"):
        raise TypeError("structure= needs pydantic 2 or newer")
    else:
        raise TypeError("structure= takes a Pydantic model class or a JSON Schema dict")
    if not plain(schema, schema).get("properties"):
        raise ValueError("the structure has no properties")
    return schema, cls


def _take_tables(schema: Dict[str, Any]):
    """Table fields are not asked of the model: they are taken out of the schema and filled from the document's tables."""
    out = copy.deepcopy(schema)
    found: List[Tuple[List[str], str, str, bool]] = []

    def is_table(s: Dict[str, Any]) -> bool:
        return plain(s, schema).get("x-kind") == "table"

    def walk(node: Dict[str, Any], path: List[str], depth: int) -> Dict[str, Any]:
        s = plain(node, schema)
        if depth > 6 or "properties" not in s:
            return node
        props, changed = {}, False
        for name, child in s["properties"].items():
            c = plain(child, schema)
            many = c.get("type") == "array" and is_table(c.get("items") or {})
            if is_table(child) or many:
                description = child.get("description") or c.get("description") or ""
                if "Table" in c.get("title", "") and not child.get("description"):
                    description = ""  # the class's own docstring says nothing about this field
                found.append((path + [name], name, description, many))
                changed = True
                continue
            if c.get("type") == "object":
                new = walk(child, path + [name], depth + 1)
                changed = changed or new is not child
                props[name] = new
            elif c.get("type") == "array" and _has_table(c.get("items") or {}, schema):
                raise ValueError(f"{name}: a Table inside a list of rows is not supported")
            else:
                props[name] = child
        if not changed:
            return node
        rest = {k: v for k, v in s.items() if k not in ("properties", "required")}
        return {**rest, "properties": props, "required": [r for r in s.get("required", []) if r in props]}

    return walk(out, [], 0), found


def _has_table(items: Dict[str, Any], root: Dict[str, Any]) -> bool:
    s = plain(items, root)
    return any(plain(c, root).get("x-kind") == "table" for c in (s.get("properties") or {}).values())


# ---------------------------------------------------------------- tables, as printed

_PLAIN_WORDS = {
    "a",
    "all",
    "an",
    "and",
    "by",
    "each",
    "every",
    "for",
    "in",
    "of",
    "on",
    "one",
    "per",
    "table",
    "tables",
    "the",
    "to",
    "with",
}


def _words(s: str) -> List[str]:
    s = re.sub(r"(?<=[a-z])(?=[A-Z])", " ", s)
    out = [w[:-1] if len(w) > 3 and w.endswith("s") else w for w in re.findall(r"[^\W_]+", s.lower())]
    return [w for w in out if w not in _PLAIN_WORDS]


def _split_row(line: str) -> List[str]:
    return [clean(c.replace("\\|", "|")) for c in re.split(r"(?<!\\)\|", line.strip().strip("|"))]


def _markdown_tables(markdown: str):
    """(columns, rows, the lines above it, start, end) of every Markdown table."""
    lines, at, k = markdown.split("\n"), [], 0
    for line in lines:
        at.append(k)
        k += len(line) + 1
    i = 0
    while i < len(lines):
        if not lines[i].startswith("|"):
            i += 1
            continue
        j = i
        while j < len(lines) and lines[j].startswith("|"):
            j += 1
        block = lines[i:j]
        if len(block) >= 3 and not set(block[1]) - set("|-: "):
            above = [x for x in lines[max(0, i - 6) : i] if x.strip() and not x.startswith("|")][-3:]
            columns = _split_row(block[0])
            rows = [(_split_row(x) + [""] * len(columns))[: len(columns)] for x in block[2:]]
            yield columns, rows, " ".join(above), at[i], at[j - 1] + len(lines[j - 1])
        i = j


def _find_tables(markdown: str, wanted: str, many: bool) -> List[Tuple[Dict[str, Any], int, int]]:
    tables = list(_markdown_tables(markdown))
    if many:
        return [({"columns": c, "rows": r}, a, b) for c, r, _, a, b in tables]
    words = set(_words(wanted))
    scored = [
        (2 * len(words & set(_words(" ".join(c)))) + len(words & set(_words(above))), -k)
        for k, (c, _, above, _, _) in enumerate(tables)
    ]
    if not tables:
        return []
    best, k = max(scored)
    if best == 0 and len(tables) > 1:  # several tables and nothing says which: none
        return []
    columns, rows, _, a, b = tables[-k]
    return [({"columns": columns, "rows": rows}, a, b)]


# ---------------------------------------------------------------- where a value stands


class _Locator:
    """From a place in the Markdown to the page and the place in the plain text."""

    def __init__(self, text: str, markdown: str):
        self.text, self.markdown = text, markdown
        self.words: List[Tuple[str, int, int, int]] = []  # word, page (from 1), start, end
        self.index: Dict[str, List[int]] = {}
        base = 0
        for number, page in enumerate(text.split("\f"), 1):
            for m in re.finditer(r"[^\W_]+", page):
                self.index.setdefault(m[0].lower(), []).append(len(self.words))
                self.words.append((m[0].lower(), number, base + m.start(), base + m.end()))
            base += len(page) + 1

    def source(self, a: int, b: int, score: float) -> Source:
        md = self.markdown
        value = clean(md[a:b])
        want = [w.lower() for w in re.findall(r"[^\W_]+", md[a:b])]
        if not want or not self.words:
            return Source(None, None, None, value, score)
        near = {
            w.lower() for w in re.findall(r"[^\W_]+", md[max(0, a - 150) : a])[-8:] + re.findall(r"[^\W_]+", md[b : b + 150])[:8]
        }
        share = a / max(1, len(md))

        def fit(k: int, n: int) -> Tuple[int, float]:
            around = {self.words[j][0] for j in range(max(0, k - 12), min(len(self.words), k + n + 12))}
            return len(near & around), -abs(k / len(self.words) - share)

        starts = self.index.get(want[0], [])
        whole = [k for k in starts if [w[0] for w in self.words[k : k + len(want)]] == want]
        if whole:
            k = max(whole, key=lambda k: fit(k, len(want)))
            return Source(self.words[k][1], self.words[k][2], self.words[k + len(want) - 1][3], value, score)
        if starts:  # the words are not in one piece in the plain text: only the page is told
            k = max(starts, key=lambda k: fit(k, 1))
            return Source(self.words[k][1], None, None, value, score)
        return Source(None, None, None, value, score)


def _trace(fields, got, markdown, values, spots, where, sources, missing) -> None:
    """Names what was not found, and finds for every value the place it was copied from."""
    first = first_of(markdown)

    def get(obj: Any, path: List[str]) -> Any:
        for k in path:
            obj = obj.get(k) if isinstance(obj, dict) else None
        return obj

    def spans_of(i: int) -> List[Tuple[float, int, int]]:
        return list(got[i].get("spans", [])) + list(got[i].get("far", []))

    def trace(i: int, value: Any, path: str, zone: Optional[Tuple[int, int]], used: set) -> None:
        f = fields[i]
        if value is None or value == [] or value == "":
            missing.append(path)
            return
        if f["type"] in ("bool", "enum"):
            return  # decided, not copied: there is no one place
        many = isinstance(value, list)
        spans = spans_of(i)
        if zone:
            spans.sort(key=lambda s: not (zone[0] <= s[1] and s[2] <= zone[1]))
        for n, v in enumerate(value if many else [value]):
            for s, a, b in spans:
                if (a, b) not in used and typed(f, markdown[a:b], first) == v:
                    if many:
                        used.add((a, b))
                    sources[f"{path}[{n}]" if many else path] = where.source(a, b, round(float(s), 3))
                    break

    def records(i: int, rows: Any, path: str, used: Dict[int, set]) -> None:
        if not rows:
            missing.append(path)
            return
        columns = [j for j, c in enumerate(fields) if c.get("parent") == i and c["type"] != "record"]
        inner = [j for j, c in enumerate(fields) if c.get("outer") == i]
        for n, row in enumerate(rows):
            here = f"{path}[{n}]"
            zone = spots.get(id(row))
            if zone:
                sources[here] = where.source(
                    zone[0], zone[1], next((round(float(s), 3) for s, a, b in got[i]["spans"] if (a, b) == zone), 1.0)
                )
            for j in columns:
                c = fields[j]
                if c["type"] in ("bool", "enum"):  # not filled inside rows
                    missing.append(f"{here}.{'.'.join(c['path'])}")
                    continue
                trace(j, get(row, c["path"]), f"{here}.{'.'.join(c['path'])}", zone, used.setdefault(j, set()))
            for j in inner:
                records(j, get(row, fields[j]["path"]), f"{here}.{'.'.join(fields[j]['path'])}", used)

    used: Dict[int, set] = {}
    for i, f in enumerate(fields):
        if f["type"] == "record":
            if "outer" not in f:
                records(i, get(values, f["path"]), ".".join(f["path"]), used)
        elif f["parent"] < 0:
            trace(i, get(values, f["path"]), ".".join(f["path"]), None, set())


# ---------------------------------------------------------------- the result


def _put(values: Dict[str, Any], path: List[str], value: Any) -> None:
    for k in path[:-1]:
        values = values.setdefault(k, {})
    values[path[-1]] = value


def _empty(v: Any) -> bool:
    if isinstance(v, dict):
        return all(_empty(x) for x in v.values())
    return v is None or v == [] or v == ""


def _tidy(value: Any, node: Dict[str, Any], root: Dict[str, Any]) -> Any:
    """An object of which nothing was found is None where the structure allows it to be left out."""
    s = plain(node, root)
    if isinstance(value, list):
        return [_tidy(x, s.get("items") or {}, root) for x in value]
    if not isinstance(value, dict) or s.get("x-kind") == "table":
        return value
    required = s.get("required", [])
    out = {}
    for name, child in (s.get("properties") or {}).items():
        if name not in value:
            continue
        v = _tidy(value[name], child, root)
        c = plain(child, root)
        if isinstance(v, dict) and c.get("type") == "object" and _empty(v):
            nullable = any(x.get("type") == "null" for x in child.get("anyOf", []) + child.get("oneOf", []))
            if nullable or name not in required:
                v = None
        out[name] = v
    for name, v in value.items():
        out.setdefault(name, v)
    return out


def _required_missing(schema: Dict[str, Any], missing: List[str]) -> List[str]:
    out = []
    for path in missing:
        node, required = schema, True
        for part in path.split("."):
            name = part.split("[")[0]
            s = plain(node, schema)
            if s.get("type") == "array":
                s = plain(s.get("items") or {}, schema)
            required = required and name in s.get("required", [])
            node = (s.get("properties") or {}).get(name, {})
        if required:
            out.append(path)
    return out


def _inner(annotation: Any) -> Any:
    """The type without Optional[...] around it."""
    args = [a for a in get_args(annotation) if a is not type(None)]
    if args and get_origin(annotation) is not None and len(args) == 1 and len(get_args(annotation)) == 2:
        return args[0]
    return annotation


def _is_model(t: Any) -> bool:
    return isinstance(t, type) and hasattr(t, "model_validate")


def _list_of_models(t: Any) -> Any:
    args = get_args(t)
    if get_origin(t) in (list, set, tuple) and args and _is_model(_inner(args[0])):
        return _inner(args[0])
    return None


def _keys(name: str, info: Any) -> str:
    alias = info.validation_alias if isinstance(info.validation_alias, str) else info.alias
    return alias or name


def _for_validation(cls: type, values: Dict[str, Any]) -> Dict[str, Any]:
    """What was not found is not passed where the class has a default for it."""
    out: Dict[str, Any] = {}
    for name, info in cls.model_fields.items():  # type: ignore[attr-defined]
        key = _keys(name, info)
        if key not in values:
            continue
        v = values[key]
        if v is None and not info.is_required():
            continue
        t = _inner(info.annotation)
        if _is_model(t) and isinstance(v, dict):
            v = _for_validation(t, v)
        elif _list_of_models(t) and isinstance(v, list):
            v = [_for_validation(_list_of_models(t), x) if isinstance(x, dict) else x for x in v]
        out[key] = v
    return out


def _construct(cls: type, values: Dict[str, Any]) -> Any:
    """An instance without validation: every field is there, what was not found is None (or its default)."""
    from pydantic import TypeAdapter

    out: Dict[str, Any] = {}
    for name, info in cls.model_fields.items():  # type: ignore[attr-defined]
        v = values.get(_keys(name, info))
        t = _inner(info.annotation)
        if v is None or (v == [] and not info.is_required()):
            out[name] = None if info.is_required() else info.get_default(call_default_factory=True)
        elif _is_model(t) and isinstance(v, dict):
            out[name] = _construct(t, v)
        elif _list_of_models(t) and isinstance(v, list):
            out[name] = [_construct(_list_of_models(t), x) if isinstance(x, dict) else x for x in v]
        else:
            try:
                out[name] = TypeAdapter(info.annotation).validate_python(v)
            except Exception:  # keep what the document says
                out[name] = v
    return cls.model_construct(**out)  # type: ignore[attr-defined]


def _instance(cls: type, values: Dict[str, Any]) -> Tuple[Any, List[str]]:
    from pydantic import ValidationError

    try:
        return cls.model_validate(_for_validation(cls, values)), []  # type: ignore[attr-defined]
    except ValidationError as e:
        errors = [f"{'.'.join(str(k) for k in x['loc'])}: {x['msg']}" for x in e.errors()]
        return _construct(cls, values), errors


# ---------------------------------------------------------------- as Markdown


def to_markdown(filled: Filled) -> str:
    """The filled structure: a title, "name: value" lines, lists of rows as tables, objects under their own headings."""
    out = [f"# {filled.title}"]
    _section(out, filled.values, filled.schema, filled.schema, 2)
    return "\n\n".join(out) + "\n"


def _label(name: str, node: Dict[str, Any]) -> str:
    title = node.get("title")
    if title and title.replace(" ", "").lower() != name.replace("_", "").lower():
        return title
    words = re.sub(r"(?<=[a-z])(?=[A-Z])", " ", name.replace("_", " ")).strip()
    return words[:1].upper() + words[1:]


def _text_of(v: Any) -> str:
    if v is None or v == [] or v == "":
        return ""
    if isinstance(v, bool):
        return "yes" if v else "no"
    if isinstance(v, dict):
        return ", ".join(f"{_label(k, {})}: {_text_of(x)}" for k, x in v.items() if not _empty(x))
    if isinstance(v, list):
        return "; ".join(_text_of(x) for x in v)
    return str(v).replace("\n", " ")


def _table(columns: List[str], rows: List[List[str]]) -> str:
    def line(cells: List[str]) -> str:
        return "| " + " | ".join(c.replace("|", "\\|") for c in cells) + " |"

    return "\n".join([line(columns), line(["---"] * len(columns))] + [line(r) for r in rows])


def _section(out: List[str], values: Dict[str, Any], node: Dict[str, Any], root: Dict[str, Any], level: int) -> None:
    props = plain(node, root).get("properties") or {}
    lines: List[str] = []
    later: List[Tuple[str, Dict[str, Any], Any]] = []
    for name, child in props.items():
        if name not in values:
            continue
        v, s = values[name], plain(child, root)
        label = _label(name, {**s, **child})
        item = plain(s.get("items") or {}, root) if s.get("type") == "array" else {}
        if v and (
            s.get("type") == "object"
            or s.get("x-kind") == "table"
            or item.get("type") == "object"
            or item.get("x-kind") == "table"
        ):
            later.append((label, child, v))
        elif v and isinstance(v, list):
            lines.append(f"- **{label}:**\n" + "\n".join(f"  - {_text_of(x)}" for x in v))
        else:
            lines.append(f"- **{label}:** {_text_of(v) or '*not found*'}")
    if lines:
        out.append("\n".join(lines))
    for label, child, v in later:
        s = plain(child, root)
        out.append("#" * min(level, 6) + " " + label)
        if s.get("x-kind") == "table":
            out.append(_table(v["columns"], v["rows"]))
        elif isinstance(v, list) and plain(s.get("items") or {}, root).get("x-kind") == "table":
            out.extend(_table(t["columns"], t["rows"]) for t in v)
        elif isinstance(v, list):
            columns = plain(s.get("items") or {}, root).get("properties") or {}
            names = [k for k in columns if any(k in row for row in v)]
            out.append(_table([_label(k, columns[k]) for k in names], [[_text_of(row.get(k)) for k in names] for row in v]))
        else:
            _section(out, v, child, root, level + 1)
