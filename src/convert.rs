//! Markdown to Typst markup conversion.

use crate::access::{Access, Refusal};
use crate::directives::{Directive, Zone};
use crate::disk;
use crate::escape::{escape_string, escape_text, is_newline};
use crate::html::{self, Event, Image, Item, Tag};
use crate::layout::BlockLayout;
use crate::{compile, template::Template};
use icu_segmenter::LineSegmenter;
use pulldown_cmark::{Alignment, Options, Parser};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;
use typst::foundations::Bytes;
use typst::visualize::{
    ExchangeFormat, ImageFormat, RasterFormat, RasterImage, SvgImage, VectorFormat,
};

/// Conversion options.
#[derive(Clone)]
pub struct ConvertOptions {
    /// Automatically turn wide blocks to landscape (`<!-- landscape -->` always
    /// works).
    pub auto_landscape: bool,
    /// The template displays the document title: a level 1 heading opening the
    /// Markdown is not repeated in the body.
    pub extract_title: bool,
    /// Title given by the metadata, if any.
    pub title: Option<String>,
    /// Folder of the input Markdown file, used to resolve images.
    pub base_dir: PathBuf,
    /// Write absolute image paths (for a file outside the document folder).
    pub absolute_images: bool,
    /// Files that can be read, besides those of `base_dir`.
    pub access: Access,
    /// Line of the file where the Markdown starts. Warnings then tell their line.
    pub first_line: Option<usize>,
}

impl Default for ConvertOptions {
    fn default() -> Self {
        Self {
            auto_landscape: true,
            extract_title: false,
            title: None,
            base_dir: PathBuf::new(),
            absolute_images: false,
            access: Access::default(),
            first_line: None,
        }
    }
}

/// Conversion result: Typst markup and warnings.
pub struct ConvertResult {
    pub body: String,
    pub warnings: Vec<String>,
    /// Title extracted from the Markdown (see `extract_title`).
    pub title: Option<String>,
    /// Title of the document, even when it stays in the body.
    pub heading: Option<String>,
    /// Lines of the Markdown file: byte offset in `body` and 1-based line, in
    /// ascending order.
    pub lines: Vec<(usize, usize)>,
    /// Typst probe of each block to measure, in document order.
    pub probes: Vec<String>,
}

/// Converts Markdown to Typst markup without measurements: everything is
/// portrait.
pub fn convert(markdown: &str, opts: &ConvertOptions) -> ConvertResult {
    convert_with(markdown, opts, &[])
}

/// Converts Markdown, placing each block according to its measurement.
/// `layouts` follows the order of the `probes` of a first conversion.
pub fn convert_with(
    markdown: &str,
    opts: &ConvertOptions,
    layouts: &[BlockLayout],
) -> ConvertResult {
    // Kept for the line marks.
    let markdown: Cow<str> = if markdown.contains(MARK) {
        markdown.replace(MARK, "\u{fffd}").into()
    } else {
        markdown.into()
    };
    let (markdown, definitions) = html::prepare(&markdown);
    let html::Reading {
        mut items,
        mut warnings,
    } = html::read(&markdown, definitions);
    let heading = opening_title(&items).map(|(_, text)| text);
    let title = if opts.extract_title {
        extract_title(&mut items, opts.title.as_deref())
    } else {
        None
    };
    let targets = resolve_anchors(&mut items);
    if let Some(line) = markdown.lines().position(|l| l.starts_with(":::")) {
        warnings.push((
            line + 1,
            "`:::` blocks are not supported: use <!-- landscape --> … \
             <!-- /landscape --> or <!-- page-break -->"
                .to_string(),
        ));
    }
    let mut w = TypstWriter::new(opts, targets);
    w.layouts = layouts;
    w.warnings = warnings;
    w.repeated_footnotes = repeated_footnotes(&items);
    let (footnotes, body) = split_footnotes(items);
    w.footnotes = footnotes;
    w.blocks(&mut Events::new(body));
    let mut result = w.finish();
    result.title = title;
    result.heading = heading;
    result
}

/// Events left to read.
struct Events<'e> {
    items: std::vec::IntoIter<Item<'e>>,
    /// Line of the last event read.
    line: usize,
}

impl<'e> Events<'e> {
    fn new(items: Vec<Item<'e>>) -> Self {
        Self {
            items: items.into_iter(),
            line: 1,
        }
    }

    fn next(&mut self) -> Option<Event<'e>> {
        let (event, line) = self.items.next()?;
        self.line = line;
        Some(event)
    }

    fn peek(&self) -> Option<&Event<'e>> {
        self.items.as_slice().first().map(|(event, _)| event)
    }

    fn next_line(&self) -> usize {
        self.items.as_slice().first().map_or(self.line, |i| i.1)
    }

    /// What is left in the current element.
    fn content(&self) -> &[Item<'e>] {
        let items = self.items.as_slice();
        &items[..end_of(items).unwrap_or(items.len())]
    }

    /// Reads the content of the current element, and its end.
    fn take_content(&mut self) -> Vec<Item<'e>> {
        let length = self.content().len();
        let content = self.items.by_ref().take(length).collect();
        self.items.next();
        content
    }
}

/// Place of the end of an element, from the start of its content.
fn end_of(items: &[Item]) -> Option<usize> {
    let mut depth = 0usize;
    items.iter().position(|(event, _)| match event {
        Event::Start(_) => {
            depth += 1;
            false
        }
        Event::End if depth == 0 => true,
        Event::End => {
            depth -= 1;
            false
        }
        _ => false,
    })
}

/// Level 1 heading that opens the document, if it is the only one at that
/// level: its place among the events, and its text.
fn opening_title(items: &[Item]) -> Option<(std::ops::Range<usize>, String)> {
    let is_h1 = |item: &&Item| matches!(item.0, Event::Start(Tag::Heading { level: 1, .. }));
    let (place, text) = first_heading(items)?;
    let first = items.get(place.start).filter(is_h1).is_some();
    (first && items.iter().filter(is_h1).count() == 1 && !text.is_empty()).then_some((place, text))
}

/// Heading that opens the document. An HTML element can hold it.
fn first_heading(items: &[Item]) -> Option<(std::ops::Range<usize>, String)> {
    let start = items
        .iter()
        .position(|(e, _)| !matches!(e, Event::Start(Tag::Align(_)) | Event::Anchor(_)))?;
    if !matches!(items[start].0, Event::Start(Tag::Heading { .. })) {
        return None;
    }
    let content = &items[start + 1..];
    let length = end_of(content)?;
    let text = visible_text(&content[..length]).trim().to_string();
    Some((start..start + length + 2, text))
}

/// Removes the document title from the body and promotes the other headings:
/// the first section is at level 1, whether the document starts at `#` or `##`.
///
/// The title from the metadata replaces the one of the Markdown. When there are
/// several level 1 headings, the first one is only removed if it repeats it.
fn extract_title(items: &mut Vec<Item>, known: Option<&str>) -> Option<String> {
    let mut found = None;
    if let Some((place, text)) = opening_title(items) {
        items.drain(place);
        found = Some(text);
    } else if let (Some(known), Some((place, text))) = (known, first_heading(items)) {
        let is_h1 = matches!(
            items[place.start].0,
            Event::Start(Tag::Heading { level: 1, .. })
        );
        if is_h1 && known.trim() == text {
            items.drain(place);
            found = Some(text);
        }
    }
    if known.is_none() && found.is_none() {
        return None;
    }
    let top = items
        .iter()
        .filter_map(|(e, _)| match e {
            Event::Start(Tag::Heading { level, .. }) => Some(*level),
            _ => None,
        })
        .min()
        .unwrap_or(1);
    for (event, _) in items.iter_mut() {
        if let Event::Start(Tag::Heading { level, .. }) = event {
            *level = *level + 1 - top;
        }
    }
    found
}

/// Prose of a document, without code or markup.
pub fn plain_text(markdown: &str) -> String {
    use pulldown_cmark::{Event, Tag, TagEnd};
    let mut text = String::new();
    let mut in_code = false;
    for ev in Parser::new_ext(markdown, Options::ENABLE_TABLES) {
        match ev {
            Event::Start(Tag::CodeBlock(_)) => in_code = true,
            Event::End(TagEnd::CodeBlock) => in_code = false,
            Event::Text(t) if !in_code => {
                text.push_str(&t);
                text.push(' ');
            }
            _ => {}
        }
    }
    text
}

/// Place that internal links can lead to.
struct Place {
    /// Its event: a heading or an anchor.
    at: usize,
    /// Label of a heading. A table can repeat its header, and a label is
    /// unique: a heading in a table gets an anchor instead.
    heading: Option<usize>,
    names: Vec<String>,
}

