//! Files inside an office document, read within limits.

use std::collections::HashSet;
use std::io::Read;
use std::path::Path;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use roxmltree::{Document, ParsingOptions};

use super::xml::clean;

// Limits against corrupt or hostile files, far above those of a real model.

/// Largest office file.
pub(super) const MAX_FILE: u64 = 500 << 20;
/// Largest XML part. Its tree takes many times this size in memory.
pub(super) const MAX_XML: u64 = 32 << 20;
/// Largest image or font.
pub(super) const MAX_DATA: u64 = 50 << 20;
/// Content read from one file, once unzipped.
pub(super) const MAX_TOTAL: u64 = 300 << 20;
/// Parts read from one file.
pub(super) const MAX_PARTS: usize = 5000;
/// XML elements and texts read from one file. Those used again, such as the
/// header of each section, count each time.
pub(super) const MAX_NODES: usize = 2_000_000;
/// Nested XML elements, as in libxml2. Real documents stay below 60.
pub(super) const MAX_DEPTH: usize = 256;
/// Attributes of one XML element.
pub(super) const MAX_ATTRIBUTES: usize = 1000;
/// Columns of a table. Word stops at 63.
pub(super) const MAX_COLUMNS: usize = 100;
/// Name of a style or of a file, in bytes. Word stops at 253 characters.
pub(super) const MAX_NAME: usize = 1000;
/// Tab stops of a paragraph, as in Word.
pub(super) const MAX_TABS: usize = 64;
/// Colors of a gradient.
pub(super) const MAX_STOPS: usize = 64;
/// Pixels recolored in one file.
pub(super) const MAX_PIXELS: u64 = 100_000_000;
/// Pixels of an image, then of all those of one file.
pub(super) const MAX_IMAGE: u64 = 100_000_000;
pub(super) const MAX_IMAGES: u64 = 1_000_000_000;
/// EMF and WMF images converted in one file.
pub(super) const MAX_DRAWINGS: usize = 100;
/// Bytes written for them, and time taken. A small one can ask for a lot.
pub(super) const MAX_DRAWN: usize = 100 << 20;
pub(super) const MAX_DRAWING_TIME: Duration = Duration::from_secs(20);

/// Zip archive of an office document.
pub struct Package {
    archive: zip::ZipArchive<std::io::Cursor<Vec<u8>>>,
    /// Read so far.
    parts: usize,
    bytes: u64,
    nodes: usize,
    /// Why the file is refused, once it goes over a limit.
    pub(super) refused: Option<String>,
}

impl Package {
    pub(super) fn open(file: &Path) -> Result<Self> {
        let cannot_read = || format!("cannot read {}", file.display());
        let size = std::fs::metadata(file).with_context(cannot_read)?.len();
        if size > MAX_FILE {
            bail!(
                "{} is too large (more than {} MB)",
                file.display(),
                MAX_FILE >> 20
            );
        }
        let bytes = std::fs::read(file).with_context(cannot_read)?;
        Self::new(bytes).with_context(|| {
            format!(
                "{} is not a valid office document (or is password protected)",
                file.display()
            )
        })
    }

    pub(super) fn new(bytes: Vec<u8>) -> Result<Self> {
        Ok(Package {
            archive: zip::ZipArchive::new(std::io::Cursor::new(bytes))?,
            parts: 0,
            bytes: 0,
            nodes: 0,
            refused: None,
        })
    }

    /// Refuses the file. The first reason is the one shown.
    pub(super) fn refuse(&mut self, reason: String) {
        self.refused.get_or_insert(reason);
    }

    /// Image or font.
    pub(super) fn bytes(&mut self, path: &str) -> Option<Vec<u8>> {
        self.read(path, MAX_DATA)
    }

    /// XML part.
    pub(super) fn text(&mut self, path: &str) -> Option<String> {
        let data = self.read(path, MAX_XML)?;
        let text = String::from_utf8(data).ok()?;
        Some(text.trim_start_matches('\u{feff}').to_string())
    }

    pub(super) fn read(&mut self, path: &str, limit: u64) -> Option<Vec<u8>> {
        if self.refused.is_some() {
            return None;
        }
        let part = self.archive.by_name(path).ok()?;
        let left = MAX_TOTAL.saturating_sub(self.bytes);
        let mut data = Vec::new();
        // The size written in the archive can be wrong.
        let read = part.take(limit.min(left) + 1).read_to_end(&mut data);
        let size = data.len() as u64;
        self.parts += 1;
        self.bytes += size;
        if self.parts > MAX_PARTS {
            self.refuse(format!("it has too many parts (more than {MAX_PARTS})"));
        } else if size > limit {
            self.refuse(format!(
                "\"{}\" is too large (more than {} MB once unzipped)",
                clean(path),
                limit >> 20
            ));
        } else if size > left {
            self.refuse(format!(
                "its content is too large (more than {} MB once unzipped)",
                MAX_TOTAL >> 20
            ));
        }
        read.ok()?;
        self.refused.is_none().then_some(data)
    }

