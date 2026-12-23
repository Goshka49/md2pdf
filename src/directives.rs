//! Blocs `::: nom` … `:::` (syntaxe « fenced div » de Pandoc).
//!
//! pulldown-cmark ne connaît pas cette syntaxe. Les lignes `:::` sont donc
//! remplacées, avant l'analyse, par des commentaires HTML que le convertisseur
//! reconnaît : le document reste analysé en une seule passe, et les notes ou
//! liens de référence fonctionnent à travers les blocs.

const PREFIX: &str = "<!--md2pdf:";
const SUFFIX: &str = "-->";

/// Ouverture ou fermeture d'un bloc `:::`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Directive {
    /// Ouverture, avec les classes déclarées.
    Open(Vec<String>),
    Close,
}

/// Remplace les lignes `:::` situées hors des blocs de code.
pub fn mark(markdown: &str) -> String {
    let mut out = String::with_capacity(markdown.len());
    let mut fence: Option<(char, usize)> = None;
    for line in markdown.split_inclusive('\n') {
        let content = line.trim_end_matches(['\n', '\r']);
        let trimmed = content.trim_start();
        if let Some((ch, len)) = fence {
            let run = trimmed.chars().take_while(|c| *c == ch).count();
            if run >= len && trimmed[run..].trim().is_empty() {
                fence = None;
            }
            out.push_str(line);
            continue;
        }
        if let Some(open) = fence_open(trimmed) {
            fence = Some(open);
            out.push_str(line);
            continue;
        }
        let indent = content.len() - trimmed.len();
        match parse(trimmed).filter(|_| indent <= 3) {
            Some(directive) => {
                out.push_str(PREFIX);
                match directive {
                    Directive::Open(classes) => {
                        out.push_str("open ");
                        out.push_str(&classes.join(" "));
                    }
                    Directive::Close => out.push_str("close"),
                }
                out.push_str(SUFFIX);
                out.push_str(&line[content.len()..]);
            }
            None => out.push_str(line),
        }
    }
    out
}

/// Relit un commentaire produit par [`mark`].
pub fn from_html(html: &str) -> Option<Directive> {
    let inner = html.trim().strip_prefix(PREFIX)?.strip_suffix(SUFFIX)?;
    if inner == "close" {
        return Some(Directive::Close);
    }
    let classes = inner.strip_prefix("open ")?;
    Some(Directive::Open(
        classes.split_whitespace().map(str::to_string).collect(),
    ))
}

fn fence_open(line: &str) -> Option<(char, usize)> {
    let ch = line.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let len = line.chars().take_while(|c| *c == ch).count();
    // Une ligne comme ```` ```code``` ```` est du code en ligne.
    if len < 3 || (ch == '`' && line[len..].contains('`')) {
        return None;
    }
    Some((ch, len))
}

fn parse(line: &str) -> Option<Directive> {
    if !line.starts_with(":::") {
        return None;
    }
    let rest = line.trim_start_matches(':').trim_end_matches(':').trim();
    if rest.is_empty() {
        return Some(Directive::Close);
    }
    let classes: Vec<String> = match rest.strip_prefix('{').and_then(|r| r.strip_suffix('}')) {
        Some(attrs) => attrs
            .split_whitespace()
            .filter_map(|a| a.strip_prefix('.'))
            .map(str::to_string)
            .collect(),
        None => vec![rest.to_string()],
    };
    let valid = |c: &String| {
        !c.is_empty()
            && c.chars()
                .all(|ch| ch.is_alphanumeric() || ch == '_' || ch == '-')
            && !c.contains("--")
    };
    classes
        .iter()
        .all(valid)
        .then_some(Directive::Open(classes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_marked_and_read_back() {
        let marked = mark("::: landscape\ntexte\n:::\n");
        let lines: Vec<&str> = marked.lines().collect();
        assert_eq!(
            from_html(lines[0]),
            Some(Directive::Open(vec!["landscape".into()]))
        );
        assert_eq!(lines[1], "texte");
        assert_eq!(from_html(lines[2]), Some(Directive::Close));
    }

    #[test]
    fn attribute_syntax_is_supported() {
        assert_eq!(
            parse("::: {.pb .autre}"),
            Some(Directive::Open(vec!["pb".into(), "autre".into()]))
        );
    }

    #[test]
    fn code_blocks_are_left_alone() {
        let md = "```\n::: pb\n:::\n```\n\n~~~~\n```\n::: pb\n~~~~\n";
        assert_eq!(mark(md), md);
    }

    #[test]
    fn free_text_after_colons_is_left_alone() {
        let md = "::: ceci n'est pas un bloc\n";
        assert_eq!(mark(md), md);
    }
}