/// Gives a Typst label to the headings and anchors targeted by internal links
/// (`[text](#heading)`), and removes the other anchors. Returns the label of
/// each target.
fn resolve_anchors(items: &mut Vec<Item>) -> HashMap<String, String> {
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
fn heading_names(text: &str, seen: &mut HashMap<String, usize>) -> Vec<String> {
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
fn slug(text: &str) -> String {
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
fn decode(url: &str) -> String {
    percent_encoding::percent_decode_str(url)
        .decode_utf8_lossy()
        .into_owned()
}

/// Names of the footnotes with several references.
fn repeated_footnotes(items: &[Item]) -> HashSet<String> {
    let (mut seen, mut repeated) = (HashSet::new(), HashSet::new());
    for (event, _) in items {
        if let Event::FootnoteReference(name) = event {
            if !seen.insert(&**name) {
                repeated.insert(name.to_string());
            }
        }
    }
    repeated
}

/// Takes the footnote definitions out of the events. Returns them by name, and
/// the other events.
fn split_footnotes(items: Vec<Item>) -> (HashMap<String, Vec<Item>>, Vec<Item>) {
    let mut footnotes = HashMap::new();
    let mut rest = Vec::with_capacity(items.len());
    // Open definitions: name, depth and content.
    let mut open: Vec<(String, usize, Vec<Item>)> = Vec::new();
    let mut depth = 0usize;
    for (event, line) in items {
        match &event {
            Event::Start(tag) => {
                depth += 1;
                if let Tag::FootnoteDefinition(name) = tag {
                    open.push((name.to_string(), depth, Vec::new()));
                    continue;
                }
            }
            Event::End => {
                depth -= 1;
                if open.last().is_some_and(|(_, start, _)| *start == depth + 1) {
                    if let Some((name, _, content)) = open.pop() {
                        // The first definition counts, as on GitHub.
                        footnotes.entry(name).or_insert(content);
                    }
                    continue;
                }
            }
            _ => {}
        }
        match open.last_mut() {
            Some((_, _, content)) => content.push((event, line)),
            None => rest.push((event, line)),
        }
    }
    (footnotes, rest)
}

/// An image only turns to landscape when it really benefits: at least twice as
/// wide as it is tall, and too detailed to be shrunk. Ordinary screenshots stay
/// in the text flow.
fn needs_landscape(width: usize, height: usize) -> bool {
    width >= 1400 && width >= 2 * height
}

/// Surrounds a line number in the markup being written, where the markup of a
/// block starts. No text holds this character.
const MARK: char = '\0';

/// Takes the line numbers out of a markup: byte offsets and lines.
fn take_marks(markup: &str) -> (String, Vec<(usize, usize)>) {
    let mut out = String::with_capacity(markup.len());
    let mut lines: Vec<(usize, usize)> = Vec::new();
    for (i, part) in markup.split(MARK).enumerate() {
        if i % 2 == 0 {
            out.push_str(part);
            continue;
        }
        let Ok(line) = part.parse() else { continue };
        if lines.last().is_some_and(|last| last.0 == out.len()) {
            lines.pop();
        }
        if lines.last().is_none_or(|last| last.1 != line) {
            lines.push((out.len(), line));
        }
    }
    (out, lines)
}

struct TypstWriter<'a, 'e> {
    opts: &'a ConvertOptions,
    out: String,
    /// Footnotes that are not written yet.
    footnotes: HashMap<String, Vec<Item<'e>>>,
    /// Footnotes written: number of their label, and whether a heading holds
    /// them.
    footnote_labels: HashMap<String, (usize, bool)>,
    repeated_footnotes: HashSet<String>,
    footnote_depth: usize,
    /// Line of the Markdown being written.
    line: usize,
    warnings: Vec<(usize, String)>,
    pending_sep: bool,
    landscape_open: bool,
    /// Depth of the current quotes and lists: Typst does not allow page changes
    /// inside them.
    nested: usize,
    nested_landscape_warned: bool,
    /// Orientation set by a `<!-- landscape -->` marker, and its line.
    zone: Option<(Zone, usize)>,
    layouts: &'a [BlockLayout],
    probes: Vec<String>,
    /// Start of the headings just written: they follow the wide block they
    /// introduce onto its landscape page.
    headings_at: Option<usize>,
    /// Label of each target of an internal link.
    targets: HashMap<String, String>,
    /// Caption of the next table.
    table_caption: Option<String>,
    /// Alignment set by `<p align="...">`.
    align: Option<&'static str>,
    /// Depth of the current tables.
    tables: usize,
    /// Anchors of a link, or of a table, which can repeat its header: they are
    /// written before.
    anchors: Option<String>,
    /// Inside a link, URLs must not become links themselves.
    in_link: bool,
    /// Inside a heading, a line break in the markup would end it.
    in_heading: bool,
}

impl<'a, 'e> TypstWriter<'a, 'e> {
    fn new(opts: &'a ConvertOptions, targets: HashMap<String, String>) -> Self {
        Self {
            opts,
            out: String::new(),
            footnotes: HashMap::new(),
            footnote_labels: HashMap::new(),
            repeated_footnotes: HashSet::new(),
            footnote_depth: 0,
            line: 1,
            warnings: Vec::new(),
            pending_sep: false,
            landscape_open: false,
            nested: 0,
            nested_landscape_warned: false,
            zone: None,
            layouts: &[],
            probes: Vec::new(),
            headings_at: None,
            targets,
            table_caption: None,
            align: None,
            tables: 0,
            anchors: None,
            in_link: false,
            in_heading: false,
        }
    }

    fn finish(mut self) -> ConvertResult {
        if let Some((zone, line)) = self.zone {
            let name = zone.name();
            self.line = line;
            self.warn(format!("<!-- {name} --> is not closed by <!-- /{name} -->"));
            self.close_zone();
        }
        if self.landscape_open {
            if !self.out.is_empty() && !self.out.ends_with('\n') {
                self.out.push('\n');
            }
            self.out.push(']');
        }
        let (body, mut lines) = take_marks(&self.out);
        let mut body = trim_markup(&body).to_string();
        lines.retain(|(at, _)| *at < body.len());
        if !body.is_empty() {
            body.push('\n');
        }
        let skipped = self.opts.first_line.unwrap_or(1).saturating_sub(1);
        lines.iter_mut().for_each(|(_, line)| *line += skipped);
        // In the order of the document.
        self.warnings.sort_by_key(|(line, _)| *line);
        let warnings = self.warnings.into_iter().map(|(line, message)| {
            if self.opts.first_line.is_some() {
                format!("line {}: {message}", line + skipped)
            } else {
                message
            }
        });
        ConvertResult {
            body,
            warnings: warnings.collect(),
            title: None,
            heading: None,
            lines,
            probes: self.probes,
        }
    }

    fn warn(&mut self, msg: String) {
        self.warnings.push((self.line, msg));
    }

    /// Notes the line of what comes next.
    fn mark(&mut self) {
        self.out.push_str(&format!("{MARK}{}{MARK}", self.line));
    }

    /// Prepares the place of a block, after a blank line if needed.
    fn sep(&mut self) {
        if self.pending_sep && !self.out.is_empty() {
            self.out.push_str("\n\n");
        }
        self.pending_sep = false;
        self.mark();
    }

    /// Writes something apart, inside another block. Returns its markup.
    fn apart(&mut self, write: impl FnOnce(&mut Self)) -> String {
        let out = std::mem::take(&mut self.out);
        let pending_sep = std::mem::take(&mut self.pending_sep);
        let landscape_open = std::mem::take(&mut self.landscape_open);
        let headings_at = self.headings_at.take();
        let caption = self.table_caption.take();
        self.nested += 1;
        write(self);
        self.nested -= 1;
        self.pending_sep = pending_sep;
        self.landscape_open = landscape_open;
        self.headings_at = headings_at;
        self.table_caption = caption;
        let markup = std::mem::replace(&mut self.out, out);
        trim_markup(&markup).trim_start().to_string()
    }

    /// Opens a landscape section, shared by adjacent wide blocks. Not possible
    /// in a quote or a list: the block stays in portrait, with a warning.
    fn open_landscape(&mut self) {
        if self.landscape_open || self.zone.is_some() {
            return;
        }
        if self.nested > 0 {
            if !self.nested_landscape_warned {
                self.nested_landscape_warned = true;
                self.warn(
                    "wide block inside a quote, a list, a table or HTML: kept in portrait"
                        .to_string(),
                );
            }
            return;
        }
        const OPEN: &str = "#page(flipped: true)[\n";
        match self.headings_at.take() {
            Some(at) => self.out.insert_str(at, OPEN),
            None => {
                self.sep();
                self.out.push_str(OPEN);
            }
        }
        self.landscape_open = true;
    }

    /// Places the next block in landscape or portrait depending on its width.
    fn orient(&mut self, wide: bool) {
        if wide && self.opts.auto_landscape {
            self.open_landscape();
        } else {
            self.close_landscape();
        }
        self.headings_at = None;
    }

    /// Records the probe of a block and returns its measurement, if known.
    fn measure(&mut self, probe: String) -> BlockLayout {
        let layout = self.layouts.get(self.probes.len()).copied();
        self.probes.push(take_marks(&probe).0);
        layout.unwrap_or_default()
    }

    /// Layout marker.
    fn directive(&mut self, directive: Directive) {
        if self.nested > 0 {
            self.warn("layout marker ignored inside a quote, a list or HTML".to_string());
            return;
        }
        match directive {
            Directive::PageBreak if matches!(self.zone, Some((Zone::Landscape, _))) => {
                // Inside a landscape section, Typst only accepts `colbreak`.
                self.sep();
                self.out.push_str("#colbreak(weak: true)");
                self.pending_sep = true;
            }
            Directive::PageBreak => self.page_break(),
            Directive::Open(zone) => {
                self.close_zone();
                self.zone = Some((zone, self.line));
                if zone == Zone::Landscape {
                    self.sep();
                    self.out.push_str("#page(flipped: true)[\n");
                }
            }
            Directive::Close(zone) if self.zone.is_some_and(|z| z.0 == zone) => self.close_zone(),
            Directive::Close(zone) => {
                let name = zone.name();
                self.warn(format!("<!-- /{name} --> without <!-- {name} -->: ignored"));
            }
        }
    }

    fn close_zone(&mut self) {
        if matches!(self.zone.take(), Some((Zone::Landscape, _))) {
            if !self.out.ends_with('\n') {
                self.out.push('\n');
            }
            self.out.push(']');
            self.pending_sep = true;
        }
    }

    fn page_break(&mut self) {
        self.sep();
        self.out.push_str("#pagebreak(weak: true)");
        self.pending_sep = true;
    }

    /// Closes the current landscape section (Typst goes back to portrait).
    fn close_landscape(&mut self) {
        if self.landscape_open {
            if !self.out.is_empty() && !self.out.ends_with('\n') {
                self.out.push('\n');
            }
            self.out.push(']');
            self.landscape_open = false;
            self.pending_sep = true;
        }
    }

    /// Writes the content of an element, and consumes its end.
    fn blocks(&mut self, it: &mut Events<'e>) {
        while self.step(it) {}
    }

    /// Writes a block, or a line of text. Returns false at the end.
    fn step(&mut self, it: &mut Events<'e>) -> bool {
        match it.peek() {
            None | Some(Event::End) => {
                it.next();
                return false;
            }
            Some(Event::Anchor(_)) => self.inline_step(it),
            Some(Event::TaskListMarker(_)) if self.out.is_empty() => self.inline_step(it),
            Some(event) if event.is_block() => {
                if let Some(event) = it.next() {
                    self.block(event, it);
                }
            }
            // Text of a list item or a cell.
            Some(_) => {
                self.line = it.next_line();
                self.sep();
                self.inline(it);
                self.pending_sep = true;
            }
        }
        true
    }

    /// Handles a block-level event.
    fn block(&mut self, ev: Event<'e>, it: &mut Events<'e>) {
        self.line = it.line;
        // Blocks that are not wide close any open landscape section. Code,
        // tables and paragraphs decide for themselves.
        match &ev {
            Event::Start(Tag::CodeBlock(_) | Tag::Table(_) | Tag::Paragraph) => {}
            Event::Start(Tag::Heading { .. }) => self.close_landscape(),
            _ => self.orient(false),
        }
        match ev {
            Event::Start(Tag::Heading {
                level,
                align,
                label,
            }) => {
                self.sep();
                if self.nested == 0 {
                    self.headings_at.get_or_insert(self.out.len());
                }
                if let Some(align) = align {
                    self.out.push_str(&format!("#align({align})["));
                }
                self.out.push_str(&"=".repeat(level));
                self.out.push(' ');
                self.in_heading = true;
                self.inline(it);
                self.in_heading = false;
                it.next(); // End
                if let Some(label) = label {
                    self.out.push_str(&format!(" <{label}>"));
                }
                if align.is_some() {
                    self.out.push(']');
                }
                self.pending_sep = true;
            }
            Event::Start(Tag::Paragraph) => {
                let events = it.take_content();
                if let Some(caption) = table_caption(&events) {
                    if matches!(it.peek(), Some(Event::Start(Tag::Table(_)))) {
                        self.table_caption = Some(self.caption(&mut Events::new(caption)));
                        return;
                    }
                }
                self.paragraph(events);
            }
            Event::Start(Tag::List(start)) => {
                self.sep();
                self.list(it, start);
                self.pending_sep = true;
            }
            Event::Start(Tag::Quote) => self.container("#quote(block: true)[", it),
            Event::Start(Tag::Alert(kind)) => {
                self.container(&format!("#md2pdf-alert(\"{kind}\")["), it);
            }
            Event::Start(Tag::Align(align)) => {
                let outer = self.align.replace(align);
                self.container(&format!("#align({align})["), it);
                self.align = outer;
            }
            Event::Start(Tag::Details) => self.details(it),
            Event::Start(Tag::Terms) => self.terms(it),
            Event::Start(Tag::CodeBlock(language)) => self.code_block(it, &language),
            Event::Start(Tag::Table(alignments)) => self.table(it, &alignments),
            Event::Rule => {
                self.sep();
                self.out
                    .push_str("#line(length: 100%, stroke: 0.5pt + luma(160))");
                self.pending_sep = true;
            }
            Event::Directive(directive) => self.directive(directive),
            // Parts of a table or a list out of their place (defensive).
            Event::Start(_) => self.blocks(it),
            _ => {}
        }
    }

    /// Block that holds other blocks.
    fn container(&mut self, open: &str, it: &mut Events<'e>) {
        self.sep();
        self.out.push_str(open);
        self.nested += 1;
        self.blocks(it);
        self.nested -= 1;
        self.out.push(']');
        self.pending_sep = true;
    }

    /// `<details>`, always open.
    fn details(&mut self, it: &mut Events<'e>) {
        let line = self.line;
        let mut summary = None;
        // The summary comes first, or it is an ordinary paragraph.
        while matches!(it.peek(), Some(Event::Anchor(_))) {
            self.inline_step(it);
        }
        if matches!(it.peek(), Some(Event::Start(Tag::Summary))) {
            it.next();
            summary = Some(self.apart(|w| w.blocks(it)));
        }
        let body = self.apart(|w| w.blocks(it));
        self.line = line;
        self.sep();
        // Without a summary, the title is in the language of the document.
        let summary = summary.map_or_else(|| "none".to_string(), |s| format!("[{s}]"));
        self.out
            .push_str(&format!("#md2pdf-details({summary})[{body}]"));
        self.pending_sep = true;
    }

    /// Definition list.
    fn terms(&mut self, it: &mut Events<'e>) {
        let line = self.line;
        // Terms and descriptions. Both can have several parts.
        let mut items: Vec<(Vec<String>, Vec<String>)> = Vec::new();
        loop {
            match it.next() {
                Some(Event::Start(Tag::Term)) => {
                    let term = self.apart(|w| w.blocks(it));
                    match items.last_mut() {
                        Some((terms, descriptions)) if descriptions.is_empty() => terms.push(term),
                        _ => items.push((vec![term], Vec::new())),
                    }
                }
                Some(Event::Start(_)) => {
                    let description = self.apart(|w| w.blocks(it));
                    match items.last_mut() {
                        Some((_, descriptions)) => descriptions.push(description),
                        None => items.push((Vec::new(), vec![description])),
                    }
                }
                Some(Event::End) | None => break,
                Some(_) => {}
            }
        }
        self.line = line;
        self.sep();
        self.out.push_str("#terms(\n");
        for (terms, descriptions) in items {
            let (terms, descriptions) = (terms.join(" \\\n"), descriptions.join("\n\n"));
            self.out
                .push_str(&format!("  terms.item([{terms}], [{descriptions}]),\n"));
        }
        self.out.push(')');
        self.pending_sep = true;
    }

    /// Paragraph. Images alone in their paragraph are centered, and turned to
    /// landscape if very wide.
    fn paragraph(&mut self, events: Vec<Item<'e>>) {
        // With `<p align="center">`, several images stay on the same line.
        let images = standalone_images(&events).filter(|i| self.align.is_none() || i.len() == 1);
        let Some(images) = images else {
            self.orient(false);
            self.sep();
            self.inline(&mut Events::new(events));
            self.pending_sep = true;
            return;
        };
        self.images(images);
    }

    fn images(&mut self, images: Vec<(Image, usize)>) {
        for (mut image, line) in images {
            self.line = line;
            let found = self.find_image(&mut image);
            let wide = image.width.is_none()
                && image.height.is_none()
                && found
                    .as_ref()
                    .ok()
                    .and_then(|found| found.size)
                    .is_some_and(|(width, height)| needs_landscape(width, height));
            if wide {
                // One page per image: it fills the remaining height.
                self.close_landscape();
            }
            self.orient(wide);
            self.sep();
            let source = match found {
                Ok(found) => found.source,
                Err(problem) => {
                    self.no_image("block", &image.dest, problem);
                    self.pending_sep = true;
                    continue;
                }
            };
            let caption = std::mem::take(&mut image.caption);
            if wide && self.landscape_open {
                let size = "width: 100%, height: 100%, fit: \"contain\"";
                let markup = image_call(&source, &image, size);
                self.out
                    .push_str(&format!("#block(width: 100%, height: 1fr, {markup})"));
                if !caption.is_empty() {
                    // The flexible block cannot live inside a figure: the
                    // figure only holds the caption.
                    self.out.push_str(&format!(
                        "\n#figure([], kind: image, caption: [{}])",
                        escape_text(&caption)
                    ));
                }
            } else {
                let markup = sized_image(&source, &image);
                self.out.push_str(&if caption.is_empty() {
                    format!("#align({}, {markup})", self.align.unwrap_or("center"))
                } else {
                    format!(
                        "#figure({markup}, kind: image, caption: [{}])",
                        escape_text(&caption)
                    )
                });
            }
            self.pending_sep = true;
        }
    }

    /// Running text: escaped, with clickable web addresses.
    fn text(&mut self, text: &str) {
        let mut rest = text;
        while let Some((before, url, after)) = split_url(rest).filter(|_| !self.in_link) {
            self.push_text(before);
            self.out.push_str(&format!(
                "#link(\"{}\")[{}]",
                escape_string(url),
                escape_text(url)
            ));
            rest = after;
        }
        self.push_text(rest);
    }

    /// Escapes text after what is already written: together, they must not form
    /// a Typst token either.
    fn push_text(&mut self, text: &str) {
        let Some(first) = text.chars().next() else {
            return;
        };
        // `&#10;` is a space, and a line break would start a block.
        let text = escape_text(&text.replace(is_newline, " "));
        // After a `#f[...]` call, Typst would read `(`, `.name` or `;` as more
        // code: a semicolon ends the call.
        let name = |c: char| c.is_alphanumeric() || !c.is_ascii();
        if ends_with_call(&self.out) {
            let field = first == '.' && text.chars().nth(1).is_some_and(name);
            if field || matches!(first, '(' | ';') {
                self.out.push(';');
            }
        } else if name(first) && self.out.strip_suffix('.').is_some_and(ends_with_call) {
            self.out.pop();
            self.out.push_str(";.");
        }
        // `1.` (list), `-?` (soft hyphen) and `-1` (minus sign) in two parts.
        let joined = match self.out.chars().last() {
            Some('-') => first == '?' || first.is_numeric(),
            Some(last) => last.is_ascii_digit() && first == '.',
            None => false,
        };
        if joined && !text.starts_with('\\') {
            self.out.push('\\');
        }
        self.out.push_str(&text);
    }

    fn line_break(&mut self) {
        self.out.push_str(if self.in_heading {
            "#linebreak();"
        } else {
            "\\\n"
        });
    }

    /// Bold or italic. The short delimiters (`*`, `_`) work neither inside a
    /// word nor nested, and `/*` is a comment: the long form is used there.
    fn styled(&mut self, it: &mut Events<'e>, mark: char, func: &str) {
        let before = |c: char| c.is_alphanumeric() || c == '/';
        let before = self.out.chars().last().is_some_and(before);
        let saved = std::mem::take(&mut self.out);
        self.inline(it);
        it.next(); // End
        let inner = std::mem::replace(&mut self.out, saved);
        let after = match it.peek() {
            Some(Event::Text(t)) => t.starts_with(char::is_alphanumeric),
            // These can show nothing, or plain text that follows directly.
            Some(Event::FootnoteReference(_) | Event::Anchor(_) | Event::Start(Tag::Link(_))) => {
                true
            }
            Some(Event::End) => self.in_link,
            _ => false,
        };
        let comment = inner.ends_with('/');
        if before || after || comment || inner.contains(mark) || inner.trim().is_empty() {
            self.out.push_str(&format!("#{func}[{inner}]"));
        } else {
            self.out.push_str(&format!("{mark}{inner}{mark}"));
        }
    }

    /// Bullet or numbered list. Consumes up to its end. A list that does not
    /// start at 1 becomes `#enum(start: N)[...][...]`, since the Typst list
    /// syntax cannot set the first number.
    fn list(&mut self, it: &mut Events<'e>, start: Option<u64>) {
        let mut items: Vec<(String, usize)> = Vec::new();
        loop {
            match it.next() {
                Some(Event::Start(_)) => {
                    let line = it.line;
                    items.push((self.apart(|w| w.item(it)), line));
                }
                Some(Event::End) | None => break,
                Some(_) => {}
            }
        }
        if let Some(n) = start.filter(|n| *n != 1) {
            let items: Vec<String> = items.into_iter().map(|(item, _)| item).collect();
            self.out
                .push_str(&format!("#enum(start: {n})[{}]", items.join("][")));
            return;
        }
        let marker = if start.is_some() { '+' } else { '-' };
        for (i, (item, line)) in items.iter().enumerate() {
            if i > 0 {
                self.out.push('\n');
            }
            self.line = *line;
            self.mark();
            self.out.push(marker);
            // Nothing, or only the mark of a line.
            if item.is_empty() || item.ends_with(MARK) {
                // Directly before a `]`, a marker is plain text.
                self.out.push_str(" #[]");
            }
            // Following lines are indented to stay attached to the item.
            for (j, line) in item.split('\n').enumerate() {
                if j > 0 {
                    self.out.push('\n');
                }
                if !line.is_empty() {
                    self.out.push_str(if j == 0 { " " } else { "  " });
                    self.out.push_str(line);
                }
            }
        }
    }

    /// Content of a list item. Consumes its end. A list inside starts on the
    /// line that follows the text.
    fn item(&mut self, it: &mut Events<'e>) {
        loop {
            if let Some(Event::Start(Tag::List(start))) = it.peek() {
                let start = *start;
                it.next();
                if !self.out.is_empty() && !self.out.ends_with('\n') {
                    self.out.push('\n');
                }
                self.list(it, start);
                self.pending_sep = true;
            } else if !self.step(it) {
                break;
            }
        }
    }

    /// Renders inline events up to the next end or nested block.
    fn inline(&mut self, it: &mut Events<'e>) {
        while it
            .peek()
            .is_some_and(|event| *event != Event::End && !event.is_block())
        {
            self.inline_step(it);
        }
    }

    /// Consumes and renders one inline element.
    fn inline_step(&mut self, it: &mut Events<'e>) {
        let event = it.next();
        self.line = it.line;
        match event {
            Some(Event::Text(t)) => self.text(&t),
            Some(Event::Code(c)) => self.raw_inline(&c),
            Some(Event::SoftBreak) => self.out.push(' '),
            Some(Event::HardBreak) => self.line_break(),
            Some(Event::Start(Tag::Strong)) => self.styled(it, '*', "strong"),
            Some(Event::Start(Tag::Emphasis)) => self.styled(it, '_', "emph"),
            Some(Event::Start(Tag::Style(function))) => {
                self.out.push_str(&format!("#{function}["));
                self.inline(it);
                it.next(); // End
                self.out.push(']');
            }
            Some(Event::Start(Tag::Link(url))) => {
                let target = match url.strip_prefix('#') {
                    None if link_problem(&url).is_some() => {
                        self.warn_link(&url, it);
                        None
                    }
                    None => Some(format!("\"{}\"", escape_string(&url))),
                    Some(anchor) => {
                        let label = self.targets.get(&decode(anchor)).cloned();
                        if label.is_none() {
                            self.warn(format!(
                                "internal link without a matching heading: #{anchor}"
                            ));
                        }
                        label.map(|l| format!("<{l}>"))
                    }
                };
                if let Some(target) = target {
                    let outer = self.anchors.replace(String::new());
                    let start = std::mem::take(&mut self.out);
                    self.link_text(it);
                    let text = std::mem::replace(&mut self.out, start);
                    // Typst does not find a target inside the link that leads to
                    // it.
                    let anchors = std::mem::replace(&mut self.anchors, outer);
                    self.write_anchor(&anchors.unwrap_or_default());
                    self.out.push_str(&format!("#link({target})[{text}]"));
                } else {
                    self.link_text(it);
                }
            }
            Some(Event::Image(image)) => self.inline_image(image),
            Some(Event::FootnoteReference(name)) => self.footnote_at(&name),
            Some(Event::TaskListMarker(checked)) => {
                self.out.push_str(if checked { "☑ " } else { "☐ " });
            }
            Some(Event::Anchor(label)) => {
                self.write_anchor(&format!("#[#metadata(none)<{label}>]"));
            }
            _ => {}
        }
    }

    /// Text of a link. Consumes its end.
    fn link_text(&mut self, it: &mut Events<'e>) {
        let outer = std::mem::replace(&mut self.in_link, true);
        self.inline(it);
        self.in_link = outer;
        it.next(); // End
    }

    /// Writes an anchor here, or keeps it for the start of the element.
    fn write_anchor(&mut self, anchor: &str) {
        match &mut self.anchors {
            Some(anchors) => anchors.push_str(anchor),
            None => self.out.push_str(anchor),
        }
    }

    /// Inline raw text. Two backticks are an empty text in Typst, and after
    /// three the first word is a language: code that holds a backtick is given
    /// as a string.
    fn raw_inline(&mut self, code: &str) {
        let code = code.replace(is_newline, " ");
        self.out
            .push_str(&if code.is_empty() || code.contains('`') {
                raw_call(&code)
            } else {
                format!("`{code}`")
            });
    }

    /// Reports a link that Typst would refuse: only its text is shown.
    fn warn_link(&mut self, url: &str, it: &Events<'e>) {
        let text = visible_text(it.content());
        let problem = link_problem(url).unwrap_or_default();
        self.warn(format!("link {problem}, shown as plain text: {text}"));
    }

    /// Raw code block, with an optional language.
    fn code_block(&mut self, it: &mut Events<'e>, info: &str) {
        let mut code = String::new();
        for (event, _) in it.take_content() {
            if let Event::Text(t) = event {
                code.push_str(&t);
            }
        }
        // Typst knows more line breaks than Markdown.
        let code = code.replace("\r\n", "\n").replace(is_newline, "\n");
        let lang = sanitize_lang(info);
        let fence = fence_for(&code, 3);
        let newline = if code.ends_with('\n') { "" } else { "\n" };
        let markup = format!("{fence}{lang}\n{code}{newline}{fence}");
        // Probe: same line lengths, but with spaces everywhere so that any line
        // that is too long wraps.
        let pattern: Vec<String> = code
            .lines()
            .map(|line| {
                let n = line.chars().count();
                let mut text = "x ".repeat(n / 2);
                text.push_str(if n % 2 == 0 { "" } else { "x" });
                text.trim_end().to_string()
            })
            .collect();
        let layout = self.measure(format!(
            "code-probe(raw(block: true, \"{}\"))",
            pattern.join("\\n")
        ));
        self.orient(layout.wide);
        self.sep();
        self.out.push_str(&markup);
        self.pending_sep = true;
    }

    /// Image inside running text.
    fn inline_image(&mut self, mut image: Image) {
        /// Below this width, in points, an image fits on any page.
        const SMALL: f64 = 200.0;
        let source = match self.find_image(&mut image) {
            Ok(found) => found.source,
            Err(problem) => {
                self.no_image("box", &image.dest, problem);
                return;
            }
        };
        let width = image.width.as_deref().and_then(|w| w.strip_suffix("pt"));
        let large = width.is_some_and(|w| w.parse().is_ok_and(|w: f64| w > SMALL));
        let markup = if large {
            sized_image(&source, &image)
        } else {
            image_call(&source, &image, &size_of(&image))
        };
        self.out.push_str(&format!("#box({markup});"));
    }

    /// Image that Typst can read, or what is wrong with it.
    fn find_image(&mut self, image: &mut Image) -> Result<Found, &'static str> {
        if let Some(width) = image.bad_width.take() {
            self.warn(format!(
                "image width ignored: {width} ({})",
                short_url(&image.dest)
            ));
        }
        if let Some(data) = strip_scheme(&image.dest, "data:") {
            return data_image(data);
        }
        let access = self.opts.access.with(&self.opts.base_dir);
        let (source, path) = self.image_path(&image.dest, &access)?;
        check_image(&source, &path, &access)?;
        Ok(Found {
            source: format!("\"{}\"", escape_string(&source)),
            size: imagesize::size(path).ok().map(|s| (s.width, s.height)),
        })
    }

    /// Document image: path for Typst and path on disk.
    fn image_path(&self, dest: &str, access: &Access) -> Result<(String, PathBuf), &'static str> {
        let mut problem = "missing image";
        for candidate in [dest.to_string(), decode(dest)] {
            // `join` keeps an absolute path as is.
            let path = self.opts.base_dir.join(&candidate);
            let full = match access.resolve(&path) {
                Ok(full) if full.is_file() => full,
                Err(Refusal::Outside) => {
                    problem = OUTSIDE;
                    continue;
                }
                _ => continue,
            };
            // Typst reads neither `\` nor what is above the document folder.
            let outside = Path::new(&candidate).is_absolute()
                || candidate.contains('\\')
                || Path::new(&candidate)
                    .components()
                    .any(|c| c == Component::ParentDir);
            let source = if outside || self.opts.absolute_images {
                disk::virtual_path(&full)
            } else {
                candidate
            };
            return Ok((source, full));
        }
        Err(problem)
    }

    /// Visible placeholder of an image that cannot be shown, in a `block` or a
    /// `box`.
    fn no_image(&mut self, element: &str, dest: &str, problem: &str) {
        let dest = short_url(dest);
        self.out.push_str(&format!(
            "#{element}(stroke: 0.5pt, inset: 8pt)[⚠ {problem}: {}]",
            escape_text(&dest)
        ));
        let hint = if problem == OUTSIDE {
            " (to accept it, add --allow with its folder)"
        } else {
            ""
        };
        self.warn(format!("{problem}: {dest}{hint}"));
    }

    /// Footnote at its reference. The body is only written at the first
    /// reference; later ones show its number, which only Typst knows: the notes
    /// inside other notes are numbered with those of their page.
    fn footnote_at(&mut self, name: &str) {
        /// Notes inside each other. Typst refuses a document with too many.
        const MAX_DEPTH: usize = 8;
        if let Some((n, in_heading)) = self.footnote_labels.get(name) {
            // The table of contents shows the headings before.
            let place = if *in_heading { "last" } else { "first" };
            self.out.push_str(&format!(
                "#context {{ let n = query(<footnote-{n}>); if n != () {{ let at = \
                 n.{place}().location(); link(at, super(numbering(footnote.numbering, \
                 ..counter(footnote).at(at)))) }} }};"
            ));
            return;
        }
        if self.footnote_depth >= MAX_DEPTH {
            self.warn(format!(
                "too many footnotes inside each other: {name} is not shown"
            ));
            self.out.push_str(&format!(
                "#super[{}]",
                escape_text(name).replace(is_newline, " ")
            ));
            return;
        }
        let Some(events) = self.footnotes.remove(name) else {
            self.warn(format!("footnote reference without a definition: {name}"));
            return;
        };
        let n = self.footnote_labels.len() + 1;
        self.footnote_labels
            .insert(name.to_string(), (n, self.in_heading));
        let line = self.line;
        // No landscape page is possible there: nothing to report.
        let warned = std::mem::replace(&mut self.nested_landscape_warned, true);
        let in_heading = std::mem::take(&mut self.in_heading);
        let in_link = std::mem::take(&mut self.in_link);
        let align = self.align.take();
        self.footnote_depth += 1;
        let body = self.apart(|w| w.blocks(&mut Events::new(events)));
        self.footnote_depth -= 1;
        self.align = align;
        self.in_link = in_link;
        self.in_heading = in_heading;
        self.nested_landscape_warned = warned;
        self.line = line;
        // In a heading, a label alone would be the one of the heading.
        let (start, end) = if self.repeated_footnotes.contains(name) {
            ("#[", format!("<footnote-{n}>]"))
        } else {
            ("", String::new())
        };
        self.out.push_str(&format!("{start}#footnote[{body}"));
        self.mark();
        self.out.push_str(&format!("]{end}"));
    }

    /// Caption of a table. The anchors inside are written before it.
    fn caption(&mut self, it: &mut Events<'e>) -> String {
        let outer = self.anchors.replace(String::new());
        let caption = self.apart(|w| w.blocks(it));
        let anchors = std::mem::replace(&mut self.anchors, outer);
        self.add_anchors(anchors);
        caption
    }

    fn add_anchors(&mut self, anchors: Option<String>) {
        let anchors = anchors.unwrap_or_default();
        match &mut self.anchors {
            Some(outer) => outer.push_str(&anchors),
            None if !anchors.is_empty() => {
                if self.pending_sep {
                    self.out.push_str("\n\n");
                }
                self.out.push_str(&anchors);
                self.pending_sep = true;
            }
            None => {}
        }
    }

    /// Table to Typst table. Consumes up to its end.
    fn table(&mut self, it: &mut Events<'e>, alignments: &[Alignment]) {
        let line = self.line;
        let mut rows: Vec<Row> = Vec::new();
        let mut depth = 0;
        let outer = self.anchors.replace(String::new());
        self.tables += 1;
        loop {
            match it.next() {
                Some(Event::Start(Tag::Row { header })) => {
                    depth += 1;
                    rows.push(Row {
                        header,
                        line: it.line,
                        cells: Vec::new(),
                    });
                }
                Some(Event::Start(Tag::Cell(cell))) => {
                    let words = cell_words(it.content());
                    let markup = self.apart(|w| w.blocks(it));
                    if let Some(row) = rows.last_mut() {
                        row.cells.push(Cell {
                            markup,
                            words,
                            place: cell,
                            x: 0,
                        });
                    }
                }
                Some(Event::Start(_)) => {
                    let caption = self.apart(|w| w.blocks(it));
                    self.table_caption = Some(caption);
                }
                Some(Event::End) if depth > 0 => depth -= 1,
                Some(Event::End) | None => break,
                Some(_) => {}
            }
        }
        self.tables -= 1;
        let anchors = std::mem::replace(&mut self.anchors, outer);
        self.add_anchors(anchors);
        self.line = line;
        let caption = self.table_caption.take();
        let grid = match Grid::new(rows) {
            Ok(grid) => grid,
            // Not a real table: one block for each cell.
            Err(cells) => {
                self.orient(false);
                for markup in caption.into_iter().chain(cells) {
                    self.sep();
                    self.out.push_str(&markup);
                    self.pending_sep = true;
                }
                return;
            }
        };
        let table = grid.table_call(alignments);
        // Without a caption, a table in a cell is laid out by Typst alone, like
        // one with merged cells.
        let nested = self.tables > 0;
        let (table, layout) = if nested {
            (table, BlockLayout::default())
        } else {
            let words = grid.words();
            let layout = self.measure(format!("table-probe({words}, {table})"));
            if grid.merged {
                (table, layout)
            } else {
                (format!("md2pdf-table({words}, {table})"), layout)
            }
        };
        self.orient(layout.wide);

        let landscape = self.landscape_open || matches!(self.zone, Some((Zone::Landscape, _)));
        let breakable = if landscape {
            layout.tall_landscape
        } else {
            layout.tall
        };
        self.sep();
        self.out.push_str(&match caption {
            None => format!("#block(breakable: {breakable})[#{table}]"),
            Some(caption) => format!(
                "#[\n#show figure: set block(breakable: {breakable})\n#figure(block({table}), \
                 kind: table, caption: [{caption}])\n]"
            ),
        });
        self.pending_sep = true;
    }
}

/// Table row.
struct Row {
    header: bool,
    line: usize,
    cells: Vec<Cell>,
}

/// Table cell.
#[derive(Default)]
struct Cell {
    markup: String,
    words: Vec<Word>,
    /// Attributes: alignment, columns and rows that it takes.
    place: html::Cell,
    /// First column.
    x: usize,
}

/// Table where each cell has its place: Typst refuses cells that overlap or
/// leave the table.
struct Grid {
    rows: Vec<Row>,
    /// Number of rows in the header.
    header: usize,
    columns: usize,
    /// Some cells take several rows or columns.
    merged: bool,
}

impl Grid {
    /// Gives the markup of the cells back when they do not make a table, or a
    /// table that is almost empty.
    fn new(mut rows: Vec<Row>) -> Result<Self, Vec<String>> {
        const MAX_SPAN: usize = 1000;
        const MAX_EMPTY: usize = 20_000;
        rows.retain(|row| !row.cells.is_empty());
        let count = rows.iter().take_while(|row| row.header).count();
        let all_headers = |row: &Row| row.cells.iter().all(|cell| cell.place.header);
        let header = if count > 0 {
            count
        } else {
            usize::from(rows.first().is_some_and(all_headers))
        };
        // First free row of each column, as in a browser.
        let mut free: Vec<usize> = Vec::new();
        let mut merged = false;
        let total = rows.len();
        for (y, row) in rows.iter_mut().enumerate() {
            let last_row = if y < header { header } else { total };
            let mut x = 0;
            for cell in &mut row.cells {
                while free.get(x).is_some_and(|f| *f > y) {
                    x += 1;
                }
                let columns = cell.place.columns.clamp(1, MAX_SPAN);
                let columns = (0..columns)
                    .take_while(|i| free.get(x + i).is_none_or(|f| *f <= y))
                    .count();
                // Zero is for all the rows that follow.
                let rows = match cell.place.rows {
                    0 => last_row - y,
                    n => n.min(last_row - y),
                };
                free.resize(free.len().max(x + columns), 0);
                free[x..x + columns].fill(y + rows);
                (cell.x, cell.place.columns, cell.place.rows) = (x, columns, rows);
                merged |= columns > 1 || rows > 1;
                x += columns;
            }
        }
        // A column where no cell starts is only there because of a wrong
        // `colspan`.
        let mut starts = vec![0; free.len() + 1];
        for cell in rows.iter().flat_map(|row| &row.cells) {
            starts[cell.x + 1] = 1;
        }
        for x in 1..starts.len() {
            starts[x] += starts[x - 1];
        }
        let columns: usize = starts[free.len()];
        let cells: usize = rows.iter().map(|row| row.cells.len()).sum();
        if columns == 0 || columns.saturating_mul(rows.len()) > MAX_EMPTY + 4 * cells {
            let cells = rows.into_iter().flat_map(|row| row.cells);
            return Err(cells.map(|cell| cell.markup).collect());
        }
        // Empty cells fill the rows that are too short.
        let mut free = vec![0; columns];
        for (y, row) in rows.iter_mut().enumerate() {
            let mut cells = std::mem::take(&mut row.cells).into_iter().peekable();
            let mut x = 0;
            while x < columns {
                if free[x] > y {
                    x += 1;
                    continue;
                }
                let next = cells.next_if(|cell| starts[cell.x] == x);
                let mut cell = next.unwrap_or_else(|| Cell {
                    place: html::Cell {
                        columns: 1,
                        rows: 1,
                        ..Default::default()
                    },
                    x: usize::MAX,
                    ..Default::default()
                });
                if cell.x != usize::MAX {
                    cell.place.columns = starts[cell.x + cell.place.columns] - x;
                }
                cell.x = x;
                free[x..x + cell.place.columns].fill(y + cell.place.rows);
                x += cell.place.columns;
                row.cells.push(cell);
            }
        }
        Ok(Self {
            rows,
            header,
            columns,
            merged,
        })
    }

    /// Longest words of each column, in the header (bold) and in the body, as a
    /// Typst array. Their real width depends on the font, so several are kept.
    fn words(&self) -> String {
        const MAX: usize = 20;
        let mut columns: Vec<[Vec<&Word>; 2]> = vec![Default::default(); self.columns];
        for (y, row) in self.rows.iter().enumerate() {
            for cell in row.cells.iter().filter(|cell| cell.place.columns == 1) {
                columns[cell.x][usize::from(y >= self.header)].extend(&cell.words);
            }
        }
        let longest = |words: &mut Vec<&Word>| -> String {
            words.sort_by(|a, b| (b.chars, &a.markup).cmp(&(a.chars, &b.markup)));
            words.dedup();
            let min = words.first().map_or(0, |w| w.chars / 2);
            let words = words.iter().take(MAX).filter(|w| w.chars >= min);
            let words: Vec<&str> = words.map(|w| w.markup.as_str()).collect();
            words.join(" \\ ")
        };
        let columns: Vec<String> = columns
            .iter_mut()
            .map(|[head, body]| format!("([{}], [{}])", longest(head), longest(body)))
            .collect();
        format!("({},)", columns.join(", "))
    }

    /// Full `table(...)` call.
    fn table_call(&self, alignments: &[Alignment]) -> String {
        let mut out = format!("table(\n  columns: {},\n", self.columns);
        if alignments.iter().any(|a| *a != Alignment::None) {
            let names: Vec<&str> = alignments
                .iter()
                .map(|a| match a {
                    Alignment::None => "auto",
                    Alignment::Left => "left",
                    Alignment::Center => "center",
                    Alignment::Right => "right",
                })
                .collect();
            out.push_str(&format!("  align: ({},),\n", names.join(", ")));
        }
        for (y, row) in self.rows.iter().enumerate() {
            let mark = format!("{MARK}{}{MARK}", row.line);
            let cells = row.cells.iter().map(|c| self.cell_call(c, y));
            let cells = cells.collect::<Vec<_>>().join(", ");
            let first = if y == 0 && self.header > 0 {
                "table.header("
            } else {
                ""
            };
            let last = if y + 1 == self.header { ")" } else { "" };
            // A row can only hold cells of the rows above.
            let comma = if cells.is_empty() && last.is_empty() {
                ""
            } else {
                ","
            };
            out.push_str(&format!("  {mark}{first}{cells}{last}{comma}\n"));
        }
        out.push(')');
        out
    }

    fn cell_call(&self, cell: &Cell, y: usize) -> String {
        let place = &cell.place;
        let mut args: Vec<String> = Vec::new();
        if place.columns > 1 {
            args.push(format!("colspan: {}", place.columns));
        }
        if place.rows > 1 {
            args.push(format!("rowspan: {}", place.rows));
        }
        if let Some(align) = place.align {
            args.push(format!("align: {align}"));
        }
        let content = if place.header && y >= self.header {
            format!("[#strong[{}]]", cell.markup)
        } else if y == 0 && self.header == 0 && !cell.markup.is_empty() {
            // The styles write the first row in bold.
            format!("[#text(weight: \"regular\")[{}]]", cell.markup)
        } else {
            format!("[{}]", cell.markup)
        };
        if args.is_empty() {
            content
        } else {
            format!("table.cell({}){content}", args.join(", "))
        }
    }
}

/// Part of a cell that stays on one line.
#[derive(Clone, PartialEq, Eq)]
struct Word {
    /// Typst markup, with the style of the text: bold and code are wider.
    markup: String,
    chars: usize,
}

/// Words of a cell, cut where Typst can break a line.
fn cell_words(items: &[Item]) -> Vec<Word> {
    // Text and its style, in pieces: (text, bold, italic, code).
    let mut pieces: Vec<(&str, bool, bool, bool)> = Vec::new();
    // Open elements: whether each one changes the style.
    let mut open: Vec<[usize; 3]> = Vec::new();
    let mut style = [0usize; 3];
    for (event, _) in items {
        let [bold, italic, code] = style.map(|n| n > 0);
        match event {
            Event::Start(tag) => {
                let change = [
                    matches!(tag, Tag::Strong | Tag::Heading { .. }),
                    matches!(tag, Tag::Emphasis),
                    matches!(tag, Tag::CodeBlock(_)),
                ]
                .map(usize::from);
                style = std::array::from_fn(|i| style[i] + change[i]);
                open.push(change);
                if !tag.is_inline() {
                    pieces.push(("\n", false, false, false));
                }
            }
            Event::End => {
                let change = open.pop().unwrap_or_default();
                style = std::array::from_fn(|i| style[i] - change[i]);
            }
            Event::Text(t) => pieces.push((t, bold, italic, code)),
            Event::Code(t) => pieces.push((t, bold, italic, true)),
            Event::HardBreak => pieces.push(("\n", false, false, false)),
            Event::SoftBreak => pieces.push((" ", false, false, false)),
            _ => {}
        }
    }
    let text: String = pieces.iter().map(|p| p.0).collect();
    let segmenter = LineSegmenter::new_for_non_complex_scripts(Default::default());
    let mut words = Vec::new();
    let mut start = 0;
    // First piece of the word, and its place in the text.
    let (mut first, mut first_offset) = (0, 0);
    for end in segmenter.segment_str(&text).filter(|end| *end > 0) {
        let end_of_word = start + text[start..end].trim_end().len();
        let mut markup = String::new();
        while first < pieces.len() && first_offset + pieces[first].0.len() <= start {
            first_offset += pieces[first].0.len();
            first += 1;
        }
        let mut offset = first_offset;
        for (piece, bold, italic, code) in &pieces[first..] {
            if offset >= end_of_word {
                break;
            }
            let from = start.max(offset);
            let to = end_of_word.min(offset + piece.len());
            if from < to {
                let part = &piece[from - offset..to - offset];
                let mut part = if *code {
                    raw_call(part)
                } else {
                    escape_text(part)
                };
                if *italic {
                    part = format!("#emph[{part}];");
                }
                if *bold {
                    part = format!("#strong[{part}];");
                }
                markup.push_str(&part);
            }
            offset += piece.len();
        }
        if !markup.is_empty() {
            words.push(Word {
                markup,
                chars: text[start..end_of_word].chars().count(),
            });
        }
        start = end;
    }
    words
}

/// Image that Typst can read.
struct Found {
    /// Typst expression: a path, or bytes.
    source: String,
    /// Size in pixels, if it is known.
    size: Option<(usize, usize)>,
}

fn image_call(source: &str, image: &Image, size: &str) -> String {
    let mut args = source.to_string();
    if !image.alt.is_empty() {
        args.push_str(&format!(", alt: \"{}\"", escape_string(&image.alt)));
    }
    if !size.is_empty() {
        args.push_str(&format!(", {size}"));
    }
    format!("image({args})")
}

/// Size requested for an image, as arguments.
fn size_of(image: &Image) -> String {
    match (&image.width, &image.height) {
        (Some(width), _) => format!("width: {width}"),
        (None, Some(height)) => format!("height: {height}"),
        (None, None) => String::new(),
    }
}

/// Image with its size. A fixed width does not exceed the width of the page.
fn sized_image(source: &str, image: &Image) -> String {
    match image.width.as_deref().filter(|w| !w.ends_with('%')) {
        None => image_call(source, image, &size_of(image)),
        Some(w) => {
            let width = format!("width: calc.min({w}, area.width)");
            format!("layout(area => {})", image_call(source, image, &width))
        }
    }
}

/// Images of a paragraph that holds nothing else, with their lines.
fn standalone_images(items: &[Item]) -> Option<Vec<(Image, usize)>> {
    let mut images = Vec::new();
    for (event, line) in items {
        match event {
            Event::Image(image) => images.push((image.clone(), *line)),
            Event::Text(t) if t.trim().is_empty() => {}
            Event::SoftBreak | Event::HardBreak => {}
            _ => return None,
        }
    }
    (!images.is_empty()).then_some(images)
}

/// Table caption: a `Table: …` paragraph right before the table.
fn table_caption<'e>(items: &[Item<'e>]) -> Option<Vec<Item<'e>>> {
    let Some((Event::Text(first), line)) = items.first() else {
        return None;
    };
    let rest = first
        .strip_prefix("Table")?
        .trim_start()
        .strip_prefix(':')?;
    let mut caption = vec![(Event::Text(rest.trim_start().to_string().into()), *line)];
    caption.extend_from_slice(&items[1..]);
    Some(caption)
}

