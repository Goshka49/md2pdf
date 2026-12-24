//! Look of the lists.

use crate::meta::Metadata;
use crate::settings::Kind::{self, *};

/// Settings key.
pub const KEY: &str = "lists";

/// What the setting accepts.
pub const KIND: Kind = Any;

/// Typst rules, applied after those of the template and before `--style`.
pub fn rules(_meta: &Metadata) -> String {
    String::new()
}
