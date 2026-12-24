//! Measures blocks in the real layout.
//!
//! The width of a table or code block depends on the style (font, margins, page
//! size). The document is therefore compiled once with one probe per block,
//! then converted again using the measurements.
//!
//! Probes also tell which references have no number, and which lists are empty.

use typst::foundations::{Label, Value};
use typst::introspection::{Introspector, MetadataElem};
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
const HELPERS: &str = r#"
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
  let tall(content, w, h) = measure(content, width: w).height > h / 2
  // A code block is too wide if its lines wrap.
  let code-probe(content) = {
    let wrapped = measure(content, width: w).height
    (wrapped > measure(content, width: 100 * w).height + 0.1pt, false, false)
  }
  // A table is too wide if its longest words do not fit.
  let table-probe(words, content) = {
    (md2pdf-min-widths(words).sum() > w, tall(content, w, h), tall(content, lw, lh))
  }
  // A reference finds no number, or a list nothing.
  let missing-probe(is-missing) = (false, false, false, is-missing)
"#;

/// Markup appended to the document to measure its blocks.
pub fn probe_markup(probes: &[String]) -> String {
    format!(
        "\n\n#context {{{HELPERS}  [#metadata((\n{}))<{LABEL}>]\n}}\n",
        probes.iter().map(|p| format!("{p},\n")).collect::<String>()
    )
}

/// Reads the measurements of a document compiled with its probes.
pub fn read(doc: &PagedDocument) -> Vec<BlockLayout> {
    let Some(label) = Label::new(PicoStr::intern(LABEL)) else {
        return Vec::new();
    };
    let Ok(content) = doc.introspector().query_label(label).cloned() else {
        return Vec::new();
    };
    let Some(Value::Array(blocks)) = content.to_packed::<MetadataElem>().map(|m| m.value.clone())
    else {
        return Vec::new();
    };
    let flag = |v: Option<&Value>| matches!(v, Some(Value::Bool(true)));
    blocks
        .iter()
        .map(|block| match block {
            Value::Array(b) => BlockLayout {
                wide: flag(b.as_slice().first()),
                tall: flag(b.as_slice().get(1)),
                tall_landscape: flag(b.as_slice().get(2)),
                missing: flag(b.as_slice().get(3)),
            },
            _ => BlockLayout::default(),
        })
        .collect()
}
