# Attached files

A PDF can hold other files: the data of a table, the source of the document, a
spreadsheet. Readers show them in a panel, often with a paper clip, and can save them.

```yaml
---
attachments: data.csv
---
```

Several files, with more details for some of them:

```yaml
---
attachments:
  - data.csv
  - file: in/results-2026-final.xlsx
    name: results.xlsx
    description: Results of all the regions
    relationship: data
---
```

| Key            | Meaning                                                              |
|----------------|----------------------------------------------------------------------|
| `file`         | Path of the file, from the folder of the document or of the settings |
| `name`         | Name in the PDF, without a folder (default: the one of the file)     |
| `description`  | Text shown by the reader (default: the name)                         |
| `relationship` | What the file is for the document, see below                         |

`relationship` is one of:

- `source`: the document was made from this file;
- `data`: the tables and charts of the document show this data;
- `alternative`: the same content in another form;
- `supplement`: something more.

## Rules

- A document attaches the files that it [can
  read](settings.md#files-that-a-document-can-read), as for its images: those of its
  folder, or of a folder given with `--allow`. A missing file is an error.
- md2pdf shows the names of the attached files in a note, so that a document received
  from someone else does not add one without you knowing.
- The type of a file comes from its extension.
- The PDF holds the name of a file, never its folder. Two files with the same name become
  `data.csv` and `data-2.csv`.
- A PDF holds at most 100 files, and 100 MB in all.
- With [`--merge`](merge.md), only the header of the first file counts, as for the other
  settings.
- `attachments: false` removes the files that come from shared settings or from a template.

## With PDF/A

The files of an archive have to be readable for a long time, so PDF/A-1, PDF/A-2 and
PDF/A-4 refuse attached files here. Use `a-3b`, or `a-4f` for PDF/A-4:

```bash
md2pdf --pdf-standard a-3b report.md
```

See [PDF standards](pdf-standards.md).
