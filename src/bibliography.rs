//! Citations and list of sources.

use anyhow::Result;

use crate::access::Access;
use crate::meta::{Metadata, Value};
use crate::settings::Kind::{self, *};

/// Settings key.
pub const KEY: &str = "bibliography";

/// What the setting accepts.
pub const KIND: Kind = Any;

/// Paths written in the setting, which are made absolute and checked.
pub fn paths(_value: &mut Value) -> Vec<&mut String> {
    Vec::new()
}

/// What the converter needs to know: the sources that can be cited.
#[derive(Debug, Clone, Default)]
pub struct Options {}

impl Options {
    /// Reads the files of the setting, whose paths are absolute.
    pub fn read(_meta: &Metadata, _access: &Access, _warnings: &mut Vec<String>) -> Result<Self> {
        Ok(Self {})
    }
}

/// Typst code that the citations need, before the template.
pub fn head(_meta: &Metadata) -> String {
    String::new()
}