/// Text after the scheme of an address, in any case.
fn strip_scheme<'u>(url: &'u str, scheme: &str) -> Option<&'u str> {
    let start = url.get(..scheme.len())?;
    start
        .eq_ignore_ascii_case(scheme)
        .then(|| &url[scheme.len()..])
}

/// Address of an image for a message: the one that holds the image is cut.
fn short_url(url: &str) -> Cow<'_, str> {
    const MAX: usize = 40;
    match url.char_indices().nth(MAX) {
        Some((end, _)) if strip_scheme(url, "data:").is_some() => {
            format!("{}...", &url[..end]).into()
        }
        _ => url.into(),
    }
}

const UNREADABLE: &str = "unreadable image";
const UNSUPPORTED: &str = "unsupported image format";

/// The size limit of a JPEG only appears when the PDF is written.
const MAX_JPEG: u32 = 16_384;

/// Image written in its address, after `data:`.
fn data_image(url: &str) -> Result<Found, &'static str> {
    /// Largest image, in bytes.
    const MAX: usize = 20 * 1024 * 1024;
    /// Largest image, in pixels: a small file can hold a huge one.
    const MAX_PIXELS: usize = 100_000_000;
    const TOO_LARGE: &str = "image too large";

    let (kind, content) = url.split_once(',').ok_or(UNREADABLE)?;
    let base64 = kind.trim_end().to_ascii_lowercase().ends_with(";base64");
    // Each byte takes 4/3 characters, or three with `%`.
    if content.len() > 4 * MAX {
        return Err(TOO_LARGE);
    }
    let mut data: Vec<u8> = percent_encoding::percent_decode_str(content).collect();
    if base64 {
        data = decode_base64(&data).ok_or(UNREADABLE)?;
    }
    if data.len() > MAX {
        return Err(TOO_LARGE);
    }
    match ImageFormat::detect(&data) {
        Some(ImageFormat::Raster(RasterFormat::Exchange(format))) => {
            let size = imagesize::blob_size(&data).map_err(|_| UNREADABLE)?;
            if size.width.saturating_mul(size.height) > MAX_PIXELS {
                return Err(TOO_LARGE);
            }
            let encoded = encode_base64(&data);
            let image = RasterImage::plain(Bytes::new(data), format).map_err(|_| UNREADABLE)?;
            if format == ExchangeFormat::Jpg && image.width().max(image.height()) > MAX_JPEG {
                return Err(UNREADABLE);
            }
            let mime = match format {
                ExchangeFormat::Png => "png",
                ExchangeFormat::Jpg => "jpeg",
                ExchangeFormat::Gif => "gif",
                ExchangeFormat::Webp => "webp",
            };
            // Typst does not decode Base64, and a list of numbers would be far
            // longer. An SVG file can hold the image as it is. Its unit is 1/96
            // inch, and Typst shows an image at 72 pixels per inch by default.
            let scale = 96.0 / image.dpi().unwrap_or(72.0);
            let width = f64::from(image.width()) * scale;
            let height = f64::from(image.height()) * scale;
            let svg = format!(
                "<svg xmlns='http://www.w3.org/2000/svg' width='{width}' height='{height}'>\
                 <image width='{width}' height='{height}' \
                 href='data:image/{mime};base64,{encoded}'/></svg>"
            );
            Ok(Found {
                source: format!("bytes(\"{svg}\")"),
                size: Some((image.width() as usize, image.height() as usize)),
            })
        }
        Some(ImageFormat::Vector(VectorFormat::Svg)) => {
            let svg = String::from_utf8(data).map_err(|_| UNREADABLE)?;
            // It has no folder: it cannot show any file.
            if links_images(svg.as_bytes()) {
                return Err(UNREADABLE);
            }
            let source = format!("bytes(\"{}\")", escape_string(&svg.replace(MARK, "")));
            SvgImage::new(Bytes::from_string(svg)).map_err(|_| UNREADABLE)?;
            Ok(Found { source, size: None })
        }
        _ => Err(UNSUPPORTED),
    }
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Decodes Base64. Spaces are accepted, the final `=` can be missing.
fn decode_base64(text: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut count) = (0u32, 0);
    let text = text.trim_ascii_end();
    let text = text.strip_suffix(b"=").unwrap_or(text);
    let text = text.strip_suffix(b"=").unwrap_or(text);
    for byte in text.iter().filter(|b| !b.is_ascii_whitespace()) {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | u32::from(value);
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
            bits &= (1 << count) - 1;
        }
    }
    Some(out)
}

