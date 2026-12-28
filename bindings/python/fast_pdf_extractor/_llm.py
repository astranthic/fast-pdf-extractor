"""A structure filled by a language model behind a server: `model="http://host:port/v1"`.

PRIVACY: the document's whole text (as Markdown) is sent to the address the caller gives, in `model=` or in
FAST_PDF_EXTRACTOR_MODEL, and nowhere else. Redirects are refused. A server on this machine is reached without a proxy;
others go through the system's proxy settings, if any. An API key is sent only if FAST_PDF_EXTRACTOR_API_KEY is set.

The server is any OpenAI-compatible one (vLLM, llama.cpp with --jinja) or Ollama. NuExtract3 is asked in its own form
(template and instructions); another model is asked in plain words. The answer is bound to the structure's JSON schema.

A model can say what the document does not say. So every value is then looked for in the text: what is not there is not
given as data, it is listed in `.unproven`. Yes/no and choice fields are decided, not copied, and cannot be proven.
Standard library only.
"""

from __future__ import annotations

import ipaddress
import json
import os
import re
import unicodedata
import urllib.error
import urllib.parse
import urllib.request
import warnings
from typing import Any, Dict, List, Optional, Tuple

from ._fill import clean, date, number

_ANSWER = 6000  # tokens of the answer
_OLLAMA_CONTEXT = 32768
_SERVER_SAYS = "the model server at {} "


# ---------------------------------------------------------------- the prompt (as train/llm_exam.py writes it)


def whole(s: Any, defs: Optional[Dict[str, Any]] = None, deep: int = 0) -> Any:
    """nested classes written out: Pydantic keeps them apart under $defs"""
    if isinstance(s, list):
        return [whole(x, defs, deep) for x in s]
    if not isinstance(s, dict):
        return s
    defs = {**(defs or {}), **s.get("$defs", {}), **s.get("definitions", {})}
    if "$ref" in s:
        if deep >= 12:
            return {"type": "string"}
        return whole({**defs.get(s["$ref"].split("/")[-1], {}), **{k: v for k, v in s.items() if k != "$ref"}}, defs, deep + 1)
    if len(s.get("allOf", [])) == 1:
        s = {**s["allOf"][0], **{k: v for k, v in s.items() if k != "allOf"}}
        return whole(s, defs, deep + 1)
    return {k: whole(v, defs, deep + 1) for k, v in s.items() if k not in ("$defs", "definitions")}


def loose(s: Dict[str, Any], top: bool = True) -> Dict[str, Any]:
    """the user's schema with null allowed everywhere, in the small part of JSON Schema that guided decoding knows"""
    if "$ref" in s or "anyOf" in s:
        x = [y for y in s.get("anyOf", []) if y.get("type") != "null"]
        # `top` goes on: an Optional field may still be null (train/llm_exam.py loses that here)
        return loose({**x[0], **{k: v for k, v in s.items() if k != "anyOf"}}, top) if x else {}
    t = s.get("type")
    t = next((x for x in t if x != "null"), "string") if isinstance(t, list) else t
    if t == "object" or "properties" in s:
        props = s.get("properties", {})
        return {
            "type": "object",
            "properties": {k: loose(v, False) for k, v in props.items()},
            "required": list(props),
            "additionalProperties": False,
        }
    if t == "array":
        return {"type": "array", "items": loose(s.get("items") or {"type": "string"}, True), "maxItems": 400}
    if "enum" in s:
        return {"enum": [x for x in s["enum"] if x is not None] + ([] if top else [None])}
    return {"type": t or "string"} if top else {"anyOf": [{"type": t or "string"}, {"type": "null"}]}


def bare(s: Any) -> Any:
    """what the model is shown: names, types, descriptions, choices"""
    if isinstance(s, dict):
        return {
            k: bare(v)
            for k, v in s.items()
            if k not in ("additionalProperties", "$schema", "title", "examples") or isinstance(v, dict) and k == "title"
        }
    return [bare(x) for x in s] if isinstance(s, list) else s


