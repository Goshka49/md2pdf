// "report" template: cover, table of contents, side band, recipients and
// revision history tables, last page.
//
// Everything is set through metadata, in a template folder (template.yaml), in
// md2pdf.yaml or in the document. The keys are listed in the README and in the
// starter template created by `md2pdf --new-template`.
//
// To go further, a template.typ can build on this one:
//
//   #import "/@templates/report/template.typ": report
//   #let template(meta, body) = report(meta, body, color: rgb("#1f5fa8"))

#let navy-blue = rgb("#1a365d")

#let as-list(value) = {
  if value == none { () } else if type(value) == array { value } else { (value,) }
}

// "bottom left", "center", "top"… as a Typst alignment.
#let read-align(spec) = {
  let words = spec.split()
  let x = if "left" in words { left } else if "right" in words { right } else { center }
  let y = if "top" in words { top } else if "bottom" in words { bottom } else { horizon }
  x + y
}

// "11pt", "2.5cm", "50%", "1fr", "auto"… as a Typst length. The text comes from
// the document: it is never run as code.
#let to-length(value) = {
  if type(value) != str { return value }
  let text = value.trim()
  if text == "auto" { return auto }
  let found = text.match(regex("^([+-]?)([0-9]+\\.?[0-9]*|\\.[0-9]+)\\s*(pt|mm|cm|in|em|%|fr)?$"))
  if found != none {
    let (sign, digits, unit) = found.captures
    let number = float(digits) * if sign == "-" { -1 } else { 1 }
    let units = (pt: 1pt, mm: 1mm, cm: 1cm, "in": 1in, em: 1em, "%": 1%, fr: 1fr)
    if unit != none { return number * units.at(unit) }
    if number == 0 { return 0pt }
  }
  assert(false, message: "invalid length: \"" + value + "\" (expected a value such as 11pt, 2.5cm or 50%)")
}

#let read-margins(margins, fallback) = {
  if type(margins) != dictionary { return if margins == none { fallback } else { to-length(margins) } }
  let result = fallback
  for (key, value) in margins { result.insert(key, to-length(value)) }
  result
}

// Settings can arrive as text ("12pt", "1.15") or as booleans.
#let to-number(value) = if type(value) == str { float(value) } else { value }
#let is-true(value) = value in (true, "true")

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

// Fixed texts in the document language, with the overrides from `labels`.
#let read-labels(meta) = {
  let all = yaml("labels.yaml")
  let lang = lower(meta.at("lang", default: "en")).split("-").first()
  all.en + all.at(lang, default: (:)) + meta.at("labels", default: (:))
}

// Table of recipients or revisions. `look` is its setting in the template:
// `columns` lists fields, or groups `(field, title, width, align)`.
// `cell(row, field)` gives the content of a cell.
#let data-table(name, look, color, labels, fields, rows, cell) = {
  let look = if type(look) == dictionary { look } else { (:) }
  let columns = as-list(look.at("columns", default: fields)).map(c => {
    let c = if type(c) == dictionary { c } else { (field: c) }
    assert("field" in c, message: name + ": each column needs a `field`")
    c
  })
  let header = rgb(look.at("header-color", default: color))
  set text(size: to-length(look.at("font-size", default: 10pt)))
  // The block follows the alignment of the page.
  block(table(
    columns: columns.map(c => to-length(c.at("width", default: auto))),
    align: columns.map(c => read-align(c.at("align", default: "center"))),
    stroke: 0.75pt + rgb(look.at("border", default: color)),
    inset: (x: 5pt, y: 4pt),
    fill: (_, y) => if y == 0 { header },
    table.header(..columns.map(c => {
      let label = if c.field == "reference" { "ref" } else { c.field }
      let title = c.at("title", default: labels.at(label, default: c.field))
      text(fill: rgb(look.at("header-text-color", default: white)), weight: "bold", title)
    })),
    ..rows.map(row => columns.map(c => [#cell(row, c.field)])).flatten(),
  ))
}

// A field that the person does not have is a role: a cross if it is theirs.
#let recipients-table(look, color, labels, recipients) = data-table(
  "recipients-table",
  look,
  color,
  labels,
  ("name", "company", "author", "approver", "recipient"),
  recipients.map(r => if type(r) == dictionary { r } else { (name: r) }),
  (row, field) => {
    let roles = as-list(row.at("role", default: none)).map(lower)
    row.at(field, default: if lower(field) in roles { "X" })
  },
)

#let revisions-table(look, color, labels, reference, revisions) = data-table(
  "revisions-table",
  look,
  color,
  labels,
  ("reference", "version", "description", "pages", "author", "date", "approval"),
  revisions,
  (row, field) => row.at(field, default: if field == "reference" { reference } else if field == "pages" {
    context counter(page).final().first()
  }),
)

