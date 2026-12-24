//! Markdown to Typst markup conversion.

use crate::access::{Access, Refusal};
use crate::directives::{self, Directive, Zone};
use crate::disk;
use crate::escape::{escape_string, escape_text, is_newline};
use crate::layout::BlockLayout;
use crate::{compile, template::Template};
use icu_segmenter::LineSegmenter;
use pulldown_cmark::{
    Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd, TextMergeStream,
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;
use typst::foundations::Bytes;
use typst::visualize::{
    ExchangeFormat, ImageFormat, RasterFormat, RasterImage, SvgImage, VectorFormat,
};

type Iter<'e> = std::iter::Peekable<std::vec::IntoIter<Event<'e>>>;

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
    let mut md_opts = Options::empty();
    md_opts.insert(Options::ENABLE_TABLES);
    md_opts.insert(Options::ENABLE_FOOTNOTES);
    md_opts.insert(Options::ENABLE_TASKLISTS);
    md_opts.insert(Options::ENABLE_STRIKETHROUGH);

    let events = TextMergeStream::new(Parser::new_ext(markdown, md_opts)).collect();
    let (mut events, flattened) = limit_depth(events);
    let heading = opening_title(&events).map(|(_, text)| text);
    let title = if opts.extract_title {
        extract_title(&mut events, opts.title.as_deref())
    } else {
        None
    };
    let anchors = Anchors::collect(&events);
    let mut warnings: Vec<String> = Vec::new();
    if markdown.lines().any(|l| l.starts_with(":::")) {
        warnings.push(
            "`:::` blocks are not supported: use <!-- landscape --> … \
             <!-- /landscape --> or <!-- page-break -->"
                .to_string(),
        );
    }
    if flattened {
        warnings.push(
            "too many quotes, lists or styles inside each other: the deepest ones are \
             shown as plain paragraphs or text"
                .to_string(),
        );
    }
    let (footnotes, body_events) = split_footnotes(events, opts, &anchors, &mut warnings);

    let mut w = TypstWriter::new(opts, &anchors);
    w.layouts = layouts;
    w.footnotes = footnotes;
    w.warnings = warnings;
    let mut it = body_events.into_iter().peekable();
    w.blocks(&mut it);
    let mut result = w.finish();
    result.title = title;
    result.heading = heading;
    result
}

/// Removes the quotes, lists and styles that are nested too deep, but not their
/// content: Typst refuses a document with more than 64 levels, and a quote
/// takes several of them. Returns the events, and whether some were removed.
fn limit_depth(events: Vec<Event>) -> (Vec<Event>, bool) {
    /// Part of the 64 levels, the rest is for tables, code and templates.
    const LIMIT: usize = 42;
    let cost = |tag: &Tag| match tag {
        Tag::BlockQuote(_) => 6,
        Tag::Item => 2,
        Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. } => 1,
        _ => 0,
    };
    let is_inline = |event: &Event| match event {
        Event::Start(tag) => is_inline_tag(&tag.to_end()),
        Event::End(tag) => is_inline_tag(tag),
        Event::Html(_) | Event::Rule => false,
        _ => true,
    };
    let mut out = Vec::with_capacity(events.len());
    let mut flattened = false;
    let mut depth = 0;
    // Open elements: (cost, removed). Styles are apart, to know the block.
    let (mut blocks, mut styles) = (Vec::new(), Vec::new());
    // Text of a removed item, put in a paragraph.
    let mut in_paragraph = false;
    for event in events {
        let inline = is_inline(&event);
        if in_paragraph && !inline {
            out.push(Event::End(TagEnd::Paragraph));
            in_paragraph = false;
        }
        if !in_paragraph && inline && matches!(blocks.last(), Some((_, true))) {
            out.push(Event::Start(Tag::Paragraph));
            in_paragraph = true;
        }
        let open = if inline { &mut styles } else { &mut blocks };
        let removed = match &event {
            Event::Start(tag) => {
                let cost = cost(tag);
                // The items of a list go with it.
                let needed = if matches!(tag, Tag::List(_)) { 2 } else { cost };
                let in_removed_list =
                    matches!(tag, Tag::Item) && matches!(open.last(), Some((_, true)));
                let removed = in_removed_list || (needed > 0 && depth + needed > LIMIT);
                open.push((if removed { 0 } else { cost }, removed));
                depth += if removed { 0 } else { cost };
                removed
            }
            Event::End(_) => {
                let (cost, removed) = open.pop().unwrap_or((0, false));
                depth -= cost;
                removed
            }
            _ => false,
        };
        flattened |= removed;
        if !removed {
            out.push(event);
        }
    }
    (out, flattened)
}

fn is_inline_tag(tag: &TagEnd) -> bool {
    matches!(
        tag,
        TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link | TagEnd::Image
    )
}

/// Level 1 heading that opens the document, if it is the only one at that
/// level: index of its last event, and text.
fn opening_title(events: &[Event]) -> Option<(usize, String)> {
    let is_h1 = |e: &&Event| matches!(e, Event::Start(Tag::Heading { level, .. }) if *level == HeadingLevel::H1);
    events.first().filter(is_h1)?;
    let end = events
        .iter()
        .position(|e| matches!(e, Event::End(TagEnd::Heading(_))))?;
    let text = visible_text(&events[1..end]).trim().to_string();
    (events.iter().filter(is_h1).count() == 1 && !text.is_empty()).then_some((end, text))
}

