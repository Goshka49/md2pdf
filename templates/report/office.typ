// Building blocks of the files created from a Word or LibreOffice document by
// `md2pdf --new-template <FOLDER> --from <FILE>`.

// Line heights and spaces as an office suite computes them.
#let layout(body, ..look) = {
  set text(top-edge: "ascender", bottom-edge: "descender", hyphenate: false, ..look)
  set par(leading: 0pt, spacing: 0pt, justify: false)
  set block(spacing: 0pt)
  set grid(stroke: none)
  body
}

// Paragraph. `look` holds text settings, `line` is a multiple of the normal
// line height or, as a length, a fixed one.
#let paragraph(
  align: left,
  above: 0pt,
  below: 0pt,
  line: 1,
  left: 0pt,
  right: 0pt,
  top: 0pt,
  bottom: 0pt,
  fill: none,
  stroke: none,
  look: (:),
  body,
) = {
  v(above)
  block(width: 100%, fill: fill, stroke: stroke, inset: (left: left, right: right, top: top, bottom: bottom), {
    set std.align(align)
    set text(..look)
    if type(line) == length {
      set text(top-edge: 0.8 * line, bottom-edge: -0.2 * line)
      body
    } else {
      // The extra height goes above each line, the first one included.
      let extra = (line - 1) * 1.2em
      set par(leading: extra)
      if extra > 0em { v(extra) }
      body
    }
  })
  v(below)
}

// Text on the left, in the center and on the right of one line.
#let zones(left, center, right) = if center == [] {
  grid(
    columns: (1fr, auto),
    column-gutter: 1em,
    align: (std.left + bottom, std.right + bottom),
    left, right,
  )
} else {
  grid(
    columns: (1fr, auto, 1fr),
    align: (std.left + bottom, std.center + bottom, std.right + bottom),
    left, center, right,
  )
}

// Content shown when the document gives at least one of these fields.
#let if-set(meta, ..names, body) = {
  let set-in(key) = meta.at(key, default: none) not in (none, false, "", ())
  if names.pos().any(name => (
    set-in(name) or (name == "created" and set-in("date")) or (name == "version" and set-in("revisions"))
  )) { body }
}

// The same lines several times.
#let repeated(count, body) = for _ in range(count) { body }

// Image seen through a white veil, from 0% to 100%. As the other images of these
// files, it is a decoration, which screen readers skip.
#let faded(veil, body) = pdf.artifact(box({
  body
  place(top + left, rect(width: 100%, height: 100%, fill: white.transparentize(100% - veil)))
}))

// Part of an image: fractions removed on the left, top, right and bottom.
#let cropped(source, width, height, crop) = {
  let (l, t, r, b) = crop
  let (w, h) = (width / (1 - l - r), height / (1 - t - b))
  pdf.artifact(box(width: width, height: height, clip: true, place(
    dx: -l * w,
    dy: -t * h,
    image(source, width: w, height: h, fit: "stretch"),
  )))
}
