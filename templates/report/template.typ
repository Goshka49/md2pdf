// "report" template: cover, table of contents, side band, recipients and
// revision history tables, last page.
//
// Everything is set through metadata, in a template folder (template.yaml), in
// md2pdf.yaml or in the document. The keys are listed in docs/templates.md and in the
// starter template created by `md2pdf --new-template`.
//
// To go further, a template.typ can build on this one:
//
//   #import "/@templates/report/template.typ": report
//   #let template(meta, body) = report(meta, body, color: rgb("#1f5fa8"))

#let navy-blue = rgb("#1a365d")

#import "common.typ": *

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
      text(fill: rgb(look.at("header-text-color", default: white)), weight: "bold", if title != false { title })
    })),
    ..rows.map(row => columns.map(c => [#as-text(cell(row, c.field))])).flatten(),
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
    let roles = as-list(row.at("role", default: none)).filter(role => type(role) in (str, content)).map(lower)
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
  let given = meta
  let meta = without-none(meta)
  let setting(key, fallback) = {
    let v = meta.at(key, default: none)
    if v == none { fallback } else { v }
  }
  // `false` removes a text or the logo of the template.
  let shown(key, fallback) = {
    let v = setting(key, fallback)
    if v != false { v }
  }
  let color = if "color" in meta { rgb(meta.color) } else { color }
  let logo = {
    let source = shown("logo", logo)
    let source = if type(source) == str { image(source) } else { source }
    // It repeats the name of the organization: screen readers skip it.
    if source != none { pdf.artifact(source) }
  }
  let organization = as-text(shown("organization", organization))
  let contact = as-text(shown("contact", contact))
  let labels = read-labels(meta)
  let look-of-headings = setting("headings", (:))
  let look-of-tables = setting("table", (:))
  let notice = as-text(shown("notice", if notice == auto { labels.rights } else { notice }))
  let title = shown("title", none)
  let authors = as-list(shown("author", none))
  let date = as-text(shown("date", none))
  let reference = as-text(shown("reference", none))
  let revisions = as-list(shown("revisions", none))
  let recipients = as-list(shown("recipients", none))
  let with-sidebar = not is-false(setting("sidebar", true))
  let cover = setting("cover", (:))
  let last-page = setting("last-page", false)
  if cover == true { cover = (:) }

  set document(title: title) if type(title) == str
  set document(author: authors) if authors.len() > 0 and authors.all(a => type(a) == str)

  // --- `$name$` fields of the pages, header and footer ---
  let value = field-reader(meta, (
    page: context counter(page).display(),
    pages: context counter(page).final().first(),
    logo: box(logo),
    notice: notice,
    recipients: if recipients.len() > 0 {
      recipients-table(setting("recipients-table", (:)), color, labels, recipients)
    },
    revisions: if revisions.len() > 0 {
      revisions-table(setting("revisions-table", (:)), color, labels, reference, revisions)
    },
    title: title,
    author: authors.join([, ]),
    organization: organization,
  ))

  // --- Page ---
  let sidebar = if with-sidebar {
    place(top + left, rect(width: 1.5cm, height: 100% - 3cm, fill: color))
    place(bottom + left, rect(width: 1.5cm, height: 2.5cm, fill: luma(204)))
  }
  let standard = (
    header: if logo != none { (left: box(logo)) } else { false },
    footer: (
      center: (title, notice, organization).filter(x => x != none).join([ | ]),
      right: text(size: 10pt, value("page")),
    ),
  )
  let options = page-options(standard + meta, given, value, margins: (
    left: if with-sidebar { 2.2cm } else { 2cm },
    right: if with-sidebar { 1.3cm } else { 2cm },
    top: 2.4cm,
    bottom: 2.4cm,
  ))
  // Underlined text, links above all: a thin unbroken line, as in an office
  // suite. By default Typst follows the font, whose line can touch the round
  // letters, and cuts it at each of them.
  set underline(offset: 0.2em, stroke: 0.05em, evade: false)

  set page(
    paper: "a4",
    ..options,
    background: {
      options.at("background", default: none)
      sidebar
    },
  )

  // --- Text ---
  show: text-look.with((font: font, font-size: 10pt) + meta, spacing: 1.1em)
  show figure.where(kind: table): set figure.caption(position: top)
  show figure.caption: set text(size: 0.9em, style: "italic")
  show: figure-look.with(meta)
  set list(indent: 0.5em, spacing: 0.8em)
  set enum(indent: 0.5em, spacing: 0.8em)

  show heading: set block(above: 1.6em, below: 1em)
  let underlined = not is-false(look-of-headings.at("underline", default: true))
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
  show: heading-levels.with(look-of-headings)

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
  set table(inset: (x: 6pt, y: 5pt))
  show table.cell.where(y: 0): set text(weight: "bold")
  show: table-look.with((border-width: 0.75pt) + look-of-tables)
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
      background: if background not in (none, false) { full-page(background, given, value) } else { sidebar },
      header: none,
      footer: if page-body == true { standard-footer },
      if page-body == true { standard } else if page-body == false { [] } else if type(page-body) == function {
        // A Typst file is used as is.
        align(read-align(settings.at("align", default: "center")), with-fields(value, page-body(given)))
      } else {
        set align(read-align(settings.at("align", default: "center")))
        // Headings are decorative there: not underlined, numbered or listed
        // in the table of contents.
        let drawn(level, body) = block(above: 1.2em, below: 1em, text(
          fill: color,
          size: (36pt, 24pt, 16pt).at(level - 1, default: 12pt),
          hyphenate: false,
          body,
        ))
        // With the look of a heading, whose size counts for the spaces.
        let heading-look(level, body) = {
          let look = look-of-headings + look-of-headings.at("level-" + str(level), default: (:))
          set text(weight: "bold", size: (2.38em, 1.68em, 1.25em, 1.1em).at(level - 1, default: 1em))
          set text(..text-options(look))
          set align(read-align(look.align).x) if "align" in look
          set block(sticky: true)
          drawn(level, body)
        }
        // The ones inside an element, such as a table.
        show heading: it => drawn(it.level, it.body)
        set heading(numbering: none, outlined: false, bookmarked: false)
        set text(size: 1.1em)
        with-fields(value, without-headings(heading-look, page-body))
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
        // The text of a choice can hold fields.
        let confidential = value("confidential")
        if confidential != none {
          block(width: 100%, stroke: 1.5pt + color, inset: 9pt, {
            set text(weight: "bold", fill: color)
            confidential
          })
          v(1cm)
        }
        set text(weight: "bold")
        for author in authors { block(author) }
        if date != none { block(date) }
        if reference != none { block[#labels.reference#if meta.at("lang", default: "en").starts-with("fr") [ ]: #reference] }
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
    let look = (size: 1.9em, bold: true, below: 1.5em) + setting("title-style", (:))
    set text(fill: color, hyphenate: false)
    styled-title(look, title)
  }

  // --- Look of the table of contents, and of the lists of figures and tables ---
  show outline: it => {
    show outline.entry: set block(above: 0.8em)
    let look = setting("toc-style", none)
    show heading: it => if look != none {
      styled-title((color: color.to-hex(), bold: false) + look, it.body)
    } else {
      block(below: 1.5cm, {
        text(size: 25pt, weight: "regular", fill: color, it.body)
        v(-0.4cm)
        line(length: 4cm, stroke: 0.75pt + luma(170))
      })
    }
    it
  }

  // --- Table of contents (unless `toc: false` or --no-toc) ---
  if not is-false(setting("toc", true)) {
    show outline.entry.where(level: 1): set text(weight: "bold")
    outline(title: contents-title(meta), indent: 1.2em)
    pagebreak(weak: true)
  }
  figure-lists(meta)

  body

  // --- Revision history ---
  if revisions.len() > 0 and setting("revisions-table", (:)) != false {
    pagebreak(weak: true)
    block(below: 1em, text(size: 13pt, weight: "bold", fill: color, labels.revisions))
    align(center, revisions-table(setting("revisions-table", (:)), color, labels, reference, revisions))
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
