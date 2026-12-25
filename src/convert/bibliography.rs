//! Citations, written as Pandoc does: `[@key, p. 12]`, or `@key` in a sentence.

use super::*;
use crate::bibliography::{Look, Options as Sources};
use crate::html::ESCAPED_AT;

/// Citation of the text.
#[derive(Debug, Clone, PartialEq)]
pub struct Citation {
    /// As it is written in the Markdown.
    pub source: String,
    /// The author is a word of the sentence: `@key`.
    in_text: bool,
    /// Nothing but spaces after another citation, which is not to be read with
    /// this one.
    apart: bool,
    works: Vec<Work>,
}

/// Source of a citation.
#[derive(Debug, Clone, PartialEq)]
struct Work {
    /// `see` in `[see @key, p. 12]`.
    prefix: String,
    key: String,
    /// `p. 12`.
    detail: String,
    /// The author is already in the sentence: `[-@key]`.
    only_year: bool,
}

/// Number of a citation in the caption of an image, which is written as a text.
const PLACE: char = '\u{1}';

/// Finds the citations of the texts, and gives back the `@` that were escaped.
/// Those that lead to nothing stay as they are written, with a warning.
pub(super) fn read_citations(
    items: &mut Vec<Item>,
    sources: &Sources,
    warnings: &mut Vec<(usize, String)>,
) {
    let mut out: Vec<Item> = Vec::with_capacity(items.len());
    // Text over several events, in a line or over several ones.
    let mut run: Vec<Item> = Vec::new();
    // Open elements, and how many of them hold no citation.
    let mut open: Vec<bool> = Vec::new();
    let mut closed = 0usize;
    for (event, line) in std::mem::take(items) {
        if closed == 0 && matches!(event, Event::Text(_) | Event::SoftBreak) {
            run.push((event, line));
            continue;
        }
        read_run(&mut run, &mut out, sources, warnings);
        match &event {
            Event::Start(tag) => {
                let no_citation = matches!(tag, Tag::CodeBlock(_) | Tag::Link(_));
                closed += usize::from(no_citation);
                open.push(no_citation);
            }
            Event::End => closed -= usize::from(open.pop().unwrap_or(false)),
            _ => {}
        }
        let event = match event {
            Event::Text(text) => Event::Text(unescape(text)),
            Event::Image(mut image) => {
                for text in [&mut image.alt, &mut image.caption] {
                    if text.contains(ESCAPED_AT) && !sources.is_set() {
                        *text = text.replace(ESCAPED_AT, "@");
                    }
                }
                image.alt = image.alt.replace(ESCAPED_AT, "@");
                Event::Image(image)
            }
            event => event,
        };
        out.push((event, line));
    }
    read_run(&mut run, &mut out, sources, warnings);
    *items = out;
}

fn unescape(text: pulldown_cmark::CowStr) -> pulldown_cmark::CowStr {
    if text.contains(ESCAPED_AT) {
        return text.replace(ESCAPED_AT, "@").into();
    }
    text
}

