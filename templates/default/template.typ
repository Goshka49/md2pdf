// Default template: optional title block and table of contents. The layout comes
// from the style (assets/style.typ, or the one passed with --style).

#let template(meta, body) = {
  let title = meta.at("title", default: none)
  let authors = meta.at("author", default: ())
  if type(authors) != array { authors = (authors,) }
  let date = meta.at("date", default: none)

  set document(title: title) if type(title) == str

  if title != none {
    align(center, block(below: 2em, {
      text(size: 1.9em, weight: "bold", title)
      let details = (authors + (date,)).filter(x => x != none)
      if details.len() > 0 {
        linebreak()
        v(0.4em)
        text(fill: luma(90), details.join([ · ]))
      }
    }))
  }

  if meta.at("toc", default: false) == true {
    // Typst translates the title to the document language.
    outline(title: auto, indent: auto)
    pagebreak(weak: true)
  }

  body
}
