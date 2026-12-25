# Markdown

What md2pdf reads in a Markdown file, and how to control the layout.

- [Supported Markdown](#supported-markdown)
- [Alerts](#alerts)
- [Definition lists](#definition-lists)
- [HTML](#html)
- [Images](#images)
- [Tables](#tables)
- [Links](#links)
- [Layout markers](#layout-markers)

## Supported Markdown

Headings, paragraphs, bold, italic, strikethrough, inline code, nested lists
(with task boxes), quotes, highlighted code blocks, web and internal links
(`[text](#heading)`), local images, GFM tables with alignment, footnotes and
rules.

See also the [formulas](math.md), the [diagrams](diagrams.md), the [references to figures
and tables](references.md) and the [remote images](remote-images.md), which are not
downloaded unless you ask for it.

## Alerts

```markdown
> [!NOTE]
> Text of the alert.
```

The kinds are `NOTE`, `TIP`, `IMPORTANT`, `WARNING` and `CAUTION`, alone on the first
line of the quote. The title is translated to the language of the document. Colors,
titles and icons are [settings](templates.md#alerts-and-small-elements).

## Definition lists

```markdown
Term
: Its definition.
```

A term can have several definitions, one after another. The `:` is followed by a
space.

## HTML

Common HTML is laid out as the Markdown it stands for:

- **Text**: `<b>`, `<strong>`, `<i>`, `<em>`, `<u>`, `<ins>`, `<s>`, `<del>`, `<mark>`,
  `<small>`, `<sub>`, `<sup>`, `<kbd>`, `<code>`, `<br>`.
- **Links**: `<a href>`, and `<a id>` or `<a name>` as a target of `[text](#id)`.
- **Blocks**: `<h1>` to `<h6>`, `<p>`, `<div>` and `<center>` with their alignment,
  lists, `<blockquote>`, `<pre>`, `<hr>`, `<picture>`.
- **Tables**: with header, alignment, `colspan`, `rowspan` and `<caption>`.
- **`<details>`**: always open in the PDF, with its `<summary>` as a title.

Any other tag is left out and its text is kept, with a warning. `<script>` and
`<style>` are left out with their content. Words in angle brackets that are not HTML,
such as `Vec<T>` or `<name>`, stay as they are.

## Images

An image with a title, `![](view.png "Overview")`, gets a numbered caption.

The text between the brackets describes the image to screen readers. Without it, the
caption is used. Without both, the image is a decoration.

Images stay in portrait, reduced to the page width. Only those at least 1400
pixels wide and twice as wide as tall move to landscape. To choose a size:
`<img src="screenshot.png" width="300">` (or `width="50%"`, or `height`). Nothing moves to
landscape inside a list or a quote.

The images must be in the folder of the document or below, or in an allowed folder:
see [Files that a document can read](settings.md#files-that-a-document-can-read).

An image can also be written in the document, as `data:image/png;base64,...` (PNG,
JPEG, GIF, WebP or SVG, up to 20 MB).

An image of more than 268 million pixels (16,384 × 16,384) is not shown, nor a
compressed SVG (`.svgz`) that holds more than 50 MB.

## Tables

A table preceded by a `Table: Breakdown by lot` paragraph gets a numbered caption.
`Table:` is the same in every language; the caption in the PDF is translated.

The columns of a table share the width of the page without cutting any word. A
word is split only when the table fits neither in portrait nor in landscape. The
text of the cells is never justified. A table with merged cells, in HTML, does not have
this protection: a very long word can leave its column.

The cells of a table with more than 500 columns are shown as paragraphs, with a warning.

## Links

A link can use `http`, `https`, `mailto`, `tel` or `ftp`, or be relative. An address
such as `<name@example.com>` opens the mail program. The text of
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

`<!-- bibliography -->` places the [list of sources](bibliography.md), which otherwise
comes at the end.
