# Lists

The `lists` setting changes the look of bulleted and numbered lists. It works with
every template, in `template.yaml`, in `md2pdf.yaml` or in the header of a document.

```yaml
lists:
  bullets: ["•", "–", "▪"]   # one per level, then from the start again
  numbering: "1.a)i."        # also one per level: 1. then a) then i.
  color: "#1f5fa8"           # bullets and numbers, not the text
  bold: true
  indent: 0.5cm              # from the margin to the bullet
  text-indent: 0.6cm         # from the bullet to the text
  spacing: 4pt               # between two items
```

Every key is optional. What is not set stays as the template has it.

| Key | Effect |
|---|---|
| `bullets` | One text for all the levels, or a list with one per level. Any character or short text works: `"-"`, `"»"`, `"✓"`. |
| `numbering` | Numbers: `1`, `a`, `A`, `i` or `I`, with the signs around them. `1)` is used by all the levels, `1.a)(i)` gives `1.`, `a)` and `(i)`. After the last one, levels start again from the first. A number above 3999 is written with the usual digits. |
| `full-numbering` | `true` also shows the numbers of the parent items: with `numbering: "1.1"`, the second level is `1.1`, `1.2`... |
| `color`, `bold`, `font` | Look of the bullets and numbers. |
| `indent` | From the margin, or from the text of the parent item, to the bullet. |
| `nested-indent` | The same for the lists inside another one, when it differs. |
| `text-indent` | From the start of the bullet or number to the text. A number that is wider pushes the text of its list. |
| `spacing` | Space between two items, in addition to the one between two lines. With `0`, items are as close as the lines of a paragraph. |

Lengths are written as `11pt`, `0.5cm`, `5mm`, `0.2in` or `1em` (the size of the text).

Bullets and numbers have separate levels, as in Word: a numbered list inside a
bulleted one starts at the first number style. A list that starts at another number
(`5.`) keeps it. Task lists (`- [x] done`) keep their box, after the bullet.

A character that the font of the text does not have comes from another font. If it is
missing everywhere, choose another bullet or set `font`.

The setting applies to the text of the document, not to a cover or last page written
in Markdown. Two lists do not follow it:

- a `<ul>` or `<ol>` written in a cell of a Markdown table;
- a list inside a footnote, with the `report` template and `cover: false`, when the
  note is before the first page break.

## From a Word or LibreOffice document

[`--new-template ... --from`](templates.md#start-from-a-word-or-libreoffice-document)
writes this setting from the styles List Bullet and List Number of the model, whatever
the language of Word, or else from the bulleted and the numbered list that it uses
most. Characters of the fonts Symbol, Wingdings and Webdings become the same signs in
Unicode. A bullet that is an image, or a sign that has no equivalent, becomes `•`.

Bullets and numbers share their color and indents in this setting: those of the
bullets are kept when they differ in the model.
