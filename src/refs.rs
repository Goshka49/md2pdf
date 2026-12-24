//! References to figures, tables, sections and equations, and their lists.

use crate::meta::Metadata;
use crate::settings::Kind;

/// What the `figures` setting accepts.
pub const KIND: Kind = Kind::Flag;

/// Typst code that the references need, before the template.
pub fn head(_meta: &Metadata) -> String {
    String::new()
}
