# Templates

A template gives the look of the PDF: cover, table of contents, header, footer,
last page, fonts and colors.

- [Choose a template](#choose-a-template)
- [Create your company template](#create-your-company-template)
- [Keys of a template](#keys-of-a-template)
- [Alerts and small elements](#alerts-and-small-elements)
- [Start from a Word or LibreOffice document](#start-from-a-word-or-libreoffice-document)
- [Cover and last page](#cover-and-last-page)
- [Recipients and revisions tables](#recipients-and-revisions-tables)
- [Offer predefined choices](#offer-predefined-choices)
- [Going further with Typst](#going-further-with-typst)
- [Style (`--style`)](#style---style)

## Choose a template

`--template` and the `template` key take a name or a path:

- **Name**, such as `reports`: looked up in `templates/` in the [storage
  folder](settings.md#storage-folder), then in the built-in templates: `default`
  (simple, laid out by the style) and `report` (cover, table of contents, header,
  footer, last page). A stored template with the name of a built-in one takes
  precedence.
- **Path**, such as `./reports`: contains `/` or `\`, or starts with `.`.

## Create your company template

```bash
md2pdf --new-template my-brand
md2pdf document.md --template my-brand
```

A simple name creates the template in the [storage
folder](settings.md#storage-folder), ready to use from anywhere. To create it
elsewhere, give a path: `--new-template ./my-brand`, then `--template ./my-brand`.
To install an existing template, copy its folder to `templates/` in the storage
folder.

The new folder holds a commented `template.yaml`, a cover (`cover.md`) and a last
page (`last-page.md`). No code is needed: see the [keys](#keys-of-a-template).

## Keys of a template

| Key | Role |
| --- | --- |
| `organization`, `contact`, `notice` | Company texts. |
| `logo`, `color`, `sidebar` | Visual identity (`sidebar: false` removes the side band). |
| `font`, `font-size`, `text-color`, `line-spacing`, `paragraph-spacing`, `justify` | Text. Fonts from the `fonts/` subfolder are used. |
| `headings: { color, underline, font, level-1: { size, color, bold, italic, uppercase, align, above, below } }` | Headings, down to `level-6`. |
| `toc-title` | Title of the table of contents: a text, or one per language, such as `{ en: "Contents", fr: "Sommaire" }`. Translated when not set. |
| `toc-style` | Look of this title, with the same keys as `level-1`. |
| `numbering` | `true`, or a pattern such as `"I.1"`. |
| `table: { header-color, header-text-color, border, border-width }` | Tables. |
| `page: { format, margins, background, background-landscape }` | Page: `a4`, `letter`, `legal`... `background` accepts a letterhead as a PDF or an image. |
| `header`, `footer` | `left`, `center` and `right` areas, a `.typ` file, or `false`. |
| `cover`, `last-page` | Cover and last page ([details](#cover-and-last-page)). |
| `recipients-table`, `revisions-table` | Columns and look of these tables ([details](#recipients-and-revisions-tables)). |
| `choices` | Predefined choices offered to the documents ([details](#offer-predefined-choices)). |
| `lists` | Bullets, numbers, indents and spacing of the lists ([details](lists.md)). |
| `watermark` | Text across the pages, such as `DRAFT`. |
| `alerts`, `elements` | Look of the alerts, `<details>` and `<kbd>` ([details](#alerts-and-small-elements)). |
| `labels` | Fixed texts (see [Language](settings.md#language)). |

They also work in `md2pdf.yaml` or in the header of a document, which takes precedence
over the template.

The `report` template uses all of them. The `default` template uses those of the text,
headings, tables, page, header, footer, table of contents, `logo`, `color`,
`watermark`, `alerts`, `elements` and `labels`. It has no cover, last page, side band,
recipients or revisions. Its logo goes to the header, on the left, unless `header` is
set: place it then with `$logo$`.

## Alerts and small elements

```yaml
alerts:
  icon: true               # color, background and icon can be set for all kinds
  note: { color: "#1f5fa8", background: "#eef4fb", title: Info }
  warning: { icon: false }
elements:
  details: { color: "#1a365d", background: "#f8f8f8", border: false }
  kbd: { background: "#ffffff", border: "#888888" }
```

The kinds are `note`, `tip`, `important`, `warning` and `caution`. `background`,
`title`, `icon` and `border` accept `false`. Without a setting, a note takes the
`color` of the template, and `labels: { note: Info }` also changes a title.

## Start from a Word or LibreOffice document

```bash
md2pdf --new-template my-brand --from "Company template.dotx"
md2pdf document.md --template my-brand
```

`--from` reads a `.docx`, `.dotx`, `.odt` or `.ott` file, without Word or
LibreOffice installed, and creates the same kind of folder. It takes over the
page size and margins, fonts, colors, headings and their numbering, tables, logo,
header, footer, watermark, page background, cover and last page.

- **Cover**: the first page, when a page or section break follows it. **Last
  page**: the last one, when it has no heading. The other pages are sample text
  and are dropped.
- **Fields**: the title, subtitle, author, date and company of the cover become
  fields filled in by each document. So do page numbers, and content controls
  that show their placeholder.
- **Content controls**: a control bound to a document property, or whose title or
  tag names a standard field, becomes that field: `title`, `subtitle`, `author`,
  `organization`, `date` (also for a revision date), `created` or `confidential`.
  The confidentiality level and the subtitle of the model become default values
  in `template.yaml`. A line is left out when the document gives none of its
  fields.
- **Drawings**: images and shapes attached to the header or footer go to the page
  background, at the same place.
- **Editing**: settings are in `template.yaml`. The header, footer, cover and last
  page are `.typ` files, close to the original layout; each one can be replaced
  with texts, a Markdown file or a PDF.
- **Fonts**: those that are neither installed nor embedded in the document are
  listed. Copy their files to the `fonts/` subfolder. Until then a similar font
  replaces them, or the bundled IBM Plex Sans for other sans serif fonts.

- **Lists**: the bullets, the numbers, their color and their indents go to the
  [`lists`](lists.md) setting.
- **First and even pages**: their own header and footer are kept. With a cover,
  those of the first page go to the cover.
- **EMF and WMF images** (also EMZ and WMZ), the drawing formats of Windows, are
  converted to SVG. Simple logos and drawings look the same. Their texts use the
  fonts installed on your computer, and some effects are only close: if the result
  is not right, save the image as SVG or PNG in the model.
- **Descriptions**: the alternative texts of the images of the cover and last page
  are kept. An image without one is marked as a decoration, as [accessible PDF
  files](pdf-standards.md) require.

Not taken over: charts and SmartArt. Older `.doc` files must be saved as `.docx`
first. Compare the first PDF with your model.

## Cover and last page

```yaml
cover: false                 # none
cover: true                  # standard page
cover: cover.pdf             # full page, exported from Word or another tool
cover: cover.md              # Markdown text
cover: cover.typ             # Typst: #let page(meta) = ...
last-page: { background: back.pdf, content: last-page.md, align: bottom left }
```

The last form puts text over a background. `align` combines `top`, `bottom`,
`left`, `right` and `center`.

Markdown texts, the header and the footer can hold fields: `$title$`, `$author$`,
`$date$`, `$logo$`, `$page$`, `$pages$`, `$notice$` ("All rights reserved",
translated), `$recipients$`, `$revisions$`, or any other key (`$client$` if the
document sets `client`). The usual fields (author, date, version...) can be
missing; another one that is not set gives a warning, as it may be a typing error.
Two fields have a fallback: `$created$` takes `date`, and `$version$` the version
of the last entry of `revisions`.

## Recipients and revisions tables

`recipients-table` and `revisions-table` choose the columns, their order, titles
and widths:

```yaml
revisions-table:
  columns:
    - version                          # a field alone
    - { field: description, title: Changes, width: 1fr, align: left }
    - { field: ticket, title: Ticket no., width: 2.5cm }
  header-color: "#1a365d"              # also header-text-color, border, font-size
recipients-table:
  columns: [name, team, approver, reader]
```

Any field works, as long as the entries of `revisions` or `recipients` use it:
`ticket` and `team` are examples. In `recipients`, a field that a person does not
have is a role, marked with a cross when it is in their `role`. A width is a
length, a share of the page such as `1fr`, or `auto`. Titles are translated for
the default columns: `reference`, `version`, `description`, `pages`, `author`,
`date` and `approval`; `name`, `company`, `author`, `approver` and `recipient`.

`revisions-table: false` removes the automatic page (and `recipients-table: false`
the table of the standard cover). The fields `$revisions$` and `$recipients$`
still place the tables elsewhere.

## Offer predefined choices

A template can prepare choices for any setting: confidentiality levels,
departments, kinds of document... Each choice has a name and the settings it
brings, all written in `template.yaml`:

```yaml
level: A                     # default choice, optional
choices:
  level:
    A: { level: Public }
    B:
      level: B - Internal    # text shown by $level$
      confidential: "Property of $client$. Internal use only."
    C:
      level: C - Restricted
      confidential: "Reserved for: $recipient-names$"
      watermark: RESTRICTED
footer: { left: $level$, right: $page$ }
```

A document picks one by its name, with `level: B`, and none with `level: false`.
Its own settings take precedence over those of the choice. The texts can hold
fields, and `$recipient-names$` lists the people of `recipients`.

Nothing is mandatory: a template without `choices` works as before, and a value
that is not in the list is used as a text, with a warning. Information needed by
the chosen text but missing from the document gives a warning and stays visible
in the PDF, as `[client]`.

## Going further with Typst

A folder can hold a `template.typ` that defines `template(meta, body)`, where
`meta` is the dictionary of settings:

```typst
#import "/@templates/report/template.typ": report
#let template(meta, body) = report(meta, body, color: rgb("#1f5fa8"))
```

## Style (`--style`)

Without a template, the style file, written in [Typst](https://typst.app/),
**entirely replaces** the default style: it must set everything it needs
(`#set page(...)`, `#set text(...)`, `#show ...` rules). Start from a copy of
[`examples/style.typ`](../examples/style.typ), which is the default style. With a
template other than `default`, the style is applied after it, as an adjustment.

```typst
#set page(width: 148mm, height: 210mm, margin: 1cm)
#set text(size: 10pt)
```