/// Reads the citations of a text.
fn read_run<'e>(
    run: &mut Vec<Item<'e>>,
    out: &mut Vec<Item<'e>>,
    sources: &Sources,
    warnings: &mut Vec<(usize, String)>,
) {
    let has_at = |(event, _): &Item| matches!(event, Event::Text(text) if text.contains('@'));
    if !sources.is_set() || !run.iter().any(has_at) {
        out.extend(run.drain(..).map(|(event, line)| match event {
            Event::Text(text) => (Event::Text(unescape(text)), line),
            event => (event, line),
        }));
        return;
    }
    let mut text = String::new();
    // Line of each part.
    let mut lines: Vec<(usize, usize)> = Vec::new();
    for (event, line) in run.drain(..) {
        lines.push((text.len(), line));
        match event {
            Event::Text(part) => text.push_str(&part),
            _ => text.push('\n'),
        }
    }
    let line_at = |at: usize| {
        let next = lines.partition_point(|(start, _)| *start <= at);
        lines[next.saturating_sub(1)].1
    };
    let write_text = |from: usize, to: usize, out: &mut Vec<Item<'e>>| {
        let mut at = from;
        for part in text[from..to].split_inclusive('\n') {
            let words = part.strip_suffix('\n').unwrap_or(part);
            if !words.is_empty() {
                let words = words.replace(ESCAPED_AT, "@");
                out.push((Event::Text(words.into()), line_at(at)));
            }
            if words.len() < part.len() {
                out.push((Event::SoftBreak, line_at(at + words.len())));
            }
            at += part.len();
        }
    };
    let mut start = 0;
    let mut last_in_text = None;
    for found in find(&text, sources) {
        let line = line_at(found.at.start);
        match found.what {
            Ok(mut citation) => {
                let next = start > 0 && text[start..found.at.start].trim().is_empty();
                citation.apart = next && (citation.in_text || last_in_text == Some(true));
                last_in_text = Some(citation.in_text);
                write_text(start, found.at.start, out);
                out.push((Event::Cite(citation), line));
                start = found.at.end;
            }
            Err(problem) => warnings.push((line, problem)),
        }
    }
    write_text(start, text.len(), out);
}

/// Citation found in a text, or what is wrong there.
struct Found {
    at: std::ops::Range<usize>,
    what: Result<Citation, String>,
}

/// Citations of a text, in order.
fn find(text: &str, sources: &Sources) -> Vec<Found> {
    let mut found = Vec::new();
    // An address can hold `@`.
    let mut urls: Vec<std::ops::Range<usize>> = Vec::new();
    let mut from = 0;
    while let Some((before, url, _)) = split_url(&text[from..]) {
        let start = from + before.len();
        from = start + url.len();
        urls.push(start..from);
    }
    let mut urls = urls.into_iter().peekable();
    let mut at = 0;
    while let Some(next) = text[at..].find(['[', '@']) {
        let start = at + next;
        while urls.next_if(|url| url.end <= start).is_some() {}
        if let Some(url) = urls.peek().filter(|url| url.contains(&start)) {
            at = url.end;
            continue;
        }
        let rest = &text[start..];
        at = start + 1;
        if let Some(inside) = rest.strip_prefix('[') {
            let Some(end) = inside.find(['[', ']']) else {
                continue;
            };
            if !inside[end..].starts_with(']') {
                continue;
            }
            let Some(what) = read_group(&inside[..end], sources) else {
                continue;
            };
            let end = start + end + 2;
            let what = what.map(|works| Citation {
                source: plain(&text[start..end]),
                in_text: false,
                apart: false,
                works,
            });
            // What is wrong is told once: its keys are not read again.
            at = end;
            found.push(Found {
                at: start..end,
                what,
            });
        } else if starts_key(&text[..start]) {
            let Some((key, length)) = read_key(rest, |key| sources.has(key)) else {
                continue;
            };
            if !sources.has(key) {
                continue;
            }
            let mut end = start + length;
            // `@key [p. 12]`.
            let mut detail = String::new();
            if let Some(more) = text[end..].strip_prefix([' ', '\n']) {
                let inside = more.strip_prefix('[').and_then(|more| more.split_once(']'));
                if let Some((inside, _)) = inside.filter(|(text, _)| !text.contains(['[', '@'])) {
                    detail = plain(inside);
                    end += inside.len() + 3;
                }
            }
            at = end;
            found.push(Found {
                at: start..end,
                what: Ok(Citation {
                    source: plain(&text[start..end]),
                    in_text: true,
                    apart: false,
                    works: vec![Work {
                        prefix: String::new(),
                        key: key.to_string(),
                        detail,
                        only_year: false,
                    }],
                }),
            });
        }
    }
    found
}

/// Text on one line, without the marks of the escaped `@`.
fn plain(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.join(" ").replace(ESCAPED_AT, "@")
}

/// Whether an `@` after this text can start a key, unlike the one of an e-mail.
fn starts_key(before: &str) -> bool {
    let last = before.chars().next_back();
    last.is_none_or(|c| !c.is_alphanumeric() && !"_.-+/\\@=&%~".contains(c))
}

