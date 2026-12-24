//! Formulas.

use super::*;
use crate::math;

impl TypstWriter<'_, '_> {
    /// Formula, in the text or on its own line. One that cannot be read is shown
    /// as it is written.
    pub(super) fn math(&mut self, latex: &str, display: bool) {
        // A heading and a link stay on their line.
        let block = display && !self.in_heading && !self.in_link;
        // Read again by the bookmarks and by screen readers.
        let source = latex.split_whitespace().collect::<Vec<_>>().join(" ");
        if source.is_empty() {
            let mark = if display { "$$" } else { "$" };
            self.push_text(&format!("{mark}{latex}{mark}"));
            return;
        }
        match math::convert(latex) {
            Ok(formula) => {
                let tag = formula.tag.filter(|_| block);
                let tag = tag.map_or_else(String::new, |tag| {
                    format!("tag: \"{}\", ", escape_string(&tag))
                });
                self.out.push_str(&format!(
                    "#md2pdf-math(block: {block}, {tag}\"{}\", \"{}\");",
                    escape_string(&formula.code),
                    escape_string(&source)
                ));
            }
            Err(problem) => {
                self.warn(format!("formula shown as written: {problem}"));
                let code = latex.trim().replace("\r\n", "\n").replace(is_newline, "\n");
                if block && code.contains('\n') {
                    // Written on one line: a list indents those of its items.
                    let code = escape_string(&code).replace('\n', "\\n");
                    self.out
                        .push_str(&format!("#raw(block: true, lang: \"latex\", \"{code}\");"));
                } else {
                    self.raw_inline(&code);
                }
            }
        }
    }
}
