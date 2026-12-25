//! Escaping of Typst markup.

/// Whether Typst ends a line at this character.
pub fn is_newline(c: char) -> bool {
    matches!(
        c,
        '\n' | '\x0b' | '\x0c' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

/// Escapes text for a Typst markup context.
///
/// `#`, `*`, `_`, `` ` ``, `$`, `\`, `<`, `>`, `@`, `~`, `[`, `]` are escaped
/// everywhere; `+`, `-`, `=`, `/` and `1.` only at the start of a line, where
/// they would open a list, a heading or a comment. Brackets would open or close
/// content blocks (`#quote[...]`).
///
/// Typst shorthands are neutralized too: `//` (comment), `--` and `---`
/// (dashes), `...` (ellipsis), `-?` (soft hyphen) and `-1` (minus sign). Text
/// comes out as written, but for NUL, which surrounds the line numbers in the
/// markup being written.
pub fn escape_text(s: &str) -> String {
    const ALWAYS: &[char] = &['#', '*', '_', '`', '$', '\\', '<', '>', '@', '~', '[', ']'];
    const LINE_START: &[char] = &['+', '-', '=', '/'];

    let mut out = String::with_capacity(s.len());
    let mut at_line_start = true;
    let mut number_at_line_start = false;
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        let ch = visible(ch);
        let next = chars.peek().copied();
        let shorthand = match ch {
            '/' => next == Some('/'),
            '-' => next.is_some_and(|n| n == '-' || n == '?' || n.is_numeric()),
            '.' => next == Some('.') || number_at_line_start,
            _ => false,
        };
        if ALWAYS.contains(&ch) || shorthand || (at_line_start && LINE_START.contains(&ch)) {
            out.push('\\');
        }
        out.push(ch);
        number_at_line_start = ch.is_ascii_digit() && (at_line_start || number_at_line_start);
        at_line_start = is_newline(ch) || (at_line_start && (ch == ' ' || ch == '\t'));
    }
    out
}

/// Replaces NUL, as Markdown does.
fn visible(c: char) -> char {
    match c {
        '\0' => '\u{fffd}',
        c => c,
    }
}

/// Escapes text for a Typst string literal `"..."`.
pub fn escape_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' | '\\' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(visible(ch)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_text_escapes_all_markup_chars() {
        let specials = ['#', '*', '_', '`', '$', '\\', '<', '>', '@', '~'];
        let input = "a*b_c#d<e>f`$\\@~";
        let expected: String = input
            .chars()
            .map(|c| {
                if specials.contains(&c) {
                    format!("\\{c}")
                } else {
                    c.to_string()
                }
            })
            .collect();
        assert_eq!(escape_text(input), expected);
    }

    #[test]
    fn escape_text_escapes_line_leading_list_chars() {
        assert_eq!(
            escape_text("- pas\n+ deux\n/ trois\n= quatre\nnormal - tiret"),
            "\\- pas\n\\+ deux\n\\/ trois\n\\= quatre\nnormal - tiret"
        );
    }

    #[test]
    fn escape_text_neutralizes_typst_shorthands() {
        assert_eq!(
            escape_text("a // b --opt ... x -1 -? c-d"),
            "a \\// b \\--opt \\.\\.. x \\-1 \\-? c-d"
        );
        assert_eq!(escape_text("2024. Une année"), "2024\\. Une année");
    }

    #[test]
    fn escape_text_line_start_after_spaces() {
        assert_eq!(escape_text("   - item"), "   \\- item");
    }

    #[test]
    fn escape_text_preserves_unicode() {
        assert_eq!(escape_text("éàœ Ç dupont"), "éàœ Ç dupont");
    }

    #[test]
    fn escape_text_escapes_brackets() {
        // `]` would close a Typst content block (#quote[...], #link(...)[...]).
        assert_eq!(
            escape_text("crochet ] et [ ouvrant"),
            "crochet \\] et \\[ ouvrant"
        );
    }

    #[test]
    fn escape_string_escapes_quotes_and_backslashes() {
        assert_eq!(escape_string("a\"b\\c"), "a\\\"b\\\\c");
    }

    #[test]
    fn escape_string_leaves_other_chars() {
        assert_eq!(escape_string("img/foo bar.png"), "img/foo bar.png");
    }

    #[test]
    fn escape_replaces_nul() {
        assert_eq!(escape_text("a\0b"), "a\u{fffd}b");
        assert_eq!(escape_string("a\0b"), "a\u{fffd}b");
    }
}
