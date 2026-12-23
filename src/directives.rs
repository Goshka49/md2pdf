//! Repères de mise en page, écrits en commentaires HTML.
//!
//! `<!-- saut-de-page -->`, `<!-- paysage -->` … `<!-- /paysage -->` et
//! `<!-- portrait -->` … `<!-- /portrait -->`. Un commentaire est invisible
//! dans les autres outils (forge Git, éditeurs) : le document y reste propre.

/// Orientation imposée à une partie du document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zone {
    Paysage,
    Portrait,
}

impl Zone {
    pub fn name(self) -> &'static str {
        match self {
            Zone::Paysage => "paysage",
            Zone::Portrait => "portrait",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Directive {
    Open(Zone),
    Close(Zone),
    PageBreak,
}

/// Reconnaît un repère. Tout autre commentaire retourne `None`.
pub fn parse(html: &str) -> Option<Directive> {
    let name = html
        .trim()
        .strip_prefix("<!--")?
        .strip_suffix("-->")?
        .trim()
        .to_lowercase();
    match name.as_str() {
        "saut-de-page" => Some(Directive::PageBreak),
        "paysage" => Some(Directive::Open(Zone::Paysage)),
        "/paysage" => Some(Directive::Close(Zone::Paysage)),
        "portrait" => Some(Directive::Open(Zone::Portrait)),
        "/portrait" => Some(Directive::Close(Zone::Portrait)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_are_recognized() {
        assert_eq!(
            parse("<!-- paysage -->\n"),
            Some(Directive::Open(Zone::Paysage))
        );
        assert_eq!(
            parse("<!--/Portrait-->"),
            Some(Directive::Close(Zone::Portrait))
        );
        assert_eq!(parse("<!-- saut-de-page -->"), Some(Directive::PageBreak));
    }

    #[test]
    fn other_comments_are_not_markers() {
        assert_eq!(parse("<!-- à revoir : paysage -->"), None);
        assert_eq!(parse("<div>"), None);
    }
}