/// Key at the start of a text, after its `@`, and the length of both. As for
/// Pandoc, a sign at the end is one of the sentence, unless the key has it.
fn read_key(text: &str, known: impl Fn(&str) -> bool) -> Option<(&str, usize)> {
    let rest = text.strip_prefix('@')?;
    if let Some(inside) = rest.strip_prefix('{') {
        let key = &inside[..inside.find('}')?];
        return (!key.trim().is_empty()).then_some((key, key.len() + 3));
    }
    let sign = |c: char| "_:.#$%&-+?<>~/*".contains(c);
    let end = rest.find(|c: char| !c.is_alphanumeric() && !sign(c));
    let mut key = &rest[..end.unwrap_or(rest.len())];
    while !known(key) && key.ends_with(|c| sign(c) && c != '_') {
        key = &key[..key.len() - 1];
    }
    key.starts_with(|c: char| c.is_alphanumeric() || c == '_')
        .then_some((key, key.len() + 1))
}

/// Works of `[see @a, p. 12; @b]`, from what is between the brackets. `None` if
/// it is not a citation.
fn read_group(text: &str, sources: &Sources) -> Option<Result<Vec<Work>, String>> {
    let mut works = Vec::new();
    let mut problem = None;
    for part in text.split(';') {
        let at = part.match_indices('@').map(|(at, _)| at).find(|at| {
            let before = &part[..*at];
            starts_key(before.strip_suffix('-').unwrap_or(before))
        });
        let work = at.and_then(|at| {
            let before = &part[..at];
            let (before, only_year) = match before.strip_suffix('-') {
                Some(before) => (before, true),
                None => (before, false),
            };
            if !before.is_empty() && !before.ends_with([' ', '\n', '(']) {
                return None;
            }
            let (key, length) = read_key(&part[at..], |key| sources.has(key))?;
            let after = &part[at + length..];
            let detail = after.trim_start();
            if !detail.is_empty() && detail.len() == after.len() && !detail.starts_with(',') {
                return None;
            }
            Some(Work {
                prefix: plain(before),
                key: key.to_string(),
                detail: plain(detail.strip_prefix(',').unwrap_or(detail)),
                only_year,
            })
        });
        match work {
            Some(work) => {
                if !sources.has(&work.key) && problem.is_none() {
                    let advice = match sources.closest(&work.key) {
                        Some(close) => format!(": did you mean @{close}?"),
                        None => String::new(),
                    };
                    let key = &work.key;
                    problem = Some(format!("unknown source, shown as text: @{key}{advice}"));
                }
                works.push(work);
            }
            // `[@a; p. 3]`: a citation, but not one that can be read.
            None if works.iter().any(|work| sources.has(&work.key)) => {
                return Some(Err(format!(
                    "citation that cannot be read, shown as text: [{}] (expected [@key, p. 12] \
                     or [@key; @other])",
                    plain(text)
                )));
            }
            None => return None,
        }
    }
    match problem {
        Some(problem) => Some(Err(problem)),
        None => Some(Ok(works)),
    }
}

/// Keys of the citations that the document shows.
pub(super) fn cited(items: &[Item], sources: &Sources) -> HashSet<String> {
    let mut keys = HashSet::new();
    if !sources.is_set() {
        return keys;
    }
    let shown: HashSet<&str> = items
        .iter()
        .filter_map(|(event, _)| match event {
            Event::FootnoteReference(name) => Some(&**name),
            _ => None,
        })
        .collect();
    // Definition of a footnote that nothing leads to, and its depth.
    let (mut depth, mut hidden) = (0usize, None);
    for (event, _) in items {
        match event {
            Event::Start(tag) => {
                depth += 1;
                if let (Tag::FootnoteDefinition(name), None) = (tag, hidden) {
                    hidden = (!shown.contains(&**name)).then_some(depth);
                }
            }
            Event::End => {
                if hidden == Some(depth) {
                    hidden = None;
                }
                depth = depth.saturating_sub(1);
            }
            _ if hidden.is_some() => {}
            Event::Cite(citation) => keys.extend(citation.works.iter().map(|w| w.key.clone())),
            Event::Image(image) => {
                let citations = find(&image.caption, sources).into_iter();
                let works = citations.filter_map(|found| found.what.ok());
                keys.extend(
                    works
                        .flat_map(|citation| citation.works)
                        .map(|work| work.key),
                );
            }
            _ => {}
        }
    }
    keys
}

