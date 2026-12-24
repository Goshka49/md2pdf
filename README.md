# md2pdf

**Markdown to PDF** converter in Rust, with an embedded Typst engine: a single
binary, with no LaTeX and no browser to install.

- **No header required**: the title is the one of the document. A YAML header
  adds the author, confidentiality, revisions, and so on, and an `md2pdf.yaml`
  file holds the settings shared by a folder, or by all your documents.
- **Company templates** (`--template`): cover, table of contents, header, footer
  and last page, in a plain folder, without code. Once stored, a template is
  called by its name, with completion in the shell.
- **Any language**: the texts generated in the PDF follow the language of the
  document, which is detected automatically.
- **Automatic landscape**: each table and code block is measured in the real
  layout (font, margins, page size). If it does not fit in portrait, it moves to
  landscape with the heading above it, then the document returns to portrait.
- **Everyday Markdown**: alerts, footnotes, definition lists and the HTML of an
  ordinary README are laid out, without visible tags.
- **Technical documents**: LaTeX formulas, Mermaid diagrams drawn without a browser,
  numbered figures and tables with references to them.
- **Company documents**: PDF/A for archiving, PDF/UA for accessibility, attached files,
  citations with a list of sources.
- **Clean page breaks**: short tables are kept whole, long ones continue on the
  next page and repeat their header.

## Installation

