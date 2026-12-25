//! Definitions of the lists of a Word document (`numbering.xml`).

use std::collections::HashMap;

use roxmltree::{Document, Node};

use super::lists::{bullet, number, word_counter, Level, Mark, MAX_LEVELS};
use super::model::TextStyle;
use super::xml::{attr, child, path, twips};

/// Definitions that lead to another one through a style. Word needs one.
const MAX_LINKS: usize = 20;

/// `num` elements, which the paragraphs name, and the `abstractNum` elements
/// that they share.
pub struct Numbering<'a, 'i> {
    nums: HashMap<&'a str, Node<'a, 'i>>,
    shared: HashMap<&'a str, Node<'a, 'i>>,
    /// Styles that hold the levels of an `abstractNum` in its place.
    links: HashMap<&'a str, &'a str>,
}

impl<'a, 'i> Numbering<'a, 'i> {
    pub fn new(doc: &'a Document<'i>) -> Self {
        let mut found = Numbering {
            nums: HashMap::new(),
            shared: HashMap::new(),
            links: HashMap::new(),
        };
        for node in doc.descendants().filter(Node::is_element) {
            let (map, key) = match node.tag_name().name() {
                "num" => (&mut found.nums, "numId"),
                "abstractNum" => (&mut found.shared, "abstractNumId"),
                _ => continue,
            };
            if let Some(id) = attr(node, key) {
                map.entry(id).or_insert(node);
            }
        }
        for (id, node) in &found.shared {
            let link = child(*node, "numStyleLink").and_then(|n| attr(n, "val"));
            found.links.extend(link.map(|style| (*id, style)));
        }
        found
    }

    /// Definition of the levels of a list. `linked` gives the list of a style,
    /// which can hold them instead.
    pub fn definition(
        &self,
        num: &str,
        linked: impl Fn(&str) -> Option<String>,
    ) -> Option<Node<'a, 'i>> {
        let mut num = num.to_string();
        for _ in 0..MAX_LINKS {
            let id = child(*self.nums.get(num.as_str())?, "abstractNumId")?;
            let id = attr(id, "val")?;
            match self.links.get(id) {
                Some(style) => num = linked(style)?,
                None => return self.shared.get(id).copied(),
            }
        }
        None
    }

    /// Levels of a list, up to the first one that shows nothing. `look` reads
    /// text properties.
    pub fn levels(
        &self,
        num: &str,
        linked: impl Fn(&str) -> Option<String>,
        look: impl Fn(Option<Node>) -> TextStyle,
    ) -> Vec<Level> {
        let Some(shared) = self.definition(num, linked) else {
            return Vec::new();
        };
        let find = |parent: Node<'a, 'i>, name: &str, level: usize| {
            parent.children().find(|n| {
                n.is_element()
                    && n.tag_name().name() == name
                    && attr(*n, "ilvl").and_then(|v| v.trim().parse().ok()) == Some(level)
            })
        };
        // A list can change some levels of the shared definition.
        let nodes: Vec<Option<Node>> = (0..MAX_LEVELS)
            .map(|level| {
                let own = self.nums.get(num).copied();
                own.and_then(|n| find(n, "lvlOverride", level))
                    .and_then(|n| child(n, "lvl"))
                    .or_else(|| find(shared, "lvl", level))
            })
            .collect();
        let counter = |level: usize| {
            let format = nodes.get(level).copied().flatten();
            let format = format.and_then(|n| child(n, "numFmt"));
            word_counter(format.and_then(|n| attr(n, "val")).unwrap_or(""))
        };
        let read = |level: usize, node: Node| {
            let value = |name: &str| child(node, name).and_then(|n| attr(n, "val"));
            let text = look(child(node, "rPr"));
            let shown = value("lvlText").unwrap_or("");
            let mark = match value("numFmt") {
                // An image: the usual bullet replaces it.
                _ if child(node, "lvlPicBulletId").is_some() => Mark::Bullet("•".to_string()),
                Some("bullet") => Mark::Bullet(bullet(shown, text.font.as_deref())),
                Some("none") => return None,
                _ => number(shown, level, counter),
            };
            if mark == Mark::Bullet(String::new()) {
                return None;
            }
            let (left, hanging) = indents(path(node, &["pPr", "ind"]));
            Some(Level {
                mark,
                text,
                left: left.unwrap_or(0.0),
                hanging: hanging.unwrap_or(0.0),
            })
        };
        (nodes.iter().enumerate())
            .map_while(|(level, node)| read(level, (*node)?))
            .collect()
    }

    /// Level of the list that a style gives to its paragraphs, when the style
    /// does not tell it.
    pub fn level_of(&self, definition: Node, style: &str) -> usize {
        let level = definition.children().find(|n| {
            let own = child(*n, "pStyle").and_then(|n| attr(n, "val"));
            own == Some(style)
        });
        level
            .and_then(|n| attr(n, "ilvl")?.trim().parse().ok())
            .unwrap_or(0)
    }
}

/// Space before the text, then from the bullet or number to the text.
pub fn indents(ind: Option<Node>) -> (Option<f64>, Option<f64>) {
    let Some(ind) = ind else { return (None, None) };
    let get = |name: &str| twips(attr(ind, name));
    let hanging = get("hanging").or_else(|| get("firstLine").map(|v| -v));
    (get("left").or_else(|| get("start")), hanging)
}