def template(s: Dict[str, Any], path: Tuple[str, ...] = (), notes: Optional[List[str]] = None) -> Any:
    """NuExtract's own form: the types in the shape of the answer; the descriptions go into the instructions"""
    if "anyOf" in s:
        x = [y for y in s["anyOf"] if y.get("type") != "null"]
        s = {**(x[0] if x else {}), **{k: v for k, v in s.items() if k != "anyOf"}}
    t = s.get("type")
    t = next((x for x in t if x != "null"), "string") if isinstance(t, list) else t
    d = (s.get("description") or "").strip()
    if d and path and notes is not None:
        notes.append(f"{'.'.join(path)}: {d}")
    if t == "object" or "properties" in s:
        return {k: template(v, path + (k,), notes) for k, v in s.get("properties", {}).items()}
    if t == "array":
        items = s.get("items") or {"type": "string"}
        return [template(items, path + ("[]",) if (s.get("items") or {}).get("properties") else path, notes)]
    if "enum" in s:
        return [str(x) for x in s["enum"] if x is not None]
    if s.get("format") == "date":
        return "date"
    other = "currency" if path and path[-1].lower().endswith("currency") else "verbatim-string"
    return {"integer": "integer", "number": "number", "boolean": "boolean"}.get(t, other)


ASK = """Fill the structure from the document. Rules:
- Copy values from the document exactly as printed (names, numbers, codes, sentences). Never guess, never add anything that is not in the document.
- A field whose value the document does not give is null (an empty list for lists). Read the descriptions: a value that belongs to another field is wrong here.
- Dates as YYYY-MM-DD unless the description asks for another form. Numbers as plain numbers without currency signs or thousands separators.
- Lists hold every item of the document in its order, without totals rows.
- yes/no fields: true if the document shows it, false if it does not.
Answer with the JSON object only.

STRUCTURE (JSON Schema):
{schema}

DOCUMENT:
{text}"""


def nuextract_form(schema: Dict[str, Any]) -> Tuple[str, str]:
    """(template, instructions) of a schema written out whole"""
    notes: List[str] = []
    shape = template(schema, (), notes)
    top = (schema.get("description") or "").strip()
    return json.dumps(shape, indent=4, ensure_ascii=False), (top + "\n" if top else "") + "\n".join(notes)


def rendered(form: Tuple[str, str], text: str) -> str:
    """NuExtract3's chat template for one document, thinking off: for a server that does not apply it (Ollama)."""
    shape, instructions = form
    return (
        "<|im_start|>user\n【task】structured\n【template_start】"
        + shape
        + "【template_end】\n"
        + (f"【instructions_start】{instructions}【instructions_end】\n" if instructions else "")
        + "【document_start】\n"
        + text.strip()
        + "\n【document_end】<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n"
    )


def shorten(text: str, keep: int) -> str:
    """the beginning and the end of a document that is too long for the model"""
    if len(text) <= keep:
        return text
    return text[: int(keep * 0.8)] + "\n[...]\n" + text[-int(keep * 0.2) :]


# ---------------------------------------------------------------- the server


class _NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args: Any, **kwargs: Any) -> None:  # the text and the key stay where they were sent
        return None


class _Refused(OSError):
    def __init__(self, message: str, code: int, body: str):
        super().__init__(message)
        self.code, self.body = code, body


