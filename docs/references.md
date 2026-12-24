# References and lists of figures

- [Give a name to an element](#give-a-name-to-an-element)
- [Refer to it](#refer-to-it)
- [Lists of figures and tables](#lists-of-figures-and-tables)
- [Settings](#settings)
- [Limits](#limits)

## Give a name to an element

Only an element with a caption has a number: an image with a title, a table after a
`Table: ...` paragraph, a Mermaid diagram after a `Figure: ...` paragraph. Put an HTML
anchor before it. It is invisible on Git hosting and in editors.

```markdown
<a id="view"></a>
![](view.png "Overview")

<a id="sales"></a>

Table: Sales by region

| Region | Sales |
|--------|------:|
| North  |    12 |
```

The anchor can also be in the paragraph of the caption, `<a id="sales"></a>Table: Sales`.
A display formula takes one in the same way, just before it. A heading needs no anchor:
its name is the one that Git hosting gives it, such as `#sales-by-region`.

## Refer to it

| Markdown | In the PDF |
|----------|------------|
| `[](#sales)` | Table 1 |
| `[](#method)` | Section 1.2 |
| `[see table #](#sales)` | see table 1 |
| `[the sales](#sales)` | the sales |

- A link without a text shows the full reference, in the language of the document.
- In the text of a link to an anchor, a `#` that stands alone is replaced by the number.
  Those of `C#` and `#1` stay, and so does one written as code.

A target without a number (a table without a caption, a heading without the `numbering`
setting) gives a warning with the line. An empty link then shows the text of the heading
or of the caption, or else the name of the anchor.

## Lists of figures and tables

These markers, alone on their line, show a list with the pages, where they are:

```markdown
<!-- list-of-figures -->

<!-- list-of-tables -->
```

Settings put them after the table of contents instead. The titles have the look of the one
of the table of contents (`toc-style`). A list with nothing to show is left out, with a
warning.

## Settings

In the header of the document, `md2pdf.yaml` or `template.yaml`, everything is optional:

```yaml
figures:
  list: true              # list of figures after the table of contents
  tables-list: true       # list of tables after it
  numbering: "1"          # pattern such as "A" or "I"; false removes the numbers
  position: bottom        # caption of the images: top or bottom
  table-position: top     # caption of the tables
  caption:                # text of the captions
    size: 9pt
    color: "#1f5fa8"
    font: IBM Plex Sans
    bold: false
    italic: true
    uppercase: false
    underline: false
    align: center

labels:                   # texts, instead of those of the language
  figure: Diagram
  table: Table
  equation: Formula
  section: Chapter
  list-of-figures: Diagrams
  list-of-tables: Tables
```

`figures: false` removes the numbers. A template with its own Typst code decides what it
does with `list`, `tables-list`, `position`, `table-position` and `caption`; references,
numbers and markers work in all of them.

## Limits

- An anchor inside a footnote cannot be a target.
- When a caption holds a footnote, its line in the list has no note, and does not lead to
  the figure.
- French captions are written `Fig. 1`, and so are the references. For `Figure 1`, set
  `labels: { figure: Figure }`.
