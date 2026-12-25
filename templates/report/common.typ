// Building blocks shared by the "default" and "report" templates: how the
// settings are read and applied. src/settings.rs checks them first.

#let as-list(value) = {
  if value == none { () } else if type(value) == array { value } else { (value,) }
}

// A list of texts, such as two dates, as one text.
#let as-text(value) = if type(value) == array { value.map(x => [#x]).join([, ]) } else { value }

// "bottom left", "center", "top"… as a Typst alignment.
#let read-align(spec) = {
  let words = lower(spec).split()
  let x = if "left" in words { left } else if "right" in words { right } else { center }
  let y = if "top" in words { top } else if "bottom" in words { bottom } else { horizon }
  x + y
}

// "11pt", "2.5cm", "50%", "1fr", "auto"… as a Typst length. The text comes from
// the document: it is never run as code. A number without limits would stop Typst.
#let to-length(value) = {
  if type(value) != str { return value }
  let text = value.trim()
  if text == "auto" { return auto }
  let found = text.match(regex("^([+-]?)([0-9]+\\.?[0-9]*|\\.[0-9]+)\\s*(pt|mm|cm|in|em|%|fr)?$"))
  if found != none {
    let (sign, digits, unit) = found.captures
    let number = calc.min(float(digits), 10000) * if sign == "-" { -1 } else { 1 }
    let units = (pt: 1pt, mm: 1mm, cm: 1cm, "in": 1in, em: 1em, "%": 1%, fr: 1fr)
    if unit != none { return number * units.at(unit) }
    if number == 0 { return 0pt }
  }
  assert(false, message: "invalid length: \"" + value + "\" (expected a value such as 11pt, 2.5cm or 50%)")
}

// Page margins: one length, or one per side. `x`, `y` and `rest` set the sides
// that are not given.
#let read-margins(margins, fallback) = {
  if type(margins) != dictionary { return if margins == none { fallback } else { to-length(margins) } }
  let given = (:)
  for key in ("left", "right", "inside", "outside", "top", "bottom", "x", "y", "rest") {
    if key in margins { given.insert(key, to-length(margins.at(key))) }
  }
  let result = (:)
  let inner = "inside" in given or "outside" in given
  for (side, group) in (left: "x", right: "x", inside: "x", outside: "x", top: "y", bottom: "y") {
    if group == "x" and (side in ("inside", "outside")) != inner { continue }
    let twin = (inside: "left", outside: "right").at(side, default: side)
    for (key, source) in ((side, given), (group, given), ("rest", given), (twin, fallback)) {
      if key in source {
        result.insert(side, source.at(key))
        break
      }
    }
  }
  result
}

// Settings can arrive as text ("12pt", "1.15") or as booleans.
#let to-number(value) = if type(value) == str { float(value) } else { value }
#let is-true(value) = value == true or (type(value) == str and lower(value) in ("true", "yes", "on"))
#let is-false(value) = value == false or (type(value) == str and lower(value) in ("false", "no", "off"))

// A key without value counts as not set, also in the groups of a list.
#let without-none(settings) = {
  if type(settings) == array { return settings.filter(it => it != none).map(without-none) }
  if type(settings) != dictionary { return settings }
  let result = (:)
  for (key, value) in settings {
    if value != none { result.insert(key, without-none(value)) }
  }
  result
}

// Text settings shared by headings and the title.
#let text-options(look) = {
  let options = (:)
  if "font" in look { options.font = look.font }
  if "size" in look { options.size = to-length(look.size) }
  if "color" in look { options.fill = rgb(look.color) }
  if "bold" in look { options.weight = if is-true(look.bold) { "bold" } else { "regular" } }
  if "italic" in look { options.style = if is-true(look.italic) { "italic" } else { "normal" } }
  options
}

// Effects of a heading level or of the title that are not text settings.
#let decorate(look, body) = {
  if is-true(look.at("uppercase", default: false)) { body = upper(body) }
  if is-true(look.at("underline", default: false)) { body = underline(offset: 3pt, stroke: auto, evade: true, body) }
  body
}

// Title of the document or of the table of contents, on its own lines.
#let styled-title(look, body) = block(
  above: to-length(look.at("above", default: 0pt)),
  below: to-length(look.at("below", default: 1cm)),
  width: 100%,
  align(
    read-align(look.at("align", default: "left")).x,
    text(..text-options(look), decorate(look, body)),
  ),
)

// Fixed texts in the document language, with the overrides from `labels`.
#let read-labels(meta) = {
  let all = yaml("labels.yaml")
  let lang = lower(meta.at("lang", default: "en")).split("-").first()
  let own = meta.at("labels", default: none)
  all.en + all.at(lang, default: (:)) + if type(own) == dictionary { own }
}