fn encode_base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let byte = |i: usize| u32::from(chunk.get(i).copied().unwrap_or(0));
        let bits = byte(0) << 16 | byte(1) << 8 | byte(2);
        for i in 0..4 {
            out.push(if i <= chunk.len() {
                BASE64[(bits >> (18 - 6 * i) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    out
}

/// Checks that Typst can read an image: it would refuse the whole document. A
/// document is converted twice, and can repeat an image: each file is checked
/// once.
fn check_image(source: &str, path: &Path, access: &Access) -> Result<(), &'static str> {
    type File = (PathBuf, u64, Option<SystemTime>, Access);
    static CHECKED: Mutex<BTreeMap<File, Result<(), &'static str>>> = Mutex::new(BTreeMap::new());

    let info = path.metadata().ok();
    let file = (
        path.to_path_buf(),
        info.as_ref().map_or(0, |i| i.len()),
        info.and_then(|i| i.modified().ok()),
        // An SVG can use files that another document cannot read.
        access.clone(),
    );
    let checked = || CHECKED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(result) = checked().get(&file) {
        return *result;
    }
    let result = load_image(source, path, access);
    checked().insert(file, result);
    result
}

/// Loads an image as Typst does. Typst remembers it: the compilation does not
/// decode it again.
fn load_image(source: &str, path: &Path, access: &Access) -> Result<(), &'static str> {
    let data = Bytes::new(std::fs::read(path).map_err(|_| UNREADABLE)?);
    // As in Typst, the extension comes first.
    let format = match source.rsplit_once('.').map_or("", |(_, ext)| ext) {
        "png" => ExchangeFormat::Png.into(),
        "jpg" | "jpeg" => ExchangeFormat::Jpg.into(),
        "gif" => ExchangeFormat::Gif.into(),
        "webp" => ExchangeFormat::Webp.into(),
        "svg" | "svgz" => VectorFormat::Svg.into(),
        "pdf" => VectorFormat::Pdf.into(),
        _ => ImageFormat::detect(&data).ok_or(UNSUPPORTED)?,
    };
    // A PDF, or the files an SVG links to, can only be read by a compilation.
    let compiles = || {
        let image = format!("#image(\"{}\")", escape_string(source));
        compile::compile_doc(&image, access, &Template::default()).is_ok()
    };
    let readable = match format {
        ImageFormat::Raster(RasterFormat::Exchange(format)) => RasterImage::plain(data, format)
            .is_ok_and(|image| {
                format != ExchangeFormat::Jpg || image.width().max(image.height()) <= MAX_JPEG
            }),
        ImageFormat::Raster(_) => false,
        ImageFormat::Vector(VectorFormat::Pdf) => compiles(),
        ImageFormat::Vector(VectorFormat::Svg) => {
            let linked = links_images(&data);
            SvgImage::new(data).is_ok() && (!linked || compiles())
        }
    };
    readable.then_some(()).ok_or(UNREADABLE)
}

/// Whether an SVG may show other image files. Unknown if it is compressed.
fn links_images(svg: &[u8]) -> bool {
    if svg.starts_with(&[0x1f, 0x8b]) {
        return true;
    }
    let svg = String::from_utf8_lossy(svg);
    svg.contains("image")
        && svg.split("href").skip(1).any(|after| {
            let value = after.trim_start_matches(|c: char| c.is_whitespace() || "='\"".contains(c));
            !value.starts_with('#') && !value.starts_with("data:")
        })
}

/// Longest address that Typst accepts, in bytes.
const MAX_URL: usize = 8000;

/// An image that exists or not, but that the document has no right to read.
const OUTSIDE: &str = "image outside the document folder";

/// Why an address cannot be a link of the PDF, if so. A PDF reader could run
/// `javascript:`, or open a program or a network share.
fn link_problem(url: &str) -> Option<&'static str> {
    const SCHEMES: [&str; 5] = ["http", "https", "mailto", "tel", "ftp"];
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Some("without an address");
    }
    if url.len() > MAX_URL {
        return Some("with an address that is too long");
    }
    let scheme = trimmed
        .find([':', '/', '\\', '?', '#'])
        .filter(|end| trimmed[*end..].starts_with(':'))
        .map(|end| trimmed[..end].to_ascii_lowercase());
    let known = scheme.is_none_or(|s| SCHEMES.contains(&s.as_str()));
    let network = trimmed.replace('\\', "/").starts_with("//");
    (!known || network).then_some("with an address of a kind that is not accepted")
}

