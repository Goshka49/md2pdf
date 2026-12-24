//! Mermaid diagrams.

use crate::meta::Metadata;
use crate::settings::Kind;

/// What the `mermaid` setting accepts.
pub const KIND: Kind = Kind::Flag;

/// Look of the diagrams.
#[derive(Debug, Clone, Default)]
pub struct Options {}

impl Options {
    pub fn read(_meta: &Metadata) -> Self {
        Self::default()
    }
}

/// Typst code that the diagrams need, before the template.
pub fn head(_meta: &Metadata) -> String {
    String::new()
}
