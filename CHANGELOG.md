# Changelog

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