/// Citations of a PDF. The time to number them grows faster than their number.
const MAX_CITATIONS: usize = 5000;

/// Leaves the citations as texts once there are too many of them. `count` is
/// the one of the texts before.
pub(super) fn limit_citations(
    items: &mut [Item],
    sources: &Sources,
    count: &mut usize,
    warnings: &mut Vec<(usize, String)>,
) {
    if !sources.is_set() {
        return;
    }
    for (event, line) in items {
        let before = *count;
        match event {
            Event::Cite(citation) => {
                *count += citation.works.len();
                if *count > MAX_CITATIONS {
                    *event = Event::Text(std::mem::take(&mut citation.source).into());
                }
            }
            Event::Image(image) => {
                let citations = find(&image.caption, sources).into_iter();
                let citations = citations.filter_map(|found| found.what.ok());
                *count += citations.map(|c| c.works.len()).sum::<usize>();
                if *count > MAX_CITATIONS {
                    image.caption = image.caption.replace('@', &ESCAPED_AT.to_string());
                }
            }
            _ => {}
        }
        if before <= MAX_CITATIONS && *count > MAX_CITATIONS {
            warnings.push((
                *line,
                format!("more than {MAX_CITATIONS} citations, the next ones are left as texts"),
            ));
        }
    }
}

/// Turns the citations of the sources that cannot be shown into texts.
pub(super) fn drop_broken(
    items: &mut [Item],
    broken: &HashSet<String>,
    warnings: &mut Vec<(usize, String)>,
) {
    if broken.is_empty() {
        return;
    }
    for (event, line) in items {
        let Event::Cite(citation) = event else {
            continue;
        };
        if let Some(work) = citation.works.iter().find(|w| broken.contains(&w.key)) {
            warnings.push((*line, broken_source(&work.key)));
            *event = Event::Text(std::mem::take(&mut citation.source).into());
        }
    }
}

fn broken_source(key: &str) -> String {
    format!("source that cannot be shown, left as a text: @{key}")
}

/// Whether a heading holds a citation.
pub(super) fn has_citation(items: &[Item]) -> bool {
    items
        .iter()
        .any(|(event, _)| matches!(event, Event::Cite(_)))
}

/// The list of sources, on its way to its place.
pub(super) enum SourceList {
    /// There is no `bibliography` setting.
    Off,
    /// No source is cited.
    Empty,
    /// Typst code to write.
    Ready(String),
    Written,
}

impl SourceList {
    /// `documents` are the ones that the PDF is made of, and `cited` their
    /// citations.
    ///
    /// `with_title` tells that the title of the document is still in its text.
    pub(super) fn new(
        documents: &[&[Item]],
        cited: &HashSet<String>,
        sources: &Sources,
        with_title: bool,
    ) -> Self {
        if !sources.is_set() {
            return SourceList::Off;
        }
        // The title of the document, alone at its level, is above the list.
        let is_h1 = |item: &&Item| matches!(item.0, Event::Start(Tag::Heading { level: 1, .. }));
        let first = documents.first().and_then(|items| opening_title(items));
        let titles = documents.iter().flat_map(|items| items.iter());
        let offset =
            usize::from(with_title && first.is_some() && titles.filter(is_h1).count() == 1);
        match sources.list(cited, offset) {
            Some(code) => SourceList::Ready(code),
            None => SourceList::Empty,
        }
    }

