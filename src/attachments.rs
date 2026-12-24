//! Files attached to the PDF.

use crate::meta::{Metadata, Value};
use crate::settings::Kind::{self, *};

/// Settings key.
pub const KEY: &str = "attachments";

/// What the setting accepts.
pub const KIND: Kind = Any;

/// Paths written in the setting, which are made absolute and checked.
pub fn paths(_value: &mut Value) -> Vec<&mut String> {
    Vec::new()
}

/// Typst code that attaches the files. It comes before the template.
pub fn head(_meta: &Metadata) -> String {
    String::new()
}
