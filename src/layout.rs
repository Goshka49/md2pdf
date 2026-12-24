//! Measures blocks in the real layout.
//!
//! The width of a table or code block depends on the style (font, margins, page
//! size). The blocks are therefore laid out once, each one in a probe, then the
//! document is converted again using the measurements.
//!
//! Probes also tell which references have no number, and which lists are empty:
//! these ones, and the blocks that show something from elsewhere in the
//! document, need the whole document.

use typst::foundations::{Label, Selector, Value};
use typst::introspection::{Introspector, MetadataElem};
use typst::syntax::{parse_code, SyntaxKind, SyntaxNode};
use typst::utils::PicoStr;
use typst_layout::PagedDocument;

/// What a probe tells: the room taken by a block, or whether a reference or a
/// list shows something.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BlockLayout {
    /// Too wide for a portrait page.
    pub wide: bool,
    /// Too tall, in portrait, to be kept in one piece.
    pub tall: bool,
    /// Too tall, in landscape, to be kept in one piece.
    pub tall_landscape: bool,
    /// Reference to an element without a number, or empty list.
    pub missing: bool,
}

const LABEL: &str = "md2pdf-layout";

/// Typst functions of the probes. Beyond half a page, a table may be split:
/// keeping it whole would leave a large gap.
///
/// Each probe is on its own, so that `--watch` only measures those that change.
const HELPERS: &str = r#"
#let md2pdf-probe(run) = context {
  let margin-of(side) = {
    let m = page.margin
    if type(m) == dictionary {
      let other = if side == "left" { "inside" } else { "outside" }
      m = m.at(side, default: m.at(other, default: m.at("rest", default: auto)))
    }
    if m == auto { return 2.5 / 21 * calc.min(page.width, page.height) }
    let total = if side in ("left", "right") { page.width } else { page.height }
    let m = m + 0%
    m.length.to-absolute() + m.ratio * total
  }
  let sides = margin-of("left") + margin-of("right")
  let ends = margin-of("top") + margin-of("bottom")
  let (w, h) = (page.width - sides, page.height - ends)
  let (lw, lh) = (page.height - sides, page.width - ends)
  let height(content, w) = measure(content, width: w).height
  // A code block is too wide if its lines wrap.
  let code-probe(content) = {
    let wrapped = height(content, w)
    (wrapped > height(content, 100 * w) + 0.1pt, false, false)
  }
  // A table is too wide if its longest words do not fit.
  let table-probe(words, content) = {
    let tall(w, h) = height(content, w) > h / 2
    (md2pdf-min-widths(words).sum() > w, tall(w, h), tall(lw, lh))
  }
  // A reference finds no number, or a list nothing.
  let missing-probe(is-missing) = (false, false, false, is-missing)
  [#metadata(run(table-probe, code-probe, missing-probe, w, lw))<md2pdf-layout>]
}
"#;

/// Markup appended to the document to measure its blocks.
pub fn probe_markup<'p>(probes: impl Iterator<Item = &'p str>) -> String {
    let calls = probes.map(|probe| {
        format!("#md2pdf-probe((table-probe, code-probe, missing-probe, w, lw) => {probe})\n\n")
    });
    format!("\n\n{HELPERS}\n{}", calls.collect::<String>())
}

/// Whether a probe gives the same measurement without the rest of the document.
/// All that it calls is known: nothing there has a number, leads to another place
/// or looks for one.
pub fn is_alone(probe: &str) -> bool {
    /// Functions, or what comes before the first dot.
    const KNOWN: &[&str] = &[
        "align",
        "block",
        "box",
        "bytes",
        "calc",
        "code-probe",
        "emph",
        "enum",
        "h",
        "highlight",
        "image",
        "layout",
        "line",
        "linebreak",
        "link",
        "list",
        "md2pdf-diagram",
        "md2pdf-kbd",
        "md2pdf-math",
        "quote",
        "raw",
        "rgb",
        "strike",
        "strong",
        "sub",
        "super",
        "table",
        "table-probe",
        "terms",
        "text",
        "underline",
    ];
    fn known(node: &SyntaxNode) -> bool {
        use SyntaxKind::*;
        let own = match node.kind() {
            FuncCall => {
                let mut callee = node.children().next();
                while let Some(access) = callee.filter(|callee| callee.kind() == FieldAccess) {
                    callee = access.children().next();
                }
                let name = callee.map_or("", |callee| callee.leaf_text());
                // A formula on its own line can have a number.
                let named = node.children().flat_map(|args| args.children());
                let numbered = name == "md2pdf-math"
                    && named.filter(|arg| arg.kind() == Named).any(|arg| {
                        arg.children()
                            .last()
                            .is_some_and(|v| v.leaf_text() == "true")
                    });
                // `(a * b).to-absolute()`
                let value = callee.is_some_and(|callee| callee.kind() == Parenthesized);
                value || (KNOWN.contains(&name) && !numbered)
            }
            Label | Ref | Heading | Contextual | SetRule | ShowRule | LetBinding | ModuleImport
            | ModuleInclude | Error => false,
            _ => true,
        };
        own && node.children().all(known)
    }
    known(&parse_code(probe))
}

/// Reads the measurements of a document compiled with its probes.
pub fn read(doc: &PagedDocument) -> Vec<BlockLayout> {
    let Some(label) = Label::new(PicoStr::intern(LABEL)) else {
        return Vec::new();
    };
    let probes = doc.introspector().query(&Selector::Label(label));
    let flag = |v: Option<&Value>| matches!(v, Some(Value::Bool(true)));
    probes
        .iter()
        .map(
            |probe| match probe.to_packed::<MetadataElem>().map(|m| &m.value) {
                Some(Value::Array(b)) => BlockLayout {
                    wide: flag(b.as_slice().first()),
                    tall: flag(b.as_slice().get(1)),
                    tall_landscape: flag(b.as_slice().get(2)),
                    missing: flag(b.as_slice().get(3)),
                },
                _ => BlockLayout::default(),
            },
        )
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_without_a_reference_is_measured_alone() {
        for probe in [
            r#"table-probe((([*a*], [#raw("x");]),), table(columns: 1, table.header([a]), [\#b #emph[c];]))"#,
            r#"table-probe((), table(columns: 1, [#link("https://a.b")[c] #md2pdf-math(block: false, "x", "x");]))"#,
            r#"code-probe(raw(block: true, "x x\nx #footnote[a] <b>"))"#,
            "((900 / 16 * 1em).to-absolute() > 1.6 * w and lw > w, false, false)",
        ] {
            assert!(is_alone(probe), "{probe}");
        }
        assert!(!is_alone("missing-probe(md2pdf-is-missing(\"a\"))"));
        for cell in [
            "#md2pdf-ref(\"a\")[b]",
            "#link(label(\"a\"))[b]",
            "#footnote[a]",
            "a <b>",
            "@a",
            "#[#metadata(none)<a>]",
            "#figure([], caption: [a])",
            "#md2pdf-math(block: true, \"x\", \"x\");",
            "#list([a #cite(<b>)])",
            "#context 1",
            "#heading[a]",
            "#something-new[a]",
        ] {
            let probe = format!("table-probe((), table(columns: 1, [{cell}]))");
            assert!(!is_alone(&probe), "{probe}");
        }
    }
}
