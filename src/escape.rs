//! Échappement du markup Typst.

/// Échappe un texte destiné au contexte markup Typst.
///
/// `#`, `*`, `_`, `` ` ``, `$`, `\`, `<`, `>`, `@`, `~`, `[`, `]` sont
/// échappés partout ; `+`, `-`, `=`, `/` seulement en début de ligne
/// (après espaces), où ils ouvriraient une liste, un titre ou un
/// commentaire. Les crochets ferment/ouvrent des blocs de contenu
/// (`#quote[...]`, `#link(...)[...]`).
pub fn escape_text(s: &str) -> String {
    const ALWAYS: &[char] = &['#', '*', '_', '`', '$', '\\', '<', '>', '@', '~', '[', ']'];
    const LINE_START: &[char] = &['+', '-', '=', '/'];

    let mut out = String::with_capacity(s.len());
    let mut at_line_start = true;
    for ch in s.chars() {
        if ALWAYS.contains(&ch) || (at_line_start && LINE_START.contains(&ch)) {
            out.push('\\');
            out.push(ch);
        } else {
            out.push(ch);
        }
        at_line_start = ch == '\n' || (at_line_start && (ch == ' ' || ch == '\t'));
    }
    out
}

/// Échappe un texte destiné à une chaîne littérale Typst `"..."`.
pub fn escape_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' | '\\' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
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
    fn escape_text_line_start_after_spaces() {
        assert_eq!(escape_text("   - item"), "   \\- item");
    }

    #[test]
    fn escape_text_preserves_unicode() {
        assert_eq!(escape_text("éàœ Ç dupont"), "éàœ Ç dupont");
    }

    #[test]
    fn escape_text_escapes_brackets() {
        // `]` fermerait un bloc de contenu typst (#quote[...], #link(...)[...]).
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
}
