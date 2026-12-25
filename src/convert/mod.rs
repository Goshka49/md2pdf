//! Markdown to Typst markup conversion.

use crate::access::{Access, Refusal};
use crate::directives::{Directive, List, Zone};
use crate::disk;
use crate::escape::{escape_string, escape_text, is_newline};
use crate::html::{self, Event, Image, Item, Tag};
use crate::layout::BlockLayout;
use crate::{compile, remote, template::Template};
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

mod anchors;
mod bibliography;
mod chapters;
mod code;
mod images;
mod math;
mod mermaid;
mod tables;

use anchors::*;
pub use bibliography::Citation;
use bibliography::{cited, drop_broken, has_citation, limit_citations, read_citations, SourceList};
pub use chapters::{convert_chapters, Chapter};
use code::*;
pub(crate) use images::check_image;
use images::*;
use mermaid::is_mermaid;
use tables::*;

/// Conversion options.
#[derive(Clone)]
pub struct ConvertOptions {
    /// Automatically turn wide blocks to landscape (`<!-- landscape -->` always
    /// works).
    pub auto_landscape: bool,
    /// The template displays the document title: a level 1 heading opening the
    /// Markdown is not repeated in the body.
    pub extract_title: bool,
    /// Keep this heading in the body, unless it repeats the title of the metadata:
    /// it is the one of a chapter.
    pub keep_heading: bool,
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
    /// Read `$...$` as formulas.
    pub math: bool,
    /// Look of the Mermaid diagrams.
    pub mermaid: crate::mermaid::Options,
    /// Images that can be downloaded.
    pub remote: remote::Options,
    /// Sources that can be cited.
    pub bibliography: crate::bibliography::Options,
    /// Start of the Typst labels, which are unique in the whole PDF.
    pub prefix: String,
}

