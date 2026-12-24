//! Layout markers, written as HTML comments.
//!
//! `<!-- page-break -->`, `<!-- landscape -->` … `<!-- /landscape -->` and
//! `<!-- portrait -->` … `<!-- /portrait -->`, `<!-- list-of-figures -->`,
//! `<!-- list-of-tables -->` and `<!-- bibliography -->`. A comment is invisible in other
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

/// List of what has a caption.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum List {
    Figures,
    Tables,
}

impl List {
    pub const ALL: [List; 2] = [List::Figures, List::Tables];

    pub fn name(self) -> &'static str {
        match self {
            List::Figures => "figures",
            List::Tables => "tables",
        }
    }

    /// Name of its marker, and of its title in the labels.
    pub fn marker(self) -> &'static str {
        match self {
            List::Figures => "list-of-figures",
            List::Tables => "list-of-tables",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Directive {
    Open(Zone),
    Close(Zone),
    PageBreak,
    List(List),
    /// List of the sources.
    Bibliography,
}

impl std::fmt::Display for Directive {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Directive::PageBreak => write!(f, "<!-- page-break -->"),
            Directive::List(list) => write!(f, "<!-- {} -->", list.marker()),
            Directive::Bibliography => write!(f, "<!-- bibliography -->"),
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
        "bibliography" => Some(Directive::Bibliography),
        "landscape" => Some(Directive::Open(Zone::Landscape)),
        "/landscape" => Some(Directive::Close(Zone::Landscape)),
        "portrait" => Some(Directive::Open(Zone::Portrait)),
        "/portrait" => Some(Directive::Close(Zone::Portrait)),
        name => List::ALL
            .into_iter()
            .find(|list| list.marker() == name)
            .map(Directive::List),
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
        assert_eq!(
            parse("<!-- bibliography -->"),
            Some(Directive::Bibliography)
        );
        assert_eq!(
            parse("<!-- list-of-tables -->"),
            Some(Directive::List(List::Tables))
        );
    }

    #[test]
    fn other_comments_are_not_markers() {
        assert_eq!(parse("<!-- to review: landscape -->"), None);
        assert_eq!(parse("<div>"), None);
    }
}
