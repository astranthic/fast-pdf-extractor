# Document types: how the library will work

Draft of 1 January 2027. **Nothing here is built yet.**

## Idea
Read a PDF once into a document, then ask it for what you want. A document type is a Python class.

```
PDF -> Read -> Parse -> Ask
F.Document        any PDF
 |-- F.Paper      built in
 `-- your own
```

```python
doc = F.read("file.pdf")                      # F.Document
paper = F.read("paper.pdf", F.Paper)
for r in F.read_many(paths, F.Paper, device="cuda"): ...
```
The library does not guess the type.

## What every document has
`text`, `markdown`, `pages`, `sections`, `sentences`, `tables`, `figures`. Each item has a page and a position.

`F.Paper` adds `title`, `authors`, `abstract`, `keywords`, `references`, the usual section names, and never answers from the reference list.

## Making a type
```python
class Tender(F.Document):
    reference_no: str = F.Label("Reference No", "Tender ID")
    closing_date: date = F.Value("Last date to submit a bid")
    scope: str = F.Section("Scope of Work", "Description of Services")
    items: list[Item] = F.Table(match="bill of quantities")
    penalties: list[F.Quote] = F.Ask("A penalty for late delivery", top=5)
    ignore = ["Annexure"]
```
A subclass of a type keeps its fields and may add or replace them. A field may be another class (nesting) or a list of them.

| Helper | Returns | Model |
|---|---|---|
| `Section(*names)` | a whole part, found by heading | none; small for unclear headings |
| `Label(*names)` | the text beside a label | none |
| `Table(match=)`, `Figure(match=)` | tables, images with caption | none or small |
| `Ask(question, top=)` | `list[Quote]`: sentences that answer | question model |
| `Value(question)` | one typed value with its sentence | value model |

`Quote`: `text`, `page`, `box`, `section`, `score`.
`Figure` holds a reference; the image bytes are read when asked for.

## Behaviour
1. Copy only. Nothing is rewritten.
2. Everything carries its page and position.
3. Every field has a status: `found`, `not_found`, `unavailable` (e.g. a scan without OCR) or `failed`. `not_found` does not claim the document lacks it.
4. Below the score threshold the answer is empty.
5. A model is loaded only when a field needs it. Plain text loads none.
6. One bad PDF never stops a batch.
7. Findings are the paper's own results: not cited work, not hypotheses. The same result is returned once, from the results section if it is there.
8. Each result records the library and model versions.

## Versions
- One: `F.Document`, `F.Paper`, custom types. `extract()` of 0.4.0 keeps working.
- Later: `Invoice`, `Contract`, `CV`, each when tested.

## Inside
One Rust codebase with one layout engine. romaparse moves in and its own heading and column code is merged with `blocks.rs`. Python stays thin; models are optional installs.

Goal, not measured: under 0.5 s a paper on an RTX 3050.