    /// Counts elements to read. False once the file is refused.
    pub(super) fn count(&mut self, nodes: usize) -> bool {
        self.nodes = self.nodes.saturating_add(nodes);
        if self.nodes > MAX_NODES {
            self.refuse(format!(
                "it is too complex (more than {MAX_NODES} elements)"
            ));
        }
        self.refused.is_none()
    }

    /// Parses a part. The rest of the program walks the tree with recursive
    /// functions, so its depth is checked here.
    pub(super) fn parse<'a>(&mut self, xml: &'a str) -> Result<Document<'a>> {
        if !is_reasonable(xml) {
            self.refuse("it has an element with too many attributes".to_string());
            bail!("too many attributes");
        }
        let options = ParsingOptions {
            // One more, to tell a full document from one over the limit.
            nodes_limit: (MAX_NODES.saturating_sub(self.nodes) + 1) as u32,
            ..Default::default()
        };
        let doc = match Document::parse_with_options(xml, options) {
            Ok(doc) => doc,
            Err(error) => {
                if matches!(error, roxmltree::Error::NodesLimitReached) {
                    self.count(MAX_NODES + 1);
                }
                return Err(error.into());
            }
        };
        self.count(doc.root().descendants().len());
        if is_deeper(&doc, MAX_DEPTH) {
            self.refuse(format!(
                "its elements are nested too deeply (more than {MAX_DEPTH} levels)"
            ));
            bail!("nested too deeply");
        }
        Ok(doc)
    }
}

/// False when the attributes would take the XML parser too much time or memory:
/// it compares those of an element with each other, and copies the namespaces
/// of an element to those inside that declare their own.
pub(super) fn is_reasonable(xml: &str) -> bool {
    // Spaces can follow the sign.
    let is_quoted = |value: &&str| value.trim_start().starts_with(['"', '\'']);
    let attributes = |tag: &str| tag.split('=').skip(1).filter(is_quoted).count();
    if xml.split('<').any(|tag| attributes(tag) > MAX_ATTRIBUTES) {
        return false;
    }
    let mut names = HashSet::new();
    let mut count = 0;
    for (at, _) in xml.match_indices("xmlns") {
        let rest = &xml[at..];
        names.insert(rest.split(['=', ' ', '>']).next());
        count += 1;
        if names.len() * count > 20_000_000 {
            return false;
        }
    }
    true
}

/// Compares the depth of a tree with a limit, without recursion.
pub(super) fn is_deeper(doc: &Document, limit: usize) -> bool {
    let mut depth = 0;
    let mut node = doc.root();
    loop {
        if let Some(child) = node.first_child() {
            node = child;
            depth += 1;
            if depth > limit {
                return true;
            }
            continue;
        }
        while node.next_sibling().is_none() {
            let Some(parent) = node.parent() else {
                return false;
            };
            node = parent;
            depth -= 1;
        }
        if let Some(next) = node.next_sibling() {
            node = next;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn package(size: usize) -> Package {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        zip.start_file("a", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&vec![b' '; size]).unwrap();
        Package::new(zip.finish().unwrap().into_inner()).unwrap()
    }

    #[test]
    fn the_total_size_is_limited() {
        let mut package = package(100);
        package.bytes = MAX_TOTAL - 150;
        assert_eq!(package.bytes("a").map(|d| d.len()), Some(100));
        assert_eq!(package.bytes("a"), None);
        assert!(package.refused.unwrap().contains("300 MB"));
    }

    #[test]
    fn the_number_of_parts_is_limited() {
        let mut package = package(1);
        for _ in 0..MAX_PARTS {
            assert!(package.bytes("a").is_some());
        }
        assert_eq!(package.bytes("a"), None);
        assert!(package.refused.unwrap().contains("too many parts"));
    }

    #[test]
    fn depth_is_measured_without_recursion() {
        let mut package = package(1);
        let xml = |depth: usize| format!("{}{}", "<a>".repeat(depth), "</a>".repeat(depth));
        assert!(package.parse(&xml(MAX_DEPTH)).is_ok());
        assert!(package.refused.is_none());
        assert!(package.parse(&xml(MAX_DEPTH + 1)).is_err());
        assert!(package.refused.is_some());
        assert!(package.parse(&xml(500_000)).is_err());
        // Siblings do not add up.
        let mut package = self::package(1);
        let wide = format!("<a>{}</a>", "<b><c/>t</b>".repeat(1000));
        assert!(package.parse(&wide).is_ok());
    }
}
