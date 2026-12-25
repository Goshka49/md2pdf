# Changelog

## 0.4.0

### Added

- `--pdf-standard` and the `pdf-standard` setting make PDF/A files, for archiving, and
  PDF/UA-1 files, for accessibility.
- The `attachments` setting puts files inside the PDF.
- Citations (`[@key, p. 12]`, `@key`) and a list of sources, with the `bibliography`
  and `citation-style` settings and the `<!-- bibliography -->` marker.
- The `lists` setting: bullets, numbers, color, indents and spacing of the lists.
- `--new-template --from` also takes over the lists, the header and footer of a
  different first page or of even pages, the descriptions of the images, and the EMF,
  WMF, EMZ and WMZ images, converted to SVG.

### Changed

- Large documents with tables or code take about half the memory and a third less
  time. With `--watch`, only what has changed is laid out again.
- An image without text is described by its caption. Without a caption, it is marked as
  a decoration. Mermaid diagrams are described by their labels.
- The boxes of the task lists look the same on every computer.
- An image of more than 268 million pixels, and an SVG of more than 50 MB once
  decompressed, are not shown. The cells of a table with more than 500 columns are shown
  as paragraphs.
- Numbers above 3999 in a list with its own `numbering` use the usual digits.

### Fixed

- On macOS, a sign that the font does not have could show as an empty box, even when
  another font had it.
- A PDF no longer replaces an image, an attached file or another file that the document
  uses.
- Text: some documents lost what followed a link with `%00` or an escaped `@` in
  `<code>`. Others were refused because of a citation right after bold or italic text,
  italic text after a styled text and a point, footnotes deep inside each other, or a
  huge `start` of a list. No more warning about `:::` inside a code block, and one for a
  footnote or an image in a title that the template takes out.
- Images: a folder named `@templates` can hold images. An error about a logo or a
  background names the file.
- Settings: the title of the text is no longer lost with an empty `title:` or
  `title: false`. More wrong values are explained with their key. `date`,
  `organization`, `contact`, `notice`, `reference` and `confidential` accept a list, and
  `revisions` and `recipients` accept `false`. Line breaks of the multi-line texts, the
  fields of a `confidential` text on the standard cover, and files that start with a
  byte order mark are read correctly.
- Formulas: `\bigl\lfloor`, `\left\lceil ... \right.` and `\begin{aligned}[t]` are read,
  and `\bigstar`, `\amalg`, `\preccurlyeq` and `\succcurlyeq` show the right sign.
- Diagrams: a label such as `theme: dark` no longer changes the theme, and `<` and `&` in
  titles are no longer shown as `&lt;` and `&amp;`.
- Sources: names with commas, suffixes and lists of pages are shown as written. A name
  with many commas or an unknown role no longer stops the conversion.
- Import from Word and LibreOffice: an image with a wrong extension is corrected, and one
  that cannot be read is skipped with a note, instead of breaking the template. Texts
  that Word cuts into pieces are kept as written. Styles, headers and images in unusual
  places are found.
- A Typst package in a style or a template gives a clear message.

### Security

- A document could run Typst code, and so show other files of its folder, with a `%00` in
  a link, an escaped `@` in `<code>`, the start of a citation after a styled text, or a
  citation in the caption of an image.
- A link in the folder of a document could make the PDF replace any file of the user. A
  PDF is no longer written through a link that leaves its folder, unless `--output` names
  it.
- An `md2pdf.yaml`, or the settings and fonts of a template given by its path, could be
  links to files outside their folder.
- Small files could crash the program, block it, or use all the memory: settings with
  thousands of groups inside each other, very long numbers, tables with thousands of
  columns, images that declare a huge size, compressed SVG images, pipes, and Word or
  LibreOffice files made for it.
- The texts of a document can no longer imitate other messages in the terminal, with line
  breaks or marks that change the direction of the text.
- A path in a document no longer tells whether a file exists outside its folder.

## 0.3.0

### Added

- LaTeX formulas: `$...$`, `$$...$$` and `math` code blocks, with numbers on request.
- Mermaid diagrams, drawn in the colors and the font of the document, without a browser.
- References: `[](#name)` shows "Table 3", "Figure 2" or "Section 1.2", and `#` alone in
  the text of a link becomes the number.
- Lists of figures and tables, with a marker or the `figures` setting, which also sets the
  look of the captions.