/// Raw text given as a string. The semicolon ends the call: what follows is not
/// code.
fn raw_call(code: &str) -> String {
    format!("#raw(\"{}\");", escape_string(code))
}

/// Whether markup ends with the `]` of a call, and not with an escaped one.
fn ends_with_call(markup: &str) -> bool {
    markup
        .strip_suffix(']')
        .is_some_and(|before| !ends_with_backslash(before))
}

/// Whether markup ends with a backslash that is not itself escaped.
fn ends_with_backslash(markup: &str) -> bool {
    let kept = markup.trim_end_matches('\\');
    (markup.len() - kept.len()) % 2 == 1
}

/// Removes the end spaces, and a last line break: its backslash would escape
/// the bracket that comes next.
fn trim_markup(markup: &str) -> &str {
    let mut markup = markup.trim_end();
    while ends_with_backslash(markup) {
        markup = markup[..markup.len() - 1].trim_end();
    }
    markup
}

/// Finds a web address: (text before, address, text after).
fn split_url(text: &str) -> Option<(&str, &str, &str)> {
    let start = [text.find("https://"), text.find("http://")]
        .into_iter()
        .flatten()
        .min()?;
    let tail = &text[start..];
    let end = tail
        .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '«' | '»'))
        .unwrap_or(tail.len());
    let mut url = tail[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', '\'']);
    // An unmatched closing parenthesis belongs to the sentence.
    let opened = url.matches('(').count();
    let mut closed = url.matches(')').count();
    while url.ends_with(')') && closed > opened {
        url = url[..url.len() - 1].trim_end_matches(['.', ',', ';', ':', '!', '?']);
        closed -= 1;
    }
    if url.ends_with("//") || url.len() > MAX_URL {
        return None;
    }
    Some((&text[..start], url, &tail[url.len()..]))
}