class Server:
    """`http://host:port/v1`, or with `#name` to say which of the server's models."""

    def __init__(self, address: str):
        url = urllib.parse.urlsplit(address)
        if url.scheme not in ("http", "https") or not url.hostname:
            raise ValueError("the model server's address looks like http://host:port/v1")
        if url.username or url.password:
            raise ValueError("no user or password in the address; a key goes into FAST_PDF_EXTRACTOR_API_KEY")
        self.wanted = urllib.parse.unquote(url.fragment)
        path = url.path.rstrip("/") or "/v1"
        self.base = f"{url.scheme}://{url.netloc}{path}"
        self.root = self.base[: -len("/v1")] if self.base.endswith("/v1") else self.base
        self.key = os.environ.get("FAST_PDF_EXTRACTOR_API_KEY", "")
        self.timeout = float(os.environ.get("FAST_PDF_EXTRACTOR_TIMEOUT") or 600)
        handlers: List[Any] = [_NoRedirect()]
        if _here(url.hostname):
            handlers.append(urllib.request.ProxyHandler({}))
        self.opener = urllib.request.build_opener(*handlers)

    def _call(self, url: str, body: Optional[Dict[str, Any]] = None) -> str:
        headers = {"Content-Type": "application/json", "User-Agent": "fast-pdf-extractor"}
        if self.key:
            headers["Authorization"] = f"Bearer {self.key}"
        data = None if body is None else json.dumps(body).encode("utf-8")
        try:
            with self.opener.open(urllib.request.Request(url, data=data, headers=headers), timeout=self.timeout) as reply:
                return reply.read().decode("utf-8", "replace")
        except urllib.error.HTTPError as e:
            said = e.read().decode("utf-8", "replace")[:600]
            raise _Refused(f"{_SERVER_SAYS.format(self.base)}answered {e.code}: {said}", e.code, said) from None
        except urllib.error.URLError as e:
            raise ConnectionError(f"{_SERVER_SAYS.format(self.base)}cannot be reached: {e.reason}") from None

    def _json(self, url: str, body: Optional[Dict[str, Any]] = None) -> Dict[str, Any]:
        said = self._call(url, body)
        try:
            out = json.loads(said)
        except ValueError:
            out = None
        if not isinstance(out, dict):
            raise OSError(f"{_SERVER_SAYS.format(self.base)}did not answer with JSON: {said[:200]!r}")
        return out

    def _is_ollama(self) -> bool:
        try:
            return self._call(self.root + "/").strip() == "Ollama is running"
        except OSError:
            return False

    def _model(self) -> Tuple[str, bool]:
        """(the model's name, whether it is a NuExtract)"""
        try:
            listed = [m for m in self._json(self.base + "/models").get("data") or [] if isinstance(m, dict) and m.get("id")]
        except _Refused:
            if not self.wanted:
                raise
            listed = []
        name = self.wanted
        if not name:
            ids = [str(m["id"]) for m in listed]
            likely = [i for i in ids if "nuextract" in i.lower()]
            if len(ids) == 1:
                name = ids[0]
            elif len(likely) == 1:
                name = likely[0]
            else:
                raise ValueError(f"say which model: add #name to the address. The server has: {', '.join(ids) or 'none'}")
        about = next((m for m in listed if m["id"] == name), {})  # vLLM names the base of a LoRA adapter as its parent
        said = " ".join(str(x) for x in (name, about.get("root"), about.get("parent")))
        if "nuextract" in said.lower():
            return name, True
        try:  # llama.cpp shows the model's chat template
            return name, "【template_start】" in str(self._json(self.root + "/props").get("chat_template"))
        except OSError:
            return name, False

    def ask(self, schema: Dict[str, Any], text: str) -> str:
        """The model's answer (JSON as text) for a schema written out whole."""
        ollama = self._is_ollama()
        name, nuextract = self._model()
        guide, form = loose(schema), nuextract_form(schema)
        shown = json.dumps(bare(schema), ensure_ascii=False)
        if ollama:
            return self._ask_ollama(name, nuextract, guide, form, shown, text)
        keep, bound = len(text), True
        for _ in range(12):
            part = shorten(text, keep)
            body: Dict[str, Any] = {
                "model": name,
                "messages": [{"role": "user", "content": part if nuextract else ASK.format(schema=shown, text=part)}],
                "temperature": 0,
                "max_tokens": _ANSWER,
                "chat_template_kwargs": {"enable_thinking": False},
            }
            if nuextract:
                body["chat_template_kwargs"] = {"template": form[0], "instructions": form[1], "enable_thinking": False}
            if bound:
                body["response_format"] = {"type": "json_schema", "json_schema": {"name": "answer", "schema": guide}}
            try:
                reply = self._json(self.base + "/chat/completions", body)
            except _Refused as e:
                said = e.body.lower()
                if e.code in (400, 413) and re.search(r"context|maximum.{0,20}length|too (long|large)|too many tokens", said):
                    keep = int(min(keep, len(part)) * 0.7)
                elif e.code in (400, 422) and bound and re.search(r"response_format|json_schema|schema|grammar|guided", said):
                    bound = False  # a schema the server's guide does not take
                else:
                    raise
                continue
            try:
                choice = reply["choices"][0]
                answer = choice["message"]["content"] or ""
            except (KeyError, IndexError, TypeError):
                raise OSError(f"{_SERVER_SAYS.format(self.base)}answered in an unknown form: {str(reply)[:200]}") from None
            if len(part) < len(text):
                warnings.warn("the document is too long for the model: its middle was left out", stacklevel=2)
            if choice.get("finish_reason") == "length":
                warnings.warn("the model's answer was cut off: the last values are missing", stacklevel=2)
            return answer
        raise OSError(f"{_SERVER_SAYS.format(self.base)}refuses the document as too long however much is left out")

    def _ask_ollama(self, name: str, nuextract: bool, guide: Dict[str, Any], form: Tuple[str, str], shown: str, text: str) -> str:
        """Ollama's own API: its OpenAI one drops the template, and cuts a long prompt without saying so."""
        part = shorten(text, (_OLLAMA_CONTEXT - _ANSWER - 1500) * 3)
        prompt = rendered(form, part) if nuextract else ASK.format(schema=shown, text=part)
        context = min(_OLLAMA_CONTEXT, max(4096, len(prompt) // 2 + _ANSWER))
        reply = self._json(
            self.root + "/api/generate",
            {
                "model": name,
                "prompt": prompt,
                "raw": nuextract,
                "format": guide,
                "stream": False,
                "options": {"temperature": 0, "num_ctx": context, "num_predict": _ANSWER},
            },
        )
        if len(part) < len(text) or (reply.get("prompt_eval_count") or 0) >= context - 8:
            warnings.warn("the document is too long for the model: part of it was left out", stacklevel=3)
        if reply.get("done_reason") == "length":
            warnings.warn("the model's answer was cut off: the last values are missing", stacklevel=3)
        return reply.get("response") or ""


def _here(host: str) -> bool:
    try:
        return ipaddress.ip_address(host).is_loopback
    except ValueError:
        return host.lower() == "localhost"


def parse(answer: str) -> Optional[Dict[str, Any]]:
    """The object in an answer; of one that was cut off, what came complete."""
    s = re.sub(r"^\s*<think>.*?</think>", "", answer, flags=re.S).strip()
    s = s[s.find("{") :] if "{" in s else s
    try:
        out = json.JSONDecoder().raw_decode(s)[0]
    except ValueError:
        out = _complete_part(s)
    return out if isinstance(out, dict) else None


def _complete_part(s: str) -> Any:
    closers: List[str] = []
    cuts: List[Tuple[int, str]] = []
    quoted = escaped = False
    for i, c in enumerate(s):
        if quoted:
            if escaped:
                escaped = False
            elif c == "\\":
                escaped = True
            elif c == '"':
                quoted = False
        elif c == '"':
            quoted = True
        elif c in "{[":
            closers.append("}" if c == "{" else "]")
        elif c in "}]" and closers:
            closers.pop()
        elif c == ",":
            cuts.append((i, "".join(reversed(closers))))
    for i, close in reversed(cuts[-50:]):
        try:
            return json.loads(s[:i] + close)
        except ValueError:
            pass
    return None


# ---------------------------------------------------------------- the proof (train/join.py Doc.proof)

_MONTHS = {m: i for i, m in enumerate("jan feb mar apr may jun jul aug sep oct nov dec".split(), 1)}
_MON = r"(jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*\.?"
_DATES = [
    ("ymd", re.compile(r"(?<!\d)((?:19|20)\d\d)[-/.](\d{1,2})[-/.](\d{1,2})(?!\d)")),
    (
        "dmy",
        re.compile(
            r"(?<!\d)(\d{1,2})(?:st|nd|rd|th)?(?:\s+day)?(?:\s+of)?[\s\-.]+" + _MON + r"[\s\-.,']+(\d{4}|\d{2})(?!\d)", re.I
        ),
    ),
    ("mdy", re.compile(r"(?<![a-z])" + _MON + r"[\s\-.]*(\d{1,2})(?:st|nd|rd|th)?[\s,\-.']+(\d{4}|\d{2})(?![\d:])", re.I)),
    ("nny", re.compile(r"(?<![\d.,])(\d{1,2})([-/.])(\d{1,2})\2(\d{4}|\d{2})(?!\d)")),
]


def flat(s: Any) -> str:
    s = unicodedata.normalize("NFKC", str(s)).lower()
    s = re.sub(r"</?[a-z][^>]{0,40}>", " ", s)
    return "".join(c for c in s if c.isalnum())


def _iso(y: str, m: int, d: int) -> Optional[str]:
    year = int(y)
    year = year if year > 99 else (2000 + year if year < 70 else 1900 + year)
    return date(f"{year:04d}-{m:02d}-{d:02d}") if 1000 <= year <= 9999 else None


class Text:
    """A document in which values are looked up: proven or not, and where."""

    def __init__(self, text: str):
        self.text = text
        blank = re.sub(r"</?[a-z][^>]{0,40}>", lambda m: " " * len(m[0]), text, flags=re.I)
        chars: List[str] = []
        self.at: List[int] = []
        i = 0
        while i < len(blank):
            j = i + 1
            while j < len(blank) and unicodedata.combining(blank[j]):  # a letter with its accents
                j += 1
            for c in unicodedata.normalize("NFKC", blank[i:j]).lower():
                if c.isalnum():
                    chars.append(c)
                    self.at.append(i)
            i = j
        self.flat = "".join(chars)
        self.numbers: Dict[float, List[Tuple[int, int]]] = {}
        for m in re.finditer(r"\d[\d.,'\u00a0 ]*\d|\d", text):
            parts = [(m[0], m.start())] + [(p[0], m.start() + p.start()) for p in re.finditer(r"\S+", m[0])]
            for x, a in parts:
                for y in (number(x), number(x.replace(".", "").replace(",", ".")), number(x.replace(",", ""))):
                    self._number(y, a, a + len(x))
        for m in re.finditer(r"([\d.,]*\d)\s*(thousand|million|billion|mn|bn|k|m)\b", text, re.I):
            self._number(number(m[0]), m.start(), m.end())
        self.dates: Dict[str, List[Tuple[int, int]]] = {}
        for kind, pattern in _DATES:
            for m in pattern.finditer(text):
                if kind == "ymd":
                    found = [_iso(m[1], int(m[2]), int(m[3]))]
                elif kind == "dmy":
                    found = [_iso(m[3], _MONTHS[m[2].lower()], int(m[1]))]
                elif kind == "mdy":
                    found = [_iso(m[3], _MONTHS[m[1].lower()], int(m[2]))]
                else:  # both readings of 3/4/2025
                    found = [_iso(m[4], int(m[1]), int(m[3])), _iso(m[4], int(m[3]), int(m[1]))]
                for d in found:
                    if d:
                        self.dates.setdefault(d, []).append((m.start(), m.end()))

    def _number(self, y: Any, a: int, b: int) -> None:
        if y is not None:
            here = self.numbers.setdefault(round(abs(float(y)), 4), [])
            for k, (c, d) in enumerate(here):
                if c <= b and a <= d:  # one place seen twice ("5 9.50" and its "9.50"): the narrower one
                    if b - a < d - c:
                        here[k] = (a, b)
                    return
            here.append((a, b))

    def proof(self, v: Any, kind: str, name: str = "") -> Optional[bool]:
        """True: stands in the text. False: does not. None: cannot be told this way."""
        if kind in ("bool", "enum"):
            return None
        if kind == "number":
            return round(abs(float(v)), 4) in self.numbers
        if re.search("currency", name, re.I):
            return None
        if re.fullmatch(r"\d{4}-\d\d-\d\d", str(v)):
            return str(v) in self.dates or flat(v) in self.flat
        x = flat(v)
        return bool(x) and x in self.flat

    def places(self, v: Any, kind: str) -> List[Tuple[int, int]]:
        if kind == "number":
            return self.numbers.get(round(abs(float(v)), 4), [])
        if kind == "date" and str(v) in self.dates:
            return self.dates[str(v)]
        x, out, k = flat(v), [], -1
        while x and len(out) < 200:
            k = self.flat.find(x, k + 1)
            if k < 0:
                break
            out.append((self.at[k], self.at[k + len(x) - 1] + 1))
        t = self.text  # whole words first: "43" is not to be found inside "2043"
        words = [(a, b) for a, b in out if not (a and t[a - 1].isalnum()) and not (b < len(t) and t[b].isalnum())]
        return words or out


# ---------------------------------------------------------------- from the answer to data


def kind_of(s: Dict[str, Any]) -> str:
    if "anyOf" in s:
        s = next((x for x in s["anyOf"] if x.get("type") != "null"), {})
    t = s.get("type")
    t = next((x for x in t if x != "null"), "string") if isinstance(t, list) else t
    if "enum" in s:
        return "enum"
    if s.get("format") == "date":
        return "date"
    names = {"number": "number", "integer": "number", "boolean": "bool", "array": "array", "object": "object"}
    return names.get(t, "object" if "properties" in s else "text")


def _not_null(s: Dict[str, Any]) -> Dict[str, Any]:
    if "anyOf" in s:
        x = next((x for x in s["anyOf"] if x.get("type") != "null"), {})
        return {**x, **{k: v for k, v in s.items() if k != "anyOf"}}
    return s


def _blank(v: Any) -> bool:
    if isinstance(v, dict):
        return all(_blank(x) for x in v.values())
    return v is None or v == [] or v == ""


def _join(path: str, name: str) -> str:
    return f"{path}.{name}" if path else name


class Gate:
    """Walks the answer along the schema: typed values that the text has; the others into `unproven`."""

    def __init__(self, doc: Text):
        self.doc = doc
        self.unproven: Dict[str, Any] = {}

    def value(self, s: Dict[str, Any], v: Any, path: str, name: str) -> Any:
        kind, s = kind_of(s), _not_null(s)
        if kind == "object":
            v = v if isinstance(v, dict) else {}
            return {k: self.value(c, v.get(k), _join(path, k), k) for k, c in (s.get("properties") or {}).items()}
        if kind == "array":
            out: List[Any] = []
            dropped: List[Any] = []
            for said in v if isinstance(v, list) else [] if v is None else [v]:
                inner = Gate(self.doc)
                x = inner.value(s.get("items") or {}, said, f"{path}[{len(out)}]", name)
                if _blank(x):
                    if not _blank(said):
                        dropped.append(said)
                else:
                    out.append(x)
                    self.unproven.update(inner.unproven)
            if dropped:
                self.unproven[path] = dropped
            return out
        if v is None or v == "" or v == [] or v == {}:
            return None
        ok, x = self._leaf(kind, s, v, name)
        if not ok:
            self.unproven[path] = v
            return None
        return x

    def _leaf(self, kind: str, s: Dict[str, Any], v: Any, name: str) -> Tuple[bool, Any]:
        if isinstance(v, (dict, list)):
            return False, None
        if kind == "bool":
            if isinstance(v, bool):
                return True, v
            said = str(v).strip().lower()
            return said in ("true", "yes", "false", "no"), said in ("true", "yes")
        if kind == "enum":
            for option in s["enum"]:
                if v == option or str(v).strip().lower() == str(option).lower():
                    return True, option
            return False, None
        if kind == "number":
            x = v if isinstance(v, (int, float)) and not isinstance(v, bool) else number(str(v))
            if x is None or s.get("type") == "integer" and x != int(x) or not self.doc.proof(x, kind):
                return False, None
            return True, int(x) if s.get("type") == "integer" else x
        x = clean(str(v))
        if kind == "date":
            x = date(x) or ""
        if not x or self.doc.proof(x, kind, name) is False:
            return False, None
        return True, x


def trace(s: Dict[str, Any], value: Any, path: str, doc: Text, near: Optional[int], found: Any, missing: List[str]) -> None:
    """Names what is empty, and gives `found(path, start, end)` for every copied value."""
    kind, s = kind_of(s), _not_null(s)
    if kind == "object" and isinstance(value, dict):
        for k, c in (s.get("properties") or {}).items():
            trace(c, value.get(k), _join(path, k), doc, near, found, missing)
    elif value is None or value == [] or value == "":
        missing.append(path)
    elif kind == "array":
        items = s.get("items") or {}
        last = -1
        for n, x in enumerate(value):
            here = f"{path}[{n}]"
            if isinstance(x, dict):  # a row: its longest words say where it stands, the other cells are looked for near them
                props = _not_null(items).get("properties") or {}
                texts = [(len(str(v)), k) for k, v in x.items() if isinstance(v, str) and kind_of(props.get(k, {})) == "text"]
                anchor = None
                if texts:
                    places = doc.places(x[max(texts)[1]], "text")
                    anchor = next((a for a, _ in places if a > last), places[0][0] if places else None)
                cells: List[Tuple[int, int]] = []
                trace(items, x, here, doc, anchor, lambda p, a, b: (cells.append((a, b)), found(p, a, b)), missing)
                if cells:
                    a, b = min(c[0] for c in cells), max(c[1] for c in cells)
                    if b - a > 600:
                        a, b = cells[0]
                    found(here, a, b)
                    last = anchor if anchor is not None else a
            else:
                trace(items, x, here, doc, None, found, missing)
    elif kind not in ("bool", "enum"):
        places = doc.places(value, kind)
        if places:
            a, b = min(places, key=lambda p: abs(p[0] - near)) if near is not None else places[0]
            found(path, a, b)