/// Removes the document title from the body and promotes the other headings:
/// the first section is at level 1, whether the document starts at `#` or `##`.
///
/// The title from the metadata replaces the one of the Markdown. When there are
/// several level 1 headings, the first one is only removed if it repeats it.
fn extract_title(events: &mut Vec<Event>, known: Option<&str>) -> Option<String> {
    let mut found = None;
    if let Some((end, text)) = opening_title(events) {
        events.drain(..=end);
        found = Some(text);
    } else if let (Some(known), Some(Event::Start(Tag::Heading { level, .. }))) =
        (known, events.first())
    {
        let end = events
            .iter()
            .position(|e| matches!(e, Event::End(TagEnd::Heading(_))))?;
        let text = visible_text(&events[1..end]).trim().to_string();
        if *level == HeadingLevel::H1 && known.trim() == text {
            events.drain(..=end);
            found = Some(text);
        }
    }
    if known.is_none() && found.is_none() {
        return None;
    }
    let top = events
        .iter()
        .filter_map(|e| match e {
            Event::Start(Tag::Heading { level, .. }) => Some(*level as usize),
            _ => None,
        })
        .min()
        .unwrap_or(1);
    for ev in events.iter_mut() {
        if let Event::Start(Tag::Heading { level, .. }) = ev {
            *level = HeadingLevel::try_from(*level as usize + 1 - top).unwrap_or(*level);
        }
    }
    found
}

/// Prose of a document, without code or markup.
pub fn plain_text(markdown: &str) -> String {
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

/// Headings targeted by internal links (`[text](#heading)`).
#[derive(Default)]
struct Anchors {
    /// Typst label of each targeted heading, by heading rank.
    labels: HashMap<usize, String>,
    /// Anchor written in the document -> Typst label.
    targets: HashMap<String, String>,
}

impl Anchors {
    fn collect(events: &[Event]) -> Self {
        let mut wanted: HashSet<String> = HashSet::new();
        // Possible anchors of each heading, most reliable first.
        let mut headings: Vec<Vec<String>> = Vec::new();
        let mut current: Option<String> = None;
        let mut seen: HashMap<String, usize> = HashMap::new();
        let mut footnotes = 0usize;
        for ev in events {
            match ev {
                Event::Start(Tag::FootnoteDefinition(_)) => footnotes += 1,
                Event::End(TagEnd::FootnoteDefinition) => footnotes -= 1,
                Event::Start(Tag::Link { dest_url, .. }) => {
                    if let Some(a) = dest_url.strip_prefix('#') {
                        wanted.insert(decode(a));
                    }
                }
                // A footnote is moved to its reference: its headings do not count.
                Event::Start(Tag::Heading { .. }) if footnotes == 0 => {
                    current = Some(String::new())
                }
                Event::Text(t) | Event::Code(t) => {
                    if let Some(text) = &mut current {
                        text.push_str(t);
                    }
                }
                Event::End(TagEnd::Heading(_)) if footnotes == 0 => {
                    let slug = slug(&current.take().unwrap_or_default());
                    let mut names: Vec<String> = Vec::new();
                    // GitHub keeps a leading number in the anchor, Pandoc drops
                    // it.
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
                    headings.push(names);
                }
                _ => {}
            }
        }
        let mut anchors = Self::default();
        for (rank, names) in headings.into_iter().enumerate() {
            for name in names.into_iter().filter(|n| wanted.contains(n)) {
                if anchors.targets.contains_key(&name) {
                    continue;
                }
                let label = anchors
                    .labels
                    .entry(rank)
                    .or_insert_with(|| format!("heading-{}", rank + 1))
                    .clone();
                anchors.targets.insert(name, label);
            }
        }
        anchors
    }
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

/// Extracts the footnote definitions from the event stream and converts them.
/// Returns (footnote -> markup, remaining events).
fn split_footnotes<'e>(
    events: Vec<Event<'e>>,
    opts: &ConvertOptions,
    anchors: &Anchors,
    warnings: &mut Vec<String>,
) -> (HashMap<String, String>, Vec<Event<'e>>) {
    let mut footnotes = HashMap::new();
    let mut rest = Vec::new();
    let mut i = 0;
    while i < events.len() {
        if let Event::Start(Tag::FootnoteDefinition(name)) = &events[i] {
            let name = name.to_string();
            i += 1;
            let mut inner: Vec<Event> = Vec::new();
            let mut depth = 1usize;
            while i < events.len() {
                match &events[i] {
                    Event::Start(Tag::FootnoteDefinition(_)) => {
                        depth += 1;
                        inner.push(events[i].clone());
                    }
                    Event::End(TagEnd::FootnoteDefinition) => {
                        depth -= 1;
                        if depth == 0 {
                            i += 1;
                            break;
                        }
                        inner.push(events[i].clone());
                    }
                    _ => inner.push(events[i].clone()),
                }
                i += 1;
            }
            let snippet = render_snippet(inner, opts, anchors, warnings);
            footnotes.insert(name, snippet);
        } else {
            rest.push(events[i].clone());
            i += 1;
        }
    }
    (footnotes, rest)
}

/// Renders block events as Typst markup, without a trailing newline.
///
/// Footnotes never get a landscape section: `#page` is not allowed inside
/// `#footnote[...]`.
fn render_snippet<'e>(
    events: Vec<Event<'e>>,
    opts: &ConvertOptions,
    anchors: &Anchors,
    warnings: &mut Vec<String>,
) -> String {
    let no_anchors = Anchors {
        targets: anchors.targets.clone(),
        ..Default::default()
    };
    let mut w = TypstWriter::new(opts, &no_anchors);
    w.warnings = std::mem::take(warnings);
    w.nested = 1;
    w.nested_landscape_warned = true; // not possible here: nothing to report
    let mut it = events.into_iter().peekable();
    w.blocks(&mut it);
    let result = w.finish();
    *warnings = result.warnings;
    result.body.trim_end().to_string()
}

