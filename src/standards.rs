//! PDF standards: archiving (PDF/A) and accessibility (PDF/UA).

use anyhow::Result;
use typst_pdf::PdfOptions;

use crate::meta::Metadata;
use crate::settings::Kind::{self, *};

/// What the `pdf-standard` setting accepts.
pub const KIND: Kind = Names;

/// Standards that the PDF has to follow.
#[derive(Debug, Clone, Default)]
pub struct Standards {}

impl Standards {
    /// Reads `--pdf-standard`, or else the settings. `heading` is the title that
    /// stays in the text, if any.
    pub fn read(
        _args: &[String],
        _meta: &Metadata,
        _heading: Option<&str>,
        _warnings: &mut Vec<String>,
    ) -> Result<Self> {
        Ok(Self {})
    }

    /// Whether at least one standard is asked for: the PDF is then checked by
    /// `--dry-run` too.
    pub fn is_set(&self) -> bool {
        false
    }

    /// Options of the PDF.
    pub fn options(&self) -> PdfOptions {
        PdfOptions::default()
    }
}

/// Clearer text for a message of the PDF export, for a person who writes
/// Markdown: `(message, hints)`. `None` keeps the ones of Typst.
pub fn reword(_message: &str) -> Option<(String, Vec<String>)> {
    None
}
