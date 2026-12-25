# Settings

Everything here is optional: a Markdown file without any setting gives a complete
PDF. The keys of the templates (logo, colors, fonts, page, header, footer...) also
work in these files: see [Templates](templates.md#keys-of-a-template).

- [Title and metadata](#title-and-metadata)
- [Checks](#checks)
- [Shared settings: `md2pdf.yaml`](#shared-settings-md2pdfyaml)
- [Files that a document can read](#files-that-a-document-can-read)
- [Storage folder](#storage-folder)
- [Language](#language)

## Title and metadata

The title is the only level 1 heading, at the top of the document (`# My title`).
It goes to the cover, and `##` sections become the first level of the table of
contents. Everything else is set in an optional YAML header:

```yaml
---
template: report           # same as --template report
lang: en                   # detected from the text when not set
toc: true                  # table of contents
auto-landscape: false      # keeps wide blocks in portrait
title: Another title       # replaces the one of the document
author: Camille Example    # or a list
date: 2026-12-23
reference: REF-0012
confidential: |            # a multi-line text is Markdown
    Confidentiality level C2 - Restricted

    Do not share this document outside the company.
recipients:                # role: author, approver, recipient
    - { name: Alex Example, company: Example Ltd, role: [approver, recipient] }
revisions:                 # reference and page count are filled in
    - { version: 1.10, description: Creation, author: C. Example, date: 2026-12-23, approval: OK }
---
```

Other keys have their own guide: `math` ([formulas](math.md#settings)), `mermaid`
([diagrams](diagrams.md#look)), `figures` ([figures and tables](references.md#settings))
`merge` ([several files](merge.md#settings-and-titles)), `lists` ([lists](lists.md)),
`bibliography` and `citation-style` ([citations](bibliography.md)), `pdf-standard`
([PDF standards](pdf-standards.md)) and `attachments` ([attached
files](attachments.md)).

All keys, including those unknown to md2pdf, are passed to the template. Values
are kept as written: `1.10` stays `1.10`, and a date keeps your format. Full
example: [`examples/report.md`](../examples/report.md).

The title and the author are also written in the properties of the PDF, with any
template. `false` removes a value that comes from a template or from shared settings,
such as `logo: false`. With `title: false`, the title is again the one of the document.

## Checks

A key that looks like a mistake gives a warning, with the place where it is written:

```text
warning: unknown key "titel" in the header of the document: did you mean "title"?
```

Your own keys are accepted: a template can show them as `$name$`. In groups such as
`page` or `table`, any unknown key gives a warning. So does a key that the chosen
template does not use, such as `cover` with the `default` template.

A wrong value is an error that names its key: `color: "rouge" is not a color`. Write
colors with quotes, `"#1f5fa8"`: without them, YAML reads a comment.

With `--strict`, warnings are errors too.

## Shared settings: `md2pdf.yaml`

The same keys, without the `---`, can be written once in an `md2pdf.yaml` file,
in the document folder or a parent folder (the nearest one is used):

```yaml
template: ./brand
author: Camille Example
organization: Example Ltd
```

For settings common to all your documents, put an `md2pdf.yaml` in the
[storage folder](#storage-folder).

Precedence: command line, document header, `md2pdf.yaml` of the nearest folder,
`md2pdf.yaml` of the storage folder, then the template. A path is relative to the
file that contains it.

## Files that a document can read

A PDF is made to be shared, and a Markdown file can come from someone else. So a
document cannot copy the other files of your computer into the PDF: the images,
pages and templates that it names must be in its folder or below. In the same way,
an `md2pdf.yaml` file and a template only name files of their own folder, and Typst
code reads nothing else. A link that leads outside does not count as inside. In the
same way, a PDF is not written through a link that leaves its folder, unless
`--output` names it.

To use a shared folder, such as `../images`, allow it:

```bash
md2pdf docs/guide.md --allow images
```

For all your documents, list the folders in the `md2pdf.yaml` of the
[storage folder](#storage-folder). This key is ignored anywhere else:

```yaml
allow: [/home/camille/brand, /home/camille/images]
```

The templates of the storage folder can be called by any document, and the
`md2pdf.yaml` of that folder can name any file: only you write there. When the
settings come from a parent folder, a note tells which file is used.

## Storage folder

Your templates and settings are kept in the standard location of your system:

| System | Folder |
| --- | --- |
| Linux | `~/.config/md2pdf`, or `$XDG_CONFIG_HOME/md2pdf` when this variable is set |
| macOS | `~/Library/Application Support/md2pdf`, then `~/.config/md2pdf` |
| Windows | `%APPDATA%\md2pdf` |

```text
md2pdf/
  md2pdf.yaml          # settings for all documents
  templates/
    my-brand/          # one folder per template, used with -t my-brand
    reports/
```

Everything in it is optional.

## Language

Commands, keys and messages are in English. The texts generated in the PDF
follow the document: "Contents" becomes "Table des matières" or
"Inhaltsverzeichnis", "Table 1" becomes "Tableau 1", and hyphenation adapts.

The most common languages are detected from the text; English is used when
unsure. Set `lang` for a document of one or two sentences, or for any other
language. The built-in templates have their own texts in English, French,
German, Spanish, Italian, Portuguese and Dutch, in
[`labels.yaml`](../templates/report/labels.yaml). The `labels` key changes them or
adds another language:

```yaml
lang: pl
labels: { recipients: Odbiorcy, name: Imię, company: Firma }
```

Bundled fonts cover Latin, Greek and Cyrillic scripts. For other scripts,
install a suitable font and select it with [`font`](templates.md#keys-of-a-template).
