//! Mermaid diagrams.

use super::*;

/// Whether the language of a code block is Mermaid.
pub(super) fn is_mermaid(info: &str) -> bool {
    sanitize_lang(info).eq_ignore_ascii_case("mermaid")
}

impl<'e> TypstWriter<'_, 'e> {
    /// Diagram. Consumes up to its end. `figure_caption` holds its caption.
    pub(super) fn mermaid(&mut self, it: &mut Events<'e>, info: &str) {
        self.figure_caption = None;
        self.code_block(it, info);
    }
}
