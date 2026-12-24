# Markdown

What md2pdf reads in a Markdown file, and how to control the layout.

- [Supported Markdown](#supported-markdown)
- [Images](#images)
- [Tables](#tables)
- [Links](#links)
- [Layout markers](#layout-markers)

## Supported Markdown

Headings, paragraphs, bold, italic, strikethrough, inline code, nested lists
(with task boxes), quotes, highlighted code blocks, web and internal links
(`[text](#heading)`), local images, GFM tables with alignment, footnotes and
rules.

`<br>`, `<img>` and HTML comments are recognized. Other HTML is rendered as plain
text, with a warning.

Not supported: remote images, math formulas, standard input, several files at
once.

## Images

An image with a title, `![](view.png "Overview")`, gets a numbered caption.

Images stay in portrait, reduced to the page width. Only those at least 1400
pixels wide and twice as wide as tall move to landscape. To choose a size:
`<img src="screenshot.png" width="300">` (or `width="50%"`). Nothing moves to
landscape inside a list or a quote.

The images must be in the folder of the document or below, or in an allowed folder:
see [Files that a document can read](settings.md#files-that-a-document-can-read).

## Tables

A table preceded by a `Table: Breakdown by lot` paragraph gets a numbered caption.
`Table:` is the same in every language; the caption in the PDF is translated.

The columns of a table share the width of the page without cutting any word. A
word is split only when the table fits neither in portrait nor in landscape. The
text of the cells is never justified.

## Links

A link can use `http`, `https`, `mailto`, `tel` or `ftp`, or be relative. The text of
any other one, such as `javascript:` or `file:`, is kept without the link, with a
warning.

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
