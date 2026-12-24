// md2pdf default style.
//
// The file given with --style ENTIRELY REPLACES this one. Copy this file, edit
// it, then pass it with --style.
//
// Landscape pages are automatic: md2pdf measures each block with the font,
// margins and page size defined here.

// --- Page: A4 portrait, 2 cm margins, page number in the footer ---
#set page(
  width: 210mm,
  height: 297mm,
  margin: 2cm,
  numbering: "1 / 1",
)

// --- Text: 11 pt (the language is the one of the document) ---
#set text(size: 11pt)

// --- Headings: navy blue, rule under level 1 headings ---
// The settings of the document (`color`, `headings`...) apply over these rules:
// the rule under a heading takes the color of its text.
#show heading: set text(fill: rgb("#1a365d"))
#show heading.where(level: 1): set block(above: 1.6em, below: 0.9em)
#show heading.where(level: 1): set line(length: 100%)
#show heading.where(level: 1): it => block(width: 100%)[
  // Around the text and the rule themselves.
  #set block(above: 1.8em / 1.4, below: 0.75em / 1.4)
  #it
  #v(-0.6em)
  #context line(stroke: 0.6pt + text.fill)
]

// --- Code: DejaVu Sans Mono on light gray ---
#show raw.where(block: true): it => block(
  fill: luma(247),
  inset: 8pt,
  radius: 3pt,
  width: 100%,
  text(font: "DejaVu Sans Mono", size: 9pt, it),
)
#show raw.where(block: false): it => box(
  fill: luma(240),
  inset: (x: 3pt, y: 0pt),
  outset: (y: 3pt),
  radius: 2pt,
  text(font: "DejaVu Sans Mono", it),
)

// --- Links: underlined blue ---
#show link: set text(fill: rgb("#2563eb"))
// An unbroken line clear of the letters, which the one of the font can touch.
#set underline(offset: 0.2em, stroke: 0.05em, evade: false)
#show link: underline

// --- Tables: thin lines, bold header ---
#set table(stroke: 0.5pt + luma(160), inset: 6pt)
#show table.cell.where(y: 0): set text(weight: "bold")

// --- Quotes: gray block ---
#show quote: it => block(
  fill: luma(248),
  inset: 8pt,
  radius: 2pt,
  width: 100%,
  it,
)
