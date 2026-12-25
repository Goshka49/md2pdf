# Citations and list of sources

- [Start](#start)
- [Cite a source](#cite-a-source)
- [Place of the list](#place-of-the-list)
- [Settings](#settings)
- [Styles](#styles)
- [Files of sources](#files-of-sources)
- [Limits](#limits)

## Start

Put the sources in a `.bib` file next to the document. Zotero, JabRef, Mendeley and most
libraries on the web export this format ([example](../examples/sources.bib), used by [`company.md`](../examples/company.md)):

```bibtex
@book{moreau2021,
  author    = {Moreau, Claire and Lind, Oskar},
  title     = {Reading a {PDF} Aloud},
  publisher = {ACME Press},
  year      = {2021},
}
```

Name the file in the header, then cite the sources by their key:

```markdown
---
bibliography: sources.bib
citation-style: apa
---

Tags help screen readers [@moreau2021, p. 12].
```

The PDF shows "(Moreau & Lind, 2021, p. 12)", and ends with the list of the cited
sources. A citation is a link to its source.

## Cite a source

The syntax is the one of Pandoc.

| Markdown | `ieee` | `apa` |
|----------|--------|-------|
| `[@moreau2021]` | [1] | (Moreau & Lind, 2021) |
| `[@moreau2021, p. 12]` | [1, p. 12] | (Moreau & Lind, 2021, p. 12) |
| `[@moreau2021; @okafor2019]` | [1], [2] | (Moreau & Lind, 2021; Okafor, 2019) |
| `[see @moreau2021, chap. 3]` | see [1, chap. 3] | see (Moreau & Lind, 2021, chap. 3) |
| `[-@moreau2021]` | [1] | (2021) |
| `@moreau2021 says` | C. Moreau and O. Lind [1] says | Moreau & Lind (2021) says |
| `@moreau2021 [p. 12]` | C. Moreau and O. Lind [1, p. 12] | Moreau & Lind (2021, p. 12) |

- What follows the key (`p. 12`, `chap. 3`) is shown as it is written, in any language.
- `@{key}` is for a key that ends with a sign, or that holds a space or a parenthesis.
- With a style that writes notes, such as `chicago-notes`, each citation is a footnote.
  Inside a footnote, the source is written there, in full.
- `[@key]` with an unknown key stays in the text, with a warning that gives the line and
  the closest key. `@name` in a sentence is only a citation when the key exists.
- E-mail addresses, web addresses, code, formulas and the texts of links are never
  citations. `\@key` neither.
- Without the `bibliography` setting, nothing is a citation.

## Place of the list

The list is at the end of the document. To put it somewhere else, write this marker,
alone on its line:

```markdown
<!-- bibliography -->
```

Its title is in the language of the document and in the table of contents. It has no
number, even with the `numbering` setting, as in most books. With `--merge`, the chapters
share one list, and the setting comes from the header of the first file.

## Settings

```yaml
bibliography: sources.bib             # or a list: [books.bib, web.yml]
citation-style: ieee                  # by default
```

The full form of the setting:

```yaml
bibliography:
  files: [books.bib, web.yml]
  title: Further reading              # false: no title
  all: true                           # also the sources that are not cited
```

`bibliography: false` cancels the one of `md2pdf.yaml`. The files follow the same rules as
the images: only those of the [allowed folders](settings.md#files-that-a-document-can-read)
are read.

## Styles

`citation-style` is the name of a style that comes with Typst:

| Name | Citation |
|------|----------|
| `ieee` | [1] |
| `apa` | (Moreau & Lind, 2021) |
| `chicago-author-date` | (Moreau and Lind 2021) |
| `chicago-notes` | in a footnote |
| `mla` | (Moreau and Lind) |
| `harvard-cite-them-right` | (Moreau and Lind, 2021) |

The [documentation of Typst](https://typst.app/docs/reference/model/bibliography/#parameters-style)
has the whole list. `alphanumeric` is refused, since it cannot write a list. A CSL file is
not accepted.

## Files of sources

- `.bib` files, in BibTeX or BibLaTeX.
- `.yml` and `.yaml` files, in the [format of
  Hayagriva](https://github.com/typst/hayagriva/blob/main/docs/file-format.md).

A formula in a title (`$O(n)$`) is read as those of the document, in LaTeX. In the other
fields, it is a text. Private notes (`annotation`), summaries (`abstract`) and paths of
attached files are not read.

An address (`url`) is a link under the same rule as the others: `http`, `https`, `ftp`,
`mailto` or `tel`. Another one is left out, with a warning.

A file that cannot be read stops the conversion: the message names the file, the entry
and, for a `.bib` file, the line.

## Limits

- 8 MB for all the files, and 100 000 bytes for one field.
- 2000 sources in the list and 5000 citations in a PDF. A warning tells when the others
  are left out.
- A citation is not written in the title of the document when the template takes it out
  of the text, nor in the table of contents and the lists of figures.
- The texts of the cover, header and footer hold no citation.
- A prefix (`see`) comes before the parentheses, not inside.
- What is between the brackets is a plain text: no bold, code or link.
