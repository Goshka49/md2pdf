//! LaTeX formulas.

use crate::escape::escape_text;
use crate::meta::{Metadata, Value};
use crate::settings::{self, Kind};

mod latex;

pub use latex::convert;

/// What the `math` setting accepts: `true`, `false` or the look of the formulas.
pub const KIND: Kind = Kind::OrFlag(&Kind::Group(&[
    ("font", Kind::Fonts),
    ("size", Kind::Size),
    ("color", Kind::Color),
    ("align", Kind::Align),
    ("numbering", Kind::Numbering),
]));

/// Whether `$...$` is a formula.
pub fn is_enabled(meta: &Metadata) -> bool {
    !settings::is_false(meta.get("math"))
}

/// Typst code that the formulas need, before the template.
pub fn head(meta: &Metadata) -> String {
    if !is_enabled(meta) {
        return String::new();
    }
    let set = |(_, value): &(String, Value)| *value != Value::Null;
    let look = match meta.get("math") {
        Some(Value::Map(look)) => look.iter().filter(|entry| set(entry)).cloned().collect(),
        _ => Vec::new(),
    };
    let look = Metadata(look).to_typst(&mut |text| escape_text(text));
    format!(
        "#import \"/@md2pdf/math.typ\": formulas\n\
         #let (md2pdf-math, md2pdf-math-rules) = formulas({look})\n\
         #show: md2pdf-math-rules\n"
    )
}
