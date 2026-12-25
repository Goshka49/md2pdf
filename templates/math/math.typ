// Functions called by the formulas that src/math/latex.rs translates.
//
// The definitions named `tex...` and the list of commands (commands.txt) are
// adapted from MiTeX 0.2.8 (https://github.com/mitex-rs/mitex), under the
// Apache License 2.0 (see LICENSE). Changes: the values that MiTeX evaluates as
// code are given as strings, already checked, arrays have their lines, and the
// names are those of Typst 0.15.

#import "/@templates/report/common.typ": is-false, is-true, read-align, to-length

#let em(text) = float(text) * 1em

// `accent` is a character that goes on the base.
#let on-top(accent) = it => math.accent(it, accent)
#let arrow(symbol) = (..args) => {
  let (above, ..below) = args.pos()
  let base = math.limits(math.stretch(symbol, size: 100% + 1em))
  if below.len() > 0 { math.attach(base, t: above, b: below.first()) } else { math.attach(base, t: above) }
}
#let brace(function) = it => math.limits(function(it))
#let canceled(symbol) = math.class("relation", math.cancel(angle: 20deg, length: 1.2em, symbol))
#let operator(name) = math.op(math.upright(name))
#let operator-with-limits(name) = math.op(limits: true, math.upright(name))

// Everything that a formula can call, besides the names of Typst for formulas.
#let scope = (
  // Commands with arguments
  texdfrac: (a, b) => math.display(math.frac(a, b)),
  textfrac: (a, b) => math.inline(math.frac(a, b)),
  texdbinom: (n, k) => math.display(math.binom(n, k)),
  textbinom: (n, k) => math.inline(math.binom(n, k)),
  texatop: (a, b) => math.mat(delim: none, (a,), (b,)),
  texbrace: (a, b) => math.mat(delim: "{", (a,), (b,)),
  texbrack: (a, b) => math.mat(delim: "[", (a,), (b,)),
  texover: (above, base) => math.attach(math.limits(base), t: above),
  texunder: (below, base) => math.attach(math.limits(base), b: below),
  texoverbrace: brace(math.overbrace),
  texunderbrace: brace(math.underbrace),
  texoverbracket: brace(math.overbracket),
  texunderbracket: brace(math.underbracket),
  texovergroup: on-top("\u{0311}"),
  texundergroup: on-top("\u{032e}"),
  texoverleftharpoon: on-top("\u{20d0}"),
  texoverrightharpoon: on-top("\u{20d1}"),
  texoverleftrightarrow: on-top("\u{20e1}"),
  texring: on-top("\u{030a}"),
  texnot: it => math.class("relation", math.cancel(angle: 20deg, length: 1.2em, it)),
  texbcancel: it => math.cancel(inverted: true, it),
  texxcancel: it => math.cancel(cross: true, it),
  texsout: it => math.cancel(angle: 90deg, it),
  texphantom: it => hide(it),
  texhphantom: it => box(height: 0pt, hide($it$)),
  texvphantom: it => box(width: 0pt, hide($it$)),
  texsmash: it => box(height: 0pt, align(bottom, $it$)),
  texclap: it => box(width: 0pt, align(center, $it$)),
  // `\mathrlap` starts here, `\mathllap` ends here.
  texrlap: it => box(width: 0pt, align(left, $it$)),
  texllap: it => box(width: 0pt, align(right, $it$)),
  texboxed: it => box(stroke: 0.05em, inset: 0.4em, $it$),
  texbf: it => math.bold(math.upright(it)),
  texbin: it => math.class("binary", it),
  texclose: it => math.class("closing", it),
  texinner: it => math.class("fence", it),
  texop: it => math.class("large", it),
  texopen: it => math.class("opening", it),
  texord: it => math.class("normal", it),
  texpunct: it => math.class("punctuation", it),
  texrel: it => math.class("relation", it),
  texpmod: it => $quad (mod thick it)$,
  texpod: it => $quad (it)$,
  texset: it => $\{ it \}$,
  texSet: it => $lr(\{ it \})$,
  texbra: it => $chevron.l it|$,
  texBra: it => $lr(chevron.l it|)$,
  texket: it => $|it chevron.r$,
  texKet: it => $lr(|it chevron.r)$,
  texbraket: it => $chevron.l it chevron.r$,
  texBraket: it => $lr(chevron.l it chevron.r)$,
  texoperator: operator,
  texoperatorlimits: operator-with-limits,
  // The size of a delimiter, and what it is.
  texbig: (size, class, it) => math.class(class, math.lr(size: em(size), it)),
  texspace: width => h(em(width)),
  texcolor: (color, it) => text(fill: rgb(color), it),
  texcolorbox: (color, it) => box(fill: rgb(color), inset: (x: 3pt), outset: (y: 3pt), radius: 2pt, $it$),
  // Text: each style applies to the letters of the font for formulas.
  textext: it => it,
  textextbf: math.bold,
  textextit: math.italic,
  textextrm: math.upright,
  textextsf: math.sans,
  textexttt: math.mono,
  // Arrows with a text
  texxleftarrow: arrow(math.arrow.l),
  texxrightarrow: arrow(math.arrow.r),
  texxLeftarrow: arrow(math.arrow.l.double),
  texxRightarrow: arrow(math.arrow.r.double),
  texxleftrightarrow: arrow(math.arrow.l.r),
  texxLeftrightarrow: arrow(math.arrow.l.r.double),
  texxhookleftarrow: arrow(math.arrow.l.hook),
  texxhookrightarrow: arrow(math.arrow.r.hook),
  texxtwoheadleftarrow: arrow(math.arrow.l.twohead),
  texxtwoheadrightarrow: arrow(math.arrow.r.twohead),
  texxleftharpoonup: arrow(math.harpoon.lt),
  texxrightharpoonup: arrow(math.harpoon.rt),
  texxleftharpoondown: arrow(math.harpoon.lb),
  texxrightharpoondown: arrow(math.harpoon.rb),
  texxleftrightharpoons: arrow(math.harpoons.ltrb),
  texxrightleftharpoons: arrow(math.harpoons.rtlb),
  texxtofrom: arrow(math.arrows.rl),
  texxmapsto: arrow(math.arrow.r.bar),
  texxlongequal: arrow(math.eq),
  // Environments
  texmatrix: math.mat.with(delim: none),
  texpmatrix: math.mat.with(delim: "("),
  texbmatrix: math.mat.with(delim: "["),
  texBmatrix: math.mat.with(delim: "{"),
  texvmatrix: math.mat.with(delim: "|"),
  texVmatrix: math.mat.with(delim: "||"),
  texsmallmatrix: (..rows) => math.inline(math.mat(delim: none, column-gap: 0.3em, row-gap: 0.15em, ..rows)),
  texcases: math.cases,
  texrcases: math.cases.with(reverse: true),
  texdcases: (..rows) => math.cases(..rows.pos().map(math.display)),
  texdrcases: (..rows) => math.cases(reverse: true, ..rows.pos().map(math.display)),
  // Lines aligned at `&`, as one part of a formula.
  texaligned: (..rows) => math.mat(delim: none, row-gap: 0.6em, ..rows.pos().map(row => row.map(math.display))),
  // Rows of cells. The first one holds the columns, such as `lc|r`, and the rows
  // that follow a line.
  texarray: ((columns, lines), ..rows) => {
    let sides = columns.clusters().filter(c => c != "|")
    let rows = rows.pos()
    let count = calc.max(sides.len(), ..rows.map(row => row.len()))
    // A line at the edge of a matrix is not possible.
    let inside(places, end) = places.filter(place => place > 0 and place < end)
    let bars = columns.split("|").map(part => part.len())
    let bars = range(1, bars.len()).map(i => bars.slice(0, i).sum())
    let rules = lines.split(" ").filter(y => y != "").map(int)
    let cell(x, it) = {
      let side = sides.at(x, default: "c")
      if side == "l" { $&#it$.body } else if side == "r" { $#it&$.body } else { it }
    }
    math.mat(
      delim: none,
      augment: (hline: inside(rules, rows.len()), vline: inside(bars, count), stroke: 0.05em),
      ..rows.map(row => row.enumerate().map(((x, it)) => cell(x, it))),
    )
  },
  // Symbols that Typst does not have. A bar opens nothing and closes nothing.
  texbar: math.class("normal", math.bar.v),
  texdoublebar: math.class("normal", math.bar.v.double),
  texlvert: math.class("opening", "|"),
  texrvert: math.class("closing", "|"),
  texlVert: math.class("opening", math.bar.v.double),
  texrVert: math.class("closing", math.bar.v.double),
  texcolon: math.class("punctuation", math.colon),
  texngeqq: canceled("\u{2267}"),
  texnleqslant: canceled(math.lt.eq.slant),
  texnleqq: canceled("\u{2266}"),
  texnsubseteqq: canceled("\u{2AC5}"),
  texnsupseteqq: canceled("\u{2AC6}"),
  texargmax: operator-with-limits("arg\u{2009}max"),
  texargmin: operator-with-limits("arg\u{2009}min"),
  texplim: operator-with-limits("plim"),
  texoparctg: operator("arctg"),
  texoparcctg: operator("arcctg"),
  texopcosec: operator("cosec"),
  texopcotg: operator("cotg"),
  texopch: operator("ch"),
  texopcth: operator("cth"),
  texopsh: operator("sh"),
  texopth: operator("th"),
  texinjlim: operator-with-limits("inj\u{2009}lim"),
  texprojlim: operator-with-limits("proj\u{2009}lim"),
  texsmallint: math.inline(math.integral),
  texthickapprox: math.bold(math.approx),
  texthicksim: math.bold(math.tilde.op),
)

