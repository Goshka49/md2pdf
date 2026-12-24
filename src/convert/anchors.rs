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
}

/// Gives a Typst label to the headings and anchors targeted by internal links
/// (`[text](#heading)`), and removes the other anchors. Returns the label of
/// each target.
pub(super) fn resolve_anchors(items: &mut Vec<Item>) -> HashMap<String, String> {
    let wanted: HashSet<String> = items
        .iter()
        .filter_map(|(event, _)| match event {
            Event::Start(Tag::Link(url)) => url.strip_prefix('#').map(decode),
            _ => None,
        })
        .collect();
    let mut places: Vec<Place> = Vec::new();
    // Anchors that stand just before a heading: they lead to it.
    let mut waiting: Vec<Place> = Vec::new();
    // Heading being read: its place, the number of open elements and its text.
    let mut current: Option<(Place, usize, String)> = None;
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
                        };
                        if table.is_none() {
                            let names = waiting.drain(..).flat_map(|p| p.names);
                            place.names.extend(names);
                        }
                        current = Some((place, depth, String::new()));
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
                    let (mut place, _, text) = current.take().expect("a heading is read");
                    let mut names = heading_names(&text, &mut seen);
                    names.append(&mut place.names);
                    place.names = names;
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
                }),
            },
            event => {
                places.append(&mut waiting);
                if let (Some((_, _, text)), Event::Text(t) | Event::Code(t)) = (&mut current, event)
                {
                    text.push_str(t);
                }
            }
        }
    }
    places.append(&mut waiting);

    let mut targets: HashMap<String, String> = HashMap::new();
    let mut labels: HashMap<usize, (String, bool)> = HashMap::new();
    for (rank, place) in places.into_iter().enumerate() {
        for name in place.names.into_iter().filter(|n| wanted.contains(n)) {
            if targets.contains_key(&name) {
                continue;
            }
            let label = labels
                .entry(place.at)
                .or_insert_with(|| match place.heading {
                    Some(rank) => (format!("heading-{rank}"), true),
                    None => (format!("anchor-{}", rank + 1), false),
                });
            targets.insert(name, label.0.clone());
        }
    }
    let has_anchor = items.iter().any(|(e, _)| matches!(e, Event::Anchor(_)));
    if labels.is_empty() && !has_anchor {
        return targets;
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
    *items = out;
    targets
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

/// Decodes the `%20` sequences of a URL.
pub(super) fn decode(url: &str) -> String {
    percent_encoding::percent_decode_str(url)
        .decode_utf8_lossy()
        .into_owned()
}
