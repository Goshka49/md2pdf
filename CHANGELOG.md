# Changelog

## 0.1.1

A corrective release: upgrading is recommended for everyone.

### Security

- Inline code in a Markdown file could run Typst code, and so copy the content
  of another file of the computer into the PDF.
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
- Logos, page backgrounds, `.typ` pages and images outside the document folder
  use paths that Typst accepts on Windows.
- An import that fails no longer leaves an incomplete template folder.

### Project

- The tests run on Windows and macOS too, and every archive is launched on its
  own system before a release is published.
- Dependencies are checked every week for known vulnerabilities.