/// An image only turns to landscape when it really benefits: at least twice as
/// wide as it is tall, and too detailed to be shrunk. Ordinary screenshots stay
/// in the text flow.
fn needs_landscape(width: usize, height: usize) -> bool {
    width >= 1400 && width >= 2 * height
}

struct TypstWriter<'a> {
    opts: &'a ConvertOptions,
    out: String,
    footnotes: HashMap<String, String>,
    /// Number given to each footnote when first emitted, for later references.
    footnote_index: HashMap<String, usize>,
    warnings: Vec<String>,
    pending_sep: bool,
    html_warned: bool,
    landscape_open: bool,
    /// Depth of the current quotes and lists: Typst does not allow page changes
    /// inside them.
    nested: usize,
    nested_landscape_warned: bool,
    /// Orientation set by a `<!-- landscape -->` marker.
    zone: Option<Zone>,
    layouts: &'a [BlockLayout],
    probes: Vec<String>,
    /// Start of the headings just written: they follow the wide block they
    /// introduce onto its landscape page.
    headings_at: Option<usize>,
    heading_rank: usize,
    anchors: &'a Anchors,
    /// Caption of the next table.
    table_caption: Option<String>,
    /// Inside a link, URLs must not become links themselves.
    in_link: bool,
    /// Inside a heading, a line break in the markup would end it.
    in_heading: bool,
}