    /// Code of the list, for the end of the document, and what there is to say.
    pub(super) fn end(self) -> (Option<String>, Option<String>) {
        match self {
            SourceList::Ready(code) => (Some(code), None),
            SourceList::Empty => {
                let warning = "bibliography: no source is cited, the list is not shown";
                (None, Some(warning.to_string()))
            }
            SourceList::Off | SourceList::Written => (None, None),
        }
    }
}

impl TypstWriter<'_, '_> {
    /// `<!-- bibliography -->`.
    pub(super) fn source_list(&mut self) {
        let name = Directive::Bibliography;
        let code = match std::mem::replace(self.source_list, SourceList::Written) {
            SourceList::Ready(code) => code,
            SourceList::Off => {
                *self.source_list = SourceList::Off;
                self.warn(format!(
                    "{name}: the `bibliography` setting gives no source, the list is not shown"
                ));
                return;
            }
            SourceList::Empty => {
                self.warn(format!("{name}: no source is cited, the list is not shown"));
                return;
            }
            SourceList::Written => {
                self.warn(format!("{name}: the document has a single list, ignored"));
                return;
            }
        };
        self.sep();
        self.out.push_str(&code);
        self.pending_sep = true;
    }

    /// Writes a citation.
    pub(super) fn cite(&mut self, citation: &Citation) {
        let sources = &self.opts.bibliography;
        let look = sources.look();
        // Typst writes the citations that follow each other as a single one. An
        // invisible sign keeps the others apart.
        const APART: &str = "\u{2060}";
        if citation.apart {
            self.out.push_str(APART);
        }
        if citation.in_text {
            for work in &citation.works {
                let (key, detail) = (&work.key, &work.detail);
                self.out.push_str(&match look {
                    Look::Note if self.footnote_depth == 0 => {
                        let author = call(key, "author", "");
                        format!("{author}{APART}{}", call(key, "normal", detail))
                    }
                    // It starts with the author.
                    Look::Note => full(work),
                    Look::Author => {
                        let author = call(key, "author", "");
                        match detail.as_str() {
                            "" => author,
                            detail => format!("{author} ({})", escape_detail(detail)),
                        }
                    }
                    _ => call(key, "prose", detail),
                });
            }
            return;
        }
        // These show only what is not already in the sentence.
        let is_short = |work: &Work| {
            work.only_year
                && match look {
                    Look::Text => sources.has_date(&work.key),
                    Look::Author => !work.detail.is_empty(),
                    Look::Mark | Look::Note => false,
                }
        };
        let write = |work: &Work| match look {
            // A note inside a note would be written apart.
            Look::Note if self.footnote_depth > 0 => full(work),
            Look::Author if is_short(work) => {
                // The list needs the citation.
                let hidden = format!(
                    "#cite(label(\"{}\"), form: none);",
                    escape_string(&work.key)
                );
                format!("({}{hidden})", escape_detail(&work.detail))
            }
            Look::Text if is_short(work) => {
                let detail = match work.detail.as_str() {
                    "" => String::new(),
                    detail => format!(", {}", escape_detail(detail)),
                };
                format!("({}{detail})", call(&work.key, "year", ""))
            }
            _ => call(&work.key, "normal", &work.detail),
        };
        let has_prefix = citation.works.iter().any(|work| !work.prefix.is_empty());
        let in_note = look == Look::Note && self.footnote_depth > 0;
        let mut out = String::new();
        if look == Look::Note && has_prefix && !in_note {
            // The prefix goes in the note, with the full sources.
            for (i, work) in citation.works.iter().enumerate() {
                out.push_str(if i > 0 { "; " } else { "" });
                out.push_str(&with_prefix(work, full(work)));
            }
            out = format!("#footnote[{out}.];");
        } else {
            let mut years = false;
            for (i, work) in citation.works.iter().enumerate() {
                let alone = is_short(work);
                if i > 0 && (in_note || !work.prefix.is_empty() || alone || years) {
                    out.push_str("; ");
                }
                years = alone;
                out.push_str(&with_prefix(work, write(work)));
            }
        }
        self.push_markup(&out);
    }

