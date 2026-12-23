// Template par défaut : bloc de titre et sommaire facultatifs. La mise en page
// vient du style (assets/style.typ, ou celui passé avec --style).

#let template(meta, body) = {
  let title = meta.at("title", default: none)
  let authors = meta.at("author", default: ())
  if type(authors) != array { authors = (authors,) }
  let date = meta.at("date", default: none)

  if type(title) == str { set document(title: title) }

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
    outline(title: [Sommaire], indent: auto)
    pagebreak(weak: true)
  }

  body
}
