//! Layout markers, written as HTML comments.
//!
//! `<!-- page-break -->`, `<!-- landscape -->` … `<!-- /landscape -->` and
//! `<!-- portrait -->` … `<!-- /portrait -->`. A comment is invisible in other
//! tools (Git hosting, editors), so the document stays clean there.

/// Orientation forced on part of the document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zone {
    Landscape,
    Portrait,
}

impl Zone {
    pub fn name(self) -> &'static str {
        match self {
            Zone::Landscape => "landscape",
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

impl std::fmt::Display for Directive {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Directive::PageBreak => write!(f, "<!-- page-break -->"),
            Directive::Open(zone) => write!(f, "<!-- {} -->", zone.name()),
            Directive::Close(zone) => write!(f, "<!-- /{} -->", zone.name()),
        }
    }
}

/// Recognizes a marker. Any other comment returns `None`.
pub fn parse(html: &str) -> Option<Directive> {
    let name = html
        .trim()
        .strip_prefix("<!--")?
        .strip_suffix("-->")?
        .trim()
        .to_lowercase();
    match name.as_str() {
        "page-break" => Some(Directive::PageBreak),
        "landscape" => Some(Directive::Open(Zone::Landscape)),
        "/landscape" => Some(Directive::Close(Zone::Landscape)),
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
            parse("<!-- landscape -->\n"),
            Some(Directive::Open(Zone::Landscape))
        );
        assert_eq!(
            parse("<!--/Portrait-->"),
            Some(Directive::Close(Zone::Portrait))
        );
        assert_eq!(parse("<!-- page-break -->"), Some(Directive::PageBreak));
    }

    #[test]
    fn other_comments_are_not_markers() {
        assert_eq!(parse("<!-- to review: landscape -->"), None);
        assert_eq!(parse("<div>"), None);
    }
}