- `--merge`: a single PDF from several files, whose links lead to the merged chapters.
- `--watch`: converts again each time a file of the document changes.
- `--remote-images`: downloads the images in `https://`. Off by default, it can only be
  allowed by the user, for all the servers or for some of them.

### Changed

- `$x$` is now a formula. Prices such as `$5 and $10` stay text. For the others, write
  `\$`, or set `math: false`.
- A `mermaid` code block is now drawn. `mermaid: false` keeps the code.
- An image after an anchor, in the same paragraph, keeps its caption.
- An SVG image in the document (`data:`) that uses other files is refused.

## 0.2.0

### Added

- Alerts (`> [!NOTE]`, `TIP`, `IMPORTANT`, `WARNING`, `CAUTION`), with a translated
  title and a look set by `alerts`.
- Common HTML: `<details>`, `<kbd>`, `<sub>`, `<sup>`, headings, lists, links, aligned
  blocks and tables, merged cells included.
- Definition lists, and images written in the document (`data:`).
- Several files at once (`md2pdf *.md`), one PDF for each, with a folder for `-o`.
- Standard input and output (`-`).
- `--strict`: any warning is an error.
- The `default` template uses `color`, `font`, `font-size`, `logo`, `watermark`,
  `header`, `footer`, `page`, `headings`, `table` and other keys that it ignored.

### Changed

- Warnings and layout errors give the line of the Markdown, such as `report.md:12:`.
- A key that looks like a typing mistake gives a warning. A wrong value, such as a
  color, is an error that names its key and its file.
- The title of the metadata replaces the one of the Markdown. Both were shown.
- Other HTML tags are left out and their text is kept. The tags were shown as text.
- A one-line paragraph followed by a line that starts with `: ` is a definition.
- A repeated reference to a footnote shows its number, with a link, without
  parentheses.
- The documentation is split into guides, in `docs/`.

### Fixed

- The title and the author are in the properties of the PDF with every template.
- An address such as `<name@example.com>` opens the mail program.
- A footnote inside another footnote is no longer lost.

## 0.1.1

A corrective release: upgrading is recommended for everyone.

### Changed

- A document only reads the files of its own folder. To use an image, a page or a
  template that is elsewhere, such as `../images/logo.png`, add `--allow <folder>`,
  or list the folder under `allow` in the `md2pdf.yaml` of the storage folder.
- The `md2pdf.yaml` of a document folder and a template given by its path only name
  files of their own folder, in the same way.
- A length in the settings is a number and a unit, such as `11pt`: calculations are
  refused.

### Security

- Inline code in a Markdown file could run Typst code, and so copy the content
  of another file of the computer into the PDF.
- A length in the YAML header, such as `font-size`, could run Typst code, with the
  same result.
- A document could put in the PDF any image, PDF or Markdown file of the computer
  whose path it knew. Typst code and SVG images could read any file. All of them are
  now limited to the folder of the document, the template and the allowed folders.
- On Windows, a document could make the computer connect to a network share.
- Links such as `javascript:` or `file:` are no longer written in the PDF.
- Messages no longer send to the terminal the control characters of a document.
- Predefined choices that repeat each other could use all the memory.
- A note tells when the settings come from the `md2pdf.yaml` of a parent folder.
- Importing a Word or LibreOffice document has limits on size, nesting and
  number of columns. A hostile file could use all the memory, crash the program
  or add code to the template.

### Fixed

- Writing the PDF over the Markdown file (`-o input.md`) is an error. It
  replaced the document.
- Inline code with backticks no longer fails the conversion or loses text.
- An image that cannot be read, or in an unsupported format, gives a warning
  and a visible placeholder. It stopped the whole document, as did an empty link
  (`[text]()`), an invalid image width or `**src/**`.
- Quotes and lists nested too deeply are flattened with a warning.
- A page break inside a content control no longer crashes the import of a
  LibreOffice document.
- Logos, page backgrounds, `.typ` pages and images outside the document folder
  use paths that Typst accepts on Windows.
- An import that fails no longer leaves an incomplete template folder.

### Project

- The tests run on Windows and macOS too, and every archive is launched on its
  own system before a release is published.
- The actions of the workflows are pinned, a published release cannot be replaced, and
  the archives get a proof of origin when the repository is public.
- Dependencies are checked every week for known vulnerabilities.
