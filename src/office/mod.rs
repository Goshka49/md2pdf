//! Creates a template folder from a Word or LibreOffice document.
//!
//! `docx` and `odt` read the file into a `Model`; `write` turns the model into
//! a template folder that stays editable. No office suite is needed.

mod docx;
mod odt;
mod write;

use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

use anyhow::{bail, Context, Result};
use roxmltree::Node;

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
    let model = read(&mut package).with_context(|| format!("cannot read {}", file.display()))?;
    write::write(model, dir)
}

/// Zip archive of an office document.
pub struct Package(zip::ZipArchive<std::io::Cursor<Vec<u8>>>);

/// Largest part read from an office file, against corrupt or hostile archives.
const MAX_PART: u64 = 100 << 20;

impl Package {
    fn open(file: &Path) -> Result<Self> {
        let bytes =
            std::fs::read(file).with_context(|| format!("cannot read {}", file.display()))?;
        let archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).with_context(|| {
            format!(
                "{} is not a valid office document (or is password protected)",
                file.display()
            )
        })?;
        Ok(Package(archive))
    }

    fn bytes(&mut self, path: &str) -> Option<Vec<u8>> {
        let part = self.0.by_name(path).ok()?;
        let mut data = Vec::new();
        part.take(MAX_PART).read_to_end(&mut data).ok()?;
        Some(data)
    }

    fn text(&mut self, path: &str) -> Option<String> {
        let data = self.bytes(path)?;
        let text = String::from_utf8(data).ok()?;
        Some(text.trim_start_matches('\u{feff}').to_string())
    }
}

/// Images copied to the template folder.
#[derive(Default)]
pub struct Images {
    names: HashMap<String, Option<String>>,
    pub files: Vec<(String, Vec<u8>)>,
    pub warnings: Vec<String>,
}

impl Images {
    /// Copies an image and returns its path in the template folder, or `None`
    /// if Typst cannot display it.
    fn add(&mut self, package: &mut Package, path: &str) -> Option<String> {
        if let Some(name) = self.names.get(path) {
            return name.clone();
        }
        let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
        let name = if !["png", "jpg", "jpeg", "gif", "svg", "webp"].contains(&ext.as_str()) {
            self.warnings.push(format!(
                "image skipped, {} format is not supported: save it as PNG or SVG in the model",
                ext.to_uppercase()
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
        let Some(png) = package.bytes(path).and_then(|d| duotone(&d, colors)) else {
            return self.add(package, path);
        };
        let name = format!("images/image-{}.png", self.files.len() + 1);
        self.files.push((name.clone(), png));
        self.names.insert(key, Some(name.clone()));
        Some(name)
    }
}

fn duotone(data: &[u8], [dark, light]: [[u8; 3]; 2]) -> Option<Vec<u8>> {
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

fn number(value: Option<&str>) -> Option<f64> {
    value?.trim().parse().ok()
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