// Look of the formulas: the `math` setting. Gives the function that writes one,
// and the one that applies to the document. The size and the color are set
// around each formula: inside, a formula in a box would take them again.
#let formulas(settings) = {
  let numbering = settings.at("numbering", default: false)
  let numbering = if is-false(numbering) { none } else if is-true(numbering) { "(1)" } else { numbering }
  let options = (:)
  if "size" in settings { options.size = to-length(settings.size) }
  if "color" in settings { options.fill = rgb(settings.color) }
  let fonts = settings.at("font", default: ())
  let fonts = if type(fonts) == array { fonts } else { (fonts,) }

  let formula(block: false, tag: none, code, source) = {
    let body = eval(code, mode: "math", scope: scope)
    let equation = if block and tag != none {
      // `\tag` replaces the number, and is not counted.
      let uncount = counter(math.equation).update(n => n - 1)
      math.equation(block: true, alt: source, numbering: _ => [(#tag)], body + uncount)
    } else {
      math.equation(block: block, alt: source, body)
    }
    if options == (:) { equation } else { text(..options, equation) }
  }
  let rules(body) = {
    set math.equation(numbering: numbering)
    show math.equation: set text(font: (..fonts, "New Computer Modern Math"))
    // The vertical part would move the formula down the page.
    show math.equation.where(block: true): set align(read-align(settings.at("align", default: "center")).x)
    body
  }
  (formula, rules)
}