impl Default for ConvertOptions {
    fn default() -> Self {
        Self {
            auto_landscape: true,
            extract_title: false,
            keep_heading: false,
            title: None,
            base_dir: PathBuf::new(),
            absolute_images: false,
            access: Access::default(),
            first_line: None,
            math: true,
            mermaid: Default::default(),
            remote: Default::default(),
            bibliography: Default::default(),
            prefix: String::new(),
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
    let chapter = Chapter {
        markdown,
        opts: opts.clone(),
        file: None,
        title: None,
    };
    convert_chapters(&[chapter], layouts).remove(0)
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

    /// Next event that is not an anchor.
    fn peek_after_anchors(&self) -> Option<&Event<'e>> {
        let mut events = self.items.as_slice().iter().map(|(event, _)| event);
        events.find(|event| !matches!(event, Event::Anchor(_)))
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
fn extract_title(items: &mut Vec<Item>, known: Option<&str>, keep: bool) -> Option<String> {
    let mut found = None;
    let opening = opening_title(items).filter(|_| !keep || known.is_none());
    if let Some((place, text)) = opening {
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
    for ev in Parser::new_ext(markdown, Options::ENABLE_TABLES | Options::ENABLE_MATH) {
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
    /// Depth of the current lines of text, and of the styles inside.
    inline_depth: usize,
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
    /// Target of each internal link, by its address. `None` if there is none.
    targets: HashMap<String, Option<Target>>,
    /// Labels of the targets whose number is shown. Marks are written around
    /// these elements, for Typst to find them.
    numbered: HashSet<String>,
    /// Anchors to write just before the next block.
    held: Vec<String>,
    /// Numbered targets whose element is being written.
    opened: Vec<String>,
    /// The same for a formula, in a line of text.
    before_math: Vec<String>,
    /// Targets whose number was searched, and whether it is missing.
    searched: HashMap<String, bool>,
    /// Target of the link being written, if a `#` stands for its number.
    number_of: Option<String>,
    /// Caption of the next table.
    table_caption: Option<String>,
    /// Caption of the next diagram.
    figure_caption: Option<String>,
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
    /// List of the sources, if it is not written yet.
    source_list: &'a mut SourceList,
}

impl<'a, 'e> TypstWriter<'a, 'e> {
    fn new(
        opts: &'a ConvertOptions,
        targets: HashMap<String, Option<Target>>,
        source_list: &'a mut SourceList,
    ) -> Self {
        Self {
            opts,
            out: String::new(),
            footnotes: HashMap::new(),
            footnote_labels: HashMap::new(),
            repeated_footnotes: HashSet::new(),
            footnote_depth: 0,
            inline_depth: 0,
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
            numbered: HashSet::new(),
            held: Vec::new(),
            opened: Vec::new(),
            before_math: Vec::new(),
            searched: HashMap::new(),
            number_of: None,
            table_caption: None,
            figure_caption: None,
            align: None,
            tables: 0,
            anchors: None,
            in_link: false,
            in_heading: false,
            source_list,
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

    /// Prepares the place of a block, after a blank line if needed, with the
    /// anchors that lead to it.
    fn sep(&mut self) {
        self.gap();
        let start = self.out.len();
        self.place_anchors();
        if self.out.len() > start {
            self.out.push_str("\n\n");
        }
    }

    /// The same without the anchors, for what only changes the page.
    fn gap(&mut self) {
        if self.pending_sep && !self.out.is_empty() {
            self.out.push_str("\n\n");
        }
        self.pending_sep = false;
        self.mark();
    }

    /// Writes the anchors kept for the next block.
    fn place_anchors(&mut self) {
        for label in std::mem::take(&mut self.held) {
            self.write_anchor(&format!("#[#metadata(none)<{label}>]"));
            if self.numbered.contains(&label) {
                self.mark_target(&label, "from");
                self.opened.push(label);
            }
        }
    }

    /// Mark before or after an element whose number is shown. In a table, it
    /// stays in its cell, unlike the anchors.
    fn mark_target(&mut self, label: &str, side: &str) {
        self.out
            .push_str(&format!("#[#metadata(none)<{label}-{side}>]"));
    }

    /// Writes something apart, inside another block. Returns its markup.
    fn apart(&mut self, write: impl FnOnce(&mut Self)) -> String {
        let out = std::mem::take(&mut self.out);
        let pending_sep = std::mem::take(&mut self.pending_sep);
        let landscape_open = std::mem::take(&mut self.landscape_open);
        let headings_at = self.headings_at.take();
        let caption = self.table_caption.take();
        let held = std::mem::take(&mut self.held);
        self.nested += 1;
        write(self);
        self.nested -= 1;
        self.pending_sep = pending_sep;
        self.landscape_open = landscape_open;
        self.headings_at = headings_at;
        self.table_caption = caption;
        self.held = held;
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
                self.gap();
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
                self.gap();
                self.out.push_str("#colbreak(weak: true)");
                self.pending_sep = true;
            }
            Directive::PageBreak => self.page_break(),
            Directive::List(list) => {
                let name = list.name();
                let probe = format!("missing-probe(md2pdf-is-empty(\"{name}\"))");
                if self.measure(probe).missing {
                    self.warn(empty_list(list));
                }
                self.sep();
                self.out.push_str(&format!("#md2pdf-list(\"{name}\")"));
                self.pending_sep = true;
            }
            Directive::Bibliography => self.source_list(),
            Directive::Open(zone) => {
                self.close_zone();
                self.zone = Some((zone, self.line));
                if zone == Zone::Landscape {
                    self.gap();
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
        self.gap();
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
                self.place_anchors();
                it.next();
                return false;
            }
            Some(Event::Anchor(_)) => self.hold_anchor(it),
            Some(Event::TaskListMarker(_)) if self.out.is_empty() => self.inline_step(it),
            Some(event) if event.is_block() => {
                if let Some(event) = it.next() {
                    self.block(event, it);
                }
            }
            // Text of a list item or a cell.
            Some(_) => {
                self.line = it.next_line();
                self.gap();
                self.place_anchors();
                self.inline(it);
                self.pending_sep = true;
            }
        }
        true
    }

    /// Keeps an anchor for the block that follows.
    fn hold_anchor(&mut self, it: &mut Events<'e>) {
        if let Some(Event::Anchor(label)) = it.next() {
            self.held.push(label);
        }
    }

    /// Writes a block. One that can have a number is marked for the links that
    /// show it.
    fn block(&mut self, ev: Event<'e>, it: &mut Events<'e>) {
        let has_number = matches!(
            &ev,
            Event::Start(
                Tag::Paragraph
                    | Tag::Heading { .. }
                    | Tag::Table(_)
                    | Tag::CodeBlock(_)
                    | Tag::Align(_)
            )
        );
        let outer = std::mem::take(&mut self.opened);
        self.write_block(ev, it);
        for label in std::mem::replace(&mut self.opened, outer) {
            if has_number {
                self.mark_target(&label, "to");
            }
        }
    }

    /// Handles a block-level event.
    fn write_block(&mut self, ev: Event<'e>, it: &mut Events<'e>) {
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
                if let Some(caption) = caption_of("Figure", &events) {
                    if matches!(it.peek_after_anchors(), Some(Event::Start(Tag::CodeBlock(l))) if is_mermaid(l))
                    {
                        self.figure_caption = Some(self.caption(&mut Events::new(caption)));
                        return;
                    }
                }
                if let Some(caption) = caption_of("Table", &events) {
                    if matches!(it.peek_after_anchors(), Some(Event::Start(Tag::Table(_)))) {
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
            Event::Start(Tag::CodeBlock(language)) if is_mermaid(&language) => {
                self.mermaid(it, &language);
            }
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
            self.hold_anchor(it);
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
        self.cited_images(images);
    }

    /// Running text: escaped, with clickable web addresses.
    fn text(&mut self, text: &str) {
        let mut rest = text;
        if let Some(label) = self.number_of.clone() {
            while let Some((before, after)) = split_number(rest) {
                self.push_text(before);
                self.out.push_str(&format!("#md2pdf-number(\"{label}\");"));
                rest = after;
            }
        }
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

    /// Ends a `#f[...]` call, maybe with a point after it, before something else
    /// than a text: a citation can start with `.name(...)`, and `._a_` is a name.
    fn end_call(&mut self) {
        let call = self.out.strip_suffix('.').unwrap_or(&self.out);
        if ends_with_call(call) {
            self.out.insert(call.len(), ';');
        }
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
            Some(
                Event::FootnoteReference(_)
                | Event::Anchor(_)
                | Event::Cite(_)
                | Event::Start(Tag::Link(_)),
            ) => true,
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
        self.inline_depth += 1;
        while it
            .peek()
            .is_some_and(|event| *event != Event::End && !event.is_block())
        {
            self.inline_step(it);
        }
        self.inline_depth -= 1;
    }

    /// Consumes and renders one inline element.
    fn inline_step(&mut self, it: &mut Events<'e>) {
        let event = it.next();
        self.line = it.line;
        // An anchor leads to a formula if nothing is between them.
        let before_math = match &event {
            Some(event) if is_blank(&[(event.clone(), 0)]) => Vec::new(),
            _ => std::mem::take(&mut self.before_math),
        };
        match event {
            Some(Event::Text(t)) => self.text(&t),
            Some(Event::Code(c)) => self.raw_inline(&c),
            Some(Event::Cite(citation)) => {
                self.end_call();
                self.cite(&citation);
            }
            Some(Event::Math { latex, display }) => {
                self.math(&latex, display);
                for label in before_math.iter().filter(|_| display) {
                    self.mark_target(label, "to");
                }
            }
            Some(Event::SoftBreak) => self.out.push(' '),
            Some(Event::HardBreak) => self.line_break(),
            Some(Event::Start(Tag::Strong)) => self.styled(it, '*', "strong"),
            Some(Event::Start(Tag::Emphasis)) => {
                self.end_call();
                self.styled(it, '_', "emph");
            }
            Some(Event::Start(Tag::Style(function))) => {
                self.out.push_str(&format!("#{function}["));
                self.inline(it);
                it.next(); // End
                self.out.push(']');
            }
            Some(Event::Start(Tag::Link(url))) => self.link(&url, it),
            Some(Event::Image(image)) => self.inline_image(image),
            Some(Event::FootnoteReference(name)) => self.footnote_at(&name),
            Some(Event::TaskListMarker(checked)) => {
                // The font of the code is always there: another one could be missing,
                // or show an emoji.
                let mark = if checked { '☑' } else { '☐' };
                self.out.push_str(&format!(
                    "#text(font: \"DejaVu Sans Mono\", size: 1.25em)[{mark}] "
                ));
            }
            Some(Event::Anchor(label)) => {
                self.write_anchor(&format!("#[#metadata(none)<{label}>]"));
                if self.numbered.contains(&label) {
                    self.mark_target(&label, "from");
                    self.before_math.push(label);
                }
            }
            _ => {}
        }
    }

    /// Link, or its text alone if it leads nowhere. Consumes its end.
    fn link(&mut self, url: &str, it: &mut Events<'e>) {
        let internal = self.targets.get(url).cloned();
        let blank = internal.is_some() && is_blank(it.content());
        let target = match &internal {
            Some(None) => {
                self.warn(format!("internal link without a matching heading: {url}"));
                None
            }
            Some(Some(target)) => {
                if wants_number(it.content()) {
                    self.check_number(url, target);
                }
                Some(format!("<{}>", target.label))
            }
            None if link_problem(url).is_some() => {
                self.warn_link(url, it);
                None
            }
            None => Some(format!("\"{}\"", escape_string(url))),
        };
        let internal = internal.flatten();
        let Some(address) = target else {
            self.link_text(it);
            if blank {
                let name = url.rsplit('#').next().unwrap_or(url);
                self.push_text(&decode(name));
            }
            return;
        };
        let outer = self.anchors.replace(String::new());
        let start = std::mem::take(&mut self.out);
        let number_of = internal.as_ref().map(|target| target.label.clone());
        let number_of = std::mem::replace(&mut self.number_of, number_of);
        self.link_text(it);
        self.number_of = number_of;
        let text = std::mem::replace(&mut self.out, start);
        // Typst does not find a target inside the link that leads to it.
        let anchors = std::mem::replace(&mut self.anchors, outer);
        self.write_anchor(&anchors.unwrap_or_default());
        self.out.push_str(&match internal.filter(|_| blank) {
            Some(target) => format!(
                "#md2pdf-ref(\"{}\")[{}]",
                target.label,
                escape_text(&target.text.replace(is_newline, " "))
            ),
            None => format!("#link({address})[{text}]"),
        });
    }

    /// Reports a link to something without a number, which only Typst knows.
    fn check_number(&mut self, url: &str, target: &Target) {
        let missing = match self.searched.get(&target.label) {
            Some(missing) => *missing,
            None => {
                let label = &target.label;
                let probe = format!("missing-probe(md2pdf-is-missing(\"{label}\"))");
                let missing = self.measure(probe).missing;
                self.searched.insert(label.clone(), missing);
                missing
            }
        };
        if missing {
            self.warn(format!(
                "link to something without a number: {url} (an image or a table needs a \
                 caption, a heading the `numbering` setting)"
            ));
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

    /// Reports a link that Typst would refuse: only its text is shown.
    fn warn_link(&mut self, url: &str, it: &Events<'e>) {
        let text = visible_text(it.content());
        let problem = link_problem(url).unwrap_or_default();
        self.warn(format!("link {problem}, shown as plain text: {text}"));
    }

    /// Footnote at its reference. The body is only written at the first
    /// reference; later ones show its number, which only Typst knows: the notes
    /// inside other notes are numbered with those of their page.
    fn footnote_at(&mut self, name: &str) {
        /// Notes inside each other. Typst refuses a document with too many.
        const MAX_DEPTH: usize = 8;
        /// Levels of code around a note. Typst reads 256 of them, and a note can
        /// hold about 100.
        const MAX_LEVEL: usize = 140;
        if let Some((n, in_heading)) = self.footnote_labels.get(name) {
            // The table of contents shows the headings before.
            let place = if *in_heading { "last" } else { "first" };
            let prefix = &self.opts.prefix;
            self.out.push_str(&format!(
                "#context {{ let n = query(<{prefix}footnote-{n}>); if n != () {{ let at = \
                 n.{place}().location(); link(at, super(numbering(footnote.numbering, \
                 ..counter(footnote).at(at)))) }} }};"
            ));
            return;
        }
        // The brackets and what they hold, and the calls around a cell.
        let level = 2 * (self.nested + self.inline_depth) + 6 * self.tables;
        if self.footnote_depth >= MAX_DEPTH || level > MAX_LEVEL {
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
        let number_of = self.number_of.take();
        let opened = std::mem::take(&mut self.opened);
        let align = self.align.take();
        self.footnote_depth += 1;
        let body = self.apart(|w| w.blocks(&mut Events::new(events)));
        self.footnote_depth -= 1;
        self.align = align;
        self.in_link = in_link;
        self.number_of = number_of;
        self.opened = opened;
        self.in_heading = in_heading;
        self.nested_landscape_warned = warned;
        self.line = line;
        // In a heading, a label alone would be the one of the heading.
        let prefix = &self.opts.prefix;
        let (start, end) = if self.repeated_footnotes.contains(name) {
            ("#[", format!("<{prefix}footnote-{n}>]"))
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
}

/// Warning about a list that has nothing to show.
pub fn empty_list(list: List) -> String {
    let what = list.name();
    format!(
        "{list}: the document has no {what} with a caption, the list is not shown",
        list = Directive::List(list)
    )
}

/// Longest address that Typst accepts, in bytes.
const MAX_URL: usize = 8000;

/// Why an address cannot be a link of the PDF, if so. A PDF reader could run
/// `javascript:`, or open a program or a network share.
pub fn link_problem(url: &str) -> Option<&'static str> {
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
            Event::Text(t) | Event::Code(t) | Event::Math { latex: t, .. } => text.push_str(t),
            Event::HardBreak => text.push('\n'),
            Event::SoftBreak => text.push(' '),
            _ => {}
        }
    }
    text
}

#[cfg(test)]
mod tests;
