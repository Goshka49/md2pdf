//! Targets of the links inside the document.

use super::*;

/// Place that internal links can lead to.
pub(super) struct Place {
    /// Its event: a heading or an anchor.
    pub(super) at: usize,
    /// Label of a heading. A table can repeat its header, and a label is
    /// unique: a heading in a table gets an anchor instead.
    pub(super) heading: Option<usize>,
    pub(super) names: Vec<String>,
    /// Text of a heading.
    pub(super) text: Option<String>,
}

/// Where an internal link leads.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Target {
    pub(super) label: String,
    /// Shown by a link without a text when the target has no number.
    pub(super) text: String,
}

/// Names that the links lead to.
#[derive(Default)]
pub(super) struct Wanted {
    names: HashSet<String>,
    /// Those whose number is shown.
    numbered: HashSet<String>,
}

impl Wanted {
    pub(super) fn has(&self, name: &str) -> bool {
        self.names.contains(name)
    }

    pub(super) fn add(&mut self, name: String, content: &[Item]) {
        if wants_number(content) {
            self.numbered.insert(name.clone());
        }
        self.names.insert(name);
    }
}

/// Links of a document: address and content.
pub(super) fn links<'i, 'e>(
    items: &'i [Item<'e>],
) -> impl Iterator<Item = (&'i str, &'i [Item<'e>])> {
    items.iter().enumerate().filter_map(|(at, (event, _))| {
        let Event::Start(Tag::Link(url)) = event else {
            return None;
        };
        let content = &items[at + 1..];
        Some((&**url, &content[..end_of(content).unwrap_or(0)]))
    })
}

/// Whether a link shows the number of its target: it has no text, or a `#`
/// stands for the number.
pub(super) fn wants_number(content: &[Item]) -> bool {
    is_blank(content)
        || content
            .iter()
            .any(|(event, _)| matches!(event, Event::Text(t) if split_number(t).is_some()))
}

/// Whether nothing is shown there.
pub(super) fn is_blank(items: &[Item]) -> bool {
    items.iter().all(|(event, _)| match event {
        Event::Text(text) => text.trim().is_empty(),
        Event::SoftBreak | Event::HardBreak | Event::Anchor(_) => true,
        _ => false,
    })
}

/// Text around the first `#` that is a word by itself, unlike those of `C#` and
/// `#1`.
pub(super) fn split_number(text: &str) -> Option<(&str, &str)> {
    let before = |c: char| c.is_whitespace() || "([{\"'«“‘".contains(c);
    let after = |c: char| c.is_whitespace() || ")]}\"'».,;:!?…”’".contains(c);
    text.match_indices('#')
        .map(|(at, _)| (&text[..at], &text[at + 1..]))
        .find(|(start, end)| {
            start.chars().next_back().is_none_or(before) && end.chars().next().is_none_or(after)
        })
}

/// Puts the anchors of an image or of a caption before its paragraph: they lead
/// to the figure or to the table. An anchor does not need a paragraph of its own.
pub(super) fn hoist_anchors(items: Vec<Item>) -> Vec<Item> {
    if !items.iter().any(|(e, _)| matches!(e, Event::Anchor(_))) {
        return items;
    }
    let mut out: Vec<Item> = Vec::with_capacity(items.len());
    // Whether each open element aligns its content: several images are then on
    // the same line.
    let mut open: Vec<bool> = Vec::new();
    let mut at = 0;
    while let Some(item) = items.get(at) {
        at += 1;
        match &item.0 {
            Event::Start(Tag::Paragraph) => {}
            event => {
                match event {
                    Event::Start(tag) => open.push(matches!(tag, Tag::Align(_))),
                    Event::End => {
                        open.pop();
                    }
                    _ => {}
                }
                out.push(item.clone());
                continue;
            }
        }
        let content = &items[at..];
        let content = &content[..end_of(content).unwrap_or(content.len())];
        let end = at + content.len();
        let is_anchor = |item: &&Item| matches!(item.0, Event::Anchor(_));
        let rest: Vec<Item> = content.iter().filter(|i| !is_anchor(i)).cloned().collect();
        let start = rest.iter().position(|i| !is_blank(std::slice::from_ref(i)));
        let rest = &rest[start.unwrap_or(rest.len())..];
        let images = standalone_images(rest).map_or(0, |images| images.len());
        let has_anchor = content.iter().any(|item| is_anchor(&item));
        if has_anchor && (images == 1 || images > 1 && !open.contains(&true)) {
            // Each image is a figure, with the anchors before it.
            for part in content {
                match &part.0 {
                    Event::Anchor(_) => out.push(part.clone()),
                    Event::Image(_) => out.extend([
                        (Event::Start(Tag::Paragraph), part.1),
                        part.clone(),
                        (Event::End, part.1),
                    ]),
                    _ => {}
                }
            }
        } else if has_anchor && (rest.is_empty() || is_caption(rest, &items[end..])) {
            out.extend(content.iter().filter(is_anchor).cloned());
            if !rest.is_empty() {
                out.push(item.clone());
                out.extend_from_slice(rest);
                out.push((Event::End, item.1));
            }
        } else {
            out.push(item.clone());
            out.extend_from_slice(content);
            out.extend(items.get(end).cloned());
        }
        at = end + 1;
    }
    out
}

/// Whether a paragraph is the caption of the element that comes after it.
fn is_caption(items: &[Item], after: &[Item]) -> bool {
    // The end of the paragraph, then maybe paragraphs that hold only an anchor.
    let next = after.iter().map(|(event, _)| event).find(|event| {
        !matches!(
            event,
            Event::End | Event::Anchor(_) | Event::Start(Tag::Paragraph)
        )
    });
    match next {
        Some(Event::Start(Tag::Table(_))) => caption_of("Table", items).is_some(),
        Some(Event::Start(Tag::CodeBlock(l))) if is_mermaid(l) => {
            caption_of("Figure", items).is_some()
        }
        _ => false,
    }
}

/// Gives a Typst label to the headings and anchors that links need, and removes
/// the other anchors. Returns the target of each name, and the labels of those
/// whose number is shown.
pub(super) fn resolve_anchors(
    items: &mut Vec<Item>,
    wanted: &[&Wanted],
    prefix: &str,
) -> (HashMap<String, Target>, HashSet<String>) {
    let mut places: Vec<Place> = Vec::new();
    // Anchors that stand just before a heading: they lead to it.
    let mut waiting: Vec<Place> = Vec::new();
    // Heading being read: its place, the number of open elements, its text, and
    // the one of its anchor, which has the citations as they are written.
    let mut current: Option<(Place, usize, String, String)> = None;
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut rank = 0;
    let (mut depth, mut footnote, mut table) = (0usize, None, None);
    for (at, (event, _)) in items.iter().enumerate() {
        match event {
            Event::Start(tag) => {
                match tag {
                    // A footnote is moved to its reference: its headings do not
                    // count.
                    _ if footnote.is_some() => {}
                    Tag::FootnoteDefinition(_) => footnote = Some(depth),
                    Tag::Heading { .. } => {
                        rank += 1;
                        let mut place = Place {
                            at,
                            heading: table.is_none().then_some(rank),
                            names: Vec::new(),
                            text: None,
                        };
                        if table.is_none() {
                            let names = waiting.drain(..).flat_map(|p| p.names);
                            place.names.extend(names);
                        }
                        current = Some((place, depth, String::new(), String::new()));
                    }
                    Tag::Paragraph | Tag::Align(_) => {}
                    _ => places.append(&mut waiting),
                }
                if table.is_none() && matches!(tag, Tag::Table(_)) {
                    table = Some(depth);
                }
                depth += 1;
            }
            Event::End => {
                depth -= 1;
                if footnote == Some(depth) {
                    footnote = None;
                }
                if table == Some(depth) {
                    table = None;
                }
                if current.as_ref().is_some_and(|c| c.1 == depth) {
                    let (mut place, _, text, name) = current.take().expect("a heading is read");
                    let mut names = heading_names(&name, &mut seen);
                    names.append(&mut place.names);
                    place.names = names;
                    place.text = Some(text.split_whitespace().collect::<Vec<_>>().join(" "));
                    places.push(place);
                }
            }
            _ if footnote.is_some() => {}
            Event::Anchor(name) => match &mut current {
                Some((place, ..)) => place.names.push(name.clone()),
                None => waiting.push(Place {
                    at,
                    heading: None,
                    names: vec![name.clone()],
                    text: None,
                }),
            },
            event => {
                places.append(&mut waiting);
                let Some((_, _, text, name)) = &mut current else {
                    continue;
                };
                match event {
                    Event::Text(t) | Event::Code(t) | Event::Math { latex: t, .. } => {
                        text.push_str(t);
                        name.push_str(t);
                    }
                    Event::Cite(citation) => name.push_str(&citation.source),
                    _ => {}
                }
            }
        }
    }
    places.append(&mut waiting);

    let mut targets: HashMap<String, Target> = HashMap::new();
    let mut numbered: HashSet<String> = HashSet::new();
    let mut labels: HashMap<usize, (String, bool)> = HashMap::new();
    for (rank, place) in places.into_iter().enumerate() {
        for name in place
            .names
            .into_iter()
            .filter(|n| wanted.iter().any(|w| w.has(n)))
        {
            if targets.contains_key(&name) {
                continue;
            }
            let label = labels
                .entry(place.at)
                .or_insert_with(|| match place.heading {
                    Some(rank) => (format!("{prefix}heading-{rank}"), true),
                    None => (format!("{prefix}anchor-{}", rank + 1), false),
                });
            if wanted.iter().any(|w| w.numbered.contains(&name)) {
                numbered.insert(label.0.clone());
            }
            let text = place.text.clone().filter(|text| !text.is_empty());
            let target = Target {
                label: label.0.clone(),
                text: text.unwrap_or_else(|| name.clone()),
            };
            targets.insert(name, target);
        }
    }
    let has_anchor = items.iter().any(|(e, _)| matches!(e, Event::Anchor(_)));
    if labels.is_empty() && !has_anchor {
        return (targets, numbered);
    }
    let mut out = Vec::with_capacity(items.len());
    for (at, (mut event, line)) in std::mem::take(items).into_iter().enumerate() {
        match (labels.remove(&at), &mut event) {
            (Some((name, true)), Event::Start(Tag::Heading { label, .. })) => *label = Some(name),
            (Some((name, _)), _) => out.push((Event::Anchor(name), line)),
            _ => {}
        }
        match event {
            Event::Anchor(_) => {}
            // The paragraph of an anchor that was removed.
            Event::End if matches!(out.last(), Some((Event::Start(Tag::Paragraph), _))) => {
                out.pop();
            }
            event => out.push((event, line)),
        }
    }
    *items = hoist_anchors(out);
    (targets, numbered)
}

/// Possible anchors of a heading, most reliable first.
pub(super) fn heading_names(text: &str, seen: &mut HashMap<String, usize>) -> Vec<String> {
    let slug = slug(text);
    let mut names: Vec<String> = Vec::new();
    // GitHub keeps a leading number in the anchor, Pandoc drops it.
    let short = slug.trim_start_matches(|c: char| !c.is_alphabetic());
    for base in [slug.as_str(), short] {
        if base.is_empty() || names.iter().any(|n| n == base) {
            continue;
        }
        let n = seen.entry(base.to_string()).or_insert(0);
        names.push(if *n == 0 {
            base.to_string()
        } else {
            format!("{base}-{n}")
        });
        *n += 1;
    }
    names
}

/// Heading identifier, as computed by GitHub and Pandoc.
pub(super) fn slug(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            c if c.is_whitespace() => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .collect()
}

/// Decodes the `%20` sequences of a URL. `%00` would be a mark of the markup.
pub(super) fn decode(url: &str) -> String {
    percent_encoding::percent_decode_str(url)
        .decode_utf8_lossy()
        .replace(MARK, "\u{fffd}")
}
