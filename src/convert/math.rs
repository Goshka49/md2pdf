//! Formulas.

use super::*;

impl TypstWriter<'_, '_> {
    pub(super) fn math(&mut self, latex: &str, display: bool) {
        let mark = if display { "$$" } else { "$" };
        self.push_text(&format!("{mark}{latex}{mark}"));
    }
}
