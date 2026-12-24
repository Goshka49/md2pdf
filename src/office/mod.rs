//! Creates a template folder from a Word or LibreOffice document.
//!
//! `docx` and `odt` read the file into a `Model`; `write` turns the model into
//! a template folder that stays editable. No office suite is needed.

mod docx;
mod metafile;
mod odt;
mod write;

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::Path;

use anyhow::{anyhow, bail, Context, Result};
use roxmltree::{Document, Node, ParsingOptions};

/// Lengths are in points.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    pub width: f64,
    pub height: f64,
    /// Top, right, bottom, left.
    pub margins: [f64; 4],
    /// Distance from the edge of the page to the header and to the footer.
    pub header: f64,
    pub footer: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TextStyle {
    pub font: Option<String>,
    pub size: Option<f64>,
    pub color: Option<String>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub caps: Option<bool>,
}

impl TextStyle {
    /// Applies the properties set in `over`.
    fn merge(&mut self, over: &TextStyle) {
        fn set<T: Clone>(to: &mut Option<T>, from: &Option<T>) {
            if from.is_some() {
                *to = from.clone();
            }
        }
        set(&mut self.font, &over.font);
        set(&mut self.size, &over.size);
        set(&mut self.color, &over.color);
        set(&mut self.bold, &over.bold);
        set(&mut self.italic, &over.italic);
        set(&mut self.underline, &over.underline);
        set(&mut self.caps, &over.caps);
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Line {
    /// Multiple of the normal line height.
    Times(f64),
    /// Fixed line height.
    Exact(f64),
}

/// Line around a box: width and color.
pub type Stroke = Option<(f64, String)>;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParStyle {
    pub align: Option<Align>,
    pub above: Option<f64>,
    pub below: Option<f64>,
    pub line: Option<Line>,
    pub left: Option<f64>,
    pub right: Option<f64>,
    pub fill: Option<String>,
    pub rule_above: Stroke,
    pub rule_below: Stroke,
    /// Space between the text and the line above it, below it.
    pub gap_above: Option<f64>,
    pub gap_below: Option<f64>,
    /// Tab stops: position and alignment.
    pub tabs: Vec<(f64, Align)>,
    /// Inherited tab stops to drop. `None` drops them all when `tabs` is set.
    pub cleared_tabs: Option<Vec<f64>>,
    pub page_break: Option<bool>,
}

impl ParStyle {
    fn merge(&mut self, over: &ParStyle) {
        fn set<T: Clone>(to: &mut Option<T>, from: &Option<T>) {
            if from.is_some() {
                *to = from.clone();
            }
        }
        set(&mut self.align, &over.align);
        set(&mut self.above, &over.above);
        set(&mut self.below, &over.below);
        set(&mut self.line, &over.line);
        set(&mut self.left, &over.left);
        set(&mut self.right, &over.right);
        set(&mut self.fill, &over.fill);
        set(&mut self.rule_above, &over.rule_above);
        set(&mut self.rule_below, &over.rule_below);
        set(&mut self.gap_above, &over.gap_above);
        set(&mut self.gap_below, &over.gap_below);
        set(&mut self.page_break, &over.page_break);
        match &over.cleared_tabs {
            Some(cleared) => {
                self.tabs
                    .retain(|(at, _)| !cleared.iter().any(|c| (c - at).abs() < 1.0));
                self.tabs.extend(over.tabs.iter().copied());
                self.tabs.truncate(MAX_TABS);
            }
            None if !over.tabs.is_empty() => self.tabs = over.tabs.clone(),
            None => {}
        }
    }
}

/// What a paragraph is, from its style.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Role {
    #[default]
    Text,
    Title,
    Subtitle,
    Heading(usize),
    Contents,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Run {
    Text(String, TextStyle),
    /// `$name$` field.
    Field(String, TextStyle),
    Image(Image),
    Tab,
    Break,
    /// Element placed relative to the paragraph.
    Placed(Placed),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Par {
    pub role: Role,
    pub style: ParStyle,
    /// Style of the paragraph mark, which gives the height of an empty line.
    pub mark: TextStyle,
    pub runs: Vec<Run>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Cell {
    pub blocks: Vec<Block>,
    pub fill: Option<String>,
    /// Top, right, bottom, left.
    pub strokes: [Stroke; 4],
    /// `top`, `horizon` or `bottom`.
    pub valign: &'static str,
    pub span: usize,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Table {
    pub widths: Vec<f64>,
    pub rows: Vec<Vec<Cell>>,
    /// Space on the left and right of the cells.
    pub inset: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Par(Par),
    Table(Table),
    /// Element at a fixed place on the page.
    Placed(Placed),
    PageBreak,
    /// Break computed by the office suite the last time the file was saved.
    SoftBreak,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    /// Path in the template folder.
    pub file: String,
    pub width: f64,
    pub height: f64,
    /// Cropped fractions: left, top, right, bottom. Negative ones add space.
    pub crop: [f64; 4],
    /// Mirrored horizontally, vertically.
    pub flip: (bool, bool),
    /// From 0 to 1 (invisible).
    pub fade: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Fill {
    Color(String),
    /// Angle in degrees, then stops (color, position from 0 to 1).
    Gradient(f64, Vec<(String, f64)>),
}

impl Shape {
    /// Mirrors the outline.
    fn flip(&mut self, horizontal: bool, vertical: bool) {
        let Shape::Path(segments) = self else { return };
        let flip = |p: &mut Point| {
            if horizontal {
                p.0 = 1.0 - p.0;
            }
            if vertical {
                p.1 = 1.0 - p.1;
            }
        };
        for segment in segments {
            match segment {
                Segment::Move(p) | Segment::Line(p) => flip(p),
                Segment::Cubic(a, b, c) => [a, b, c].into_iter().for_each(flip),
                Segment::Close => {}
            }
        }
    }
}

/// Point as fractions of the width and height of a shape.
pub type Point = (f64, f64);

#[derive(Debug, Clone, PartialEq)]
pub enum Segment {
    Move(Point),
    Line(Point),
    Cubic(Point, Point, Point),
    Close,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Image(Image),
    Rect,
    /// Corner radius in points.
    Round(f64),
    Ellipse,
    Path(Vec<Segment>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// Degrees, clockwise.
    pub rotation: f64,
    pub shape: Shape,
    pub fill: Option<Fill>,
    pub stroke: Stroke,
    pub text: Vec<Block>,
    pub valign: &'static str,
    /// Top, right, bottom, left.
    pub inset: [f64; 4],
    /// Stacking order: in front of the text or not, then height.
    pub order: (bool, i64),
}

impl Placed {
    fn new(shape: Shape, x: f64, y: f64, width: f64, height: f64) -> Self {
        Placed {
            x,
            y,
            width,
            height,
            rotation: 0.0,
            shape,
            fill: None,
            stroke: None,
            text: Vec::new(),
            valign: "top",
            inset: [0.0; 4],
            order: (true, 0),
        }
    }
}

/// Part of the document with its own page settings.
#[derive(Debug, Clone, Default)]
pub struct Section {
    pub page: Page,
    pub blocks: Vec<Block>,
    pub header: Vec<Block>,
    pub footer: Vec<Block>,
    /// Header and footer of the first page, when they differ.
    pub first: Option<(Vec<Block>, Vec<Block>)>,
    /// `top`, `horizon` or `bottom`.
    pub valign: &'static str,
}

#[derive(Debug, Clone, Default)]
pub struct Heading {
    pub text: TextStyle,
    pub par: ParStyle,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableStyle {
    pub header_fill: Option<String>,
    pub header_text: Option<String>,
    pub border: Stroke,
}

/// Everything read from the office document.
#[derive(Debug, Default)]
pub struct Model {
    pub lang: Option<String>,
    pub title: Option<String>,
    pub author: Option<String>,
    pub organization: Option<String>,
    pub accent: Option<String>,
    pub text: TextStyle,
    pub par: ParStyle,
    pub headings: Vec<Heading>,
    /// Adds up the space below a paragraph and the space above the next one.
    /// Otherwise, the larger one is used.
    pub adds_spaces: bool,
    /// Look of the document title.
    pub title_style: Option<Heading>,
    /// Typst numbering pattern of the headings.
    pub numbering: Option<String>,
    pub table: TableStyle,
    pub sections: Vec<Section>,
    pub watermark: Option<String>,
    /// Images and fonts: path in the template folder, content.
    pub files: Vec<(String, Vec<u8>)>,
    /// Texts shown by the fields in the model.
    pub values: Vec<(String, String)>,
    pub warnings: Vec<String>,
}

/// Creates the template folder `dir` from an office document. Returns the
/// remarks to show to the user.
pub fn import(file: &Path, dir: &Path) -> Result<Vec<String>> {
    let ext = file
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let read = match ext.as_str() {
        "docx" | "dotx" | "docm" | "dotm" => docx::read,
        "odt" | "ott" => odt::read,
        "doc" | "dot" | "rtf" | "fodt" | "sxw" => {
            bail!("{ext} files are not supported: save the document as .docx or .odt first")
        }
        _ => bail!("expected a .docx, .dotx, .odt or .ott file"),
    };
    if dir.exists() {
        bail!("{} already exists", dir.display());
    }
    let mut package = Package::open(file)?;
    let model = read(&mut package);
    // A refused part explains the errors that follow from it.
    let model = match package.refused.take() {
        Some(reason) => Err(anyhow!(reason)),
        None => model,
    };
    let model = model.with_context(|| format!("cannot read {}", file.display()))?;
    write::write(model, dir)
}

// Limits against corrupt or hostile files, far above those of a real model.

/// Largest office file.
const MAX_FILE: u64 = 500 << 20;
/// Largest XML part. Its tree takes many times this size in memory.
const MAX_XML: u64 = 32 << 20;
/// Largest image or font.
const MAX_DATA: u64 = 50 << 20;
/// Content read from one file, once unzipped.
const MAX_TOTAL: u64 = 300 << 20;
/// Parts read from one file.
const MAX_PARTS: usize = 5000;
/// XML elements and texts read from one file. Those used again, such as the
/// header of each section, count each time.
const MAX_NODES: usize = 2_000_000;
/// Nested XML elements, as in libxml2. Real documents stay below 60.
const MAX_DEPTH: usize = 256;
/// Attributes of one XML element.
const MAX_ATTRIBUTES: usize = 1000;
/// Columns of a table. Word stops at 63.
const MAX_COLUMNS: usize = 100;
/// Tab stops of a paragraph, as in Word.
const MAX_TABS: usize = 64;
/// Colors of a gradient.
const MAX_STOPS: usize = 64;
/// Pixels recolored in one file.
const MAX_PIXELS: u64 = 100_000_000;

/// Zip archive of an office document.
pub struct Package {
    archive: zip::ZipArchive<std::io::Cursor<Vec<u8>>>,
    /// Read so far.
    parts: usize,
    bytes: u64,
    nodes: usize,
    /// Why the file is refused, once it goes over a limit.
    refused: Option<String>,
}

impl Package {
    fn open(file: &Path) -> Result<Self> {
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

    fn new(bytes: Vec<u8>) -> Result<Self> {
        Ok(Package {
            archive: zip::ZipArchive::new(std::io::Cursor::new(bytes))?,
            parts: 0,
            bytes: 0,
            nodes: 0,
            refused: None,
        })
    }

    /// Refuses the file. The first reason is the one shown.
    fn refuse(&mut self, reason: String) {
        self.refused.get_or_insert(reason);
    }

    /// Image or font.
    fn bytes(&mut self, path: &str) -> Option<Vec<u8>> {
        self.read(path, MAX_DATA)
    }

    /// XML part.
    fn text(&mut self, path: &str) -> Option<String> {
        let data = self.read(path, MAX_XML)?;
        let text = String::from_utf8(data).ok()?;
        Some(text.trim_start_matches('\u{feff}').to_string())
    }

    fn read(&mut self, path: &str, limit: u64) -> Option<Vec<u8>> {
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
    fn count(&mut self, nodes: usize) -> bool {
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
    fn parse<'a>(&mut self, xml: &'a str) -> Result<Document<'a>> {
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
fn is_reasonable(xml: &str) -> bool {
    let attributes = |tag: &str| tag.matches("=\"").count() + tag.matches("='").count();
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
fn is_deeper(doc: &Document, limit: usize) -> bool {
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

/// Elements that blocks hold, with the squares of their tables.
fn weight(blocks: &[Block]) -> usize {
    let placed = |p: &Placed| {
        let points = match &p.shape {
            Shape::Path(segments) => segments.len(),
            _ => 0,
        };
        1 + points + weight(&p.text)
    };
    let one = |block: &Block| match block {
        Block::Par(par) => {
            let runs = par.runs.iter().map(|run| match run {
                Run::Placed(p) => placed(p),
                _ => 1,
            });
            1 + runs.sum::<usize>()
        }
        Block::Table(table) => {
            let cells = table.rows.iter().flatten().map(|c| weight(&c.blocks));
            1 + table.rows.len() * table.columns() + cells.sum::<usize>()
        }
        Block::Placed(p) => placed(p),
        Block::PageBreak | Block::SoftBreak => 1,
    };
    blocks.iter().map(one).sum()
}

impl Table {
    /// Columns of the longest row.
    fn columns(&self) -> usize {
        let spans = |row: &Vec<Cell>| row.iter().map(|c| c.span).sum();
        self.rows.iter().map(spans).max().unwrap_or(1)
    }

    /// Drops what goes over the largest number of columns. Returns whether it
    /// dropped cells.
    fn limit_columns(&mut self) -> bool {
        self.widths.truncate(MAX_COLUMNS);
        let mut dropped = false;
        for row in &mut self.rows {
            let mut left = MAX_COLUMNS;
            row.retain_mut(|cell| {
                cell.span = cell.span.min(left);
                left -= cell.span;
                dropped |= cell.span == 0;
                cell.span > 0
            });
        }
        dropped
    }
}

/// Images copied to the template folder.
#[derive(Default)]
pub struct Images {
    names: HashMap<String, Option<String>>,
    pub files: Vec<(String, Vec<u8>)>,
    pub warnings: Vec<String>,
    /// Pixels recolored so far.
    pixels: u64,
}

impl Images {
    /// Applies the limits to a table that was just read.
    fn check_table(&mut self, table: &mut Table) {
        let warning =
            format!("a table has more than {MAX_COLUMNS} columns: the last ones are left out");
        if table.limit_columns() && !self.warnings.contains(&warning) {
            self.warnings.push(warning);
        }
    }

    /// Copies an image and returns its path in the template folder, or `None`
    /// if Typst cannot display it.
    fn add(&mut self, package: &mut Package, path: &str) -> Option<String> {
        if let Some(name) = self.names.get(path) {
            return name.clone();
        }
        let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
        // Drawings of Windows, which Typst cannot display.
        let name = if ["emf", "wmf", "emz", "wmz"].contains(&ext.as_str()) {
            let svg = package.bytes(path).and_then(|data| metafile::to_svg(&data));
            if svg.is_none() {
                self.warnings.push(format!(
                    "{} image skipped, it cannot be read: save it as PNG or SVG in the model",
                    ext.to_uppercase()
                ));
            }
            svg.map(|svg| {
                let name = format!("images/image-{}.svg", self.files.len() + 1);
                self.files.push((name.clone(), svg));
                name
            })
        } else if !["png", "jpg", "jpeg", "gif", "svg", "webp"].contains(&ext.as_str()) {
            self.warnings.push(format!(
                "image skipped, {} format is not supported: save it as PNG or SVG in the model",
                clean(&ext).to_uppercase()
            ));
            None
        } else if let Some(data) = package.bytes(path) {
            let name = format!("images/image-{}.{ext}", self.files.len() + 1);
            self.files.push((name.clone(), data));
            Some(name)
        } else {
            self.warnings
                .push("a linked image is not in the file".to_string());
            None
        };
        self.names.insert(path.to_string(), name.clone());
        name
    }

    /// Copies an image with its shades replaced with those between two colors,
    /// from the darkest to the lightest.
    fn add_duotone(
        &mut self,
        package: &mut Package,
        path: &str,
        colors: [[u8; 3]; 2],
    ) -> Option<String> {
        let key = format!("{path} {colors:?}");
        if let Some(name) = self.names.get(&key) {
            return name.clone();
        }
        let Some(png) = package
            .bytes(path)
            .and_then(|data| duotone(&data, colors, &mut self.pixels))
        else {
            return self.add(package, path);
        };
        let name = format!("images/image-{}.png", self.files.len() + 1);
        self.files.push((name.clone(), png));
        self.names.insert(key, Some(name.clone()));
        Some(name)
    }
}

/// `None` when the image cannot be read, or would take too much memory.
fn duotone(data: &[u8], [dark, light]: [[u8; 3]; 2], pixels: &mut u64) -> Option<Vec<u8>> {
    let size = imagesize::blob_size(data).ok()?;
    *pixels = pixels.saturating_add((size.width as u64).saturating_mul(size.height as u64));
    if *pixels > MAX_PIXELS {
        return None;
    }
    let mut picture = image::load_from_memory(data).ok()?.to_rgba8();
    for pixel in picture.pixels_mut() {
        let [r, g, b, alpha] = pixel.0.map(f64::from);
        let shade = (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255.0;
        let mix = |i: usize| {
            (f64::from(dark[i]) * (1.0 - shade) + f64::from(light[i]) * shade).round() as u8
        };
        pixel.0 = [mix(0), mix(1), mix(2), alpha as u8];
    }
    let mut png = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some(png.into_inner())
}

/// Attribute by local name, whatever its namespace.
fn attr<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == name)
        .map(|a| a.value())
}

/// First child element with this local name.
fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children()
        .find(|n| n.is_element() && n.tag_name().name() == name)
}

/// Element reached by following local names.
fn path<'a, 'i>(node: Node<'a, 'i>, names: &[&str]) -> Option<Node<'a, 'i>> {
    names.iter().try_fold(node, |n, name| child(n, name))
}

/// First descendant with this local name.
fn find<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.descendants()
        .find(|n| n.is_element() && n.tag_name().name() == name)
}

/// Infinite and absurd values count as missing.
fn number(value: Option<&str>) -> Option<f64> {
    let number: f64 = value?.trim().parse().ok()?;
    (number.abs() < 1e12).then_some(number)
}

/// Font size in points. Word stops at 1638.
fn font_size(size: f64) -> Option<f64> {
    (0.5..=2000.0).contains(&size).then_some(size)
}

/// Text on one line, without the characters that Typst, YAML or a terminal
/// could read as something else.
fn clean(text: &str) -> String {
    let special = |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}');
    text.replace(special, " ")
}

fn font_name(name: &str) -> Option<String> {
    let name = clean(name).trim().to_string();
    (!name.is_empty() && name.len() <= 200).then_some(name)
}

/// `en`, `fr-FR`… `None` for anything else.
fn language(code: &str) -> Option<String> {
    let mut parts = code.split('-');
    let valid = |part: &str, letters: bool| {
        (1..=8).contains(&part.len())
            && part
                .chars()
                .all(|c| c.is_ascii_alphabetic() || (!letters && c.is_ascii_digit()))
    };
    (parts.next().is_some_and(|p| valid(p, true)) && parts.all(|p| valid(p, false)))
        .then(|| code.to_string())
}

/// `#rrggbb`, or `None` for an automatic color.
fn hex(value: &str) -> Option<String> {
    let v = value.trim().trim_start_matches('#');
    (v.len() == 6 && v.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| format!("#{}", v.to_lowercase()))
}

/// Field for a document property, or for the label or name of a control.
fn property(label: &str) -> Option<String> {
    let name = slug(label)?;
    let has = |parts: &[&str]| parts.iter().any(|p| name.contains(p));
    let known = match name.as_str() {
        "creator" | "auteur" => "author",
        "company" | "société" | "entreprise" => "organization",
        "titre" => "title",
        "sous-titre" => "subtitle",
        _ if has(&["confidential", "classification"]) => "confidential",
        _ if !has(&["date"]) => return Some(name),
        "publishdate" | "publish-date" | "date-de-publication" => "date",
        _ if has(&["creat", "créat"]) => "created",
        _ if has(&["revis", "révis", "modif"]) => "date",
        _ => return Some(name),
    };
    Some(known.to_string())
}

/// Fields of the standard document properties.
const KNOWN: [&str; 8] = [
    "title",
    "subtitle",
    "subject",
    "author",
    "organization",
    "date",
    "created",
    "confidential",
];

/// Field name from the label of a placeholder: `Client name` → `client-name`.
fn slug(label: &str) -> Option<String> {
    // `dateRevision` holds two words.
    let mut spaced = String::new();
    for c in label.chars() {
        if c.is_uppercase() && spaced.ends_with(char::is_lowercase) {
            spaced.push(' ');
        }
        spaced.push(c);
    }
    let label = spaced;
    let words: Vec<String> = label
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    let name = words.join("-");
    (!name.is_empty() && name.chars().count() <= 40).then_some(name)
}

/// Visible text of blocks, without placed elements.
fn plain(blocks: &[Block]) -> String {
    let mut out = String::new();
    for block in blocks {
        match block {
            Block::Par(par) => {
                for run in &par.runs {
                    match run {
                        Run::Text(t, _) => out.push_str(t),
                        Run::Field(name, _) => out.push_str(&format!("${name}$")),
                        _ => {}
                    }
                }
                out.push('\n');
            }
            Block::Table(table) => {
                for cell in table.rows.iter().flatten() {
                    out.push_str(&plain(&cell.blocks));
                }
            }
            _ => {}
        }
    }
    out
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

    #[test]
    fn huge_images_are_not_recolored() {
        let mut png = std::io::Cursor::new(Vec::new());
        let picture = image::GrayImage::new(20, 10);
        picture.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let png = png.into_inner();
        let mut pixels = 0;
        assert!(duotone(&png, [[0; 3], [255; 3]], &mut pixels).is_some());
        assert_eq!(pixels, 200);
        pixels = MAX_PIXELS - 100;
        assert!(duotone(&png, [[0; 3], [255; 3]], &mut pixels).is_none());
    }

    #[test]
    fn only_language_codes_are_kept() {
        for code in ["en", "fr-FR", "zh-Hant-TW", "es-419"] {
            assert_eq!(language(code).as_deref(), Some(code));
        }
        for code in ["", "en\nx: 1", "a: b", "-", "en-", "123"] {
            assert_eq!(language(code), None, "{code}");
        }
    }
}
