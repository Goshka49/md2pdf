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
//   #let template(meta, body) = report(meta, body, color: rgb("#c5000b"))

#let navy-blue = rgb("#1a365d")

// Table style of the cover and of the revision history.
#let framed-table(color, headers, rows) = {
  set text(size: 10pt)
  table(
    columns: headers.len(),
    align: center + horizon,
    stroke: 0.75pt + color,
    inset: (x: 5pt, y: 4pt),
    fill: (_, y) => if y == 0 { color },
    table.header(..headers.map(e => text(fill: white, weight: "bold", e))),
    ..rows.flatten(),
  )
}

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

#let to-length(value) = if type(value) == str { eval(value) } else { value }

#let read-margins(margins, fallback) = {
  if type(margins) != dictionary { return if margins == none { fallback } else { to-length(margins) } }
  let result = fallback
  for (key, value) in margins { result.insert(key, to-length(value)) }
  result
}

#let full-page(path) = if path != none {
  image(path, width: 100%, height: 100%, fit: "stretch")
}

// Fixed texts in the document language, with the overrides from `labels`.
#let read-labels(meta) = {
  let all = yaml("labels.yaml")
  let lang = lower(meta.at("lang", default: "en")).split("-").first()
  all.en + all.at(lang, default: (:)) + meta.at("labels", default: (:))
}

#let recipients-table(color, labels, recipients) = framed-table(
  color,
  ("name", "company", "author", "approver", "recipient").map(k => labels.at(k)),
  recipients.map(r => {
    let roles = as-list(r.at("role", default: none)).map(lower)
    let tick(role) = if role in roles { [X] } else { [] }
    (
      [#r.at("name", default: none)],
      [#r.at("company", default: none)],
      tick("author"),
      tick("approver"),
      tick("recipient"),
    )
  }),
)

#let revisions-table(color, labels, reference, revisions) = framed-table(
  color,
  ("ref", "version", "description", "pages", "author", "date", "approval").map(k => labels.at(k)),
  revisions.map(r => {
    let field(k, fallback: none) = [#r.at(k, default: fallback)]
    (
      field("reference", fallback: reference),
      field("version"),
      field("description"),
      context counter(page).final().first(),
      field("author"),
      field("date"),
      field("approval"),
    )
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
      if recipients.len() > 0 { recipients-table(color, labels, recipients) }
    } else if name == "revisions" {
      if revisions.len() > 0 { revisions-table(color, labels, setting("reference", none), revisions) }
    } else if name == "author" { authors.join([, ]) } else if name == "organization" {
      organization
    } else {
      let v = meta.at(name, default: none)
      if type(v) in (str, content) { v } else if type(v) == array { v.map(x => [#x]).join([, ]) }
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
    header: if header != false { band(header) },
    footer: if footer != false { band(footer) },
  )

  // --- Text ---
  set text(font: setting("font", font), size: to-length(setting("font-size", 10pt)))
  set par(leading: 0.65em, spacing: 1.1em, justify: setting("justify", false) == true)
  set heading(numbering: if setting("numbering", false) == true { "1.1" })
  show figure.where(kind: table): set figure.caption(position: top)
  show figure.caption: set text(size: 0.9em, style: "italic")
  set list(indent: 0.5em, spacing: 0.8em)
  set enum(indent: 0.5em, spacing: 0.8em)

  show heading: set block(above: 1.6em, below: 1em)
  let headings = setting("headings", (:))
  let underlined = headings.at("underline", default: true) == true
  show heading: set text(fill: rgb(headings.color)) if "color" in headings
  show heading: it => if underlined and it.level <= 2 { underline(offset: 3pt, it) } else { it }
  show heading.where(level: 1): set text(size: 1.7em)
  show heading.where(level: 2): set text(size: 1.4em)
  show heading.where(level: 3): set text(size: 1.25em)
  show heading.where(level: 4): set text(size: 1.1em)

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
  set table(stroke: 0.75pt + black, inset: (x: 6pt, y: 5pt))
  show table.cell.where(y: 0): set text(weight: "bold")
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
      if page-body == true { standard } else if page-body == false { [] } else {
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
        if type(page-body) == function { page-body(meta) } else { with-fields(page-body) }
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
        if recipients.len() > 0 {
          v(1cm)
          block(text(size: 13pt, fill: color, labels.recipients))
          set text(weight: "regular")
          recipients-table(color, labels, recipients)
        }
        v(2fr)
      },
    )
  }

  // --- Table of contents (unless `toc: false` or --no-toc) ---
  if setting("toc", true) != false {
    show outline.entry.where(level: 1): set text(weight: "bold")
    show outline.entry: set block(above: 0.8em)
    // Typst translates the title to the document language.
    show heading: it => block(below: 1.5cm, {
      text(size: 25pt, weight: "regular", fill: color, it.body)
      v(-0.4cm)
      line(length: 4cm, stroke: 0.75pt + luma(170))
    })
    outline(title: auto, indent: 1.2em)
    pagebreak(weak: true)
  }

  body

  // --- Revision history ---
  if revisions.len() > 0 {
    pagebreak(weak: true)
    block(below: 1em, text(size: 13pt, weight: "bold", fill: color, labels.revisions))
    align(center, revisions-table(color, labels, setting("reference", none), revisions))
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
