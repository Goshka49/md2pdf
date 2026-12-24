// Parts of the Markdown that Typst has no element for: alerts, foldable blocks,
// keys and references. Imported by every document, whatever its template.

#import "common.typ": figure-list, has-figures, is-false, plain, read-labels, to-length

#let kinds = (
  note: rgb("#1f5fa8"),
  tip: rgb("#1f7a46"),
  important: rgb("#6d3fb3"),
  warning: rgb("#96640a"),
  caution: rgb("#b3261e"),
)

// Marks drawn in a square of 10 by 10, so that no font is needed.
#let mark(height, paint) = {
  // The point of an "i" is above its bar, the one of a "!" is below.
  let (bar, dot) = if height == "i" { (4.4, 2.2) } else { (2.2, 6.7) }
  place(dx: 4.4em, dy: bar * 1em, rect(width: 1.2em, height: 3.6em, radius: 0.4em, fill: paint))
  place(dx: 4.4em, dy: dot * 1em, rect(width: 1.2em, height: 1.2em, radius: 0.4em, fill: paint))
}

#let icon(kind, paint) = {
  set text(size: 0.1em)
  let shape = if kind == "warning" {
    polygon(fill: paint, stroke: (paint: paint, thickness: 1em, join: "round"), (5em, 0.8em), (9.5em, 9em), (0.5em, 9em))
  } else if kind == "caution" {
    polygon(fill: paint, (3em, 0em), (7em, 0em), (10em, 3em), (10em, 7em), (7em, 10em), (3em, 10em), (0em, 7em), (0em, 3em))
  } else if kind == "important" {
    rect(width: 10em, height: 10em, radius: 2em, fill: paint)
  } else {
    circle(radius: 5em, fill: paint)
  }
  box(width: 10em, height: 10em, baseline: 1.4em, {
    place(top + left, shape)
    if kind == "tip" {
      place(top + left, curve(
        stroke: (paint: white, thickness: 1.2em, cap: "round", join: "round"),
        curve.move((2.8em, 5.2em)),
        curve.line((4.4em, 6.9em)),
        curve.line((7.3em, 3.3em)),
      ))
    } else {
      place(top + left, dy: if kind == "warning" { 1.1em } else { 0em }, mark(if kind == "note" { "i" } else { "!" }, white))
    }
  })
}

// `meta` holds `lang`, `labels`, `color`, `alerts` and `elements`, when they
// are set.
#let elements(meta) = {
  let labels = read-labels(meta)
  let alerts = meta.at("alerts", default: (:))
  let own = meta.at("elements", default: (:))
  let kinds = kinds
  if "color" in meta { kinds.note = rgb(meta.color) }
  // A color, or none for `false`.
  let paint(look, key, fallback) = {
    let value = look.at(key, default: none)
    if value == false { none } else if value == none { fallback } else { rgb(value) }
  }

  let alert(kind, body) = {
    // What is set for one kind comes before what is set for all.
    let look = alerts + alerts.at(kind, default: (:))
    let color = paint(look, "color", kinds.at(kind, default: kinds.note))
    let title = look.at("title", default: labels.at(kind, default: kind))
    block(
      width: 100%,
      above: 1.2em,
      below: 1.2em,
      inset: (left: 11pt, right: 10pt, y: 9pt),
      radius: (right: 2pt),
      stroke: (left: 3pt + color),
      fill: paint(look, "background", color.lighten(93%)),
      {
        if title != false {
          block(above: 0pt, below: 0.8em, sticky: true, {
            if not is-false(look.at("icon", default: true)) {
              icon(kind, color)
              h(0.45em)
            }
            text(weight: "bold", fill: color, title)
          })
        }
        body
      },
    )
  }

  let details(summary, body) = {
    let look = own.at("details", default: (:))
    let border = paint(look, "border", luma(200))
    block(
      width: 100%,
      above: 1.2em,
      below: 1.2em,
      inset: (x: 10pt, y: 8pt),
      radius: 2pt,
      stroke: if border != none { 0.6pt + border },
      fill: paint(look, "background", none),
      {
        block(above: 0pt, below: 0.8em, sticky: true, {
          let color = paint(look, "color", none)
          set text(weight: "bold")
          set text(fill: color) if color != none
          context box(baseline: -0.1em, polygon(fill: text.fill, (0em, 0em), (0.6em, 0em), (0.3em, 0.45em)))
          h(0.45em)
          if summary == none { labels.details } else { summary }
        })
        body
      },
    )
  }

  let kbd(body) = {
    let look = own.at("kbd", default: (:))
    let border = paint(look, "border", luma(170))
    let color = paint(look, "color", none)
    box(
      fill: paint(look, "background", luma(248)),
      stroke: if border != none { (rest: 0.5pt + border, bottom: 1.2pt + border) },
      inset: (x: 0.3em),
      outset: (y: 0.22em),
      radius: 2pt,
      {
        set text(font: "DejaVu Sans Mono", size: 0.8em)
        set text(fill: color) if color != none
        body
      },
    )
  }

  (alert: alert, details: details, kbd: kbd)
}

// References to headings, figures, tables and equations. `meta` holds `lang` and
// `labels`.
//
// A target is known by its name: the label of a heading, or the one of an anchor.
// The marks `<name-from>` and `<name-to>` are then around the element.
#let references(meta) = {
  let labels = read-labels(meta)
  let own = meta.at("labels", default: (:))
  let lang = lower(meta.at("lang", default: "en")).split("-").first()
  // Without a text in this language, Typst has one.
  let section = own.at("section", default: if lang in yaml("labels.yaml") { labels.section })

  let numbered(it) = {
    it.numbering != none and (it.func() != figure or it.caption != none)
  }

  let find(name) = {
    let headings = query(label(name)).filter(it => it.func() == heading)
    if headings != () { return headings.first() }
    let from = query(label(name + "-from"))
    let to = query(label(name + "-to"))
    if from == () or to == () { return none }
    let targets = selector(figure).or(heading).or(math.equation.where(block: true))
    let inside = query(targets.after(from.first().location()).before(to.first().location()))
    let found = inside.find(numbered)
    if found != none { found } else { inside.find(it => it.func() == figure) }
  }

  let number-of(it) = {
    let at = it.location()
    let counter = if it.func() == figure { it.counter } else { counter(it.func()) }
    let number = numbering(it.numbering, ..counter.at(at))
    // `1.` starts a heading, and would end a sentence.
    if it.func() == heading and type(number) == str { number.trim(".", at: end) } else { number }
  }

  let is-missing(name) = {
    let it = find(name)
    it == none or not numbered(it)
  }

  // Number alone, in the text of a link.
  let number(name) = context {
    if is-missing(name) { [\#] } else { number-of(find(name)) }
  }

  // Full reference. Without a number, the text of the target.
  let reference(name, fallback) = context {
    let it = find(name)
    let shown = if it != none and numbered(it) {
      let supplement = if it.func() == heading and section != none { section } else { it.supplement }
      if supplement in (none, [], "") { number-of(it) } else { [#supplement~#number-of(it)] }
    } else {
      let caption = if it != none and it.func() == figure and it.caption != none { plain(it.caption.body) }
      if caption in (none, "") { fallback } else { caption }
    }
    if query(label(name)).len() == 1 { link(label(name), shown) } else { shown }
  }

  let list(name) = figure-list(labels, name)

  (reference: reference, number: number, list: list, is-missing: is-missing, is-empty: name => not has-figures(name))
}