    /// Adds markup that can start with a text.
    fn push_markup(&mut self, markup: &str) {
        // `(` after a call would be its arguments.
        if markup.starts_with('(') && ends_with_call(&self.out) {
            self.out.push(';');
        }
        self.out.push_str(markup);
    }

    fn not_broken(&self, citation: Citation) -> Result<Citation, String> {
        let sources = &self.opts.bibliography;
        match citation.works.iter().find(|w| sources.is_broken(&w.key)) {
            Some(work) => Err(broken_source(&work.key)),
            None => Ok(citation),
        }
    }

    /// Writes images whose captions can hold citations. The captions are written
    /// as texts: a number stands there for each citation.
    pub(super) fn cited_images(&mut self, images: Vec<(Image, usize)>) {
        for (image, line) in images {
            self.cited_image(image, line);
        }
    }

    fn cited_image(&mut self, mut image: Image, line: usize) {
        self.line = line;
        if !self.opts.bibliography.is_set() || !image.caption.contains(['@', ESCAPED_AT]) {
            return self.images(vec![(image, line)]);
        }
        let mut citations = Vec::new();
        let caption = std::mem::take(&mut image.caption);
        if image.alt.trim().is_empty() {
            // The description of the image is a text: its citations stay as
            // they are written.
            image.alt = caption.replace(PLACE, "").replace(ESCAPED_AT, "@");
        }
        let mut start = 0;
        for found in find(&caption, &self.opts.bibliography) {
            match found.what.and_then(|citation| self.not_broken(citation)) {
                Ok(citation) => {
                    let number = citations.len();
                    let before = caption[start..found.at.start].replace(PLACE, "");
                    image.caption.push_str(&before);
                    image.caption.push_str(&format!("{PLACE}{number}{PLACE}"));
                    citations.push(citation);
                    start = found.at.end;
                }
                Err(problem) => self.warn(problem),
            }
        }
        image.caption.push_str(&caption[start..].replace(PLACE, ""));
        image.caption = image.caption.replace(ESCAPED_AT, "@");
        let shown = escape_text(&image.caption);
        let mut start = self.out.len();
        self.images(vec![(image, line)]);
        if citations.is_empty() {
            return;
        }
        // Something can only be added before.
        while !self.out.is_char_boundary(start) {
            start -= 1;
        }
        // The caption is the last text of an image. The others, such as its name,
        // can hold anything and are in strings: nothing is replaced there.
        let Some(at) = self.out[start..].rfind(&shown) else {
            return;
        };
        let after = self.out.split_off(start + at + shown.len());
        self.out.truncate(start + at);
        for (i, part) in shown.split(PLACE).enumerate() {
            // A text, then the number of a citation, then a text...
            match part.parse().ok().filter(|_: &usize| i % 2 == 1) {
                Some(number) => self.cite(&citations[number]),
                None => self.out.push_str(part),
            }
        }
        self.out.push_str(&after);
    }
}

fn with_prefix(work: &Work, citation: String) -> String {
    match work.prefix.as_str() {
        "" => citation,
        prefix => format!("{} {citation}", escape_detail(prefix)),
    }
}

/// All about a source, as in the list. Typst puts the detail at the place of the
/// pages, or forgets it.
fn full(work: &Work) -> String {
    let source = call(&work.key, "full", "");
    match work.detail.as_str() {
        "" => source,
        detail => format!("{source}, {}", escape_detail(detail)),
    }
}

/// Text on its line, whose start is not the one of a line.
fn escape_detail(text: &str) -> String {
    escape_text(&text.replace(is_newline, " "))
}

/// Typst citation, in one of its forms.
fn call(key: &str, form: &str, detail: &str) -> String {
    let detail = match detail {
        "" => String::new(),
        detail => format!(", supplement: [{}]", escape_detail(detail)),
    };
    let form = match form {
        "normal" => String::new(),
        form => format!(", form: \"{form}\""),
    };
    format!("#cite(label(\"{}\"){form}{detail});", escape_string(key))
}