Download the archive for your computer from the
[releases page](https://github.com/Goshka49/md2pdf/releases):

| Computer | Archive |
| --- | --- |
| Windows | `md2pdf-<version>-windows-x86_64.zip` |
| Mac with an Apple chip (M1 and later) | `md2pdf-<version>-macos-arm64.tar.gz` |
| Mac with an Intel chip | `md2pdf-<version>-macos-x86_64.tar.gz` |
| Linux, Intel or AMD | `md2pdf-<version>-linux-x86_64.tar.gz` |
| Linux, ARM | `md2pdf-<version>-linux-arm64.tar.gz` |

Extract it: the `md2pdf` program (`md2pdf.exe` on Windows) works on its own, with
nothing else to install. Run it from a terminal, or move it to a folder of your
`PATH` to call it from anywhere, for example on Linux and macOS:

```bash
tar xzf md2pdf-<version>-linux-x86_64.tar.gz
sudo install md2pdf-<version>-linux-x86_64/md2pdf /usr/local/bin/
```

The binaries are not signed by a registered publisher: if the system blocks the
first run, see [what to do](docs/installation.md#if-the-system-blocks-the-first-run).

With Nix, `nix run github:Goshka49/md2pdf -- input.md` runs the program without
installing it. The [installation guide](docs/installation.md) also covers building
from source and the completion of options and template names in your shell.

## Quick start

```bash
md2pdf input.md                      # writes input.pdf
md2pdf input.md -o output.pdf
md2pdf *.md -o pdf/                  # one PDF per file, in the folder pdf
md2pdf --merge a.md b.md -o all.pdf  # a single PDF from several files
md2pdf input.md --watch              # again at each change of the file
md2pdf - < input.md > output.pdf     # standard input and output
md2pdf input.md --template report    # cover, contents, revision history
md2pdf input.md -t my-brand          # your own template, by its name
md2pdf input.md -t ./my-brand        # template in a folder of your choice
md2pdf input.md --style style.typ    # your own Typst style
```

The title is the only level 1 heading, at the top of the document (`# My title`),
and nothing else is required.

## A short tour

**Settings.** An optional YAML header describes the document. The same keys can be
shared in an [`md2pdf.yaml`](docs/settings.md#shared-settings-md2pdfyaml) file:

```yaml
---
template: report
author: Camille Example
date: 2026-12-23
toc: true
---
```

**Your own template.** Create one, change its texts, logo and colors in
`template.yaml`, then call it by its name. It can also [start from a Word or
LibreOffice
document](docs/templates.md#start-from-a-word-or-libreoffice-document):

```bash
md2pdf --new-template my-brand       # add --from "Company template.dotx" to copy its look
md2pdf document.md --template my-brand
```

**Layout.** When the automatic layout is not enough,
[markers](docs/markdown.md#layout-markers) take over: `<!-- page-break -->`,
`<!-- landscape -->` and `<!-- portrait -->`.

**Formulas, diagrams, references.** `$E = mc^2$` is a [formula](docs/math.md), a
`mermaid` code block becomes a [diagram](docs/diagrams.md), and `[](#sales)` shows
"Table 3" with a [link to it](docs/references.md). See
[`examples/technical.md`](examples/technical.md).

**Archive, attach, cite.** `--pdf-standard a-2b` makes a PDF [to archive](docs/pdf-standards.md),
and `ua-1` an accessible one. `attachments: data.xlsx` puts a [file inside the
PDF](docs/attachments.md). With `bibliography: sources.bib`, `[@key, p. 12]`
[cites a source](docs/bibliography.md). See [`examples/company.md`](examples/company.md).

**Safe to share.** A document only reads the files of its own folder. To use
others, such as shared images, [allow their
folder](docs/settings.md#files-that-a-document-can-read). It never uses the network,
unless you ask for its [remote images](docs/remote-images.md).

Full example: [`examples/report.md`](examples/report.md).

## Options

| Option | Description |
| --- | --- |
| `INPUT.md...` | Markdown files to convert, one PDF for each. `-` reads the standard input. |
| `-o, --output <FILE\|FOLDER>` | Output PDF (default: `<input>.pdf`), or folder of the PDFs. `-` writes to the standard output. |
| `--new-template <NAME\|FOLDER>` | Creates a template to customize, in the storage folder (name) or at a path. |
| `--from <FILE>` | With `--new-template`: copies the look of a Word or LibreOffice document. |
| `-t, --template <NAME\|FOLDER>` | Template to use: a stored or built-in (`default`, `report`) one by its name, or a path. |
| `-s, --style <FILE>` | Typst file: replaces the default style, or adjusts the chosen template. |
| `-l, --lang <LANG>` | Document language, such as `fr` or `pt-BR` (default: detected). |
| `--allow <FOLDER>` | Folder that the document can read, besides its own (repeatable, see [Files that a document can read](docs/settings.md#files-that-a-document-can-read)). |
| `--toc`, `--no-toc` | Adds or removes the table of contents. |
| `--merge` | Makes a single PDF from all the inputs, in their order (see [One PDF from several files](docs/merge.md)). |
| `--watch` | Converts again each time a file of the document changes, until Ctrl+C (see [Convert at each change](docs/watch.md)). |
| `--remote-images` | Downloads the images in `https://` (see [Remote images](docs/remote-images.md)). |
| `--pdf-standard <STANDARD>` | Makes a PDF that follows a standard, such as `a-2b` or `ua-1` (repeatable, see [PDF standards](docs/pdf-standards.md)). |
| `--dry-run` | Checks the document without writing the PDF. |
| `--strict` | Any warning is an error: no PDF is written for that file. |
| `--completions <SHELL>` | Prints the completion script for `bash`, `zsh`, `fish`, `powershell` or `elvish`. |

Exit codes: `0` success, `1` error (missing file, failed compilation, output not
writable), `2` invalid arguments. A missing image gives a warning and a visible
placeholder, without failing, unless `--strict` is set. Messages give the line of the
Markdown: `report.md:12: missing image: view.png`.

### Several files

`-o` is then a folder: an existing one, or a name that ends with `/`, which is
created. A file that fails does not stop the others, and the exit code is `1`. Nothing
is written if two files would give the same PDF, or if a PDF would replace one of the
files to convert.

### Standard input and output

`md2pdf -` writes the PDF to the standard output, unless `-o` names a file. Images and
`md2pdf.yaml` are looked up from the current folder. `md2pdf input.md -o -` writes to
the standard output too. In Windows PowerShell, which can change the data sent through
`>` or `|`, prefer `-o output.pdf`.

## Guides

| Guide | Content |
| --- | --- |
| [Installation](docs/installation.md) | Blocked first run, Nix, source, shell completion. |
| [Markdown](docs/markdown.md) | Supported Markdown, images, tables, links, layout markers. |
| [Formulas](docs/math.md) | LaTeX formulas, numbers, look. |
| [Diagrams](docs/diagrams.md) | Mermaid diagrams, themes, size. |
| [References](docs/references.md) | Numbers of figures, tables, sections and formulas, lists of figures and tables. |
| [Citations](docs/bibliography.md) | Sources of a `.bib` file, styles, list of sources. |
| [Lists](docs/lists.md) | Bullets, numbers, indents. |
| [PDF standards](docs/pdf-standards.md) | PDF/A for archiving, PDF/UA for accessibility. |
| [Attached files](docs/attachments.md) | Files inside the PDF. |
| [Merge](docs/merge.md) | One PDF from several files. |
| [Watch](docs/watch.md) | PDF converted again at each change. |
| [Remote images](docs/remote-images.md) | Images of the web, on request. |
| [Settings](docs/settings.md) | Metadata, `md2pdf.yaml`, files a document can read, storage folder, language. |
| [Templates](docs/templates.md) | Built-in and company templates, all the keys, import from Word or LibreOffice, choices, Typst, style. |
| [Contributing](CONTRIBUTING.md) | Development, tests, releases, proposing a change, reporting a security problem. |

## License

md2pdf is released under the MIT license, see [`LICENSE`](LICENSE). The embedded
IBM Plex Sans fonts are under the OFL, see
[`templates/report/fonts/LICENSE.txt`](templates/report/fonts/LICENSE.txt). The
release archives also carry the licenses of the embedded fonts. The commands of the
formulas come from [MiTeX](https://github.com/mitex-rs/mitex), under the Apache 2.0
license, see [`templates/math/LICENSE`](templates/math/LICENSE).