/// Visible text of an inline fragment, without link addresses or images, which
/// take no text width.
fn visible_text(items: &[Item]) -> String {
    let mut text = String::new();
    for (event, _) in items {
        match event {
            Event::Text(t) | Event::Code(t) => text.push_str(t),
            Event::HardBreak => text.push('\n'),
            Event::SoftBreak => text.push(' '),
            _ => {}
        }
    }
    text
}

/// Raw delimiter (backticks) longer than any run in the content.
fn fence_for(content: &str, min: usize) -> String {
    let mut max_run = 0;
    let mut run = 0;
    for ch in content.chars() {
        if ch == '`' {
            run += 1;
            max_run = max_run.max(run);
        } else {
            run = 0;
        }
    }
    let n = (max_run + 1).max(min).max(1); // at least `min` backticks
    "`".repeat(n)
}

/// Plain language name, `[A-Za-z][A-Za-z0-9-]*`, that starts the info string:
/// `rust` for `rust,ignore` or `{.rust}`. Typst would add any other to the code.
fn sanitize_lang(info: &str) -> String {
    let name = info.trim_start_matches(['{', '.', ' ']);
    if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return String::new();
    }
    name.chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn conv(md: &str) -> ConvertResult {
        let base = std::env::temp_dir().join("md2pdf-conv-tests");
        fs::create_dir_all(&base).unwrap();
        convert(
            md,
            &ConvertOptions {
                base_dir: base,
                ..Default::default()
            },
        )
    }

    fn conv_in(md: &str, base: &std::path::Path) -> ConvertResult {
        convert(
            md,
            &ConvertOptions {
                base_dir: base.to_path_buf(),
                ..Default::default()
            },
        )
    }

    /// Conversion where each measured block is too wide, or not.
    fn conv_wide(md: &str, wide: &[bool]) -> ConvertResult {
        let layouts: Vec<BlockLayout> = wide
            .iter()
            .map(|w| BlockLayout {
                wide: *w,
                ..Default::default()
            })
            .collect();
        convert_with(md, &ConvertOptions::default(), &layouts)
    }

    fn titled(md: &str, known: Option<&str>) -> ConvertResult {
        convert(
            md,
            &ConvertOptions {
                extract_title: true,
                title: known.map(str::to_string),
                ..Default::default()
            },
        )
    }

    #[test]
    fn heading_and_paragraph() {
        assert_eq!(
            conv("# Titre\n\nUn paragraphe.").body,
            "= Titre\n\nUn paragraphe.\n"
        );
    }

    #[test]
    fn heading_level2() {
        assert_eq!(conv("## Sous-titre").body, "== Sous-titre\n");
    }

    #[test]
    fn inline_marks() {
        assert_eq!(
            conv("Voici **du gras**, _de l'italique_ et `du code`.").body,
            "Voici *du gras*, _de l'italique_ et `du code`.\n"
        );
    }

    #[test]
    fn softbreak_becomes_space() {
        assert_eq!(conv("ligne a\nligne b").body, "ligne a ligne b\n");
    }

    #[test]
    fn hostile_text_is_escaped() {
        // Unpaired characters are literal text in CommonMark, and must come
        // out escaped in Typst.
        let r = conv("Symboles : # a*b 2_3 < et > @ ~ $ \\ `seul");
        assert_eq!(
            r.body,
            "Symboles : \\# a\\*b 2\\_3 \\< et \\> \\@ \\~ \\$ \\\\ \\`seul\n"
        );
    }

    #[test]
    fn nested_and_ordered_lists() {
        assert_eq!(
            conv("- a\n- b\n  - b1\n\n1. premier\n2. deuxième").body,
            "- a\n- b\n  - b1\n\n+ premier\n+ deuxième\n"
        );
    }

    #[test]
    fn task_lists() {
        assert_eq!(
            conv("- [x] fait\n- [ ] à faire").body,
            "- ☑ fait\n- ☐ à faire\n"
        );
    }

    #[test]
    fn code_block_with_language() {
        assert_eq!(
            conv("```rust\nfn main() {}\n```").body,
            "```rust\nfn main() {}\n```\n"
        );
    }

    #[test]
    fn code_block_with_backticks_gets_longer_fence() {
        assert_eq!(
            conv("````\ncontenu ``` triple\n````").body,
            "````\ncontenu ``` triple\n````\n"
        );
    }

    #[test]
    fn indented_code_block_has_no_language() {
        assert_eq!(conv("    code simple").body, "```\ncode simple\n```\n");
    }

    #[test]
    fn blockquote() {
        assert_eq!(
            conv("> Une citation").body,
            "#quote(block: true)[Une citation]\n"
        );
    }

    #[test]
    fn rule_becomes_line() {
        assert!(conv("a\n\n---").body.starts_with("a\n\n#line("));
    }

    #[test]
    fn link() {
        assert_eq!(
            conv("[Un lien](https://ex.fr)").body,
            "#link(\"https://ex.fr\")[Un lien]\n"
        );
    }

    #[test]
    fn link_with_markup_label() {
        assert_eq!(
            conv("[**gras** en lien](https://ex.fr)").body,
            "#link(\"https://ex.fr\")[*gras* en lien]\n"
        );
    }

    #[test]
    fn inline_footnote_is_inlined_at_reference() {
        assert_eq!(
            conv("Un mot[^1].\n\n[^1]: la définition").body,
            "Un mot#footnote[la définition].\n"
        );
    }

    #[test]
    fn missing_image_gives_placeholder_and_warning() {
        let r = conv("![alt](inconnu.png)");
        assert_eq!(
            r.body,
            "#block(stroke: 0.5pt, inset: 8pt)[⚠ missing image: inconnu.png]\n"
        );
        assert_eq!(r.warnings.len(), 1);
        assert!(r.warnings[0].contains("inconnu.png"));
    }

    #[test]
    fn existing_image_is_referenced() {
        let base = std::env::temp_dir().join("md2pdf-conv-img-ok");
        fs::create_dir_all(&base).unwrap();
        fs::write(
            base.join("img.png"),
            include_bytes!("../tests/fixtures/1x1.png"),
        )
        .unwrap();
        let r = conv_in("![alt](img.png)", &base);
        assert_eq!(r.body, "#align(center, image(\"img.png\", alt: \"alt\"))\n");
        assert!(r.warnings.is_empty());
    }

    #[test]
    fn empty_markdown() {
        let r = conv("");
        assert_eq!(r.body, "");
        assert!(r.warnings.is_empty());
    }

    #[test]
    fn html_is_read_and_words_in_brackets_stay() {
        let r = conv("<div>x</div>\n\na <b>gras</b> Vec<T>");
        assert_eq!(r.body, "x\n\na *gras* Vec\\<T\\>\n");
        assert!(r.warnings.is_empty());
    }

    #[test]
    fn base64_goes_both_ways() {
        for data in ["", "a", "ab", "abc", "abcd\u{ff}"] {
            let encoded = encode_base64(data.as_bytes());
            assert_eq!(decode_base64(encoded.as_bytes()).unwrap(), data.as_bytes());
        }
        assert_eq!(encode_base64(b"ab"), "YWI=");
        assert_eq!(decode_base64(b"YW\nI").unwrap(), b"ab");
        assert_eq!(decode_base64(b"YW\"I"), None);
    }

    #[test]
    fn simple_table() {
        assert_eq!(
            conv("| A | B |\n|---|---|\n| 1 | 2 |").body,
            "#block(breakable: false)[#md2pdf-table((([A], [1]), ([B], [2]),), table(\n  columns: 2,\n  table.header([A], [B]),\n  [1], [2],\n))]\n"
        );
    }

    #[test]
    fn table_cell_with_markup_chars() {
        // `\|` and `\*` are escaped Markdown: literal, then escaped again
        // for Typst.
        let r = conv("| a\\|b \\*x\\* | ok |\n|---|---|\n| y | z |");
        assert_eq!(
            r.body,
            "#block(breakable: false)[#md2pdf-table((([\\*x\\* \\ a| \\ b], [y]), ([ok], [z]),), table(\n  columns: 2,\n  table.header([a|b \\*x\\*], [ok]),\n  [y], [z],\n))]\n"
        );
    }

    #[test]
    fn table_empty_cell() {
        assert_eq!(
            conv("|  |  |\n|---|---|\n| y | z |").body,
            "#block(breakable: false)[#md2pdf-table((([], [y]), ([], [z]),), table(\n  columns: 2,\n  table.header([], []),\n  [y], [z],\n))]\n"
        );
    }

    #[test]
    fn table_cell_with_inline_markup() {
        let r = conv("| **gras** | [lien](u) |\n|---|---|\n| y | z |");
        assert_eq!(
            r.body,
            "#block(breakable: false)[#md2pdf-table((([#strong[gras];], [y]), ([lien], [z]),), table(\n  columns: 2,\n  table.header([*gras*], [#link(\"u\")[lien]]),\n  [y], [z],\n))]\n"
        );
    }

    #[test]
    fn words_of_a_cell_follow_the_line_breaks_and_the_style() {
        let md = "| A |\n|---|\n| ZZ80-44 pre-fix **bo**ld `a_b c` |";
        let items = html::read(md, true).items;
        let start = |(e, _): &Item| matches!(e, Event::Text(t) if t.starts_with("ZZ"));
        let start = items.iter().position(start).unwrap();
        let words: Vec<String> = cell_words(&items[start..])
            .into_iter()
            .map(|w| w.markup)
            .collect();
        // No break between a hyphen and a digit.
        let expected = [
            "ZZ80\\-44",
            "pre-",
            "fix",
            "#strong[bo];ld",
            "#raw(\"a_b\");",
            "#raw(\"c\");",
        ];
        assert_eq!(words, expected);
    }

    #[test]
    fn table_column_count_variants() {
        let one = conv("| x |\n|---|\n| y |");
        assert!(one.body.contains("columns: 1,"));
        let eight = conv("| a | b | c | d | e | f | g | h |\n|---|---|---|---|---|---|---|---|\n| 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 |");
        assert!(eight.body.contains("columns: 8,"));
    }

    #[test]
    fn wide_code_wraps_in_landscape() {
        let long = "x".repeat(100);
        let md = format!("intro\n\n```x\n{long}\n```\n\noutro");
        let expected = format!("intro\n\n#page(flipped: true)[\n```x\n{long}\n```\n]\n\noutro\n");
        assert_eq!(conv_wide(&md, &[true, true]).body, expected);
    }

    #[test]
    fn wide_table_wraps_in_landscape() {
        let long = "c".repeat(100);
        let md = format!("| {long} |\n|---|\n| y |");
        let expected = format!(
            "#page(flipped: true)[\n#block(breakable: false)[#md2pdf-table((([{long}], [y]),), table(\n  columns: 1,\n  table.header([{long}]),\n  [y],\n))]\n]\n"
        );
        assert_eq!(conv_wide(&md, &[true, true]).body, expected);
    }

    #[test]
    fn adjacent_wide_blocks_share_one_landscape_section() {
        let long = "c".repeat(100);
        let md = format!("| {long} |\n|---|\n| y |\n\n```x\n{long}\n```");
        let expected = format!(
            "#page(flipped: true)[\n#block(breakable: false)[#md2pdf-table((([{long}], [y]),), table(\n  columns: 1,\n  table.header([{long}]),\n  [y],\n))]\n\n```x\n{long}\n```\n]\n"
        );
        assert_eq!(conv_wide(&md, &[true, true]).body, expected);
    }

    #[test]
    fn hostile_text_survives_block_and_inline() {
        // `]` must be escaped: it would close a content block or a link.
        let r = conv("crochet ] fermé");
        assert_eq!(r.body, "crochet \\] fermé\n");
    }

    #[test]
    fn strikethrough_renders_strike() {
        let r = conv("un ~barré~ et **gras**");
        assert!(r.body.contains("#strike[barré]"), "body: {}", r.body);
    }

    #[test]
    fn ordered_list_with_start_uses_enum() {
        let r = conv("3. un\n4. deux\n");
        assert!(r.body.contains("#enum(start: 3)"), "body: {}", r.body);
        assert!(
            r.body.contains("un") && r.body.contains("deux"),
            "body: {}",
            r.body
        );
        let r1 = conv("1. un\n2. deux\n");
        assert!(!r1.body.contains("#enum"), "liste 1..2 : {}", r1.body);
        assert!(r1.body.contains("+ "), "body: {}", r1.body);
    }

    #[test]
    fn wide_narrow_wide_switches_twice() {
        let md = format!(
            "```\n{}\n```\n\ntexte\n\n```\n{}\n```\n",
            "y".repeat(100),
            "z".repeat(100)
        );
        let r = conv_wide(&md, &[true, true]);
        assert_eq!(
            r.body.matches("#page(flipped: true)[").count(),
            2,
            "body: {}",
            r.body
        );
        assert!(r.body.trim_end().ends_with(']'), "body: {}", r.body);
    }

    #[test]
    fn trailing_wide_block_is_closed() {
        let md = format!("texte\n\n```\n{}\n```\n", "q".repeat(120));
        let r = conv_wide(&md, &[true, true]);
        assert_eq!(
            r.body.matches("#page(flipped: true)[").count(),
            1,
            "body: {}",
            r.body
        );
        assert!(r.body.trim_end().ends_with(']'), "body: {}", r.body);
    }

    #[test]
    fn table_cell_with_backticks_renders_raw_inline() {
        let r = conv("| `code` | x |\n|---|---|\n| 1 | 2 |\n");
        assert!(r.body.contains("`code`"), "body: {}", r.body);
        assert!(r.body.contains("columns: 2"), "body: {}", r.body);
    }

    #[test]
    fn absolute_image_path_is_referenced() {
        let base = std::env::temp_dir().join("md2pdf-conv-abs-img");
        fs::create_dir_all(&base).unwrap();
        let abs = base.join("abs.png");
        fs::write(&abs, include_bytes!("../tests/fixtures/1x1.png")).unwrap();
        let opts = ConvertOptions {
            base_dir: PathBuf::from("/nonexistent"),
            access: Access::new(&base),
            ..Default::default()
        };
        let r = convert(&format!("![alt]({})", abs.display()), &opts);
        assert!(r.body.contains("image(\""), "body: {}", r.body);
        assert!(!r.body.contains("missing image"), "body: {}", r.body);
        assert!(r.warnings.is_empty(), "warnings : {:?}", r.warnings);
    }

    #[test]
    fn task_list_with_paragraphs_keeps_its_boxes() {
        assert_eq!(conv("- [x] a\n\n- [ ] b").body, "- ☑ a\n- ☐ b\n");
    }

    #[test]
    fn numbered_list_continues_after_a_code_block() {
        assert_eq!(
            conv("1. un\n\n   ```sh\n   a\n     b\n   ```\n2. deux").body,
            "+ un\n\n  ```sh\n  a\n    b\n  ```\n+ deux\n"
        );
    }

    #[test]
    fn cell_text_after_markup_is_kept() {
        let r = conv("| a |\n|---|\n| **b** c<br>d |");
        assert!(r.body.contains("[*b* c\\\nd]"), "{}", r.body);
        assert!(r.warnings.is_empty());
    }

    #[test]
    fn column_alignment_is_kept() {
        let r = conv("| a | b |\n|:-:|---|\n| 1 | 2 |");
        assert!(r.body.contains("align: (center, auto,)"), "{}", r.body);
    }

    #[test]
    fn heading_follows_its_wide_block() {
        let long = "x".repeat(100);
        let r = conv_wide(&format!("intro\n\n## T\n\n```\n{long}\n```"), &[true]);
        assert!(
            r.body
                .starts_with("intro\n\n#page(flipped: true)[\n== T\n\n```"),
            "{}",
            r.body
        );
    }

    #[test]
    fn landscape_and_page_break_markers() {
        assert_eq!(
            conv("a\n\n<!-- landscape -->\nb\n<!-- /landscape -->\n\nc\n<!-- page-break -->\nd")
                .body,
            "a\n\n#page(flipped: true)[\nb\n]\n\nc\n\n#pagebreak(weak: true)\n\nd\n"
        );
    }

    #[test]
    fn portrait_marker_keeps_a_wide_block_in_portrait() {
        let md = "<!-- portrait -->\n```\nx\n```\n<!-- /portrait -->\n\n```\ny\n```";
        let r = conv_wide(md, &[true, true]);
        assert!(r.body.starts_with("```\nx\n```"), "{}", r.body);
        assert_eq!(r.body.matches("#page(").count(), 1);
    }

    #[test]
    fn unbalanced_markers_warn() {
        assert_eq!(conv("<!-- landscape -->\na").warnings.len(), 1);
        assert_eq!(conv("a\n\n<!-- /landscape -->").warnings.len(), 1);
        assert_eq!(conv("- a\n\n  <!-- landscape -->\n").warnings.len(), 1);
        assert_eq!(conv("::: landscape\na\n:::").warnings.len(), 1);
    }

    #[test]
    fn title_is_taken_from_the_document() {
        let r = titled("# Mon *titre*\n\n## A\n\n### B", None);
        assert_eq!(r.title.as_deref(), Some("Mon titre"));
        assert_eq!(r.body, "= A\n\n== B\n");
    }

    #[test]
    fn several_top_headings_are_not_a_title() {
        let r = titled("# A\n\n# B", None);
        assert_eq!(r.title, None);
        assert_eq!(r.body, "= A\n\n= B\n");
    }

    #[test]
    fn known_title_is_not_repeated() {
        assert_eq!(titled("# T\n\n## A", Some("T")).body, "= A\n");
        // The title of the metadata replaces the one of the document.
        assert_eq!(titled("# X\n\n## A", Some("T")).body, "= A\n");
    }

    #[test]
    fn html_images_carry_a_width() {
        let base = tempfile::tempdir().unwrap();
        fs::write(
            base.path().join("i.png"),
            include_bytes!("../tests/fixtures/1x1.png"),
        )
        .unwrap();
        let r = conv_in("<img src=\"i.png\" alt=\"A b\" width=\"50%\">", base.path());
        assert_eq!(
            r.body,
            "#align(center, image(\"i.png\", alt: \"A b\", width: 50%))\n"
        );
        let r = conv_in("un <img src='i.png' width=20 /> icône", base.path());
        assert_eq!(r.body, "un #box(image(\"i.png\", width: 15pt)); icône\n");
        assert!(r.warnings.is_empty());
    }

    #[test]
    fn wide_block_in_manual_landscape_opens_nothing_more() {
        let r = conv_wide(
            "<!-- landscape -->\n```\nx\n```\n<!-- /landscape -->",
            &[true],
        );
        assert_eq!(r.body.matches("#page(").count(), 1);
    }

    #[test]
    fn auto_landscape_can_be_disabled() {
        let opts = ConvertOptions {
            auto_landscape: false,
            ..Default::default()
        };
        let wide = BlockLayout {
            wide: true,
            ..Default::default()
        };
        assert!(!convert_with("```\nx\n```", &opts, &[wide])
            .body
            .contains("#page("));
    }

    #[test]
    fn internal_links_reach_headings() {
        let r =
            conv("[a](#détails) [b](#1-intro) [c](#intro) [d](#rien)\n\n# 1. Intro\n\n# Détails");
        assert_eq!(
            r.body,
            "#link(<heading-2>)[a] #link(<heading-1>)[b] #link(<heading-1>)[c] d\n\n\
             = 1\\. Intro <heading-1>\n\n= Détails <heading-2>\n"
        );
        assert_eq!(r.warnings.len(), 1);
    }

    #[test]
    fn emphasis_inside_a_word() {
        assert_eq!(conv("**gras**partiel").body, "#strong[gras]partiel\n");
    }

    #[test]
    fn text_after_a_call_is_not_code() {
        assert_eq!(conv("[a](u)(b)").body, "#link(\"u\")[a];(b)\n");
    }

    #[test]
    fn bare_url_is_a_link() {
        assert_eq!(
            conv("Voir (https://a.fr/b_c).").body,
            "Voir (#link(\"https://a.fr/b_c\")[https:\\//a.fr/b\\_c]).\n"
        );
    }

    #[test]
    fn html_comments_are_dropped() {
        let r = conv("a\n\n<!-- note -->\n\nb");
        assert_eq!(r.body, "a\n\nb\n");
        assert!(r.warnings.is_empty());
    }
}
