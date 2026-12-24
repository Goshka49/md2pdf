//! LaTeX formulas.

use crate::meta::Metadata;
use crate::settings::{self, Kind};

/// What the `math` setting accepts.
pub const KIND: Kind = Kind::Flag;

/// Whether `$...$` is a formula.
pub fn is_enabled(meta: &Metadata) -> bool {
    !settings::is_false(meta.get("math"))
}

/// Typst code that the formulas need, before the template.
pub fn head(_meta: &Metadata) -> String {
    String::new()
}
