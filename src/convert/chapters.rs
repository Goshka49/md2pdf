//! Conversion of one document, or of several ones merged in the same PDF.

use super::*;
use crate::access::normalize;

/// Markdown file of the document.
pub struct Chapter<'a> {
    pub markdown: &'a str,
    pub opts: ConvertOptions,
    /// The file: links of the other chapters can lead to it.
    pub file: Option<PathBuf>,
    /// Level 1 heading, for a chapter that has none.
    pub title: Option<String>,
}

/// Name of the start of a chapter. No anchor of a document can hold this
/// character.
const START: &str = "\0";

/// Where an internal link leads: a chapter, or the current one first and then
/// the others, and the name of an anchor.
type Destination = (Option<usize>, String);

/// Destination of a link. `None` if it leaves the document. The disk is not
/// read: an address can be the one of a network share.
fn destination(chapters: &[Chapter], current: usize, url: &str) -> Option<Destination> {
    if let Some(name) = url.strip_prefix('#') {
        return Some((None, decode(name)));
    }
    if chapters.len() < 2 {
        return None;
    }
    let (path, name) = url.split_once('#').unwrap_or((url, ""));
    let folder = &chapters[current].opts.base_dir;
    let found = [path.to_string(), decode(path)].iter().find_map(|path| {
        let file = Some(normalize(&folder.join(path)));
        chapters.iter().position(|chapter| chapter.file == file)
    })?;
    let name = if name.is_empty() {
        START.to_string()
    } else {
        decode(name)
    };
    Some((Some(found), name))
}

/// Adds the title of a chapter, if it has no level 1 heading. Returns a warning
/// when this title is not used.
fn add_title(items: &mut Vec<Item>, title: &str) -> Option<String> {
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut headings = items.iter().enumerate();
    let first = headings
        .find(|(_, (event, _))| matches!(event, Event::Start(Tag::Heading { level: 1, .. })));
    if let Some((at, _)) = first {
        let content = &items[at + 1..];
        let text = visible_text(&content[..end_of(content).unwrap_or(0)]);
        return (text.trim() != title).then(|| {
            format!("title of the header ignored, the chapter has a level 1 heading: {title}")
        });
    }
    let tag = Tag::Heading {
        level: 1,
        align: None,
        label: None,
    };
    let heading = [
        (Event::Start(tag), 1),
        (Event::Text(title.into()), 1),
        (Event::End, 1),
    ];
    items.splice(0..0, heading);
    None
}

/// Converts the chapters. `layouts` follows the order of the `probes` of a first
/// conversion, one chapter after another.
pub fn convert_chapters(chapters: &[Chapter], layouts: &[BlockLayout]) -> Vec<ConvertResult> {
    // Kept for the line marks.
    let texts: Vec<Cow<str>> = chapters
        .iter()
        .map(|chapter| match chapter.markdown {
            text if text.contains(MARK) => text.replace(MARK, "\u{fffd}").into(),
            text => text.into(),
        })
        .collect();
    let texts: Vec<(Cow<str>, bool)> = texts
        .iter()
        .zip(chapters)
        .map(|(text, chapter)| html::prepare(text, chapter.opts.math))
        .collect();
    let mut parts: Vec<Part> = texts
        .iter()
        .zip(chapters)
        .map(|((text, definitions), chapter)| Part::read(text, *definitions, chapter))
        .collect();

    let mut source_list = SourceList::Off;
    let mut too_many = None;
    let mut rules = String::new();
    if let Some(opts) = chapters.first().map(|chapter| &chapter.opts) {
        let sources = &opts.bibliography;
        let mut count = 0;
        for part in &mut parts {
            limit_citations(&mut part.items, sources, &mut count, &mut part.warnings);
        }
        let keys = parts.iter().flat_map(|part| cited(&part.items, sources));
        let keys: HashSet<String> = keys.collect();
        // A source that cannot be shown would stop Typst.
        let broken = sources.broken(&keys);
        for part in &mut parts {
            drop_broken(&mut part.items, &broken, &mut part.warnings);
        }
        let documents: Vec<&[Item]> = parts.iter().map(|part| part.items.as_slice()).collect();
        source_list = SourceList::new(&documents, &keys, sources, !opts.extract_title);
        too_many = sources.too_many(&keys);
        rules = sources.rules(&keys);
    }

    // Names that the links need, in each chapter and in all of them.
    let mut wanted: Vec<Wanted> = chapters.iter().map(|_| Wanted::default()).collect();
    let mut anywhere = Wanted::default();
    for (current, part) in parts.iter().enumerate() {
        for (url, content) in links(&part.items) {
            match destination(chapters, current, url) {
                Some((Some(chapter), name)) => wanted[chapter].add(name, content),
                Some((None, name)) => anywhere.add(name, content),
                None => {}
            }
        }
    }
    let mut names: Vec<HashMap<String, Target>> = Vec::new();
    for ((part, wanted), chapter) in parts.iter_mut().zip(&wanted).zip(chapters) {
        if wanted.has(START) {
            part.items.insert(0, (Event::Anchor(START.to_string()), 1));
        }
        let prefix = &chapter.opts.prefix;
        let (mut found, numbered) = resolve_anchors(&mut part.items, &[wanted, &anywhere], prefix);
        if let Some(start) = found.get_mut(START).filter(|start| start.text == START) {
            let file = chapter.file.as_ref().and_then(|file| file.file_stem());
            start.text = file.unwrap_or_default().to_string_lossy().into_owned();
        }
        part.numbered = numbered;
        names.push(found);
    }

    let mut results = Vec::new();
    let mut start = 0;
    for (current, (part, chapter)) in parts.into_iter().zip(chapters).enumerate() {
        let targets = links(&part.items)
            .filter_map(|(url, _)| {
                let (place, name) = destination(chapters, current, url)?;
                let target = match place {
                    Some(place) => names[place].get(&name),
                    None => names[current]
                        .get(&name)
                        .or_else(|| names.iter().find_map(|names| names.get(&name))),
                };
                Some((url.to_string(), target.cloned()))
            })
            .collect();
        let layouts = layouts.get(start..).unwrap_or_default();
        let result = part.write(&chapter.opts, targets, layouts, &mut source_list);
        start += result.probes.len();
        results.push(result);
    }
    if let Some(first) = results.first_mut() {
        first.body.insert_str(0, &rules);
    }
    let (code, warning) = source_list.end();
    if let Some(last) = results.last_mut() {
        if let Some(code) = code {
            last.body.push_str(&format!("\n{code}\n"));
        }
        last.warnings.extend(warning.into_iter().chain(too_many));
    }
    results
}

