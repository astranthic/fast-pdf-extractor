# fast-pdf-extractor for Python

Very fast PDF text extraction. Written in Rust, no other packages needed.

```bash
pip install fast-pdf-extractor
```

```python
import fast_pdf_extractor

doc = fast_pdf_extractor.extract("paper.pdf")      # a path, bytes, or a file opened with "rb"
print(doc.text)                          # all text
for number, page in enumerate(doc, 1):   # page by page
    print(number, page)

# Many files, on all cores. A broken file gives a PDFError in its place.
for result in fast_pdf_extractor.extract_many(["a.pdf", "b.pdf"]):
    if isinstance(result, fast_pdf_extractor.PDFError):
        print("could not read:", result)
    else:
        print(result.page_count)

# Tables that have a caption such as "Table 3".
for table in fast_pdf_extractor.tables("paper.pdf"):
    print(table.page, table.caption, table.rows)
```

Other Python threads keep running while a PDF is read, and files that need a password raise `PDFError`.

## Markdown and OCR

```python
doc = fast_pdf_extractor.extract("paper.pdf", markdown=True)
print(doc.markdown)                 # headings, lists, code, tables, links

text = fast_pdf_extractor.extract("scan.pdf", ocr=True).text    # pages that are only a picture
```

`ocr=True` needs the OCR package and its models: `pip install "fast-pdf-extractor[ocr]"`. Handwriting still gives poor lines.

## Fill a structure

Say what you want to know as a [Pydantic](https://docs.pydantic.dev) class or a JSON Schema, and get it back filled from the
PDF. Values are **copied from the document, never made up**: what is not there is left empty and listed.

```bash
pip install "fast-pdf-extractor[structure,pydantic]"
```

It needs a model folder (`model.onnx`, `tokenizer.json`, `export.json`), given as `model=` or in the environment variable
`FAST_PDF_EXTRACTOR_MODEL`. The package does not download one. It runs on the processor with onnxruntime.

An invoice:

```python
import datetime, decimal
from typing import List, Optional
from pydantic import BaseModel, Field
import fast_pdf_extractor

class Line(BaseModel):
    description: str
    quantity: Optional[int] = None
    amount: Optional[decimal.Decimal] = None

class Invoice(BaseModel):
    invoice_number: str
    date: Optional[datetime.date] = None
    seller: Optional[str] = Field(None, description="The company that sends the invoice")
    total: Optional[decimal.Decimal] = Field(None, description="Total amount to pay")
    lines: List[Line] = Field(default_factory=list, description="Every line of the invoice")

doc = fast_pdf_extractor.extract("invoice.pdf", structure=Invoice, model="path/to/model", markdown=True)
doc.data                 # an Invoice
doc.data.lines[0].amount # a Decimal
doc.missing              # what was not found, such as ["date", "lines[1].quantity"]
doc.sources["total"]     # Source(page=1, start=277, end=283, text="467.00", score=...)
print(doc.data_markdown) # the invoice as Markdown: "name: value" lines, the lines as a table
```

A research paper, with one of its tables:

```python
from typing import List, Optional
from pydantic import BaseModel, Field
from fast_pdf_extractor.fields import Table

class Paper(BaseModel):
    title: str = Field(description="Title of the paper")
    authors: List[str] = Field(default_factory=list, description="Names of the authors")
    abstract: Optional[str] = Field(None, description="The abstract, in full")
    scores: Table = Field(default_factory=Table, description="BLEU score and training cost by model")

paper = fast_pdf_extractor.extract("paper.pdf", structure=Paper, model="path/to/model").data
paper.scores.columns     # the column titles, as printed
paper.scores.records()   # a dict for every row
```

What to know:

- **A required field that is not found** does not raise and is not made up: `doc.valid` is `False`, `doc.errors` says why,
  and `doc.data` is built without validation (`model_construct`), with `None` in that place.
- With a JSON Schema (a dict) instead of a class, `doc.data` is a dict.
- Field names and descriptions are what the model is asked. A clear description helps.
- Classes inside classes, lists of classes (rows), lists of values, `Optional`, `Literal` and `Enum`, `date`, `Decimal` and
  `bool` work. A list inside a row works one level deep.
- `Table` copies a table the document prints, found by the words in the field's name and description. (It is not
  `fast_pdf_extractor.Table`, which `tables()` returns.)
- `doc.sources` gives the page and, where the words are in one piece, their place in `doc.text`. A choice or yes/no is decided,
  not copied, so it has no place.
- Not filled yet: yes/no and choice columns inside rows. Scanned pages need `ocr=True`.

As a [LangChain](https://python.langchain.com) tool (`pip install "fast-pdf-extractor[langchain]"`):

```python
tool = fast_pdf_extractor.pdf_tool(Invoice, model="path/to/model", root="invoices/")
tool.invoke({"path": "2025-05.pdf"})   # {"data": {...}, "missing": [...], "valid": True}
```

A language model chooses the path, so give `root=`: the tool then reads only inside that folder.

### With a language model behind a server

`model=` also takes the address of a server you run: any OpenAI-compatible one (vLLM, llama.cpp with `--jinja`) or
Ollama, with [NuExtract3](https://huggingface.co/numind/NuExtract3) or another model. Nothing more to install
(`pydantic` if you pass a class).

```bash
vllm serve numind/NuExtract3            # or: llama-server -m NuExtract3.gguf --jinja
```

```python
doc = fast_pdf_extractor.extract("paper.pdf", structure=Paper, model="http://127.0.0.1:8000/v1")
doc.data        # only values that stand in the document
doc.unproven    # what the model said and the document does not have: {"buyer": "Globex", "lines[1].quantity": 7}
```

**Privacy: the whole text of the document is sent to the address you give**, and nowhere else. A local server keeps it
on your machine.

- A language model can say what is not there. So every value is looked for in the text; one that is not found is left
  out of `data` and listed in `unproven`. A sentence the model puts in its own words is not found either. That a value
  stands in the text does not show that it is the right one. Yes/no and choice fields cannot be proven at all.
- `http://host:port/v1#name` says which model, if the server has several. `FAST_PDF_EXTRACTOR_API_KEY` is sent as the
  key, `FAST_PDF_EXTRACTOR_TIMEOUT` is in seconds (600).
- A document too long for the model has its middle left out, with a warning.

Before you use it on files from strangers, read the
[limits](https://github.com/astranthic/fast-pdf-extractor#limits). MIT license.
