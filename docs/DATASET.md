# What one labelled article looks like

One JSON record per PDF. Labels point at pieces of **our own reader's output** (blocks and sentences) by id, so
training and use see the same text. The example is a real paper; blocks and ids are shortened and illustrative.

```json
{
  "id": "ecbis-562",
  "pdf": "pdf/9d34bb5a.pdf",
  "source": "https://ecbis.net/index.php/go/article/download/562/559",
  "type": "paper",
  "reader": "fast-pdf-extractor <commit>",
  "split": "train",

  "blocks": [
    {"id": "b1", "page": 1, "box": [85, 90, 524, 140], "role": "title", "text": "THE EFFECT OF DIGITAL LEADERSHIP, ..."},
    {"id": "b7", "page": 1, "role": "heading", "level": 1, "text": "Abstract"},
    {"id": "b8", "page": 1, "role": "paragraph", "text": "The rapid development of digital technologies ..."},
    {"id": "b30", "page": 3, "role": "heading", "level": 1, "text": "2. RESEARCH METHOD"},
    {"id": "b90", "page": 7, "role": "table", "text": "..."},
    {"id": "b140", "page": 10, "role": "reference", "text": "Hair, J. F., Risher, J. J., ... (2019). ..."}
  ],
  "sections": [
    {"kind": "abstract", "heading": "b7", "blocks": ["b8"]},
    {"kind": "methods", "heading": "b30", "blocks": ["b31", "b32", "b33"]}
  ],
  "references": [
    {"block": "b140", "authors": ["Hair, J. F.", "Risher, J. J."], "year": 2019,
     "title": "When to use and how to report the results of PLS-SEM", "source": "European Business Review", "doi": "10.1108/EBR-11-2018-0203"}
  ],
  "tables": [
    {"block": "b90", "label": "Table 7", "caption": "Hypothesis Testing", "header": 1,
     "rows": [["Hypothesis", "Structural Path", "β", "STDEV", "t-value", "p-value", "Decision"],
              ["H1", "Digital Leadership → Employee Performance", "0.247", "0.059", "4.218", "0.000", "Supported"]]}
  ],
  "sentences": [
    {"id": "s3", "block": "b8", "page": 1, "whose": "background", "text": "This study aims to examine the effect of ..."},
    {"id": "s41", "block": "b33", "page": 3, "whose": "own", "text": "In this research, cross-sectional survey method was used ..."},
    {"id": "s120", "block": "b95", "page": 7, "whose": "own", "text": "... positively influenced the performance of employees (β = 0.247; t = 4.218; p < 0.001)."},
    {"id": "s88", "block": "b50", "page": 2, "whose": "cited", "text": "Hence, digital leadership may enhance employee performance ... (Caron, 2009; Tahiiev, 2024)."}
  ],
  "questions": [
    {"question": "What type of study is this?", "answers": ["s41"]},
    {"question": "What did the study find about digital leadership?", "answers": ["s120"]},
    {"question": "What limitation does the study state?", "answers": []}
  ],
  "values": [
    {"question": "How many employees took part?", "type": "integer", "value": 250, "sentence": "s60", "span": [23, 26]}
  ],
  "labelled_by": {"sections": "publisher XML | model | person", "sentences": "model", "checked_by": null}
}
```

## What trains what
| Part of the record | Makes better | Where the labels come from |
|---|---|---|
| `blocks.role`, `level`, `sections` | finding title, headings, abstract, sections | PubMed Central XML, matched to our blocks; model for other fields |
| `references` | splitting the reference list | publisher XML |
| `tables` | table cells and header | publisher XML; synthetic tables |
| `sentences.whose` | own result against cited work and hypothesis | an open model; cue words as a check |
| `questions` | `Ask` | open model; section headings give some for free |
| `values` | `Value` | publisher metadata; open model |

`whose`: `own`, `cited`, `hypothesis`, `background`.

## Rules
- Unanswered questions (`answers: []`) are needed, at least one in three, or the model never learns to return nothing.
- One question is asked in several wordings across the set.
- An answer lists **every** sentence that answers it; a missed one is taught as wrong.
- Text of a label must be found in the PDF text, else it is left out.
- Split by journal, so tests use journals never trained on. Test records are checked by a person.
- Reference-list sentences are never answers.
- Include two-column, scanned and non-English-journal papers, and fields beyond medicine.
