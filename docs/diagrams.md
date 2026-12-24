# Diagrams

A code block whose language is `mermaid` becomes a drawing in the PDF. Nothing has to be installed, and
nothing is sent on the network.

````markdown
Figure: The path of an order

```mermaid
flowchart LR
  A[Order] --> B{In stock?}
  B -->|yes| C[Delivery]
  B -->|no| D[Supplier]
```
````

The paragraph `Figure: ...` placed right before the block is optional: it gives the diagram a number and a
caption, as for the other figures.

The syntax is the one of [Mermaid](https://mermaid.js.org/). These kinds give a good result:

| Kind | First word |
|------|------------|
| Flowchart | `flowchart`, `graph` |
| Sequence | `sequenceDiagram` |
| Classes | `classDiagram` |
| States | `stateDiagram-v2` |
| Entities and relations | `erDiagram` |
| Schedule | `gantt` |
| Mind map | `mindmap` |
| Git branches | `gitGraph` |
| Timeline, user journey | `timeline`, `journey` |
| Charts | `pie`, `xychart-beta`, `quadrantChart`, `radar-beta`, `sankey-beta`, `treemap-beta` |
| Architecture, C4 | `architecture-beta`, `C4Context`, `C4Container` |
| Others | `block-beta`, `requirementDiagram`, `kanban`, `packet-beta` |

## Look

By default, the diagrams use light tints of the `color` of the document, its `font` (IBM Plex Sans when it is
not set), and a text a little smaller than the one around them. The `mermaid` setting changes this, in the
header of a document, in `md2pdf.yaml` or in a template. Every key is optional:

```yaml
mermaid:
  theme: neutral          # document (default), default, neutral, forest, base or dark
  color: "#1f5fa8"        # main color of the theme `document`, instead of the color of the document
  background: "#f6f7f9"   # color behind the diagrams (none by default)
  font: Carlito           # font of the text, instead of the font of the document
  font-size: 9pt          # size of an ordinary text: the diagrams are larger or smaller with it
  width: 80%              # same width for all the diagrams, instead of their natural size
```

`mermaid: false` leaves the blocks as code.

A diagram can also choose its own look, with the header or the directives of Mermaid, `classDef` and `style`:

```text
%%{init: {'theme': 'forest'}}%%
flowchart LR
  A --> B
  style B fill:#fde68a
```

## Size

A diagram is never larger than the page. When it is much wider than the page, and wider than tall, it goes on
a landscape page, unless `auto-landscape: false` is set. A diagram that is still too small to read is often
better in the other direction (`flowchart TD` instead of `flowchart LR`), or cut in two.

## Description

The PDF holds a description of each diagram, for screen readers: write it with the `accTitle` and `accDescr`
lines of Mermaid. Without them, it is the title of the diagram, or its kind.

## What is different on paper

- Links and actions (`click`, `link`) are ignored.
- In the labels, `<br/>` breaks the line. The other tags (`<b>`, `<span>`...) are removed: write
  ``"`**bold**`"`` for a bold text. Icons such as `fa:fa-car` are removed.
- The `elk` layout, the hand-drawn look, `themeCSS` and the fonts chosen by a diagram are ignored.
- Images in a node and formulas (`$$...$$`) are not supported.
- "Today" is not the date of the day, so that the same document always gives the same PDF: give every task of
  a `gantt` a date, or `after` another task.
- As in Mermaid, a flowchart has at most 500 links.

A diagram that cannot be drawn is shown as code, with a warning that tells its line and the reason.
