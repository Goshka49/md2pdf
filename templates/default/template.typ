// Default template: optional title block and table of contents. The layout comes
// from the style (assets/style.typ, or the one passed with --style). Only the
// settings that are given change it.

#import "/@templates/report/common.typ": *

#let template(meta, body) = {
  let given = meta
  let meta = without-none(meta)
  // `false` removes a text or the logo of the shared settings.
  let shown(key) = {
    let v = meta.at(key, default: none)
    if v != false { v }
  }
  let title = shown("title")
  let authors = as-list(shown("author"))
  let date = as-text(shown("date"))
  let logo = if shown("logo") != none { pdf.artifact(image(meta.logo)) }
  let headings = meta.at("headings", default: (:))

  // --- Page: the logo goes to the header, unless it is laid out otherwise ---
  let value = field-reader(meta, (
    page: context counter(page).get().first(),
    pages: context counter(page).final().first(),
    logo: box(logo),
    notice: if "notice" in meta { as-text(shown("notice")) } else { read-labels(meta).rights },
    title: title,
    author: authors.join([, ]),
  ))
  let header = if logo != none { (header: (left: box(logo))) }
  set page(..page-options((:) + header + meta, given, value))

  // --- Text and headings ---
  show: text-look.with(meta)
  let heading-look = (:)
  if "color" in meta { heading-look.color = meta.color }
  for key in ("color", "font") {
    if key in headings { heading-look.insert(key, headings.at(key)) }
  }
  show heading: set text(..text-options(heading-look)) if heading-look != (:)
  // The rule of the style is a `line` that follows the color of the heading.
  show heading.where(level: 1): set line(length: 0pt) if is-false(headings.at("underline", default: true))
  show heading: it => decorate(headings.at("level-" + str(it.level), default: (:)), it)
  show: heading-levels.with(headings)
  show: table-look.with(meta.at("table", default: (:)))
  show: figure-look.with(meta)

  if title != none {
    align(center, block(below: 2em, {
      let look = (size: 1.9em, bold: true)
      if "color" in meta { look.color = meta.color }
      look += meta.at("title-style", default: (:))
      let line = text(..text-options(look), decorate(look, title))
      if "title-style" in meta {
        styled-title((align: "center", below: 0pt) + look, title)
      } else { line }
      let details = (authors + (date,)).filter(x => x != none)
      if details.len() > 0 {
        linebreak()
        v(0.4em)
        text(fill: luma(90), details.join([ · ]))
      }
    }))
  }

  // The table of contents, and the lists of figures and tables.
  show outline: it => {
    show heading: it => if "toc-style" in meta { styled-title(meta.toc-style, it.body) } else { it }
    it
  }
  if is-true(meta.at("toc", default: false)) {
    outline(title: contents-title(meta), indent: auto)
    pagebreak(weak: true)
  }
  figure-lists(meta)

  body
}
