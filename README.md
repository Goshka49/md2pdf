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
- **Clean page breaks**: short tables are kept whole, long ones continue on the
  next page and repeat their header.

## Installation

### Ready-to-use binaries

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

The binaries are not signed by a registered publisher, so the system may block
the first run:

- **macOS**: run `xattr -d com.apple.quarantine md2pdf` in the extracted folder.
- **Windows**: choose "More info", then "Run anyway".

`SHA256SUMS`, on the same page, lets you check the download.

### Nix

On Linux and on Macs with an Apple chip, with flakes enabled:

```bash
# try it without installing
nix run github:Goshka49/md2pdf -- input.md
# install it
nix profile install github:Goshka49/md2pdf
```

In a NixOS or Home Manager flake, add the input
`md2pdf.url = "github:Goshka49/md2pdf"` and the package
`md2pdf.packages.${system}.default`. The first installation compiles the program.

### From source

With a recent stable Rust toolchain:

```bash
cargo build --release
# binary: target/release/md2pdf
```

## Shell completion

With completion installed, Tab after `-t` lists the built-in templates and those
of your [storage folder](#storage-folder). The list is read as you type, so a new
template appears at once. With `./` or another path, Tab completes folders.
Options and files are completed too.

`md2pdf` must be in your `PATH`. The Nix package installs the bash, zsh and fish
completions by itself. Otherwise, run the lines for your shell once, then open a
new terminal:

```bash
# bash
echo 'eval "$(md2pdf --completions bash)"' >> ~/.bashrc

# zsh
echo 'eval "$(md2pdf --completions zsh)"' >> ~/.zshrc

# fish
mkdir -p ~/.config/fish/completions
echo 'md2pdf --completions fish | source' > ~/.config/fish/completions/md2pdf.fish
```

In zsh, the line must come after `compinit`. If your `~/.zshrc` does not set up
completion yet, add `autoload -Uz compinit && compinit` before it.

In PowerShell, the first line creates the profile file if it is missing:

```powershell
if (!(Test-Path $PROFILE)) { New-Item -ItemType File -Path $PROFILE -Force }
Add-Content $PROFILE 'md2pdf --completions powershell | Out-String | Invoke-Expression'
```

`md2pdf --completions elvish` prints the script for Elvish.

## Usage

```bash
md2pdf input.md                      # writes input.pdf
md2pdf input.md -o output.pdf
md2pdf input.md --template report    # cover, contents, revision history
md2pdf input.md -t my-brand          # your own template, by its name
md2pdf input.md -t ./my-brand        # template in a folder of your choice
md2pdf input.md --style style.typ    # your own Typst style
```

| Option | Description |
| --- | --- |
| `INPUT.md` | Markdown file to convert. |
| `-o, --output <FILE>` | Output PDF (default: `<input>.pdf`). |
| `--new-template <NAME\|FOLDER>` | Creates a template to customize, in the storage folder (name) or at a path. |
| `--from <FILE>` | With `--new-template`: copies the look of a Word or LibreOffice document. |
| `-t, --template <NAME\|FOLDER>` | Template to use: a stored or built-in (`default`, `report`) one by its name, or a path. |
| `-s, --style <FILE>` | Typst file: replaces the default style, or adjusts the chosen template. |
| `-l, --lang <LANG>` | Document language, such as `fr` or `pt-BR` (default: detected). |
| `--allow <FOLDER>` | Folder that the document can read, besides its own (repeatable, see [Files that a document can read](#files-that-a-document-can-read)). |
| `--toc`, `--no-toc` | Adds or removes the table of contents. |
| `--dry-run` | Checks the document without writing the PDF. |
| `--completions <SHELL>` | Prints the completion script for `bash`, `zsh`, `fish`, `powershell` or `elvish`. |

Exit codes: `0` success, `1` error (missing file, failed compilation, output not
writable), `2` invalid arguments. A missing image gives a warning and a visible
placeholder, without failing.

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

All keys, including those unknown to md2pdf, are passed to the template. Values
are kept as written: `1.10` stays `1.10`, and a date keeps your format. Full
example: [`examples/report.md`](examples/report.md).

### Shared settings: `md2pdf.yaml`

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

### Files that a document can read

A PDF is made to be shared, and a Markdown file can come from someone else. So a
document cannot copy the other files of your computer into the PDF: the images,
pages and templates that it names must be in its folder or below. In the same way,
an `md2pdf.yaml` file and a template only name files of their own folder, and Typst
code reads nothing else. A link that leads outside does not count as inside.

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

### Storage folder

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
language. The report template has its own texts in English, French,
German, Spanish, Italian, Portuguese and Dutch, in
[`labels.yaml`](templates/report/labels.yaml). The `labels` key changes them or
adds another language:

```yaml
lang: pl
labels: { recipients: Odbiorcy, name: Imię, company: Firma }
```

Bundled fonts cover Latin, Greek and Cyrillic scripts. For other scripts,
install a suitable font and select it with `font`.

## Templates

`--template` and the `template` key take a name or a path:

- **Name**, such as `reports`: looked up in `templates/` in the
  [storage folder](#storage-folder), then in the built-in templates: `default`
  (simple, laid out by the style) and `report` (cover, table of contents, header,
  footer, last page). A stored template with the name of a built-in one takes
  precedence.
- **Path**, such as `./reports`: contains `/` or `\`, or starts with `.`.

### Create your company template

```bash
md2pdf --new-template my-brand
md2pdf document.md --template my-brand
```

A simple name creates the template in the [storage folder](#storage-folder), ready
to use from anywhere. To create it elsewhere, give a path:
`--new-template ./my-brand`, then `--template ./my-brand`. To install an existing
template, copy its folder to `templates/` in the storage folder.

The new folder holds a commented `template.yaml`, a cover (`cover.md`) and a last
page (`last-page.md`). No code is needed:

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
| `cover`, `last-page` | Cover and last page (see below). |
| `recipients-table`, `revisions-table` | Columns and look of these tables (see below). |
| `choices` | Predefined choices offered to the documents (see below). |
| `watermark` | Text across the pages, such as `DRAFT`. |
| `labels` | Fixed texts (see [Language](#language)). |

These are the keys of the `report` template. They also work in `md2pdf.yaml` or
in the header of a document, which takes precedence over the template.

### Start from a Word or LibreOffice document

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

Not taken over: charts, SmartArt, EMF and WMF images, lists and a different first
page header when there is no cover. Older `.doc` files must be saved as `.docx`
first. Compare the first PDF with your model.

### Cover and last page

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
`$date$`, `$logo$`, `$page$`, `$pages$`, `$notice$` ("All rights reserved", translated),
`$recipients$`, `$revisions$`, or any other key (`$client$` if the document sets `client`).
The usual fields (author, date, version...) can be missing; another one that is
not set gives a warning, as it may be a typing error. Two fields have a fallback: `$created$` takes `date`, and
`$version$` the version of the last entry of `revisions`.

### Recipients and revisions tables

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

### Offer predefined choices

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

### Going further with Typst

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
[`examples/style.typ`](examples/style.typ), which is the default style. With a
template other than `default`, the style is applied after it, as an adjustment.

```typst
#set page(width: 148mm, height: 210mm, margin: 1cm)
#set text(size: 10pt)
```

## Layout markers

When the automatic layout is not enough, HTML comments, alone on their line, take
over. They are invisible on Git hosting and in editors.

```markdown
<!-- page-break -->

<!-- landscape -->
Content in landscape, even plain text.
<!-- /landscape -->

<!-- portrait -->
Content kept in portrait, even if too wide.
<!-- /portrait -->
```

Images stay in portrait, reduced to the page width. Only those at least 1400
pixels wide and twice as wide as tall move to landscape. To choose a size:
`<img src="screenshot.png" width="300">` (or `width="50%"`). Nothing moves to
landscape inside a list or a quote.

## Supported Markdown

Headings, paragraphs, bold, italic, strikethrough, inline code, nested lists
(with task boxes), quotes, highlighted code blocks, web and internal links
(`[text](#heading)`), local images, GFM tables with alignment, footnotes and
rules.

An image with a title, `![](view.png "Overview")`, and a table preceded by a
`Table: Breakdown by lot` paragraph get a numbered caption. `Table:` is the same
in every language; the caption in the PDF is translated.

The columns of a table share the width of the page without cutting any word. A
word is split only when the table fits neither in portrait nor in landscape. The
text of the cells is never justified.

`<br>`, `<img>` and HTML comments are recognized. Other HTML is rendered as plain
text, with a warning.

A link can use `http`, `https`, `mailto`, `tel` or `ftp`, or be relative. The text of
any other one, such as `javascript:` or `file:`, is kept without the link, with a
warning.

Not supported: remote images, math formulas, standard input, several files at
once.

## Development

```bash
cargo test
cargo fmt
cargo clippy --all-targets -- -D warnings
```

End-to-end tests build real PDFs and check their pages and texts.

`nix develop` opens a shell with the Rust tools. Every push runs these checks
on Linux; pull requests to `main` and `main` itself also run the tests on Windows
and macOS (`.github/workflows/ci.yml`). `.github/workflows/audit.yml` looks for
known vulnerabilities and unexpected licenses in the dependencies (`deny.toml`).

To publish a release, set `version` in `Cargo.toml`, run `cargo build` to update
`Cargo.lock`, commit, then push the matching tag:

```bash
git tag v0.1.0
git push origin v0.1.0
```

`.github/workflows/release.yml` then builds the archives, runs each one on its own
system and publishes them, with the notes of that version in `CHANGELOG.md`. To
build them by hand on Linux x86_64: `scripts/build-release.sh`.

- `src/access.rs`: files that a document can read.
- `src/meta.rs`: YAML metadata.
- `src/storage.rs`: storage folder of each OS.
- `src/template.rs`: template lookup and reading.
- `src/completion.rs`: shell completion.
- `src/pages.rs`: cover, last page, header and footer.
- `src/office/`: templates created from Word and LibreOffice documents.
- `src/directives.rs`: layout markers.
- `src/layout.rs`: block measurement in the real layout.
- `src/convert.rs`: Markdown to Typst markup.
- `src/escape.rs`: Typst escaping.
- `src/compile.rs`: Typst world (files, fonts) and PDF output.
- `assets/style.typ`: default style, identical to `examples/style.typ`.
- `templates/`: built-in templates. `report` uses the IBM Plex Sans font (OFL
  license, see `templates/report/fonts/LICENSE.txt`).

## License

md2pdf is released under the MIT license, see [`LICENSE`](LICENSE). The embedded
IBM Plex Sans fonts are under the OFL, see
[`templates/report/fonts/LICENSE.txt`](templates/report/fonts/LICENSE.txt). The
release archives also carry the licenses of the embedded fonts.