/// Chapter that was read.
struct Part<'e> {
    items: Vec<Item<'e>>,
    warnings: Vec<(usize, String)>,
    /// See `ConvertResult`.
    title: Option<String>,
    heading: Option<String>,
    numbered: HashSet<String>,
}

impl<'e> Part<'e> {
    fn read(markdown: &'e str, definitions: bool, chapter: &Chapter) -> Self {
        let opts = &chapter.opts;
        let html::Reading {
            mut items,
            mut warnings,
        } = html::read(markdown, definitions, opts.math);
        read_citations(&mut items, &opts.bibliography, &mut warnings);
        // What the title loses once it is a text.
        let first = first_heading(&items).map(|(place, text)| {
            let content = &items[place];
            let has = |found: fn(&Event) -> bool| content.iter().any(|(event, _)| found(event));
            let notes = has(|event| matches!(event, Event::FootnoteReference(_)));
            let images = has(|event| matches!(event, Event::Image(_)));
            let lost = [
                (has_citation(content), "citation"),
                (notes, "footnote"),
                (images, "image"),
            ];
            (text, content[0].1, lost)
        });
        let heading = opening_title(&items).map(|(_, text)| text);
        let title = if opts.extract_title {
            extract_title(&mut items, opts.title.as_deref(), opts.keep_heading)
        } else {
            None
        };
        if let Some((_, line, lost)) = first.filter(|(text, ..)| title.as_ref() == Some(text)) {
            for (_, what) in lost.iter().filter(|(found, _)| *found) {
                let warning = format!("{what} in the title of the document: not shown");
                warnings.push((line, warning));
            }
        }
        if let Some(title) = &chapter.title {
            warnings.extend(add_title(&mut items, title).map(|warning| (1, warning)));
        }
        let fence = items.windows(2).find(|pair| {
            matches!(
                pair[0].0,
                Event::Start(Tag::Paragraph) | Event::SoftBreak | Event::HardBreak
            ) && matches!(&pair[1].0, Event::Text(text) if text.starts_with(":::"))
        });
        if let Some([_, (_, line)]) = fence {
            warnings.push((
                *line,
                "`:::` blocks are not supported: use <!-- landscape --> … \
                 <!-- /landscape --> or <!-- page-break -->"
                    .to_string(),
            ));
        }
        Self {
            items,
            warnings,
            title,
            heading,
            numbered: HashSet::new(),
        }
    }

    fn write(
        self,
        opts: &ConvertOptions,
        targets: HashMap<String, Option<Target>>,
        layouts: &[BlockLayout],
        source_list: &mut SourceList,
    ) -> ConvertResult {
        let mut w = TypstWriter::new(opts, targets, source_list);
        w.numbered = self.numbered;
        w.layouts = layouts;
        w.warnings = self.warnings;
        w.repeated_footnotes = repeated_footnotes(&self.items);
        let (footnotes, body) = split_footnotes(self.items);
        w.footnotes = footnotes;
        w.blocks(&mut Events::new(body));
        let mut result = w.finish();
        result.title = self.title;
        result.heading = self.heading;
        result
    }
}