impl<'a, 'e> TypstWriter<'a> {
    fn new(opts: &'a ConvertOptions, anchors: &'a Anchors) -> Self {
        Self {
            opts,
            out: String::new(),
            footnotes: HashMap::new(),
            footnote_index: HashMap::new(),
            warnings: Vec::new(),
            pending_sep: false,
            html_warned: false,
            landscape_open: false,
            nested: 0,
            nested_landscape_warned: false,
            zone: None,
            layouts: &[],
            probes: Vec::new(),
            headings_at: None,
            heading_rank: 0,
            anchors,
            in_link: false,
            in_heading: false,
            table_caption: None,
        }
    }

    fn finish(mut self) -> ConvertResult {
        if let Some(zone) = self.zone {
            let name = zone.name();
            self.warn(format!("<!-- {name} --> is not closed by <!-- /{name} -->"));
            self.close_zone();
        }
        if self.landscape_open {
            if !self.out.is_empty() && !self.out.ends_with('\n') {
                self.out.push('\n');
            }
            self.out.push(']');
        }
        let mut body = trim_markup(&self.out).to_string();
        if !body.is_empty() {
            body.push('\n');
        }
        ConvertResult {
            body,
            warnings: self.warnings,
            title: None,
            heading: None,
            lines: Vec::new(),
            probes: self.probes,
        }
    }

    fn warn(&mut self, msg: String) {
        self.warnings.push(msg);
    }

    fn warn_html(&mut self) {
        if !self.html_warned {
            self.html_warned = true;
            self.warnings
                .push("unsupported HTML is rendered as plain text".to_string());
        }
    }

    /// Separates two blocks with a blank line if needed.
    fn sep(&mut self) {
        if self.pending_sep && !self.out.is_empty() {
            self.out.push_str("\n\n");
        }
        self.pending_sep = false;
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
                self.warnings
                    .push("wide block inside a quote or a list: kept in portrait".to_string());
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
        self.probes.push(probe);
        layout.unwrap_or_default()
    }

    /// Layout marker.
    fn directive(&mut self, directive: Directive) {
        if self.nested > 0 {
            self.warn("layout marker ignored inside a quote or a list".to_string());
            return;
        }
        match directive {
            Directive::PageBreak if self.zone == Some(Zone::Landscape) => {
                // Inside a landscape section, Typst only accepts `colbreak`.
                self.sep();
                self.out.push_str("#colbreak(weak: true)");
                self.pending_sep = true;
            }
            Directive::PageBreak => self.page_break(),
            Directive::Open(zone) => {
                self.close_zone();
                self.zone = Some(zone);
                if zone == Zone::Landscape {
                    self.sep();
                    self.out.push_str("#page(flipped: true)[\n");
                }
            }
            Directive::Close(zone) if self.zone == Some(zone) => self.close_zone(),
            Directive::Close(zone) => {
                let name = zone.name();
                self.warn(format!("<!-- /{name} --> without <!-- {name} -->: ignored"));
            }
        }
    }

    fn close_zone(&mut self) {
        if self.zone.take() == Some(Zone::Landscape) {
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

    /// Loops over top-level blocks.
    fn blocks(&mut self, it: &mut Iter<'e>) {
        while let Some(ev) = it.next() {
            self.block(ev, it);
        }
    }

    /// Handles a block-level event.
    fn block(&mut self, ev: Event<'e>, it: &mut Iter<'e>) {
        // Blocks that are not wide close any open landscape section. Code,
        // tables and paragraphs decide for themselves.
        match &ev {
            Event::Start(Tag::CodeBlock(_))
            | Event::Start(Tag::Table(_))
            | Event::Start(Tag::Paragraph) => {}
            Event::Start(Tag::Heading { .. }) => self.close_landscape(),
            _ => self.orient(false),
        }
        match ev {
            Event::Start(Tag::Heading { level, .. }) => {
                self.sep();
                if self.nested == 0 {
                    self.headings_at.get_or_insert(self.out.len());
                }
                let n = level as usize;
                self.out.push_str(&"=".repeat(n));
                self.out.push(' ');
                self.in_heading = true;
                self.inline(it);
                self.in_heading = false;
                it.next(); // End(Heading)
                if let Some(label) = self.anchors.labels.get(&self.heading_rank) {
                    self.out.push_str(&format!(" <{label}>"));
                }
                self.heading_rank += 1;
                self.pending_sep = true;
            }
            Event::Start(Tag::Paragraph) => {
                let mut events: Vec<Event<'e>> = Vec::new();
                for ev in it.by_ref() {
                    if matches!(ev, Event::End(TagEnd::Paragraph)) {
                        break;
                    }
                    events.push(ev);
                }
                if let Some(caption) = table_caption(&events) {
                    if matches!(it.peek(), Some(Event::Start(Tag::Table(_)))) {
                        let saved = std::mem::take(&mut self.out);
                        self.inline(&mut caption.into_iter().peekable());
                        self.table_caption = Some(std::mem::replace(&mut self.out, saved));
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
            Event::Start(Tag::BlockQuote(_)) => {
                self.sep();
                self.nested += 1;
                self.out.push_str("#quote(block: true)[");
                loop {
                    match it.next() {
                        Some(Event::End(TagEnd::BlockQuote(_))) => break,
                        Some(inner) => self.block(inner, it),
                        None => break,
                    }
                }
                self.out.push(']');
                self.nested -= 1;
                self.pending_sep = true;
            }
            Event::Start(Tag::CodeBlock(kind)) => self.code_block(it, &kind),
            Event::Start(Tag::Table(alignments)) => self.table(it, &alignments),
            Event::Start(Tag::HtmlBlock) => {
                let mut html = String::new();
                loop {
                    match it.next() {
                        Some(Event::Html(h)) => html.push_str(&h),
                        Some(Event::End(TagEnd::HtmlBlock)) | None => break,
                        Some(_) => {}
                    }
                }
                self.html_block(&html);
            }
            Event::Rule => {
                self.sep();
                self.out
                    .push_str("#line(length: 100%, stroke: 0.5pt + luma(160))");
                self.pending_sep = true;
            }
            Event::Html(h) => self.html_block(&h),
            Event::Text(t) => {
                // Text outside any block (defensive): rendered as a plain
                // paragraph.
                self.sep();
                self.text(&t);
                self.pending_sep = true;
            }
            Event::FootnoteReference(name) => {
                self.footnote_at(&name);
            }
            _ => {}
        }
    }

    /// Paragraph. Images alone in their paragraph are centered, and turned to
    /// landscape if very wide.
    fn paragraph(&mut self, events: Vec<Event<'e>>) {
        let Some(images) = standalone_images(&events) else {
            self.orient(false);
            self.sep();
            self.inline(&mut events.into_iter().peekable());
            self.pending_sep = true;
            return;
        };
        self.images(images);
    }

    fn images(&mut self, images: Vec<Image>) {
        for mut image in images {
            let found = self.find_image(&mut image);
            let wide = image.width.is_none()
                && found
                    .as_ref()
                    .ok()
                    .and_then(|(_, path)| imagesize::size(path).ok())
                    .is_some_and(|s| needs_landscape(s.width, s.height));
            if wide {
                // One page per image: it fills the remaining height.
                self.close_landscape();
            }
            self.orient(wide);
            self.sep();
            let source = match found {
                Ok((source, _)) => source,
                Err(problem) => {
                    self.no_image(&image.dest, problem);
                    self.pending_sep = true;
                    continue;
                }
            };
            image.dest = source;
            let caption = std::mem::take(&mut image.caption);
            if wide && self.landscape_open {
                let markup = image_call(&image, "width: 100%, height: 100%, fit: \"contain\"");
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
                let markup = match image.width.as_deref() {
                    None => image_call(&image, ""),
                    Some(w) if w.ends_with('%') => image_call(&image, &format!("width: {w}")),
                    // A fixed width must not exceed the page width.
                    Some(w) => {
                        let width = format!("width: calc.min({w}, area.width)");
                        format!("layout(area => {})", image_call(&image, &width))
                    }
                };
                self.out.push_str(&if caption.is_empty() {
                    format!("#align(center, {markup})")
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

    /// HTML block: marker, images, comment (ignored) or plain text.
    fn html_block(&mut self, html: &str) {
        if let Some(directive) = directives::parse(html) {
            self.directive(directive);
            return;
        }
        let text = strip_comments(html);
        if text.trim().is_empty() {
            return;
        }
        let images: Option<Vec<Image>> = text
            .trim()
            .split_inclusive('>')
            .map(|tag| parse_img(tag.trim()))
            .collect();
        if let Some(images) = images {
            self.images(images);
            return;
        }
        self.sep();
        self.out.push_str(&escape_text(&text));
        self.warn_html();
        self.pending_sep = true;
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
    fn styled(&mut self, it: &mut Iter<'e>, mark: char, func: &str) {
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
                Event::InlineHtml(_)
                | Event::FootnoteReference(_)
                | Event::Start(Tag::Link { .. })
                | Event::End(TagEnd::Link),
            ) => true,
            _ => false,
        };
        let comment = inner.ends_with('/');
        if before || after || comment || inner.contains(mark) || inner.trim().is_empty() {
            self.out.push_str(&format!("#{func}[{inner}]"));
        } else {
            self.out.push_str(&format!("{mark}{inner}{mark}"));
        }
    }

    /// Renders an item into a separate buffer.
    fn item_markup(&mut self, it: &mut Iter<'e>) -> String {
        let saved = std::mem::take(&mut self.out);
        let saved_sep = std::mem::take(&mut self.pending_sep);
        self.nested += 1;
        self.item(it);
        self.nested -= 1;
        self.pending_sep = saved_sep;
        let markup = std::mem::replace(&mut self.out, saved);
        trim_markup(&markup).trim_start().to_string()
    }

    /// Bullet or numbered list. Consumes up to End(List). A list that does not
    /// start at 1 becomes `#enum(start: N)[...][...]`, since the Typst list
    /// syntax cannot set the first number.
    fn list(&mut self, it: &mut Iter<'e>, start: Option<u64>) {
        let mut items: Vec<String> = Vec::new();
        loop {
            match it.next() {
                Some(Event::Start(Tag::Item)) => items.push(self.item_markup(it)),
                Some(Event::End(TagEnd::List(_))) | None => break,
                Some(_) => {}
            }
        }
        if let Some(n) = start.filter(|n| *n != 1) {
            self.out
                .push_str(&format!("#enum(start: {n})[{}]", items.join("][")));
            return;
        }
        let marker = if start.is_some() { '+' } else { '-' };
        for (i, item) in items.iter().enumerate() {
            if i > 0 {
                self.out.push('\n');
            }
            self.out.push(marker);
            if item.is_empty() {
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

    /// Content of a list item. Consumes up to End(Item).
    ///
    /// Block events go to `block()` and everything else to `inline()`. Every
    /// path moves the stream forward, so this cannot loop forever.
    fn item(&mut self, it: &mut Iter<'e>) {
        loop {
            let peeked = it.peek().cloned();
            match peeked {
                None | Some(Event::End(TagEnd::Item)) => {
                    it.next();
                    break;
                }
                Some(Event::Start(Tag::List(start))) => {
                    it.next();
                    if !self.out.is_empty() && !self.out.ends_with('\n') {
                        self.out.push('\n');
                    }
                    self.pending_sep = false;
                    self.list(it, start);
                    self.pending_sep = true;
                }
                Some(Event::Start(Tag::Paragraph)) => {
                    let ev = it.next().expect("event already peeked");
                    self.block(ev, it);
                }
                Some(Event::Start(Tag::Heading { .. }))
                | Some(Event::Start(Tag::CodeBlock(_)))
                | Some(Event::Start(Tag::BlockQuote(_)))
                | Some(Event::Start(Tag::Table(_)))
                | Some(Event::Start(Tag::HtmlBlock))
                | Some(Event::Rule) => {
                    let ev = it.next().expect("event already peeked");
                    self.block(ev, it);
                }
                Some(Event::TaskListMarker(checked)) => {
                    it.next();
                    self.out.push_str(if checked { "☑ " } else { "☐ " });
                }
                Some(Event::FootnoteReference(name)) => {
                    let name = name.to_string();
                    it.next();
                    self.footnote_at(&name);
                }
                Some(Event::End(_)) => {
                    // Unexpected end: move on rather than loop.
                    it.next();
                    break;
                }
                _ => {
                    // Inline event: consume up to the next End or block.
                    self.sep();
                    self.inline(it);
                    self.pending_sep = true;
                }
            }
        }
    }

    /// Renders inline events up to the next End or nested block.
    fn inline(&mut self, it: &mut Iter<'e>) {
        while let Some(p) = it.peek() {
            match p {
                Event::End(_)
                | Event::Start(Tag::List(_))
                | Event::Start(Tag::Paragraph)
                | Event::Start(Tag::Heading { .. })
                | Event::Start(Tag::CodeBlock(_))
                | Event::Start(Tag::BlockQuote(_))
                | Event::Start(Tag::HtmlBlock)
                | Event::Rule
                | Event::Start(Tag::Table(_)) => break,
                _ => {}
            }
            self.inline_step(it);
        }
    }

    /// Consumes and renders one inline element.
    fn inline_step(&mut self, it: &mut Iter<'e>) {
        match it.next() {
            Some(Event::Text(t)) => self.text(&t),
            Some(Event::Code(c)) => self.raw_inline(&c),
            Some(Event::SoftBreak) => self.out.push(' '),
            Some(Event::HardBreak) => self.line_break(),
            Some(Event::InlineHtml(h)) | Some(Event::Html(h)) => {
                if is_br(&h) {
                    self.line_break();
                    return;
                }
                if directives::parse(&h).is_some() {
                    self.warn(format!("marker {h} ignored: it must be alone on its line"));
                    return;
                }
                if let Some(image) = parse_img(&h) {
                    self.inline_image(image);
                    return;
                }
                let h = strip_comments(&h);
                if h.is_empty() {
                    return;
                }
                self.push_text(&h);
                self.warn_html();
            }
            Some(Event::InlineMath(t)) | Some(Event::DisplayMath(t)) => {
                self.push_text(&t);
            }
            Some(Event::Start(Tag::Strong)) => self.styled(it, '*', "strong"),
            Some(Event::Start(Tag::Emphasis)) => self.styled(it, '_', "emph"),
            Some(Event::Start(Tag::Strikethrough)) => {
                self.out.push_str("#strike[");
                self.inline(it);
                it.next(); // End(Strikethrough)
                self.out.push(']');
            }
            Some(Event::Start(Tag::Link { dest_url, .. })) => {
                let target = match dest_url.strip_prefix('#') {
                    None if link_problem(&dest_url).is_some() => {
                        self.warn_link(&dest_url, it);
                        None
                    }
                    None => Some(format!("\"{}\"", escape_string(&dest_url))),
                    Some(anchor) => {
                        let label = self.anchors.targets.get(&decode(anchor));
                        if label.is_none() {
                            self.warnings.push(format!(
                                "internal link without a matching heading: #{anchor}"
                            ));
                        }
                        label.map(|l| format!("<{l}>"))
                    }
                };
                if let Some(target) = &target {
                    self.out.push_str(&format!("#link({target})["));
                }
                let outer = std::mem::replace(&mut self.in_link, true);
                self.inline(it);
                self.in_link = outer;
                it.next(); // End(Link)
                if target.is_some() {
                    self.out.push(']');
                }
            }
            Some(Event::Start(Tag::Image { dest_url, .. })) => {
                let mut alt = String::new();
                let mut depth = 1;
                while depth > 0 {
                    match it.next() {
                        None => break,
                        Some(Event::Start(Tag::Image { .. })) => depth += 1,
                        Some(Event::End(TagEnd::Image)) => depth -= 1,
                        Some(Event::Text(t)) | Some(Event::Code(t)) => alt.push_str(&t),
                        Some(_) => {}
                    }
                }
                self.inline_image(Image {
                    caption: String::new(),
                    dest: dest_url.to_string(),
                    alt,
                    width: None,
                    bad_width: None,
                });
            }
            Some(Event::FootnoteReference(name)) => self.footnote_at(&name),
            Some(Event::TaskListMarker(checked)) => {
                self.out.push_str(if checked { "☑ " } else { "☐ " });
            }
            Some(_) => {}
            None => {}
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
    fn warn_link(&mut self, url: &str, it: &Iter<'e>) {
        let events: Vec<Event> = it
            .clone()
            .take_while(|e| !matches!(e, Event::End(TagEnd::Link)))
            .collect();
        let text = visible_text(&events);
        let problem = link_problem(url).unwrap_or_default();
        self.warn(format!("link {problem}, shown as plain text: {text}"));
    }

    /// Raw code block, with an optional language.
    fn code_block(&mut self, it: &mut Iter<'e>, kind: &CodeBlockKind) {
        let mut code = String::new();
        loop {
            match it.next() {
                Some(Event::Text(t)) => code.push_str(&t),
                Some(Event::Html(h)) => code.push_str(&h),
                Some(Event::End(TagEnd::CodeBlock)) | None => break,
                Some(_) => {}
            }
        }
        // Typst knows more line breaks than Markdown.
        let code = code.replace("\r\n", "\n").replace(is_newline, "\n");
        let lang = match kind {
            CodeBlockKind::Fenced(info) => sanitize_lang(info),
            CodeBlockKind::Indented => String::new(),
        };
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
        match self.find_image(&mut image) {
            Ok((source, _)) => image.dest = source,
            Err(problem) => {
                self.no_image(&image.dest, problem);
                return;
            }
        }
        let size = image.width.as_deref().map(|w| format!("width: {w}"));
        let markup = image_call(&image, size.as_deref().unwrap_or(""));
        self.out.push_str(&format!("#box({markup});"));
    }

    /// Path of an image that Typst can read, or what is wrong with it.
    fn find_image(&mut self, image: &mut Image) -> Result<(String, PathBuf), &'static str> {
        if let Some(width) = image.bad_width.take() {
            self.warn(format!("image width ignored: {width} ({})", image.dest));
        }
        let access = self.opts.access.with(&self.opts.base_dir);
        let (source, path) = self.image_path(&image.dest, &access)?;
        check_image(&source, &path, &access)?;
        Ok((source, path))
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

    /// Visible placeholder of an image that cannot be shown.
    fn no_image(&mut self, dest: &str, problem: &str) {
        self.out.push_str(&format!(
            "#block(stroke: 0.5pt, inset: 8pt)[⚠ {problem}: {}]",
            escape_text(dest)
        ));
        let hint = if problem == OUTSIDE {
            " (to accept it, add --allow with its folder)"
        } else {
            ""
        };
        self.warn(format!("{problem}: {dest}{hint}"));
    }

    /// Footnote at its reference. The body is only written at the first
    /// reference; later ones show its number (Typst numbers footnotes by first
    /// reference).
    fn footnote_at(&mut self, name: &str) {
        let Some(def) = self.footnotes.get(name).cloned() else {
            self.warn(format!("footnote reference without a definition: {name}"));
            return;
        };
        match self.footnote_index.get(name) {
            Some(&n) => {
                self.out.push_str("#super[(");
                self.out.push_str(&n.to_string());
                self.out.push_str(")]");
            }
            None => {
                let n = self.footnote_index.len() + 1;
                self.footnote_index.insert(name.to_string(), n);
                self.out.push_str("#footnote[");
                self.out.push_str(&def);
                self.out.push(']');
            }
        }
    }

    /// GFM table to Typst table. Consumes up to End(Table).
    fn table(&mut self, it: &mut Iter<'e>, alignments: &[Alignment]) {
        let mut rows: Vec<Vec<Cell>> = Vec::new();
        loop {
            match it.next() {
                Some(Event::Start(Tag::TableHead | Tag::TableRow)) => rows.push(Vec::new()),
                Some(Event::Start(Tag::TableCell)) => {
                    let cell = self.cell(it);
                    if let Some(row) = rows.last_mut() {
                        row.push(cell);
                    }
                }
                Some(Event::End(TagEnd::Table)) | None => break,
                Some(_) => {}
            }
        }
        let ncols = rows.iter().map(Vec::len).max().unwrap_or(0);
        if ncols == 0 {
            return;
        }
        let words = table_words(&rows, ncols);
        let table = table_call(&rows, ncols, alignments);
        let layout = self.measure(format!("table-probe({words}, {table})"));
        self.orient(layout.wide);
        let table = format!("md2pdf-table({words}, {table})");

        let landscape = self.landscape_open || self.zone == Some(Zone::Landscape);
        let breakable = if landscape {
            layout.tall_landscape
        } else {
            layout.tall
        };
        self.sep();
        self.out.push_str(&match self.table_caption.take() {
            None => format!("#block(breakable: {breakable})[#{table}]"),
            Some(caption) => format!(
                "#[\n#show figure: set block(breakable: {breakable})\n#figure(block({table}), \
                 kind: table, caption: [{caption}])\n]"
            ),
        });
        self.pending_sep = true;
    }

    /// Content of a cell. Consumes End(TableCell).
    fn cell(&mut self, it: &mut Iter<'e>) -> Cell {
        let mut events: Vec<Event<'e>> = Vec::new();
        for ev in it.by_ref() {
            if matches!(ev, Event::End(TagEnd::TableCell)) {
                break;
            }
            events.push(ev);
        }
        let words = cell_words(&events);
        let saved = std::mem::take(&mut self.out);
        self.inline(&mut events.into_iter().peekable());
        Cell {
            markup: std::mem::replace(&mut self.out, saved),
            words,
        }
    }
}

/// Table cell.
struct Cell {
    markup: String,
    words: Vec<Word>,
}

/// Part of a cell that stays on one line.
#[derive(Clone, PartialEq, Eq)]
struct Word {
    /// Typst markup, with the style of the text: bold and code are wider.
    markup: String,
    chars: usize,
}

/// Words of a cell, cut where Typst can break a line.
fn cell_words(events: &[Event]) -> Vec<Word> {
    // Text and its style, in pieces: (text, bold, italic, code).
    let mut pieces: Vec<(&str, bool, bool, bool)> = Vec::new();
    let (mut bold, mut italic, mut images) = (0usize, 0usize, 0usize);
    for ev in events {
        match ev {
            Event::Start(Tag::Strong) => bold += 1,
            Event::End(TagEnd::Strong) => bold = bold.saturating_sub(1),
            Event::Start(Tag::Emphasis) => italic += 1,
            Event::End(TagEnd::Emphasis) => italic = italic.saturating_sub(1),
            Event::Start(Tag::Image { .. }) => images += 1,
            Event::End(TagEnd::Image) => images = images.saturating_sub(1),
            Event::Text(t) if images == 0 => pieces.push((t, bold > 0, italic > 0, false)),
            Event::Code(t) if images == 0 => pieces.push((t, bold > 0, italic > 0, true)),
            Event::InlineHtml(h) if is_br(h) => pieces.push(("\n", false, false, false)),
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

/// Longest words of each column, in the header (bold) and in the body, as a
/// Typst array. Their real width depends on the font, so several are kept.
fn table_words(rows: &[Vec<Cell>], ncols: usize) -> String {
    const MAX: usize = 20;
    let longest = |rows: &[Vec<Cell>], column: usize| -> String {
        let cells = rows.iter().filter_map(|r| r.get(column));
        let mut words: Vec<&Word> = cells.flat_map(|c| &c.words).collect();
        words.sort_by(|a, b| (b.chars, &a.markup).cmp(&(a.chars, &b.markup)));
        words.dedup();
        let min = words.first().map_or(0, |w| w.chars / 2);
        let words = words.iter().take(MAX).filter(|w| w.chars >= min);
        let words: Vec<&str> = words.map(|w| w.markup.as_str()).collect();
        words.join(" \\ ")
    };
    let columns: Vec<String> = (0..ncols)
        .map(|c| {
            let (head, body) = (longest(&rows[..1], c), longest(&rows[1..], c));
            format!("([{head}], [{body}])")
        })
        .collect();
    format!("({},)", columns.join(", "))
}

/// Full `table(...)` call.
fn table_call(rows: &[Vec<Cell>], ncols: usize, alignments: &[Alignment]) -> String {
    let mut out = format!("table(\n  columns: {ncols},\n");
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
    for (i, row) in rows.iter().enumerate() {
        let cells: Vec<String> = row.iter().map(|c| format!("[{}]", c.markup)).collect();
        let cells = cells.join(", ");
        out.push_str(&if i == 0 {
            format!("  table.header({cells}),\n")
        } else {
            format!("  {cells},\n")
        });
    }
    out.push(')');
    out
}

/// Image and its attributes.
struct Image {
    dest: String,
    alt: String,
    /// Caption: the Markdown title, `![](x.png "Caption")`.
    caption: String,
    /// Typst width requested by `<img width="…">`.
    width: Option<String>,
    /// Width that makes no sense, to report.
    bad_width: Option<String>,
}

fn image_call(image: &Image, size: &str) -> String {
    let mut args = format!("\"{}\"", escape_string(&image.dest));
    if !image.alt.is_empty() {
        args.push_str(&format!(", alt: \"{}\"", escape_string(&image.alt)));
    }
    if !size.is_empty() {
        args.push_str(&format!(", {size}"));
    }
    format!("image({args})")
}

/// Images of a paragraph that holds nothing else.
fn standalone_images(events: &[Event]) -> Option<Vec<Image>> {
    let mut images: Vec<Image> = Vec::new();
    let mut inside = false;
    for ev in events {
        match ev {
            Event::Start(Tag::Image {
                dest_url, title, ..
            }) => {
                if std::mem::replace(&mut inside, true) {
                    return None;
                }
                images.push(Image {
                    caption: title.to_string(),
                    dest: dest_url.to_string(),
                    alt: String::new(),
                    width: None,
                    bad_width: None,
                });
            }
            Event::End(TagEnd::Image) => inside = false,
            Event::Text(t) | Event::Code(t) if inside => images.last_mut()?.alt.push_str(t),
            Event::Text(t) if t.trim().is_empty() => {}
            Event::InlineHtml(h) if !inside => images.push(parse_img(h)?),
            Event::SoftBreak | Event::HardBreak => {}
            _ if inside => {}
            _ => return None,
        }
    }
    (!images.is_empty()).then_some(images)
}

/// Table caption: a `Table: …` paragraph right before the table.
fn table_caption<'e>(events: &[Event<'e>]) -> Option<Vec<Event<'e>>> {
    let Some(Event::Text(first)) = events.first() else {
        return None;
    };
    let rest = first
        .strip_prefix("Table")?
        .trim_start()
        .strip_prefix(':')?;
    let mut caption = vec![Event::Text(rest.trim_start().to_string().into())];
    caption.extend_from_slice(&events[1..]);
    Some(caption)
}

/// `<img src="…" alt="…" width="…">` tag: the standard way to size an image,
/// understood by Git hosting and editors.
fn parse_img(html: &str) -> Option<Image> {
    let html = html.trim();
    let is_img =
        html.get(..4)?.eq_ignore_ascii_case("<img") && html[4..].starts_with(char::is_whitespace);
    let mut rest = html[4..].strip_suffix('>').filter(|_| is_img)?.trim();
    let mut image = Image {
        dest: String::new(),
        caption: String::new(),
        alt: String::new(),
        width: None,
        bad_width: None,
    };
    while let Some((name, after)) = rest.split_once('=') {
        let name = name.split_whitespace().last().unwrap_or("");
        let after = after.trim_start();
        let (value, next) = match after.chars().next().filter(|c| matches!(c, '"' | '\'')) {
            Some(quote) => after[1..].split_once(quote)?,
            None => after.split_once(char::is_whitespace).unwrap_or((after, "")),
        };
        match name.to_ascii_lowercase().as_str() {
            "src" => image.dest = value.to_string(),
            "alt" => image.alt = value.to_string(),
            "title" => image.caption = value.to_string(),
            "width" => {
                image.width = image_width(value);
                let bad = image.width.is_none() && !value.eq_ignore_ascii_case("auto");
                image.bad_width = bad.then(|| value.to_string());
            }
            _ => {}
        }
        rest = next;
    }
    (!image.dest.is_empty()).then_some(image)
}

/// HTML width (`300`, `300px`, `50%`) in Typst notation. `None` if it is not
/// one, or cannot be the width of an image (`inf`, `-20`, `0%`).
fn image_width(value: &str) -> Option<String> {
    let value = value.trim();
    let (number, factor, unit) = match value.strip_suffix('%') {
        Some(percent) => (percent, 1.0, "%"),
        None => (value.trim_end_matches("px"), 0.75, "pt"),
    };
    let number: f64 = number.trim().parse().ok()?;
    let size = number * factor;
    (0.01..=100_000.0)
        .contains(&size)
        .then(|| format!("{size}{unit}"))
}

/// Checks that Typst can read an image: it would refuse the whole document. A
/// document is converted twice, and can repeat an image: each file is checked
/// once.
fn check_image(source: &str, path: &Path, access: &Access) -> Result<(), &'static str> {
    type File = (PathBuf, u64, Option<SystemTime>);
    static CHECKED: Mutex<BTreeMap<File, Result<(), &'static str>>> = Mutex::new(BTreeMap::new());

    let info = path.metadata().ok();
    let file = (
        path.to_path_buf(),
        info.as_ref().map_or(0, |i| i.len()),
        info.and_then(|i| i.modified().ok()),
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
    const UNREADABLE: &str = "unreadable image";
    let data = Bytes::new(std::fs::read(path).map_err(|_| UNREADABLE)?);
    // As in Typst, the extension comes first.
    let format = match source.rsplit_once('.').map_or("", |(_, ext)| ext) {
        "png" => ExchangeFormat::Png.into(),
        "jpg" | "jpeg" => ExchangeFormat::Jpg.into(),
        "gif" => ExchangeFormat::Gif.into(),
        "webp" => ExchangeFormat::Webp.into(),
        "svg" | "svgz" => VectorFormat::Svg.into(),
        "pdf" => VectorFormat::Pdf.into(),
        _ => ImageFormat::detect(&data).ok_or("unsupported image format")?,
    };
    // A PDF, or the files an SVG links to, can only be read by a compilation.
    let compiles = || {
        let image = format!("#image(\"{}\")", escape_string(source));
        compile::compile_quiet(&image, access, &Template::default()).is_ok()
    };
    let readable = match format {
        ImageFormat::Raster(RasterFormat::Exchange(format)) => {
            // The size limit of a JPEG only appears when the PDF is written.
            const MAX_JPEG: u32 = 16_384;
            RasterImage::plain(data, format).is_ok_and(|image| {
                format != ExchangeFormat::Jpg || image.width().max(image.height()) <= MAX_JPEG
            })
        }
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

fn is_br(html: &str) -> bool {
    let tag = html.trim().to_ascii_lowercase();
    matches!(
        tag.trim_start_matches('<')
            .trim_end_matches('>')
            .trim_end_matches('/')
            .trim(),
        "br"
    )
}

/// Removes HTML comments.
fn strip_comments(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        rest = match rest[start..].find("-->") {
            Some(end) => &rest[start + end + 3..],
            None => "",
        };
    }
    out.push_str(rest);
    out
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
fn visible_text(events: &[Event]) -> String {
    let mut text = String::new();
    let mut images = 0usize;
    for ev in events {
        match ev {
            Event::Start(Tag::Image { .. }) => images += 1,
            Event::End(TagEnd::Image) => images = images.saturating_sub(1),
            Event::Text(t) | Event::Code(t) if images == 0 => text.push_str(t),
            Event::InlineHtml(h) if is_br(h) => text.push('\n'),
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
    fn html_is_rendered_as_text_with_single_warning() {
        let r = conv("<div>x</div>\n\na <b>gras</b>");
        // A `/` inside text is not escaped (only at the start of a line).
        assert!(r.body.contains("\\<div\\>x\\</div\\>"));
        assert!(r.body.contains("\\<b\\>gras\\</b\\>"));
        assert_eq!(r.warnings.len(), 1);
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
        let events: Vec<Event> = Parser::new_ext(md, Options::ENABLE_TABLES)
            .skip_while(|e| !matches!(e, Event::Text(t) if t.starts_with("ZZ")))
            .take_while(|e| !matches!(e, Event::End(TagEnd::TableCell)))
            .collect();
        let words: Vec<String> = cell_words(&events).into_iter().map(|w| w.markup).collect();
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
