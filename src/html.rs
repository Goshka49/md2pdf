//! Elements of a document: the Markdown and the HTML it holds, as one stream of
//! events.
//!
//! The HTML of a document comes in pieces, mixed with Markdown, and is often
//! wrong. A tokenizer cuts it into tags, then a builder puts the elements in
//! order: whatever the input, each start has its end, a block never stands
//! inside a line, and nothing is nested deeper than Typst accepts. Each step
//! reads its input once.

use crate::convert::Citation;
use crate::directives::{self, Directive};
use pulldown_cmark::{
    Alignment, BlockQuoteKind, CodeBlockKind, CowStr, Event as Md, LinkType, Options, Parser,
    Tag as MdTag, TagEnd, TextMergeWithOffset,
};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// Event and its line, counted from 1 in the Markdown.
pub type Item<'e> = (Event<'e>, usize);

#[derive(Debug, Clone, PartialEq)]
pub enum Event<'e> {
    Start(Tag<'e>),
    /// End of the last element still open.
    End,
    Text(CowStr<'e>),
    Code(CowStr<'e>),
    /// LaTeX formula, in the text or on its own line.
    Math {
        latex: CowStr<'e>,
        display: bool,
    },
    SoftBreak,
    HardBreak,
    Rule,
    Image(Image),
    FootnoteReference(CowStr<'e>),
    TaskListMarker(bool),
    /// Citation of the sources. The converter finds them in the texts.
    Cite(Citation),
    /// Target of internal links: name in the document, then Typst label.
    Anchor(String),
    Directive(Directive),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Tag<'e> {
    Paragraph,
    Heading {
        level: usize,
        align: Option<&'static str>,
        /// Typst label, if a link leads to the heading.
        label: Option<String>,
    },
    Quote,
    Alert(&'static str),
    Details,
    /// First line of `Details`, always visible.
    Summary,
    Align(&'static str),
    /// Code and its language, as written.
    CodeBlock(CowStr<'e>),
    List(Option<u64>),
    Item,
    Terms,
    Term,
    Description,
    FootnoteDefinition(CowStr<'e>),
    Table(Vec<Alignment>),
    Caption,
    Row {
        header: bool,
    },
    Cell(Cell),
    Emphasis,
    Strong,
    /// Style with its Typst function, such as `underline`.
    Style(&'static str),
    Link(CowStr<'e>),
}

/// Image and its attributes.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Image {
    pub dest: String,
    pub alt: String,
    /// Caption: the Markdown title, `![](x.png "Caption")`.
    pub caption: String,
    /// Typst width requested by `<img width="...">`.
    pub width: Option<String>,
    /// Typst height, when there is no width.
    pub height: Option<String>,
    /// Width that makes no sense, to report.
    pub bad_width: Option<String>,
}

/// Attributes of a table cell.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Cell {
    pub header: bool,
    pub align: Option<&'static str>,
    pub columns: usize,
    pub rows: usize,
}

impl Tag<'_> {
    pub fn is_inline(&self) -> bool {
        matches!(
            self,
            Tag::Emphasis | Tag::Strong | Tag::Style(_) | Tag::Link(_)
        )
    }

    /// Levels taken in Typst, which refuses more than 64 of them.
    fn cost(&self) -> usize {
        match self {
            Tag::Alert(_) | Tag::Details => 10,
            Tag::Quote => 6,
            Tag::Terms => 5,
            Tag::Align(_) | Tag::Item => 2,
            tag if tag.is_inline() => 1,
            _ => 0,
        }
    }
}

impl Event<'_> {
    /// Whether the event cannot stand inside a line.
    pub fn is_block(&self) -> bool {
        match self {
            Event::Start(tag) => !tag.is_inline(),
            Event::Rule | Event::Directive(_) => true,
            _ => false,
        }
    }
}

/// Document read as events.
pub struct Reading<'e> {
    pub items: Vec<Item<'e>>,
    /// Line and message.
    pub warnings: Vec<(usize, String)>,
}

/// Stands for an `@` that was escaped, which does not start a citation. No
/// document holds this character: the converter replaces it.
pub const ESCAPED_AT: char = '\0';

/// Whether the `@` at the start of a text was written `\@` or `&#64;`.
fn is_escaped_at(markdown: &str, text: &str, start: usize) -> bool {
    let before = &markdown.as_bytes()[..start];
    let backslashes = before.iter().rev().take_while(|b| **b == b'\\').count();
    text.starts_with('@') && (backslashes % 2 == 1 || !markdown[start..].starts_with('@'))
}

/// Lines of a text, to find the one of an offset.
struct Lines(Vec<usize>);

impl Lines {
    fn new(text: &str) -> Self {
        Self(text.match_indices('\n').map(|(at, _)| at).collect())
    }

    fn at(&self, offset: usize) -> usize {
        self.0.partition_point(|end| *end < offset) + 1
    }
}

fn options(definitions: bool, math: bool) -> Options {
    let mut options = Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_GFM;
    options.set(Options::ENABLE_DEFINITION_LIST, definitions);
    options.set(Options::ENABLE_MATH, math);
    options
}

/// Places of the `:` that are read as definitions, and should not be: those
/// without a space after, as in `:warning:`, and those that follow several lines
/// of text, as a term has a single line.
fn false_definitions(markdown: &str, math: bool) -> Vec<usize> {
    let mut found = Vec::new();
    // Nothing to search in most documents.
    let marker = |line: &str| line.trim_start_matches([' ', '\t', '>']).starts_with(':');
    if !markdown.lines().any(marker) {
        return found;
    }
    let (mut in_term, mut long) = (false, false);
    for (event, range) in Parser::new_ext(markdown, options(true, math)).into_offset_iter() {
        match event {
            Md::Start(MdTag::DefinitionListTitle) => (in_term, long) = (true, false),
            Md::End(TagEnd::DefinitionListTitle) => in_term = false,
            Md::SoftBreak | Md::HardBreak if in_term => long = true,
            Md::Start(MdTag::DefinitionListDefinition) => {
                let start = &markdown[range.start..];
                let Some(at) = start.find(':') else { continue };
                if long || !start[at + 1..].starts_with([' ', '\t']) {
                    found.push(range.start + at);
                }
            }
            _ => {}
        }
    }
    found
}

/// Whether `$latex$` is not a formula but text with two `$`: prices, as in
/// `$5-$10`, and names of variables, as in `$HOME/$USER`.
fn is_false_formula(markdown: &str, range: &Range<usize>, latex: &str) -> bool {
    let before = markdown[..range.start].chars().next_back();
    let after = markdown[range.end..].chars().next();
    // The rule of Pandoc.
    if after.is_some_and(|c| c.is_ascii_digit()) {
        return true;
    }
    // `$10, US$ 5` and `5$/day and 10$/week`: words next to a number, without any
    // sign of a formula.
    let next_to_number = latex.starts_with(|c: char| c.is_ascii_digit())
        || before.is_some_and(char::is_alphanumeric);
    // `\$` is a price too, here or in the document.
    let latex = latex.replace("\\$", "");
    let signs = ['\\', '^', '_', '=', '+', '<', '>'];
    let mut words = latex.split(|c: char| !c.is_alphabetic());
    if next_to_number
        && latex.contains(' ')
        && !latex.contains(signs)
        && words.any(|word| word.chars().count() > 1)
    {
        return true;
    }
    let name = latex
        .bytes()
        .take_while(|b| b.is_ascii_uppercase() || *b == b'_');
    name.count() > 1 && after.is_some_and(|c| c.is_ascii_uppercase() || c == '_')
}

/// Places of the `$` that open false formulas.
fn false_formulas(markdown: &str) -> Vec<usize> {
    if !markdown.contains('$') {
        return Vec::new();
    }
    let events = Parser::new_ext(markdown, options(true, true)).into_offset_iter();
    events
        .filter_map(|(event, range)| match event {
            Md::InlineMath(latex) if is_false_formula(markdown, &range, &latex) => {
                Some(range.start)
            }
            _ => None,
        })
        .collect()
}

/// Adds a backslash before each of these places.
fn escape_at(text: &str, places: Vec<usize>) -> String {
    let mut out = String::with_capacity(text.len() + places.len());
    let mut start = 0;
    for at in places {
        out.push_str(&text[start..at]);
        out.push('\\');
        start = at;
    }
    out.push_str(&text[start..]);
    out
}

/// The text of a document, where a `:` that is not a definition and a `$` that
/// is not the one of a formula are escaped, and whether it can hold definition
/// lists.
pub fn prepare(markdown: &str, math: bool) -> (Cow<'_, str>, bool) {
    let mut text = Cow::Borrowed(markdown);
    // Once escaped, the next `$` can open a formula with another one. What is
    // left after some rounds is read as text.
    for _ in 0..8 {
        let found = if math {
            false_formulas(&text)
        } else {
            Vec::new()
        };
        if found.is_empty() {
            break;
        }
        text = escape_at(&text, found).into();
    }
    let markdown = text.clone();
    // Once escaped, a line belongs to the paragraph before, and the next one can
    // then follow several lines.
    for _ in 0..8 {
        let found = false_definitions(&text, math);
        if found.is_empty() {
            return (text, true);
        }
        text = escape_at(&text, found).into();
    }
    (markdown, false)
}

/// Reads a document.
pub fn read(markdown: &str, definitions: bool, math: bool) -> Reading<'_> {
    let lines = Lines::new(markdown);
    let mut parts: Vec<(Part, usize)> = Vec::new();
    let parser = Parser::new_ext(markdown, options(definitions, math)).into_offset_iter();
    let parser = parser.map(|(event, range)| match event {
        Md::Text(text) if is_escaped_at(markdown, &text, range.start) => {
            let text = format!("{ESCAPED_AT}{}", &text[1..]);
            (Md::Text(text.into()), range)
        }
        event => (event, range),
    });
    // HTML block: its text, and where each piece of it starts in the document.
    let mut block: Option<(String, Vec<(usize, usize)>)> = None;
    // Text of a ```math block.
    let mut formula: Option<String> = None;
    for (event, range) in TextMergeWithOffset::new(parser) {
        let line = lines.at(range.start);
        match event {
            Md::Start(MdTag::CodeBlock(CodeBlockKind::Fenced(info)))
                if math && info.split([' ', ',']).next() == Some("math") =>
            {
                formula = Some(String::new());
            }
            Md::Text(text) if formula.is_some() => {
                if let Some(formula) = &mut formula {
                    formula.push_str(&text);
                }
            }
            Md::End(TagEnd::CodeBlock) if formula.is_some() => {
                let latex = formula.take().unwrap_or_default();
                if !latex.trim().is_empty() {
                    let events = [
                        Md::Start(MdTag::Paragraph),
                        Md::DisplayMath(latex.into()),
                        Md::End(TagEnd::Paragraph),
                    ];
                    parts.extend(events.map(|event| (Part::Markdown(event), line)));
                }
            }
            Md::InlineMath(latex) if is_false_formula(markdown, &range, &latex) => {
                let text = Md::Text(markdown[range].to_string().into());
                parts.push((Part::Markdown(text), line));
            }
            Md::Start(MdTag::HtmlBlock) => block = Some(Default::default()),
            Md::Html(html) => match &mut block {
                Some((text, pieces)) => {
                    pieces.push((text.len(), range.start));
                    text.push_str(&html);
                }
                None => tokenize(&html, true, |token, _| parts.push((token.into(), line))),
            },
            Md::End(TagEnd::HtmlBlock) => {
                let (text, pieces) = block.take().unwrap_or_default();
                let mut piece = 0;
                tokenize(&text, true, |token, at| {
                    while pieces.get(piece + 1).is_some_and(|next| next.0 <= at) {
                        piece += 1;
                    }
                    let (start, offset) = pieces.get(piece).copied().unwrap_or_default();
                    parts.push((token.into(), lines.at(offset + at - start)));
                });
            }
            Md::InlineHtml(html) => {
                tokenize(&html, false, |token, _| parts.push((token.into(), line)))
            }
            event => parts.push((Part::Markdown(event), line)),
        }
    }
    build(parts)
}

/// Piece of the document, before its elements are in order.
enum Part<'e> {
    Markdown(Md<'e>),
    Html(Token),
}

impl From<Token> for Part<'_> {
    fn from(token: Token) -> Self {
        Part::Html(token)
    }
}

/// Piece of HTML.
#[derive(Debug, Clone, PartialEq)]
enum Token {
    Open(Element),
    /// End tag: name in lowercase, and as written.
    Close(String, String),
    /// Decoded text.
    Text(String),
    /// Layout marker, and whether it is alone on its line.
    Directive(Directive, bool),
    /// Comment without an end: it hides the rest.
    OpenComment,
}

#[derive(Debug, Clone, PartialEq)]
struct Element {
    /// Name, in lowercase.
    name: String,
    /// Attributes, their names in lowercase and their values decoded.
    attributes: Vec<(String, String)>,
    /// The tag as written, shown if it is not HTML in the end.
    source: String,
}

impl Element {
    fn get(&self, name: &str) -> Option<&str> {
        let found = self.attributes.iter().find(|(n, _)| n == name);
        found.map(|(_, value)| value.trim())
    }

    /// Horizontal alignment, as a Typst value.
    fn align(&self) -> Option<&'static str> {
        let style = || {
            self.get("style")?.split(';').find_map(|rule| {
                let (name, value) = rule.split_once(':')?;
                (name.trim() == "text-align").then(|| value.trim())
            })
        };
        let value = self.get("align").or_else(style)?;
        ["left", "center", "right"]
            .into_iter()
            .find(|a| value.eq_ignore_ascii_case(a))
    }

    fn number(&self, name: &str) -> usize {
        self.get(name).and_then(|n| n.parse().ok()).unwrap_or(1)
    }
}

/// Cuts HTML into tokens, each with its place. What is not a tag is text.
fn tokenize(html: &str, alone: bool, mut emit: impl FnMut(Token, usize)) {
    let bytes = html.as_bytes();
    // Start of the text not given yet, and place read.
    let (mut text, mut at) = (0, 0);
    // Quotes that have no other end further.
    let mut no_quote = (false, false);
    while let Some(found) = html[at..].find('<') {
        let start = at + found;
        let mut flush = |emit: &mut dyn FnMut(Token, usize), end: usize| {
            if text < start {
                emit(Token::Text(decode_entities(&html[text..start])), text);
            }
            text = end;
            at = end;
        };
        let rest = &html[start..];
        if rest.starts_with("<!--") {
            match rest.find("-->") {
                Some(length) => {
                    let end = start + length + 3;
                    flush(&mut emit, end);
                    if let Some(directive) = directives::parse(&html[start..end]) {
                        let other = |c: &char| !matches!(c, ' ' | '\t' | '\r');
                        let before = html[..start].chars().rev().find(other);
                        let after = html[end..].chars().find(other);
                        let limit = |c: Option<char>| c.is_none_or(|c| c == '\n');
                        let alone = alone && limit(before) && limit(after);
                        emit(Token::Directive(directive, alone), start);
                    }
                }
                None => {
                    flush(&mut emit, html.len());
                    emit(Token::OpenComment, start);
                    return;
                }
            }
            continue;
        }
        if let Some(content) = rest.strip_prefix("<![CDATA[") {
            let length = content.find("]]>").unwrap_or(content.len());
            flush(&mut emit, (start + length + 12).min(html.len()));
            emit(Token::Text(content[..length].to_string()), start);
            continue;
        }
        let declaration = rest[1..].starts_with('?')
            || rest[1..].starts_with('!')
                && bytes.get(start + 2).is_some_and(u8::is_ascii_alphabetic);
        if declaration {
            let end = if rest[1..].starts_with('?') {
                "?>"
            } else {
                ">"
            };
            let length = rest.find(end).map_or(rest.len(), |l| l + end.len());
            flush(&mut emit, start + length);
            continue;
        }
        match read_tag(html, start, &mut no_quote) {
            Ok((token, end)) => {
                flush(&mut emit, end);
                let raw = match &token {
                    Token::Open(e) if HIDDEN.contains(&e.name.as_str()) => Some(e.name.clone()),
                    _ => None,
                };
                emit(token, start);
                // Nothing is a tag in there, apart from the end.
                if let Some(name) = raw {
                    let length = find_end(&html[end..], &name);
                    if length > 0 {
                        emit(Token::Text(html[end..end + length].to_string()), end);
                    }
                    (text, at) = (end + length, end + length);
                }
            }
            // Read further from where it is wrong: each part is read once.
            Err(end) => at = end,
        }
    }
    if text < html.len() {
        emit(Token::Text(decode_entities(&html[text..])), text);
    }
}

/// Place of the end tag of a raw element, or end of the text.
fn find_end(html: &str, name: &str) -> usize {
    let is_end = |at: &usize| {
        let after = html.as_bytes().get(at + 2..at + 2 + name.len());
        after.is_some_and(|n| n.eq_ignore_ascii_case(name.as_bytes()))
    };
    let mut ends = html.match_indices("</").map(|(at, _)| at);
    ends.find(is_end).unwrap_or(html.len())
}

/// Reads the tag that starts at an offset. Returns its end, or the place where
/// it stops being one.
fn read_tag(
    html: &str,
    start: usize,
    no_quote: &mut (bool, bool),
) -> Result<(Token, usize), usize> {
    let bytes = html.as_bytes();
    let get = |at: usize| bytes.get(at).copied().unwrap_or(0);
    let closing = get(start + 1) == b'/';
    let name_start = start + 1 + usize::from(closing);
    if !get(name_start).is_ascii_alphabetic() {
        return Err(name_start.min(html.len()));
    }
    let skip = |mut at: usize, accept: &dyn Fn(u8) -> bool| {
        while at < bytes.len() && accept(bytes[at]) {
            at += 1;
        }
        at
    };
    let is_name = |b: u8| b.is_ascii_alphanumeric() || b"-_:.".contains(&b);
    let is_space = |b: u8| b.is_ascii_whitespace();
    let name_end = skip(name_start, &is_name);
    let name = html[name_start..name_end].to_ascii_lowercase();
    let mut attributes: Vec<(String, String)> = Vec::new();
    let mut at = name_end;
    loop {
        let next = skip(at, &is_space);
        match get(next) {
            b'>' => {
                let source = html[start..=next].to_string();
                let token = if closing {
                    Token::Close(name, source)
                } else {
                    Token::Open(Element {
                        name,
                        attributes,
                        source,
                    })
                };
                return Ok((token, next + 1));
            }
            b'/' if get(next + 1) == b'>' => {
                at = next + 1;
                continue;
            }
            // Two attributes are apart.
            b if next == at || closing || !(is_name(b) || b == b'@') => {
                return Err(next.max(start + 1));
            }
            _ => {}
        }
        let end = skip(next + 1, &|b| is_name(b) || b == b'@');
        let attribute = html[next..end].to_ascii_lowercase();
        at = end;
        let equal = skip(end, &is_space);
        if get(equal) != b'=' {
            attributes.push((attribute, String::new()));
            continue;
        }
        let value = skip(equal + 1, &is_space);
        let quote = get(value);
        let (from, to) = if matches!(quote, b'"' | b'\'') {
            let missing = if quote == b'"' {
                &mut no_quote.0
            } else {
                &mut no_quote.1
            };
            let length = if *missing {
                None
            } else {
                html[value + 1..].find(quote as char)
            };
            let Some(length) = length else {
                *missing = true;
                return Err(value);
            };
            at = value + 1 + length + 1;
            (value + 1, at - 1)
        } else {
            at = skip(value, &|b| !is_space(b) && !b"<>\"'`=".contains(&b));
            // `<br clear=all/>`: the slash ends the tag.
            if get(at) == b'>'
                && at > value
                && get(at - 1) == b'/'
                && !html[value..at].contains(':')
            {
                at -= 1;
            }
            (value, at)
        };
        attributes.push((attribute, decode_entities(&html[from..to])));
    }
}

/// Decodes `&eacute;` and `&#233;`, as Markdown does.
fn decode_entities(text: &str) -> String {
    /// Longest name, `&CounterClockwiseContourIntegral;`.
    const MAX: usize = 33;
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let end = rest.bytes().take(MAX).position(|b| b == b';');
        let entity = end.map(|end| &rest[..=end]).filter(|entity| {
            entity[1..entity.len() - 1]
                .trim_start_matches('#')
                .bytes()
                .all(|b| b.is_ascii_alphanumeric())
        });
        match entity {
            Some(entity) => {
                // One that does not exist comes back as it is.
                for event in Parser::new(entity) {
                    if let Md::Text(text) = event {
                        out.push_str(&text);
                    }
                }
                rest = &rest[entity.len()..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Elements whose content is not text.
const HIDDEN: &[&str] = &["script", "style"];

/// Elements without a style of their own: only their content counts.
const PLAIN: &[&str] = &[
    "abbr", "acronym", "bdi", "bdo", "big", "font", "nobr", "picture", "q", "span", "time", "wbr",
];

/// Blocks without a style of their own.
const BLOCKS: &[&str] = &[
    "address",
    "article",
    "aside",
    "body",
    "center",
    "div",
    "figcaption",
    "figure",
    "footer",
    "header",
    "hgroup",
    "html",
    "main",
    "nav",
    "p",
    "section",
];

/// Other elements that are read.
const ELEMENTS: &[&str] = &[
    "a",
    "b",
    "blockquote",
    "br",
    "caption",
    "cite",
    "code",
    "col",
    "colgroup",
    "dd",
    "del",
    "details",
    "dfn",
    "dl",
    "dt",
    "em",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "hr",
    "i",
    "img",
    "ins",
    "kbd",
    "li",
    "mark",
    "ol",
    "pre",
    "s",
    "samp",
    "small",
    "source",
    "strike",
    "strong",
    "sub",
    "summary",
    "sup",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "tr",
    "tt",
    "u",
    "ul",
    "var",
];

/// Other names of HTML: their tags are dropped. Any other name is text, such as
/// the `<T>` of `Vec<T>`.
const UNSUPPORTED: &[&str] = &[
    "applet", "area", "audio", "base", "button", "canvas", "circle", "data", "datalist", "defs",
    "dialog", "embed", "fieldset", "form", "frame", "frameset", "g", "head", "iframe", "input",
    "label", "legend", "line", "link", "map", "marquee", "math", "menu", "meta", "meter",
    "noscript", "object", "optgroup", "option", "output", "param", "path", "polygon", "progress",
    "rect", "ruby", "rp", "rt", "search", "select", "slot", "svg", "template", "text", "textarea",
    "title", "track", "video",
];

/// Name of an element that is read.
fn known(name: &str) -> Option<&'static str> {
    [ELEMENTS, BLOCKS, PLAIN, HIDDEN]
        .into_iter()
        .flatten()
        .find(|n| **n == name)
        .copied()
}

/// What an open element can hold.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    /// Blocks. A line of text needs a paragraph.
    Blocks,
    /// Blocks and text, such as a list item.
    Flow,
    List,
    Terms,
    Table,
    Row,
    Paragraph,
    Inline,
}

/// Open element.
struct Frame {
    kind: Kind,
    /// Name of the HTML element. `None` for one that was added.
    name: Option<&'static str>,
    markdown: bool,
    /// Its start is in the output: its end must follow.
    written: bool,
    /// Its parts, such as the items of a list, are kept.
    kept: bool,
    cost: usize,
    /// Only a line of text can stand inside.
    line_only: bool,
    /// Goes on after a Markdown block. Otherwise its end tag is missing.
    goes_on: bool,
    /// Shown on its own lines inside a line of text.
    breaks: bool,
    /// Next number, in a list inside a line of text.
    number: Option<u64>,
    /// Rows of a header.
    header: bool,
}

impl Frame {
    fn new(kind: Kind) -> Self {
        Self {
            kind,
            name: None,
            markdown: false,
            written: false,
            kept: true,
            cost: 0,
            line_only: false,
            goes_on: true,
            breaks: false,
            number: None,
            header: false,
        }
    }

    fn named(kind: Kind, name: &'static str) -> Self {
        Self {
            name: Some(name),
            ..Self::new(kind)
        }
    }

    fn markdown(kind: Kind) -> Self {
        Self {
            markdown: true,
            ..Self::new(kind)
        }
    }

    fn line(self) -> Self {
        Self {
            line_only: true,
            ..self
        }
    }
}

/// Element whose text is read apart.
struct Capture {
    name: &'static str,
    /// Language of a code block.
    language: String,
    text: String,
    /// Markdown styles opened inside.
    styles: usize,
    line: usize,
}

struct Builder<'e> {
    out: Vec<Item<'e>>,
    /// Open elements. The first one is the document.
    frames: Vec<Frame>,
    /// Places in `frames` of the open elements, by name.
    open: HashMap<&'static str, Vec<usize>>,
    /// Places in `frames` of the Markdown elements.
    markdown: Vec<usize>,
    /// Sum of the costs of the open elements.
    depth: usize,
    /// The last element closed is a block.
    after_block: bool,
    /// A line break must come before the next text.
    break_due: bool,
    capture: Option<Capture>,
    line: usize,
    warnings: Vec<(usize, String)>,
    /// Names of the tags that were dropped, and first line.
    dropped: Vec<String>,
    dropped_line: usize,
    hidden: Vec<&'static str>,
    hidden_line: usize,
    /// First line where elements are nested too deep.
    flattened: Option<usize>,
}

fn build(parts: Vec<(Part<'_>, usize)>) -> Reading<'_> {
    // Names that have an end tag, for those that can also be text.
    let mut closed: HashSet<String> = HashSet::new();
    // Whether the next tag of the same name ends the element.
    let mut next_closes: HashMap<&'static str, bool> = HashMap::new();
    let mut goes_on = vec![false; parts.len()];
    for (i, (part, _)) in parts.iter().enumerate().rev() {
        match part {
            Part::Html(Token::Open(element)) => {
                if let Some(name) = known(&element.name) {
                    goes_on[i] = next_closes.insert(name, false).unwrap_or(false);
                }
            }
            Part::Html(Token::Close(name, _)) => {
                closed.insert(name.clone());
                if let Some(name) = known(name) {
                    next_closes.insert(name, true);
                }
            }
            _ => {}
        }
    }
    let mut builder = Builder {
        out: Vec::with_capacity(parts.len()),
        frames: vec![Frame::new(Kind::Blocks)],
        open: HashMap::new(),
        markdown: Vec::new(),
        depth: 0,
        after_block: false,
        break_due: false,
        capture: None,
        line: 1,
        warnings: Vec::new(),
        dropped: Vec::new(),
        dropped_line: 0,
        hidden: Vec::new(),
        hidden_line: 0,
        flattened: None,
    };
    // Unknown names that were dropped: their end tags go too.
    let mut unknown: HashSet<String> = HashSet::new();
    let mut parts = parts.into_iter().zip(goes_on);
    while let Some(((part, line), goes_on)) = parts.next() {
        builder.line = line;
        match part {
            Part::Markdown(Md::Start(MdTag::Image {
                dest_url, title, ..
            })) => {
                let mut alt = String::new();
                let mut depth = 1;
                for ((part, _), _) in parts.by_ref() {
                    match part {
                        Part::Markdown(Md::Start(_)) => depth += 1,
                        Part::Markdown(Md::End(_)) => depth -= 1,
                        Part::Markdown(Md::Text(t) | Md::Code(t)) => alt.push_str(&t),
                        Part::Markdown(Md::InlineMath(t) | Md::DisplayMath(t)) => alt.push_str(&t),
                        Part::Markdown(Md::SoftBreak | Md::HardBreak) => alt.push(' '),
                        _ => {}
                    }
                    if depth == 0 {
                        break;
                    }
                }
                builder.image(Image {
                    dest: dest_url.to_string(),
                    alt,
                    caption: title.to_string(),
                    ..Default::default()
                });
            }
            Part::Markdown(event) => builder.markdown(event),
            Part::Html(Token::Open(element)) => {
                let name = element.name.as_str();
                let letter = element.source.as_bytes()[1];
                let bare = element.attributes.is_empty() && !closed.contains(name);
                // `Box<A>` is a type and `<b>` a tag. In a command, `<source>` is
                // a word to replace.
                let is_type = name.len() == 1 && letter.is_ascii_uppercase();
                let is_word = [PLAIN, BLOCKS, &["source"]].concat().contains(&name)
                    && !["p", "div", "center", "html", "body", "span", "wbr"].contains(&name);
                match known(name).filter(|_| !(bare && (is_type || is_word))) {
                    Some(name) => builder.open(name, &element, goes_on),
                    None => {
                        let has_value = element.source.contains('=');
                        let html = if UNSUPPORTED.contains(&name) {
                            !bare
                        } else {
                            has_value
                        };
                        if name == "input" && element.get("type") == Some("checkbox") {
                            builder.leaf(Event::TaskListMarker(element.get("checked").is_some()));
                        } else if html {
                            builder.drop_tag(name);
                            unknown.insert(element.name);
                        } else {
                            builder.text(element.source.into());
                        }
                    }
                }
            }
            Part::Html(Token::Close(name, source)) => match known(&name) {
                Some(name) => builder.close(name),
                None if unknown.contains(&name) || UNSUPPORTED.contains(&name.as_str()) => {}
                None => builder.text(source.into()),
            },
            Part::Html(Token::Text(text)) => builder.html_text(&text),
            Part::Html(Token::Directive(directive, alone)) => {
                if alone && builder.start_block() {
                    builder.push(Event::Directive(directive));
                } else {
                    builder.warnings.push((
                        line,
                        format!("marker {directive} ignored: it must be alone on its line"),
                    ));
                }
            }
            Part::Html(Token::OpenComment) => builder.warnings.push((
                line,
                "comment without its end, `-->`: the text that follows is not shown".to_string(),
            )),
        }
    }
    builder.finish()
}

impl<'e> Builder<'e> {
    fn finish(mut self) -> Reading<'e> {
        self.end_capture();
        self.pop_to(1);
        let list = |names: &[String]| names.join(", ");
        if !self.dropped.is_empty() {
            const SHOWN: usize = 8;
            let more = if self.dropped.len() > SHOWN {
                ", ..."
            } else {
                ""
            };
            self.dropped.truncate(SHOWN);
            let names = list(&self.dropped);
            self.warnings.push((
                self.dropped_line,
                format!("HTML tags ignored, only their text is shown: {names}{more}"),
            ));
        }
        if !self.hidden.is_empty() {
            let names: Vec<String> = self.hidden.iter().map(|n| format!("<{n}>")).collect();
            self.warnings.push((
                self.hidden_line,
                format!("HTML ignored with its content: {}", list(&names)),
            ));
        }
        if let Some(line) = self.flattened {
            self.warnings.push((
                line,
                "too many quotes, lists or styles inside each other: the deepest ones are \
                 shown as plain paragraphs or text"
                    .to_string(),
            ));
        }
        Reading {
            items: self.out,
            warnings: self.warnings,
        }
    }

    fn drop_tag(&mut self, name: &str) {
        let name = format!("<{name}>");
        if self.dropped.is_empty() {
            self.dropped_line = self.line;
        }
        // Only the first names are shown.
        if self.dropped.len() < 10 && !self.dropped.contains(&name) {
            self.dropped.push(name);
        }
    }

    fn top(&self) -> &Frame {
        self.frames.last().expect("the document is always open")
    }

    fn push(&mut self, event: Event<'e>) {
        self.out.push((event, self.line));
    }

    /// Opens an element, without its tag if it is too deep.
    fn start(&mut self, tag: Tag<'e>, mut frame: Frame) {
        /// Part of the 64 levels. The rest is for tables, code and templates.
        const LIMIT: usize = 42;
        let cost = tag.cost();
        // The parts of a list, a table or a detail go with it.
        let is_part = matches!(
            tag,
            Tag::Item | Tag::Term | Tag::Description | Tag::Row { .. } | Tag::Cell(_)
        );
        let html_table = matches!(tag, Tag::Table(_)) && !frame.markdown;
        let in_table = self.open.get("table").is_some_and(|t| !t.is_empty());
        let needed = match tag {
            Tag::List(_) => 2,
            // What it holds is counted, the first table is in the rest.
            Tag::Table(_) if in_table => TABLE_COST,
            _ => cost,
        };
        frame.written = if is_part {
            self.top().kept
        } else {
            needed == 0 || self.depth + needed <= LIMIT
        };
        frame.kept = frame.written;
        if frame.written {
            frame.cost = if html_table { TABLE_COST } else { cost };
            self.push(Event::Start(tag));
        } else {
            self.flattened.get_or_insert(self.line);
            if frame.kind != Kind::Inline {
                frame.kind = Kind::Blocks;
            }
        }
        self.enter(frame);
    }

    /// Adds an open element.
    fn enter(&mut self, frame: Frame) {
        self.depth += frame.cost;
        if let Some(name) = frame.name {
            self.open.entry(name).or_default().push(self.frames.len());
        }
        if frame.markdown {
            self.markdown.push(self.frames.len());
        }
        self.frames.push(frame);
    }

    /// Closes the last open element.
    fn pop(&mut self) {
        let frame = self.frames.pop().expect("an element is open");
        self.depth -= frame.cost;
        if let Some(places) = frame.name.and_then(|name| self.open.get_mut(name)) {
            places.pop();
        }
        if frame.markdown {
            self.markdown.pop();
        }
        if !self.top().line_only {
            self.break_due = false;
        } else if frame.breaks {
            self.boundary();
        }
        if !frame.written {
            return;
        }
        // The space before an end tag.
        if !frame.markdown && frame.kind != Kind::Inline {
            if let Some((Event::Text(text), _)) = self.out.last_mut() {
                let kept = text.trim_end_matches(' ').len();
                if kept == 0 {
                    self.out.pop();
                } else if kept < text.len() {
                    *text = text[..kept].to_string().into();
                }
            }
        }
        // A paragraph with only a line break is there to add space.
        if let [.., (Event::Start(Tag::Paragraph), _), (Event::HardBreak, _)] = &self.out[..] {
            self.out.pop();
        }
        // Nothing inside: no trace of it.
        let removable = match self.out.last() {
            Some((Event::Start(Tag::Paragraph | Tag::Align(_)), _)) => true,
            Some((Event::Start(tag), _)) => tag.is_inline() && !frame.markdown,
            _ => false,
        };
        if removable {
            self.out.pop();
        } else {
            self.push(Event::End);
            self.after_block = frame.kind != Kind::Inline;
        }
    }

    /// Closes the elements from a place on.
    fn pop_to(&mut self, place: usize) {
        while self.frames.len() > place {
            self.pop();
        }
    }

    /// Place of the last open element with one of these names. The Markdown
    /// element that holds the HTML is a limit.
    fn find(&self, names: &[&'static str]) -> Option<usize> {
        let limit = self.markdown.last().copied().unwrap_or(0);
        let places = names.iter().filter_map(|n| self.open.get(n)?.last());
        places.max().copied().filter(|place| *place > limit)
    }

    /// Marks the limit of a block shown inside a line of text.
    fn boundary(&mut self) {
        let empty = match self.out.last() {
            Some((Event::HardBreak, _)) | None => true,
            Some((Event::Start(tag), _)) => !tag.is_inline(),
            _ => false,
        };
        self.break_due |= !empty;
    }

    /// Opens what a table or a list needs to hold some content.
    fn enter_part(&mut self) -> bool {
        match self.top().kind {
            Kind::List => self.start(Tag::Item, Frame::new(Kind::Flow)),
            Kind::Terms => self.start(Tag::Description, Frame::new(Kind::Flow)),
            Kind::Table => {
                let header = self.top().header;
                self.start(Tag::Row { header }, Frame::new(Kind::Row));
            }
            Kind::Row => self.start(
                Tag::Cell(Cell {
                    columns: 1,
                    rows: 1,
                    ..Default::default()
                }),
                Frame::new(Kind::Flow),
            ),
            _ => return false,
        }
        true
    }

    /// Prepares the place of some text or style.
    fn start_inline(&mut self) {
        while self.enter_part() {}
        if self.top().kind == Kind::Blocks {
            self.start(Tag::Paragraph, Frame::new(Kind::Paragraph));
        }
        if std::mem::take(&mut self.break_due) {
            self.push(Event::HardBreak);
        }
    }

    /// Prepares the place of a block. Returns false inside a line of text, which
    /// cannot hold one.
    fn start_block(&mut self) -> bool {
        self.end_capture();
        if self.top().line_only {
            return false;
        }
        while matches!(self.top().kind, Kind::Inline | Kind::Paragraph) {
            if !self.top().markdown {
                self.pop();
                continue;
            }
            // The paragraph is cut in two.
            if self.top().written {
                if matches!(self.out.last(), Some((Event::Start(Tag::Paragraph), _))) {
                    self.out.pop();
                } else {
                    self.push(Event::End);
                }
            }
            let frame = self.frames.last_mut().expect("an element is open");
            frame.written = false;
            frame.kind = Kind::Blocks;
        }
        while self.enter_part() {}
        true
    }

    fn leaf(&mut self, event: Event<'e>) {
        if self.capture.is_none() {
            self.start_inline();
            self.push(event);
        }
    }

    fn image(&mut self, image: Image) {
        self.leaf(Event::Image(image));
    }

    fn text(&mut self, text: CowStr<'e>) {
        if let Some(capture) = &mut self.capture {
            capture.text.push_str(&text);
            return;
        }
        // Spaces around blocks.
        let blank = text.bytes().all(|b| b.is_ascii_whitespace());
        let kind = self.top().kind;
        let between = !matches!(kind, Kind::Flow | Kind::Paragraph | Kind::Inline);
        if blank && (between || self.break_due) {
            return;
        }
        let spaces = text.len() - text.trim_start_matches(' ').len();
        let text = if between && spaces > 0 {
            text[spaces..].to_string().into()
        } else {
            text
        };
        self.leaf(Event::Text(text));
    }

    /// Text of an HTML block: line breaks and repeated spaces are one space.
    fn html_text(&mut self, text: &str) {
        if self.capture.is_some() {
            self.text(text.to_string().into());
            return;
        }
        let mut out = String::with_capacity(text.len());
        for c in text.chars() {
            if !c.is_ascii_whitespace() {
                out.push(c);
            } else if !out.ends_with(' ') {
                out.push(' ');
            }
        }
        let kind = self.top().kind;
        let between = !matches!(kind, Kind::Flow | Kind::Paragraph | Kind::Inline);
        let at_start = match self.out.last() {
            Some((Event::Start(tag), _)) => !tag.is_inline(),
            Some((Event::HardBreak | Event::Rule | Event::Directive(_), _)) => true,
            Some((Event::End, _)) => self.after_block,
            _ => false,
        };
        if at_start || between || self.break_due {
            out.drain(..out.len() - out.trim_start_matches(' ').len());
        }
        if !out.is_empty() {
            self.text(out.into());
        }
    }

    /// Text read apart. Returns whether the event was part of it.
    fn captured(&mut self, event: &Md<'e>) -> bool {
        let Some(capture) = &mut self.capture else {
            return false;
        };
        match event {
            Md::Text(t) | Md::Code(t) => capture.text.push_str(&t.replace(ESCAPED_AT, "@")),
            Md::InlineMath(t) => capture.text.push_str(&format!("${t}$")),
            Md::DisplayMath(t) => capture.text.push_str(&format!("$${t}$$")),
            Md::SoftBreak | Md::HardBreak => capture.text.push('\n'),
            Md::FootnoteReference(name) => capture.text.push_str(&format!("[^{name}]")),
            Md::Start(
                MdTag::Emphasis | MdTag::Strong | MdTag::Strikethrough | MdTag::Link { .. },
            ) => capture.styles += 1,
            Md::End(_) if capture.styles > 0 => capture.styles -= 1,
            _ => return false,
        }
        true
    }

    /// Writes the text that was read apart.
    fn end_capture(&mut self) {
        let Some(capture) = self.capture.take() else {
            return;
        };
        let line = std::mem::replace(&mut self.line, capture.line);
        if capture.name == "pre" {
            // The first line break is not shown.
            let text = capture.text.strip_prefix("\r\n");
            let text = text.or_else(|| capture.text.strip_prefix('\n'));
            let text = text.unwrap_or(&capture.text).to_string();
            if text.trim().is_empty() {
            } else if self.start_block() {
                self.push(Event::Start(Tag::CodeBlock(capture.language.into())));
                self.push(Event::Text(text.into()));
                self.push(Event::End);
            } else {
                self.boundary();
                for line in text.lines() {
                    self.leaf(Event::Code(line.to_string().into()));
                    self.boundary();
                }
            }
        } else if !HIDDEN.contains(&capture.name) {
            let words: Vec<&str> = capture.text.split_ascii_whitespace().collect();
            if !words.is_empty() {
                self.leaf(Event::Code(words.join(" ").into()));
            }
        }
        self.line = line;
        // The ends of these styles are still to come.
        for _ in 0..capture.styles {
            let frame = Frame::markdown(Kind::Inline).line();
            self.enter(frame);
        }
    }

    /// Style, in Markdown or in HTML.
    fn style(&mut self, tag: Tag<'e>, frame: Frame) {
        self.start_inline();
        let line_only = frame.markdown || self.top().line_only;
        self.start(tag, Frame { line_only, ..frame });
    }

    /// Block shown inside a line of text, with line breaks around it.
    fn block_in_line(&mut self, frame: Frame) {
        self.boundary();
        self.enter(Frame {
            kind: Kind::Inline,
            line_only: true,
            breaks: true,
            ..frame
        });
    }

    /// Item of a list shown inside a line of text.
    fn item_in_line(&mut self, frame: Frame) {
        let list = self.top_mut();
        let mark = match &mut list.number {
            Some(n) => {
                let mark = format!("{n}. ");
                *n = n.saturating_add(1);
                mark
            }
            None => "• ".to_string(),
        };
        self.block_in_line(frame);
        self.leaf(Event::Text(mark.into()));
    }

    fn top_mut(&mut self) -> &mut Frame {
        self.frames.last_mut().expect("the document is always open")
    }

    fn markdown(&mut self, event: Md<'e>) {
        if self.captured(&event) {
            return;
        }
        match event {
            Md::Start(tag) => self.markdown_start(tag),
            Md::End(_) => {
                self.end_capture();
                if let Some(place) = self.markdown.last().copied() {
                    self.pop_to(place);
                }
            }
            Md::Text(text) => self.text(text),
            Md::Code(text) => self.leaf(Event::Code(text)),
            Md::SoftBreak if self.break_due || self.top().kind == Kind::Blocks => {}
            Md::SoftBreak => self.leaf(Event::SoftBreak),
            Md::HardBreak => self.leaf(Event::HardBreak),
            Md::Rule => {
                self.markdown_block();
                if self.start_block() {
                    self.push(Event::Rule);
                } else {
                    self.boundary();
                }
            }
            Md::FootnoteReference(name) => self.leaf(Event::FootnoteReference(name)),
            Md::TaskListMarker(checked) => self.leaf(Event::TaskListMarker(checked)),
            Md::InlineMath(latex) => self.leaf(Event::Math {
                latex,
                display: false,
            }),
            Md::DisplayMath(latex) => self.leaf(Event::Math {
                latex,
                display: true,
            }),
            Md::Html(_) | Md::InlineHtml(_) => {}
        }
    }

    /// Closes the HTML that does not go on after a Markdown block.
    fn markdown_block(&mut self) {
        self.end_capture();
        loop {
            let top = self.top();
            let ends = matches!(top.kind, Kind::Inline | Kind::Paragraph) && !top.breaks;
            if top.markdown || self.frames.len() == 1 || !(ends || !top.goes_on) {
                return;
            }
            self.pop();
        }
    }

    fn markdown_start(&mut self, tag: MdTag<'e>) {
        let inline = Frame::markdown(Kind::Inline);
        match tag {
            MdTag::Emphasis => return self.style(Tag::Emphasis, inline),
            MdTag::Strong => return self.style(Tag::Strong, inline),
            MdTag::Strikethrough => return self.style(Tag::Style("strike"), inline),
            MdTag::Superscript => return self.style(Tag::Style("super"), inline),
            MdTag::Subscript => return self.style(Tag::Style("sub"), inline),
            MdTag::Link {
                link_type,
                dest_url,
                ..
            } => {
                let url = match link_type {
                    LinkType::Email => format!("mailto:{dest_url}").into(),
                    _ => dest_url,
                };
                return self.style(Tag::Link(url), inline);
            }
            // Read before.
            MdTag::Image { .. } => return self.enter(inline),
            _ => {}
        }
        // The parts of a table or a list are in place.
        let part = matches!(
            tag,
            MdTag::Item
                | MdTag::TableHead
                | MdTag::TableRow
                | MdTag::TableCell
                | MdTag::DefinitionListTitle
                | MdTag::DefinitionListDefinition
        );
        if !part {
            self.markdown_block();
        }
        if self.top().line_only || !part && !self.start_block() {
            // Inside `<summary>` or `<h1>`.
            return match tag {
                MdTag::Item => self.item_in_line(inline),
                MdTag::List(number) => self.block_in_line(Frame { number, ..inline }),
                MdTag::Heading { .. } => {
                    self.block_in_line(inline);
                    self.start_inline();
                    self.top_mut().written = true;
                    self.push(Event::Start(Tag::Strong));
                }
                _ => self.block_in_line(inline),
            };
        }
        let blocks = Frame::markdown(Kind::Blocks);
        let flow = Frame::markdown(Kind::Flow);
        match tag {
            MdTag::Paragraph => self.start(Tag::Paragraph, Frame::markdown(Kind::Paragraph)),
            MdTag::Heading { level, .. } => {
                let tag = Tag::Heading {
                    level: level as usize,
                    align: None,
                    label: None,
                };
                self.start(tag, flow.line());
            }
            MdTag::BlockQuote(kind) => {
                let tag = match kind {
                    None => Tag::Quote,
                    Some(BlockQuoteKind::Note) => Tag::Alert("note"),
                    Some(BlockQuoteKind::Tip) => Tag::Alert("tip"),
                    Some(BlockQuoteKind::Important) => Tag::Alert("important"),
                    Some(BlockQuoteKind::Warning) => Tag::Alert("warning"),
                    Some(BlockQuoteKind::Caution) => Tag::Alert("caution"),
                };
                self.start(tag, blocks);
            }
            MdTag::CodeBlock(kind) => {
                let language = match kind {
                    CodeBlockKind::Fenced(info) => info,
                    CodeBlockKind::Indented => "".into(),
                };
                self.start(Tag::CodeBlock(language), flow.line());
            }
            MdTag::List(start) => self.start(Tag::List(start), Frame::markdown(Kind::List)),
            MdTag::Item => self.start(Tag::Item, flow),
            MdTag::DefinitionList => self.start(Tag::Terms, Frame::markdown(Kind::Terms)),
            MdTag::DefinitionListTitle => self.start(Tag::Term, flow.line()),
            MdTag::DefinitionListDefinition => self.start(Tag::Description, flow),
            MdTag::FootnoteDefinition(name) => self.start(Tag::FootnoteDefinition(name), blocks),
            MdTag::Table(columns) => {
                self.start(Tag::Table(columns), Frame::markdown(Kind::Table));
            }
            MdTag::TableHead => {
                self.start(Tag::Row { header: true }, Frame::markdown(Kind::Row));
            }
            MdTag::TableRow => {
                self.start(Tag::Row { header: false }, Frame::markdown(Kind::Row));
            }
            MdTag::TableCell => {
                let cell = Cell {
                    columns: 1,
                    rows: 1,
                    ..Default::default()
                };
                self.start(Tag::Cell(cell), flow.line());
            }
            _ => self.enter(blocks),
        }
    }

    /// Start tag of an element that is read.
    fn open(&mut self, name: &'static str, element: &Element, goes_on: bool) {
        if let Some(capture) = &mut self.capture {
            match name {
                "br" => capture.text.push('\n'),
                "code" if capture.text.trim().is_empty() && capture.language.is_empty() => {
                    capture.language = language(element);
                }
                _ => {}
            }
            return;
        }
        let anchor = match name {
            "a" => element.get("id").or_else(|| element.get("name")),
            _ => element.get("id"),
        };
        let anchor = anchor.filter(|a| !a.is_empty()).map(str::to_string);
        // The target is inside its heading, cell or paragraph, or before.
        let inside = matches!(
            name,
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "td" | "th" | "li" | "dt" | "dd" | "summary"
        );
        let anchor = if inside {
            anchor
        } else {
            self.anchor(anchor);
            None
        };
        let inline = Frame::named(Kind::Inline, name);
        match name {
            "br" => self.leaf(Event::HardBreak),
            "img" => match image(element) {
                Some(image) => self.image(image),
                None => self.drop_tag(name),
            },
            // The image of `<picture>` is the one shown.
            "source" | "wbr" | "col" | "colgroup" => {}
            "hr" => {
                self.close_paragraph();
                if self.start_block() {
                    self.push(Event::Rule);
                } else {
                    self.boundary();
                }
            }
            "b" | "strong" => self.style(Tag::Strong, inline),
            "i" | "em" | "cite" | "dfn" | "var" => self.style(Tag::Emphasis, inline),
            "s" | "del" | "strike" => self.style(Tag::Style("strike"), inline),
            "u" | "ins" => self.style(Tag::Style("underline"), inline),
            "mark" => self.style(Tag::Style("highlight"), inline),
            "sub" => self.style(Tag::Style("sub"), inline),
            "sup" => self.style(Tag::Style("super"), inline),
            "small" => self.style(Tag::Style("text(0.85em)"), inline),
            "kbd" => self.style(Tag::Style("md2pdf-kbd"), inline),
            "a" => {
                // A link has no other link inside.
                if let Some(place) = self.find(&["a"]) {
                    self.pop_to(place);
                }
                match element.get("href") {
                    Some(url) => self.style(Tag::Link(url.to_string().into()), inline),
                    None => self.plain(inline),
                }
            }
            "code" | "samp" | "tt" | "pre" | "script" | "style" => {
                if HIDDEN.contains(&name) {
                    if self.hidden.is_empty() {
                        self.hidden_line = self.line;
                    }
                    if !self.hidden.contains(&name) {
                        self.hidden.push(name);
                    }
                }
                let language = if name == "pre" {
                    language(element)
                } else {
                    String::new()
                };
                self.capture = Some(Capture {
                    name,
                    language,
                    text: String::new(),
                    styles: 0,
                    line: self.line,
                });
            }
            name if PLAIN.contains(&name) => self.plain(inline),
            _ => self.open_block(name, element, goes_on),
        }
        self.anchor(anchor);
    }

    /// Target of links. It takes no room, and needs no paragraph.
    fn anchor(&mut self, name: Option<String>) {
        let parts = matches!(
            self.top().kind,
            Kind::List | Kind::Terms | Kind::Table | Kind::Row
        );
        if let Some(name) = name.filter(|_| !parts) {
            self.push(Event::Anchor(name));
        }
    }

    /// Element without a style.
    fn plain(&mut self, frame: Frame) {
        self.start_inline();
        let line_only = self.top().line_only;
        self.enter(Frame { line_only, ..frame });
    }

    /// A paragraph or a heading without its own end stops where another block
    /// starts.
    fn close_paragraph(&mut self) {
        const NAMES: &[&str] = &[
            "p", "h1", "h2", "h3", "h4", "h5", "h6", "summary", "caption",
        ];
        let Some(place) = self.find(NAMES) else {
            return;
        };
        let only_text = self
            .frames
            .get(place + 1)
            .is_none_or(|f| matches!(f.kind, Kind::Paragraph | Kind::Inline));
        if !self.frames[place].goes_on && only_text {
            self.pop_to(place);
        }
    }

    fn open_block(&mut self, name: &'static str, element: &Element, goes_on: bool) {
        // A part of a list or a table ends the one before, and what it left open.
        let table = self.find(&["table"]);
        let last =
            |place: Option<usize>, other: Option<usize>| place.map(|p| p.max(other.unwrap_or(0)));
        let holder = match name {
            "li" => self.find(&["ul", "ol"]),
            "dt" | "dd" => self.find(&["dl"]),
            "td" | "th" => last(table, self.find(&["tr", "thead", "tbody", "tfoot"])),
            "tr" => last(table, self.find(&["thead", "tbody", "tfoot"])),
            "thead" | "tbody" | "tfoot" => table,
            _ => None,
        };
        if let Some(holder) = holder {
            self.pop_to(holder + 1);
        }
        self.close_paragraph();
        let flow = Frame::named(Kind::Flow, name);
        let blocks = Frame::named(Kind::Blocks, name);
        let top = self.top();
        let kind = top.kind;
        // Each part in its place.
        let start_number = element
            .get("start")
            .and_then(|n| n.parse().ok())
            .filter(|n| *n <= MAX_NUMBER)
            .unwrap_or(1);
        match name {
            "li" if kind == Kind::List => return self.start(Tag::Item, flow),
            "dt" if kind == Kind::Terms => return self.start(Tag::Term, flow.line()),
            "dd" if kind == Kind::Terms => return self.start(Tag::Description, flow),
            "caption" if top.name == Some("table") && kind == Kind::Table => {
                let frame = Frame { goes_on, ..flow };
                return self.start(Tag::Caption, frame.line());
            }
            "thead" | "tbody" | "tfoot" if kind == Kind::Table => {
                let mut frame = Frame::named(Kind::Table, name);
                frame.header = name == "thead";
                frame.kept = top.kept;
                // For its rows. It has no end of its own.
                self.enter(frame);
                return;
            }
            "tr" if kind == Kind::Table => {
                let header = top.header;
                return self.start(Tag::Row { header }, Frame::named(Kind::Row, name));
            }
            "td" | "th" if matches!(kind, Kind::Row | Kind::Table) => {
                if kind == Kind::Table {
                    self.enter_part();
                }
                let cell = Cell {
                    header: name == "th",
                    align: element.align(),
                    columns: element.number("colspan"),
                    rows: element.number("rowspan"),
                };
                return self.start(Tag::Cell(cell), flow);
            }
            "summary" if top.name == Some("details") && top.written => {
                let frame = Frame { goes_on, ..flow };
                return self.start(Tag::Summary, frame.line());
            }
            _ => {}
        }
        if !self.start_block() {
            let number = (name == "ol").then_some(start_number);
            return match name {
                "li" => self.item_in_line(Frame::named(Kind::Inline, name)),
                "td" | "th" => {
                    self.leaf(Event::Text(" ".into()));
                    self.plain(Frame::named(Kind::Inline, name));
                }
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                    self.boundary();
                    let frame = Frame {
                        breaks: true,
                        goes_on,
                        ..Frame::named(Kind::Inline, name)
                    };
                    self.style(Tag::Strong, frame);
                }
                _ => self.block_in_line(Frame {
                    number,
                    ..Frame::named(Kind::Inline, name)
                }),
            };
        }
        match name {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let tag = Tag::Heading {
                    level: usize::from(name.as_bytes()[1] - b'0'),
                    align: element.align(),
                    label: None,
                };
                self.start(tag, Frame { goes_on, ..flow }.line());
            }
            "ul" => self.start(Tag::List(None), Frame::named(Kind::List, name)),
            "ol" => self.start(
                Tag::List(Some(start_number)),
                Frame::named(Kind::List, name),
            ),
            "dl" => self.start(Tag::Terms, Frame::named(Kind::Terms, name)),
            "table" => self.start(Tag::Table(Vec::new()), Frame::named(Kind::Table, name)),
            "blockquote" => self.start(Tag::Quote, blocks),
            "details" => self.start(Tag::Details, blocks),
            // Out of its list.
            "li" => {
                self.enter(blocks);
                self.leaf(Event::Text("• ".into()));
            }
            _ => {
                let align = match name {
                    "center" => Some("center"),
                    _ => element.align(),
                };
                let frame = Frame {
                    goes_on: goes_on || name != "p",
                    ..blocks
                };
                match align {
                    Some(align) => self.start(Tag::Align(align), frame),
                    None => self.enter(frame),
                }
            }
        }
    }

    /// End tag of an element that is read.
    fn close(&mut self, name: &'static str) {
        if let Some(capture) = &self.capture {
            if capture.name == name {
                self.end_capture();
            }
            return;
        }
        match self.find(&[name]) {
            Some(place) => self.pop_to(place),
            None if name == "br" => self.leaf(Event::HardBreak),
            None => {}
        }
    }
}

/// Largest first number of a list, as in Markdown. Typst refuses the huge ones.
const MAX_NUMBER: u64 = 999_999_999;

/// Levels taken by an HTML table, which can hold any block.
const TABLE_COST: usize = 14;

/// Language of a code block: `<pre lang="rust">`, or the class of `<code>`.
fn language(element: &Element) -> String {
    let class = element.get("class").and_then(|classes| {
        classes
            .split_whitespace()
            .find_map(|c| c.strip_prefix("language-").or(c.strip_prefix("lang-")))
    });
    class.or(element.get("lang")).unwrap_or("").to_string()
}

/// `<img src="..." alt="..." width="...">`: the standard way to size an image,
/// understood by Git hosting and editors.
fn image(element: &Element) -> Option<Image> {
    let text = |name| element.get(name).unwrap_or("").to_string();
    let mut image = Image {
        dest: text("src"),
        alt: text("alt"),
        caption: text("title"),
        ..Default::default()
    };
    if let Some(value) = element.get("width") {
        image.width = image_size(value);
        let bad = image.width.is_none() && !value.eq_ignore_ascii_case("auto");
        image.bad_width = bad.then(|| value.to_string());
    }
    if image.width.is_none() {
        let height = element.get("height").filter(|h| !h.ends_with('%'));
        image.height = height.and_then(image_size);
    }
    (!image.dest.is_empty()).then_some(image)
}

/// HTML size (`300`, `300px`, `50%`) in Typst notation. `None` if it is not
/// one, or cannot be the size of an image (`inf`, `-20`, `0%`).
fn image_size(value: &str) -> Option<String> {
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