// Title of the table of contents. Without one, Typst writes it in the language
// of the document.
#let contents-title(meta) = {
  let title = meta.at("toc-title", default: auto)
  if type(title) == dictionary {
    let lang = lower(meta.at("lang", default: "en")).split("-").first()
    title = title.at(lang, default: auto)
  }
  if title == false { none } else { title }
}

// Gives the content of a `$name$` field. `known` holds those that the template
// computes.
#let field-reader(meta, known) = {
  let value(name) = {
    if name in known { return known.at(name) }
    // The version is the one of the last revision, and a new document is
    // created on its date.
    let fallback = if name == "created" { meta.at("date", default: none) } else if name == "version" {
      let revisions = as-list(meta.at("revisions", default: none))
      if revisions.len() > 0 and type(revisions.last()) == dictionary { revisions.last().at("version", default: none) }
    }
    let v = meta.at(name, default: fallback)
    if type(v) in (str, content) {
      // A text chosen in the template can hold these fields.
      if name in ("created", "version") { v } else {
        show regex("\\$(title|created|version)\\$"): field => value(field.text.trim("$"))
        v
      }
    } else if type(v) == array { as-text(v) }
  }
  value
}

#let with-fields(value, page-body) = {
  show regex("\\$[\\p{L}\\d_-]+\\$"): field => value(field.text.trim("$"))
  page-body
}

// Content whose headings are ordinary text, drawn by `show-heading(level, body)`.
// A show rule is not enough: screen readers would still announce headings, with
// their `$name$` fields as they are written.
#let without-headings(show-heading, it) = {
  if type(it) != content { return it }
  let again = without-headings.with(show-heading)
  if it.func() == heading {
    let shown = show-heading(it.at("level", default: it.at("depth", default: 1)), it.body)
    // A link can lead there.
    if it.has("label") { [#shown#it.label] } else { shown }
  } else if it.func() == align { align(it.alignment, again(it.body)) } else if it.has("children") and it.func() == [a *b*].func() {
    it.children.map(again).join()
  } else { it }
}

// Page background: an image or PDF, or a function that draws it.
#let full-page(source, meta, value) = if type(source) == function {
  block(width: 100%, height: 100%, with-fields(value, source(meta)))
} else if source not in (none, false) {
  image(source, width: 100%, height: 100%, fit: "stretch")
}

// Header or footer: a function draws in the whole margin, zones use the
// standard band.
#let band(zones, position, meta, value) = if type(zones) == function {
  block(width: 100%, height: 100%, align(position, with-fields(value, zones(meta))))
} else {
  set text(size: 8pt)
  set image(height: 1.1cm)
  let zone(name) = {
    let body = zones.at(name, default: [])
    if body != false { with-fields(value, body) }
  }
  grid(
    columns: (1fr, auto, 1fr),
    column-gutter: 0.5cm,
    align: (left + horizon, center + horizon, right + horizon),
    zone("left"), zone("center"), zone("right"),
  )
}

// Options of `set page` for the settings that are given. `given` is the
// dictionary of settings as the document wrote it, for the Typst files.
#let page-options(meta, given, value, margins: (:)) = {
  let settings = meta.at("page", default: (:))
  let options = (:)
  if "format" in settings {
    let format = lower(settings.format)
    options.paper = if format in ("letter", "legal") { "us-" + format } else { format }
  }
  if "margins" in settings or margins != (:) {
    options.margin = read-margins(settings.at("margins", default: none), margins)
  }
  if "background" in settings or "background-landscape" in settings {
    options.background = context full-page(
      settings.at(if page.flipped { "background-landscape" } else { "background" }, default: none),
      given,
      value,
    )
  }
  let watermark = meta.at("watermark", default: false)
  if watermark != false {
    options.foreground = rotate(-45deg, text(size: 80pt, weight: "bold", fill: luma(120, 25%), watermark))
  }
  for (name, position, gap) in (("header", top, "header-ascent"), ("footer", bottom, "footer-descent")) {
    if name not in meta { continue }
    let zones = meta.at(name)
    options.insert(name, if zones != false { band(zones, position, given, value) })
    if type(zones) == function { options.insert(gap, 0pt) }
  }
  options
}