#let report(
  meta,
  body,
  color: navy-blue,
  logo: none,
  organization: none,
  contact: none,
  notice: auto,
  font: "IBM Plex Sans",
) = {
  // --- Settings: metadata takes precedence over the arguments ---
  let setting(key, fallback) = {
    let v = meta.at(key, default: none)
    if v == none { fallback } else { v }
  }
  let color = if "color" in meta { rgb(meta.color) } else { color }
  let logo = if "logo" in meta { image(meta.logo) } else { logo }
  let organization = setting("organization", organization)
  let contact = setting("contact", contact)
  let labels = read-labels(meta)
  let look-of-headings = setting("headings", (:))
  let look-of-tables = setting("table", (:))
  let notice = setting("notice", if notice == auto { labels.rights } else { notice })
  let title = setting("title", none)
  let authors = as-list(setting("author", none))
  let revisions = as-list(setting("revisions", none))
  let recipients = as-list(setting("recipients", none))
  let page-settings = setting("page", (:))
  let with-sidebar = setting("sidebar", true)
  let cover = setting("cover", (:))
  let last-page = setting("last-page", false)
  if cover == true { cover = (:) }

  set document(title: title) if type(title) == str
  set document(author: authors) if authors.len() > 0 and authors.all(a => type(a) == str)

  // --- `$name$` fields of the pages, header and footer ---
  let value(name) = {
    if name == "page" { context counter(page).display() } else if name == "pages" {
      context counter(page).final().first()
    } else if name == "logo" { box(logo) } else if name == "notice" { notice } else if name == "recipients" {
      if recipients.len() > 0 { recipients-table(setting("recipients-table", (:)), color, labels, recipients) }
    } else if name == "revisions" {
      if revisions.len() > 0 { revisions-table(setting("revisions-table", (:)), color, labels, setting("reference", none), revisions) }
    } else if name == "title" { title } else if name == "author" { authors.join([, ]) } else if name == "organization" {
      organization
    } else {
      // The version is the one of the last revision, and a new document is
      // created on its date.
      let fallback = if name == "created" { meta.at("date", default: none) } else if name == "version" and revisions.len() > 0 {
        revisions.last().at("version", default: none)
      }
      let v = setting(name, fallback)
      if type(v) in (str, content) {
        // A text chosen in the template can hold these fields.
        if name in ("created", "version") { v } else {
          show regex("\\$(title|created|version)\\$"): field => value(field.text.trim("$"))
          v
        }
      } else if type(v) == array { v.map(x => [#x]).join([, ]) }
    }
  }
  let with-fields(page-body) = {
    show regex("\\$[\\p{L}\\d_-]+\\$"): field => value(field.text.trim("$"))
    page-body
  }

  // --- Page ---
  let sidebar = if with-sidebar {
    place(top + left, rect(width: 1.5cm, height: 100% - 3cm, fill: color))
    place(bottom + left, rect(width: 1.5cm, height: 2.5cm, fill: luma(204)))
  }
  // Page background: an image or PDF, or a function that draws it.
  let full-page(source) = if type(source) == function {
    block(width: 100%, height: 100%, with-fields(source(meta)))
  } else if source != none {
    image(source, width: 100%, height: 100%, fit: "stretch")
  }
  // A function draws in the whole margin; zones use the standard band.
  let whole-margin(position, draw) = block(
    width: 100%,
    height: 100%,
    align(position, with-fields(draw(meta))),
  )
  let band(zones) = {
    set text(size: 8pt)
    set image(height: 1.1cm)
    let zone(name) = with-fields(zones.at(name, default: []))
    grid(
      columns: (1fr, auto, 1fr),
      column-gutter: 0.5cm,
      align: (left + horizon, center + horizon, right + horizon),
      zone("left"), zone("center"), zone("right"),
    )
  }
  let header = setting("header", if logo != none { (left: box(logo)) } else { false })
  let footer = setting("footer", (
    center: (title, notice, organization).filter(x => x != none).join([ | ]),
    right: text(size: 10pt, value("page")),
  ))
  // Underlined text, links above all: a thin unbroken line, as in an office
  // suite. By default Typst follows the font, whose line can touch the round
  // letters, and cuts it at each of them.
  set underline(offset: 0.2em, stroke: 0.05em, evade: false)

  set page(
    paper: {
      let format = lower(page-settings.at("format", default: "a4"))
      if format in ("letter", "legal") { "us-" + format } else { format }
    },
    margin: read-margins(
      page-settings.at("margins", default: none),
      (
        left: if with-sidebar { 2.2cm } else { 2cm },
        right: if with-sidebar { 1.3cm } else { 2cm },
        top: 2.4cm,
        bottom: 2.4cm,
      ),
    ),
    background: {
      context full-page(
        page-settings.at(if page.flipped { "background-landscape" } else { "background" }, default: none),
      )
      sidebar
    },
    foreground: if setting("watermark", none) != none {
      rotate(-45deg, text(size: 80pt, weight: "bold", fill: luma(120, 25%), meta.watermark))
    },
    ..if type(header) == function { (header-ascent: 0pt) },
    ..if type(footer) == function { (footer-descent: 0pt) },
    header: if type(header) == function { whole-margin(top, header) } else if header != false {
      band(header)
    },
    footer: if type(footer) == function { whole-margin(bottom, footer) } else if footer != false {
      band(footer)
    },
  )

  // --- Text ---
  set text(font: setting("font", font), size: to-length(setting("font-size", 10pt)))
  set text(fill: rgb(meta.text-color)) if "text-color" in meta
  // `line-spacing` counts lines as an office suite does; 0.67em is about the
  // height of the capitals, which Typst leaves out of the leading.
  let leading = if "line-spacing" in meta {
    (to-number(meta.line-spacing) * 1.2 - 0.67) * 1em
  } else { 0.65em }
  let spacing = if "paragraph-spacing" in meta {
    leading + to-length(meta.paragraph-spacing)
  } else { calc.max(leading, 1.1em) }
  set par(leading: leading, spacing: spacing, justify: setting("justify", false) == true)
  let numbering = setting("numbering", false)
  set heading(numbering: if numbering == true { "1.1" } else if type(numbering) == str { numbering })
  show figure.where(kind: table): set figure.caption(position: top)
  show figure.caption: set text(size: 0.9em, style: "italic")
  set list(indent: 0.5em, spacing: 0.8em)
  set enum(indent: 0.5em, spacing: 0.8em)

  show heading: set block(above: 1.6em, below: 1em)
  let underlined = look-of-headings.at("underline", default: true) == true
  show heading: set text(..text-options((
    :
    ..if "color" in look-of-headings { (color: look-of-headings.color) },
    ..if "font" in look-of-headings { (font: look-of-headings.font) },
  )))
  show heading: it => {
    let own = look-of-headings.at("level-" + str(it.level), default: (:))
    // The level decides on its own underline.
    if "underline" not in own and underlined and it.level <= 2 { own.underline = true }
    decorate(own, it)
  }
  show heading.where(level: 1): set text(size: 1.7em)
  show heading.where(level: 2): set text(size: 1.4em)
  show heading.where(level: 3): set text(size: 1.25em)
  show heading.where(level: 4): set text(size: 1.1em)
  show: body => {
    for (key, look) in look-of-headings {
      if not key.starts-with("level-") { continue }
      let target = heading.where(level: int(key.trim("level-", at: start)))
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

  // Table of contents entries, which target a heading, stay black.
  show link: it => if type(it.dest) in (str, label) {
    text(fill: rgb("#1d4ed8"), weight: "bold", underline(it))
  } else { it }

  // --- Code ---
  set raw(theme: "one-dark.tmTheme")
  show raw: set text(font: "DejaVu Sans Mono", size: 8.5pt)
  show raw.where(block: true): it => block(
    width: 100%,
    fill: rgb("#282c34"),
    inset: 9pt,
    radius: 3pt,
    text(fill: rgb("#abb2bf"), it),
  )
  show raw.where(block: false): it => highlight(
    fill: luma(226),
    extent: 1.5pt,
    radius: 1.5pt,
    it,
  )
  show heading: it => {
    show raw.where(block: false): r => text(size: 1em / 0.85, r)
    it
  }

  // --- Tables and quotes ---
  let border = look-of-tables.at("border", default: "#000000")
  let border-width = to-length(look-of-tables.at("border-width", default: 0.75pt))
  set table(
    stroke: if border != false { border-width + rgb(border) },
    inset: (x: 6pt, y: 5pt),
  )
  set table(
    fill: (_, y) => if y == 0 { rgb(look-of-tables.header-color) },
  ) if "header-color" in look-of-tables
  show table.cell.where(y: 0): set text(weight: "bold")
  show table.cell.where(y: 0): set text(
    fill: rgb(look-of-tables.header-text-color),
  ) if "header-text-color" in look-of-tables
  show quote.where(block: true): it => block(
    width: 100%,
    fill: rgb("#e8f1f8"),
    stroke: (left: 4pt + rgb("#94b7d5")),
    inset: (x: 12pt, y: 9pt),
    radius: (right: 3pt),
    {
      set text(fill: rgb("#3a3a3a"), style: "italic")
      it.body
    },
  )

  // --- Cover and last page ---
  // `standard` is the content used when no file is given.
  let free-page(settings, standard, standard-footer: none) = {
    let page-body = settings.at("content", default: true)
    let background = settings.at("background", default: none)
    let margins = read-margins(
      settings.at("margins", default: none),
      (
        left: if with-sidebar { 2.5cm } else { 2cm },
        right: if with-sidebar { 1.3cm } else { 2cm },
        top: 3cm,
        bottom: 1.8cm,
      ),
    )
    page(
      margin: margins,
      background: if background != none { full-page(background) } else { sidebar },
      header: none,
      footer: if page-body == true { standard-footer },
      if page-body == true { standard } else if page-body == false { [] } else if type(page-body) == function {
        // A Typst file is used as is.
        align(read-align(settings.at("align", default: "center")), with-fields(page-body(meta)))
      } else {
        set align(read-align(settings.at("align", default: "center")))
        // Headings are decorative there: not underlined, numbered or listed
        // in the table of contents.
        show heading: it => block(above: 1.2em, below: 1em, text(
          fill: color,
          size: (36pt, 24pt, 16pt).at(it.level - 1, default: 12pt),
          hyphenate: false,
          it.body,
        ))
        set heading(numbering: none, outlined: false, bookmarked: false)
        set text(size: 1.1em)
        with-fields(page-body)
      },
    )
  }

  if cover != false and (title != none or cover != (:)) {
    free-page(
      cover,
      standard-footer: if contact != none { align(center, text(size: 8pt, contact)) },
      {
        set align(center)
        block(height: 5cm, width: 100%, if logo != none {
          set image(width: 85%)
          logo
        })
        v(1fr)
        {
          let title-length = if type(title) == str { title.clusters().len() } else { 0 }
          let title-size = if title-length > 60 { 26pt } else if title-length > 40 { 30pt } else { 36pt }
          set par(leading: 0.4em)
          text(size: title-size, weight: "bold", fill: color, hyphenate: false, title)
        }
        v(1cm)
        if setting("confidential", none) != none {
          block(width: 100%, stroke: 1.5pt + color, inset: 9pt, {
            set text(weight: "bold", fill: color)
            meta.confidential
          })
          v(1cm)
        }
        set text(weight: "bold")
        for author in authors { block(author) }
        if setting("date", none) != none { block(meta.date) }
        if setting("reference", none) != none { block[#labels.reference#if meta.at("lang", default: "en").starts-with("fr") [ ]: #meta.reference] }
        if recipients.len() > 0 and setting("recipients-table", (:)) != false {
          v(1cm)
          block(text(size: 13pt, fill: color, labels.recipients))
          set text(weight: "regular")
          recipients-table(setting("recipients-table", (:)), color, labels, recipients)
        }
        v(2fr)
      },
    )
  }

  // Without a cover, the title opens the document.
  if cover == false and title != none {
    let look = (size: 1.9em, bold: true) + setting("title-style", (:))
    set text(fill: color, hyphenate: false)
    block(
      width: 100%,
      above: to-length(look.at("above", default: 0pt)),
      below: to-length(look.at("below", default: 1.5em)),
      align(
        read-align(look.at("align", default: "left")).x,
        text(..text-options(look), decorate(look, title)),
      ),
    )
  }

  // --- Table of contents (unless `toc: false` or --no-toc) ---
  if setting("toc", true) != false {
    show outline.entry.where(level: 1): set text(weight: "bold")
    show outline.entry: set block(above: 0.8em)
    let look = setting("toc-style", none)
    show heading: it => if look != none {
      block(
        above: to-length(look.at("above", default: 0pt)),
        below: to-length(look.at("below", default: 1cm)),
        width: 100%,
        align(
          read-align(look.at("align", default: "left")).x,
          text(..text-options((color: color.to-hex(), bold: false) + look), decorate(look, it.body)),
        ),
      )
    } else {
      block(below: 1.5cm, {
        text(size: 25pt, weight: "regular", fill: color, it.body)
        v(-0.4cm)
        line(length: 4cm, stroke: 0.75pt + luma(170))
      })
    }
    // Without a title of its own, Typst writes it in the document language.
    let title = setting("toc-title", auto)
    if type(title) == dictionary {
      let lang = lower(meta.at("lang", default: "en")).split("-").first()
      title = title.at(lang, default: auto)
    }
    outline(title: title, indent: 1.2em)
    pagebreak(weak: true)
  }

  body

  // --- Revision history ---
  if revisions.len() > 0 and setting("revisions-table", (:)) != false {
    pagebreak(weak: true)
    block(below: 1em, text(size: 13pt, weight: "bold", fill: color, labels.revisions))
    align(center, revisions-table(setting("revisions-table", (:)), color, labels, setting("reference", none), revisions))
  }

  if last-page != false {
    free-page(if last-page == true { (:) } else { last-page }, align(center + horizon, {
      set image(width: 60%)
      logo
      v(1cm)
      text(size: 1.2em, weight: "bold", organization)
      parbreak()
      contact
    }))
  }
}

#let template(meta, body) = report(meta, body)
