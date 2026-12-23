# Installation report

Demonstration of the **Markdown to PDF** conversion with `md2pdf`.

## Context

This document shows the main features: headings, lists, quotes, tables, code
blocks, footnotes and rules.

- Bullet lists with **bold** and *italic*.
- Numbered list:
  1. First item
  2. Second item

> A sample quote, with *italic* and **bold** text.

## Wide table

The table below has too many columns for a portrait page: it moves to
**landscape** automatically, then the document returns to portrait.

| Identifier | Responsible | Vulnerability | Classification | Remediation | Availability | Confidentiality | Observations |
| --- | --- | --- | --- | --- | --- | --- | --- |
| SRV-001 | Operations | Critical | Internal | Scheduled | High | Medium | None |

A cell holding a long sentence simply wraps.

## Code

The block below holds a very long line, to show the same behavior for code.

```bash
# Very long line on purpose: it is wider than the page, so the code block moves
# to a landscape page.
printf '%s\n' "an even longer output line, to show how the code block behaves on a landscape page of the document"
```

## Footnote

A paragraph with a footnote.[^demo]

[^demo]: The sample footnote.

---

## Conclusion

The document ends here. Typst handles pagination: short tables are kept whole,
and wide blocks move to landscape.