// Text and paragraphs. `spacing` is the one of paragraphs when only the line
// spacing changes; `none` leaves both as they are.
#let text-look(meta, spacing: none, body) = {
  set text(font: meta.font) if "font" in meta
  set text(size: to-length(meta.font-size)) if "font-size" in meta
  set text(fill: rgb(meta.text-color)) if "text-color" in meta
  // `line-spacing` counts lines as an office suite does; 0.67em is about the
  // height of the capitals, which Typst leaves out of the leading.
  let leading = if "line-spacing" in meta {
    (to-number(meta.line-spacing) * 1.2 - 0.67) * 1em
  } else { 0.65em }
  set par(leading: leading) if "line-spacing" in meta
  set par(spacing: calc.max(leading, if spacing == none { 1.2em } else { spacing })) if spacing != none or "line-spacing" in meta
  set par(spacing: leading + to-length(meta.paragraph-spacing)) if "paragraph-spacing" in meta
  set par(justify: is-true(meta.justify)) if "justify" in meta
  let numbering = meta.at("numbering", default: none)
  set heading(numbering: if is-true(numbering) { "1.1" } else if is-false(numbering) { none } else { numbering }) if numbering != none
  body
}

// Look of each heading level: `level-1`, `level-2`…
#let heading-levels(look, body) = {
  for level in range(1, 7) {
    let look = look.at("level-" + str(level), default: (:))
    if look == (:) { continue }
    let target = heading.where(level: level)
    let space = (:)
    if "above" in look { space.above = to-length(look.above) }
    if "below" in look { space.below = to-length(look.below) }
    body = {
      show target: set text(..text-options(look))
      show target: set block(..space)
      show target: set align(read-align(look.align).x) if "align" in look
      body
    }
  }
  body
}

// Tables: lines, and colors of the first row. `look` is the `table` setting,
// `width` the one of the lines when it only gives their color.
#let table-look(look, width: 1pt, body) = {
  let border = look.at("border", default: "#000000")
  let border-width = to-length(look.at("border-width", default: width))
  set table(stroke: if border != false { border-width + rgb(border) }) if "border" in look or "border-width" in look
  set table(
    fill: (_, y) => if y == 0 { rgb(look.header-color) },
  ) if "header-color" in look
  show table.cell.where(y: 0): set text(
    fill: rgb(look.header-text-color),
  ) if "header-text-color" in look
  body
}

// Text of some content, without its links, notes and labels.
#let plain(it) = {
  if type(it) == str { return it }
  if type(it) != content { return "" }
  if it.has("text") { plain(it.text) } else if it.has("children") {
    it.children.map(plain).join()
  } else if it.func() == footnote { "" } else if it.has("body") { plain(it.body) } else if it.has("child") {
    plain(it.child)
  } else if it == [ ] or it.func() == linebreak { " " }
}

// Content without its footnotes, which must stay where they are called.
#let has-notes(it) = {
  if type(it) != content { return false }
  let inside = it.at("children", default: ()) + (it.at("body", default: none), it.at("child", default: none))
  it.func() == footnote or inside.any(has-notes)
}
#let without-notes(it) = {
  if not has-notes(it) { it } else if it.has("children") { it.children.map(without-notes).join() } else { plain(it) }
}

// List of the figures or of the tables that have a caption, with their pages.
// It is an outline, as the table of contents: the template gives its look. An
// empty list is not shown.
#let list-target(name) = figure.where(kind: if name == "tables" { table } else { image }, outlined: true)
#let has-figures(name) = query(list-target(name)).any(it => it.caption != none)
#let figure-list(labels, name) = context if has-figures(name) {
  show outline.entry: it => if has-notes(it.body()) {
    let line = [#without-notes(it.body()) #box(width: 1fr, it.fill) #it.page()]
    // Not a link: the style of links would change its look.
    it.indented(it.prefix(), line)
  } else { it }
  outline(title: labels.at("list-of-" + name), target: list-target(name))
}

// Lists asked by the `figures` setting, after the table of contents.
#let figure-lists(meta) = {
  let look = meta.at("figures", default: none)
  if type(look) != dictionary { return }
  let names = (("list", "figures"), ("tables-list", "tables"))
    .filter(((key, _)) => is-true(look.at(key, default: false)))
    .map(((_, name)) => name)
  for name in names { figure-list(read-labels(meta), name) }
  context if names.any(has-figures) { pagebreak(weak: true) }
}

// Captions: their place and their text. The numbers are set before the template.
#let figure-look(meta, body) = {
  let look = meta.at("figures", default: none)
  if type(look) != dictionary { look = (:) }
  let place(key) = if read-align(look.at(key)).y == top { top } else { bottom }
  show figure.where(kind: image): set figure.caption(position: place("position")) if "position" in look
  show figure.where(kind: table): set figure.caption(position: place("table-position")) if "table-position" in look
  let caption = look.at("caption", default: (:))
  show figure.caption: set text(..text-options(caption))
  show figure.caption: set align(read-align(caption.align).x) if "align" in caption
  show figure.caption: it => decorate(caption, it)
  body
}
