//! Code, in the text and in blocks.

use super::*;

impl<'e> TypstWriter<'_, 'e> {
    /// Inline raw text. Two backticks are an empty text in Typst, and after
    /// three the first word is a language: code that holds a backtick is given
    /// as a string.
    pub(super) fn raw_inline(&mut self, code: &str) {
        let code = code.replace(is_newline, " ");
        self.out
            .push_str(&if code.is_empty() || code.contains('`') {
                raw_call(&code)
            } else {
                format!("`{code}`")
            });
    }

    /// Raw code block, with an optional language.
    pub(super) fn code_block(&mut self, it: &mut Events<'e>, info: &str) {
        let code = code_text(it);
        self.write_code(&code, info);
    }

    pub(super) fn write_code(&mut self, code: &str, info: &str) {
        // Typst knows more line breaks than Markdown.
        let code = code.replace("\r\n", "\n").replace(is_newline, "\n");
        let lang = sanitize_lang(info);
        let fence = fence_for(&code, 3);
        let newline = if code.ends_with('\n') { "" } else { "\n" };
        let markup = format!("{fence}{lang}\n{code}{newline}{fence}");
        // Probe: same line lengths, but with spaces everywhere so that any line
        // that is too long wraps.
        let pattern: Vec<String> = code
            .lines()
            .map(|line| {
                let n = line.chars().count();
                let mut text = "x ".repeat(n / 2);
                text.push_str(if n % 2 == 0 { "" } else { "x" });
                text.trim_end().to_string()
            })
            .collect();
        let layout = self.measure(format!(
            "code-probe(raw(block: true, \"{}\"))",
            pattern.join("\\n")
        ));
        self.orient(layout.wide);
        self.sep();
        self.out.push_str(&markup);
        self.pending_sep = true;
    }
}

/// Text of a code block. Consumes up to its end.
pub(super) fn code_text(it: &mut Events) -> String {
    it.take_content()
        .iter()
        .filter_map(|(event, _)| match event {
            Event::Text(text) => Some(&**text),
            _ => None,
        })
        .collect()
}

/// Raw text given as a string. The semicolon ends the call: what follows is not
/// code.
pub(super) fn raw_call(code: &str) -> String {
    format!("#raw(\"{}\");", escape_string(code))
}

/// Raw delimiter (backticks) longer than any run in the content.
pub(super) fn fence_for(content: &str, min: usize) -> String {
    let mut max_run = 0;
    let mut run = 0;
    for ch in content.chars() {
        if ch == '`' {
            run += 1;
            max_run = max_run.max(run);
        } else {
            run = 0;
        }
    }
    let n = (max_run + 1).max(min).max(1); // at least `min` backticks
    "`".repeat(n)
}

/// Plain language name, `[A-Za-z][A-Za-z0-9-]*`, that starts the info string:
/// `rust` for `rust,ignore` or `{.rust}`. Typst would add any other to the code.
pub(super) fn sanitize_lang(info: &str) -> String {
    let name = info.trim_start_matches(['{', '.', ' ']);
    if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return String::new();
    }
    name.chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect()
}
