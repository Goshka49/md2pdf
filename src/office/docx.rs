//! Reads Word documents (.docx, .dotx).

use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result};
use roxmltree::{Document, Node, NodeId};

use super::fields::{property, slug, KNOWN};
use super::images::Images;
use super::lists::{Choice, List};
use super::model::{
    weight, Block, Cell, Fill, Heading, Image, Line, Model, Page, Par, ParStyle, Placed, Point,
    Role, Run, Section, Segment, Shape, Stroke, Table, TableStyle, TextStyle,
};
use super::numbering::{indents, Numbering};
use super::package::{Package, MAX_NAME, MAX_NODES, MAX_STOPS, MAX_TABS};
use super::read::{
    align, chain, describe, description, has_look, is_drawn, known_shape, line, style_work,
    table_look, valign, whole_image, Inline,
};
use super::xml::{
    attr, child, find, font_name, font_size, hex, language, length, number, path, twips,
};

/// Drawing unit: 12700 per point.
const EMU: f64 = 12700.0;

/// Characters kept from the text of a control.
const MAX_VALUE: usize = 1000;

#[derive(Default, Clone)]
struct Style {
    name: String,
    parent: Option<String>,
    text: TextStyle,
    par: ParStyle,
    level: Option<usize>,
    /// List of the paragraphs, and their level in it.
    numbering: Option<(String, Option<usize>)>,
    /// Space before the text and from the bullet to the text.
    indents: (Option<f64>, Option<f64>),
    /// No space between paragraphs of this style.
    contextual: Option<bool>,
    table: TableStyle,
    borders: [Stroke; 6],
}

#[derive(Default)]
struct Theme {
    major: Option<String>,
    minor: Option<String>,
    colors: HashMap<String, String>,
}

struct Reader<'p> {
    package: &'p mut Package,
    images: Images,
    theme: Theme,
    styles: HashMap<String, Style>,
    default_par: String,
    text: TextStyle,
    par: ParStyle,
    watermark: Option<String>,
    values: Vec<(String, String)>,
    /// First table of the body: its look is the one of the template.
    table: Option<TableStyle>,
    /// Lists of the body, each with the style of its paragraphs.
    lists: Choice<(String, String)>,
    in_body: bool,
    page: Page,
}

type Rels = HashMap<String, String>;

pub fn read(package: &mut Package) -> Result<Model> {
    let root = package.text("_rels/.rels");
    let main = root
        .and_then(|xml| {
            let doc = package.parse(&xml).ok()?;
            let rel = doc
                .descendants()
                .find(|n| attr(*n, "Type").is_some_and(|t| t.ends_with("/officeDocument")))?;
            Some(attr(rel, "Target")?.trim_start_matches('/').to_string())
        })
        .unwrap_or_else(|| "word/document.xml".to_string());
    let xml = package
        .text(&main)
        .context("the main document is missing")?;
    let rels = relations(package, &main);
    let target = |kind: &str| {
        let mut rels = rels.iter();
        let (_, target) = rels.find(|(k, _)| k.starts_with(&format!("{kind}:")))?;
        Some(target.as_str())
    };
    let part = |package: &mut Package, kind: &str| package.text(target(kind)?);

    let mut model = Model::default();
    let theme = part(package, "theme")
        .map(|xml| read_theme(package, &xml))
        .transpose()?
        .unwrap_or_default();
    model.accent = theme.colors.get("accent1").cloned();
    let styles_xml = part(package, "styles").unwrap_or_else(|| "<styles/>".to_string());
    let numbering_xml = part(package, "numbering");
    let fonts_xml = part(package, "fontTable");
    let mut even_pages = false;
    if let Some(xml) = part(package, "settings") {
        let settings = package.parse(&xml)?;
        let is_on = |name: &str| on(find(settings.root(), name)) == Some(true);
        model.adds_spaces = is_on("doNotUseHTMLParagraphAutoSpacing");
        even_pages = is_on("evenAndOddHeaders");
    }

    let mut reader = Reader {
        package,
        images: Images::default(),
        theme,
        styles: HashMap::new(),
        default_par: String::new(),
        text: TextStyle::default(),
        par: ParStyle::default(),
        watermark: None,
        values: Vec::new(),
        table: None,
        lists: Choice::default(),
        in_body: false,
        page: Page::default(),
    };
    let styles = reader.package.parse(&styles_xml)?;
    reader.read_styles(&styles);
    reader.read_properties(&mut model);
    model.lang = find(styles.root(), "rPrDefault")
        .and_then(|n| find(n, "lang"))
        .and_then(|n| attr(n, "val"))
        .and_then(language);

    let document = reader.package.parse(&xml)?;
    let body = find(document.root(), "body").context("the document has no body")?;
    model.sections = reader.sections(body, &rels, even_pages);

    let (text, par) = reader.style(&reader.default_par.clone());
    model.text = text;
    model.par = par;
    for level in 0..6 {
        let id = reader
            .styles
            .iter()
            .filter(|(_, s)| is_heading(&s.name) == Some(level))
            .map(|(id, _)| id.clone())
            .min();
        let Some(id) = id else { break };
        let (text, par) = reader.style(&id);
        model.headings.push(Heading { text, par });
    }
    let title = reader.styles.iter().find(|(_, s)| s.name == "title");
    model.title_style = title.map(|(id, _)| id.clone()).map(|id| {
        let (text, par) = reader.style(&id);
        Heading { text, par }
    });
    if let Some(xml) = numbering_xml {
        if let Ok(doc) = reader.package.parse(&xml) {
            let numbering = Numbering::new(&doc);
            model.numbering = reader.heading_numbering(&numbering);
            model.lists = reader.lists(&numbering, model.adds_spaces);
        }
    }
    model.table = reader.table.take().unwrap_or_else(|| {
        let custom = reader
            .styles
            .values()
            .filter(|s| s.table.header_fill.is_some());
        custom
            .min_by_key(|s| s.name.clone())
            .filter(|_| {
                reader
                    .styles
                    .values()
                    .filter(|s| s.table.header_fill.is_some())
                    .count()
                    == 1
            })
            .map(|s| s.table.clone())
            .unwrap_or_default()
    });
    model.values = std::mem::take(&mut reader.values);
    model.watermark = reader.watermark.take();
    model.files = std::mem::take(&mut reader.images.files);
    model.warnings = std::mem::take(&mut reader.images.warnings);
    if let Some(xml) = fonts_xml {
        let rels = relations(reader.package, target("fontTable").unwrap_or_default());
        model
            .files
            .extend(embedded_fonts(reader.package, &xml, &rels));
    }
    Ok(model)
}

/// Relations of a part: identifier → path, and `kind:id` → path.
fn relations(package: &mut Package, part: &str) -> Rels {
    let (dir, name) = part.rsplit_once('/').unwrap_or(("", part));
    let mut rels = Rels::new();
    // The document can be at the root of the file.
    let path = format!("{dir}/_rels/{name}.rels");
    let Some(xml) = package.text(path.trim_start_matches('/')) else {
        return rels;
    };
    let Ok(doc) = package.parse(&xml) else {
        return rels;
    };
    for rel in doc.descendants() {
        let (Some(id), Some(target)) = (attr(rel, "Id"), attr(rel, "Target")) else {
            continue;
        };
        if target.len() > MAX_NAME {
            continue;
        }
        let full = match target.strip_prefix('/') {
            Some(absolute) => absolute.to_string(),
            None => {
                let mut parts: Vec<&str> = dir.split('/').collect();
                for piece in target.split('/') {
                    match piece {
                        ".." => drop(parts.pop()),
                        "." => {}
                        _ => parts.push(piece),
                    }
                }
                parts.join("/").trim_start_matches('/').to_string()
            }
        };
        let kind = attr(rel, "Type").and_then(|t| t.rsplit('/').next());
        rels.insert(format!("{}:{id}", kind.unwrap_or("")), full.clone());
        rels.insert(id.to_string(), full);
    }
    rels
}

fn read_theme(package: &mut Package, xml: &str) -> Result<Theme> {
    let doc = package.parse(xml)?;
    let font = |kind| {
        find(doc.root(), kind)
            .and_then(|n| child(n, "latin"))
            .and_then(|n| attr(n, "typeface"))
            .and_then(font_name)
    };
    let mut colors = HashMap::new();
    if let Some(scheme) = find(doc.root(), "clrScheme") {
        for entry in scheme.children().filter(Node::is_element) {
            let value = entry
                .first_element_child()
                .and_then(|c| attr(c, "lastClr").or_else(|| attr(c, "val")));
            if let Some(color) = value.and_then(hex) {
                colors.insert(entry.tag_name().name().to_string(), color);
            }
        }
    }
    Ok(Theme {
        major: font("majorFont"),
        minor: font("minorFont"),
        colors,
    })
}

/// Level (from 0) of a built-in heading style. Word stores its English name
/// whatever the language.
fn is_heading(name: &str) -> Option<usize> {
    let level: usize = name.strip_prefix("heading ")?.parse().ok()?;
    (1..=9).contains(&level).then(|| level - 1)
}

fn on(node: Option<Node>) -> Option<bool> {
    node.map(|n| !matches!(attr(n, "val"), Some("0" | "false" | "none" | "off")))
}

fn border(node: Option<Node>) -> Stroke {
    let node = node?;
    if matches!(attr(node, "val"), None | Some("nil" | "none")) {
        return None;
    }
    let width = number(attr(node, "sz")).unwrap_or(4.0) / 8.0;
    line(width, attr(node, "color").and_then(hex))
}

fn shading(node: Option<Node>) -> Option<String> {
    child(node?, "shd")
        .and_then(|n| attr(n, "fill"))
        .and_then(hex)
}

fn par_style(node: Option<Node>) -> ParStyle {
    let mut style = ParStyle::default();
    let Some(p) = node else { return style };
    style.align = child(p, "jc").and_then(|n| attr(n, "val")).and_then(align);
    if let Some(spacing) = child(p, "spacing") {
        style.above = twips(attr(spacing, "before"));
        style.below = twips(attr(spacing, "after"));
        style.line = number(attr(spacing, "line")).map(|v| match attr(spacing, "lineRule") {
            Some("exact" | "atLeast") => Line::Exact(v / 20.0),
            _ => Line::Times(v / 240.0),
        });
    }
    if let Some(ind) = child(p, "ind") {
        style.left = twips(attr(ind, "left").or_else(|| attr(ind, "start")));
        style.right = twips(attr(ind, "right").or_else(|| attr(ind, "end")));
    }
    style.fill = shading(node);
    style.rule_above = border(path(p, &["pBdr", "top"]));
    style.rule_below = border(path(p, &["pBdr", "bottom"]));
    let gap = |side| number(attr(path(p, &["pBdr", side])?, "space"));
    style.gap_above = gap("top");
    style.gap_below = gap("bottom");
    if let Some(tabs) = child(p, "tabs") {
        style.tabs = tabs
            .children()
            .filter_map(|t| Some((twips(attr(t, "pos"))?, attr(t, "val").and_then(align)?)))
            .take(MAX_TABS)
            .collect();
        let cleared = tabs.children().filter(|t| attr(*t, "val") == Some("clear"));
        let cleared = cleared.filter_map(|t| twips(attr(t, "pos")));
        style.cleared_tabs = Some(cleared.take(MAX_TABS).collect());
    }
    style.page_break = on(child(p, "pageBreakBefore"));
    style
}

/// List of a paragraph or of a style, and the level in it.
fn list_of(properties: Node) -> Option<(String, Option<usize>)> {
    let list = child(properties, "numPr")?;
    let value = |key| {
        let value = child(list, key).and_then(|n| attr(n, "val"));
        value.filter(|v| v.len() <= MAX_NAME)
    };
    let level = value("ilvl").and_then(|v| v.parse().ok());
    Some((value("numId").unwrap_or("").to_string(), level))
}

/// Description of a drawing. `None` when it is marked as decorative.
fn alt_of(properties: Option<Node>) -> Option<String> {
    let node = properties?;
    if find(node, "decorative").is_some_and(|n| attr(n, "val") == Some("1")) {
        return None;
    }
    description(attr(node, "descr")).or_else(|| description(attr(node, "title")))
}

/// Name of a `$name$` field for a Word field instruction.
fn field_name(instruction: &str) -> Option<String> {
    let mut words = instruction.split_whitespace();
    let name = match words.next()?.to_uppercase().as_str() {
        "PAGE" => "page",
        "NUMPAGES" | "SECTIONPAGES" => "pages",
        "TITLE" => "title",
        "STYLEREF" => "title",
        "SUBJECT" => "subject",
        "AUTHOR" | "USERNAME" | "LASTSAVEDBY" => "author",
        "DATE" | "SAVEDATE" | "CREATEDATE" | "PRINTDATE" | "TIME" => "date",
        "DOCPROPERTY" | "MERGEFIELD" => {
            let rest: Vec<&str> = words.take_while(|w| !w.starts_with('\\')).collect();
            return property(rest.join(" ").trim_matches('"'));
        }
        _ => return None,
    };
    Some(name.to_string())
}

/// Field shown by a content control.
fn control_field(sdt: Node) -> Option<String> {
    let properties = child(sdt, "sdtPr")?;
    if child(properties, "docPartObj").is_some() || child(properties, "picture").is_some() {
        return None;
    }
    let label = ["alias", "tag"]
        .iter()
        .find_map(|key| child(properties, key).and_then(|n| attr(n, "val")))
        .and_then(property);
    // The label tells more than the property when it names a standard field:
    // the subject of the document often holds its subtitle.
    if let Some(name) = label.as_ref().filter(|l| KNOWN.contains(&l.as_str())) {
        return Some(name.clone());
    }
    let bound = child(properties, "dataBinding")
        .and_then(|n| attr(n, "xpath"))
        .and_then(|xpath| {
            let last = xpath.trim_end_matches('/').rsplit([':', '/']).next()?;
            property(last.split('[').next()?)
        });
    if bound.is_some() {
        return bound;
    }
    if child(properties, "date").is_some() {
        return Some("date".to_string());
    }
    // A control still showing its placeholder waits for a value.
    child(properties, "showingPlcHdr")?;
    label
}

impl Reader<'_> {
    fn font(&self, node: Node) -> Option<String> {
        let themed = attr(node, "asciiTheme").or_else(|| attr(node, "hAnsiTheme"));
        match themed {
            Some(t) if t.starts_with("major") => self.theme.major.clone(),
            Some(_) => self.theme.minor.clone(),
            None => attr(node, "ascii")
                .or_else(|| attr(node, "hAnsi"))
                .and_then(font_name),
        }
    }

    fn text_style(&self, node: Option<Node>) -> TextStyle {
        let Some(r) = node else {
            return TextStyle::default();
        };
        TextStyle {
            font: child(r, "rFonts").and_then(|n| self.font(n)),
            size: number(child(r, "sz").and_then(|n| attr(n, "val")))
                .and_then(|v| font_size(v / 2.0)),
            color: child(r, "color").and_then(|n| attr(n, "val")).and_then(hex),
            bold: on(child(r, "b")),
            italic: on(child(r, "i")),
            underline: on(child(r, "u")),
            caps: on(child(r, "caps")),
        }
    }

    fn read_styles(&mut self, doc: &Document) {
        let root = doc.root();
        self.text = TextStyle {
            size: Some(10.0),
            ..Default::default()
        };
        let defaults = find(root, "rPrDefault").and_then(|n| child(n, "rPr"));
        let defaults = self.text_style(defaults);
        self.text.merge(&defaults);
        self.par = par_style(find(root, "pPrDefault").and_then(|n| child(n, "pPr")));
        for node in doc.descendants().filter(|n| n.has_tag_name_local("style")) {
            let Some(id) = attr(node, "styleId").filter(|id| id.len() <= MAX_NAME) else {
                continue;
            };
            let kind = attr(node, "type").unwrap_or("");
            let p = child(node, "pPr");
            if kind == "paragraph" && matches!(attr(node, "default"), Some("1" | "true")) {
                self.default_par = id.to_string();
            }
            let mut style = Style {
                name: child(node, "name")
                    .and_then(|n| attr(n, "val"))
                    .unwrap_or("")
                    .to_lowercase(),
                parent: child(node, "basedOn")
                    .and_then(|n| attr(n, "val"))
                    .filter(|id| id.len() <= MAX_NAME)
                    .map(str::to_string),
                text: self.text_style(child(node, "rPr")),
                par: par_style(p),
                level: p
                    .and_then(|p| child(p, "outlineLvl"))
                    .and_then(|n| attr(n, "val"))
                    .and_then(|v| v.parse().ok()),
                numbering: p.and_then(list_of),
                indents: indents(p.and_then(|p| child(p, "ind"))),
                contextual: on(p.and_then(|p| child(p, "contextualSpacing"))),
                ..Default::default()
            };
            if kind == "table" {
                style.borders = table_borders(path(node, &["tblPr", "tblBorders"]));
                let first = node
                    .children()
                    .find(|n| attr(*n, "type") == Some("firstRow"));
                style.table = TableStyle {
                    header_fill: first.and_then(|n| shading(child(n, "tcPr"))),
                    header_text: first.and_then(|n| self.text_style(child(n, "rPr")).color),
                    border: style.borders.iter().flatten().next().cloned(),
                };
            }
            self.styles.insert(id.to_string(), style);
        }
    }

    /// Style and its parents, nearest first.
    fn chain(&self, id: &str) -> Vec<&Style> {
        chain(self.styles.get(id), |s| {
            self.styles.get(s.parent.as_deref()?)
        })
    }

    /// Counts the work to resolve a style. False once the file is refused.
    fn count_style(&mut self, id: &str) -> bool {
        let work = |s: &&Style| {
            let list = s.numbering.as_ref().map(|(num, _)| num);
            style_work(&s.par, s.parent.iter().chain(list))
        };
        let work: usize = self.chain(id).iter().map(work).sum();
        self.package.count(work / 4)
    }

    /// Full look of a paragraph style.
    fn style(&self, id: &str) -> (TextStyle, ParStyle) {
        let (mut text, mut par) = (self.text.clone(), self.par.clone());
        for style in self.chain(id).iter().rev() {
            text.merge(&style.text);
            par.merge(&style.par);
        }
        (text, par)
    }

    fn role(&self, id: &str) -> Role {
        for style in self.chain(id) {
            if style.name == "title" {
                return Role::Title;
            }
            if style.name == "subtitle" {
                return Role::Subtitle;
            }
            if let Some(level) = is_heading(&style.name).or(style.level.filter(|l| *l < 9)) {
                return Role::Heading(level);
            }
            if style.name.starts_with("toc ") && style.name != "toc heading" {
                return Role::Contents;
            }
        }
        Role::Text
    }

    fn read_properties(&mut self, model: &mut Model) {
        let mut get = |part: &str, key: &str| {
            let xml = self.package.text(part)?;
            let doc = self.package.parse(&xml).ok()?;
            let text = find(doc.root(), key)?.text()?.trim().to_string();
            (!text.is_empty()).then_some(text)
        };
        model.title = get("docProps/core.xml", "title");
        model.author = get("docProps/core.xml", "creator");
        model.organization = get("docProps/app.xml", "Company");
    }

    /// Typst pattern of the numbering attached to heading styles.
    fn heading_numbering(&self, numbering: &Numbering) -> Option<String> {
        let id = (0..2).find_map(|level| {
            self.styles
                .values()
                .find(|s| is_heading(&s.name) == Some(level))
                .and_then(|s| s.numbering.clone())
        });
        let (num, _) = id?;
        let list = numbering.definition(&num, |style| self.linked_list(style))?;
        let level = |i: usize| {
            list.children()
                .find(|n| attr(*n, "ilvl") == Some(&i.to_string()))
        };
        let symbol = |i: usize| {
            let format = level(i).and_then(|l| child(l, "numFmt"))?;
            Some(match attr(format, "val")? {
                "decimal" => "1",
                "decimalZero" => "01",
                "upperRoman" => "I",
                "lowerRoman" => "i",
                "upperLetter" => "A",
                "lowerLetter" => "a",
                _ => return None,
            })
        };
        // The second level shows how numbers are joined.
        [1, 0].iter().find_map(|&depth| {
            let text = attr(child(level(depth)?, "lvlText")?, "val")?;
            let mut pattern = text.to_string();
            for i in 0..=depth {
                pattern = pattern.replace(&format!("%{}", i + 1), symbol(i)?);
            }
            let plain = text.replace(|c: char| c.is_ascii_digit(), "");
            // Letters around the numbers would be read as counters.
            (text.contains("%1") && !plain.chars().any(char::is_alphabetic)).then_some(pattern)
        })
    }

    /// List held by a numbering style.
    fn linked_list(&self, style: &str) -> Option<String> {
        let (num, _) = self.styles.get(style)?.numbering.as_ref()?;
        Some(num.clone())
    }

    /// Bullets and numbers of the usual list styles, or else of the lists of
    /// the body.
    fn lists(&self, numbering: &Numbering, adds_spaces: bool) -> [Option<List>; 2] {
        let styled = ["list bullet", "list number"]
            .map(|name| self.styled_list(numbering, name, adds_spaces));
        // Lists can share a definition, which is read again for each one.
        let mut left = MAX_NODES;
        self.lists.finish(styled, |(num, style)| {
            let shared = numbering.definition(num, |style| self.linked_list(style))?;
            left = left.checked_sub(shared.descendants().len())?;
            self.list(numbering, num, 0, style, adds_spaces)
        })
    }

    /// List of a built-in style. Word stores its English name whatever the
    /// language.
    fn styled_list(&self, numbering: &Numbering, name: &str, adds_spaces: bool) -> Option<List> {
        let read = |name: &str| {
            let named = self.styles.iter().filter(|(_, s)| s.name == name);
            let id = named.map(|(id, _)| id).min()?;
            let (num, level) = self.chain(id).iter().find_map(|s| s.numbering.clone())?;
            let level = level.unwrap_or_else(|| {
                let definition = numbering.definition(&num, |style| self.linked_list(style));
                definition.map_or(0, |node| numbering.level_of(node, id))
            });
            self.list(numbering, &num, level, id, adds_spaces)
        };
        let mut list = read(name)?;
        if list.levels.len() == 1 {
            // The next levels have their own styles.
            let next = (2..=5).map_while(|level| read(&format!("{name} {level}")));
            list.levels
                .extend(next.map(|mut list| list.levels.swap_remove(0)));
        }
        Some(list)
    }

    /// Levels of a list from the one of paragraphs of this style.
    fn list(
        &self,
        numbering: &Numbering,
        num: &str,
        level: usize,
        style: &str,
        adds_spaces: bool,
    ) -> Option<List> {
        let linked = |style: &str| self.linked_list(style);
        let mut levels = numbering.levels(num, linked, |node| self.text_style(node));
        levels.drain(..level.min(levels.len()));
        let first = levels.first_mut()?;
        let chain = self.chain(style);
        // The indents of a style that brings its list replace those of the list.
        if let Some(own) = chain.iter().find(|s| s.numbering.is_some()) {
            if own.numbering.as_ref().is_some_and(|(n, _)| n == num) {
                first.left = own.indents.0.unwrap_or(first.left);
                first.hanging = own.indents.1.unwrap_or(first.hanging);
            }
        }
        let contextual = chain.iter().find_map(|s| s.contextual) == Some(true);
        let (_, par) = self.style(style);
        let spacing = if contextual {
            0.0
        } else {
            par.between(adds_spaces)
        };
        Some(List {
            levels,
            spacing: Some(spacing),
        })
    }

    fn sections(&mut self, body: Node, rels: &Rels, even_pages: bool) -> Vec<Section> {
        let properties: Vec<Node> = body
            .descendants()
            .filter(|n| {
                n.has_tag_name_local("sectPr")
                    && !n.ancestors().any(|a| a.has_tag_name_local("sectPrChange"))
            })
            .collect();
        let mut sections: Vec<Section> = Vec::new();
        let mut parts: HashMap<String, (Vec<Block>, Vec<Block>)> = HashMap::new();
        for node in &properties {
            let page = read_page(*node);
            self.page = page.clone();
            // Headers and footers are inherited from the previous section.
            for reference in node.children().filter(|n| {
                n.has_tag_name_local("headerReference") || n.has_tag_name_local("footerReference")
            }) {
                let header = reference.has_tag_name_local("headerReference");
                let kind = attr(reference, "type").unwrap_or("default").to_string();
                let target = reference
                    .attributes()
                    .find(|a| a.name() == "id")
                    .and_then(|a| rels.get(a.value()));
                let Some(target) = target else { continue };
                let blocks = self.part(target);
                let entry = parts.entry(kind).or_default();
                if header {
                    entry.0 = blocks;
                } else {
                    entry.1 = blocks;
                }
            }
            let (header, footer) = parts.get("default").cloned().unwrap_or_default();
            let first = on(child(*node, "titlePg"))
                .unwrap_or(false)
                .then(|| parts.get("first").cloned().unwrap_or_default());
            let even = even_pages.then(|| parts.get("even").cloned().unwrap_or_default());
            // The next sections get copies of these blocks.
            let copied = [
                Some((&header, &footer)),
                first.as_ref().map(|(h, f)| (h, f)),
                even.as_ref().map(|(h, f)| (h, f)),
            ];
            let copied = copied.into_iter().flatten();
            if !(self.package).count(copied.map(|(h, f)| weight(h) + weight(f)).sum()) {
                break;
            }
            sections.push(Section {
                page,
                header,
                footer,
                first,
                even,
                valign: valign(child(*node, "vAlign").and_then(|n| attr(n, "val"))),
                blocks: Vec::new(),
            });
        }
        if sections.is_empty() {
            sections.push(Section {
                page: read_page(body),
                valign: "top",
                ..Default::default()
            });
        }

        self.in_body = true;
        let mut index = 0;
        let ends: HashSet<NodeId> = properties.iter().map(Node::id).collect();
        self.page = sections[0].page.clone();
        let elements: Vec<Node> = body.children().filter(Node::is_element).collect();
        for element in elements {
            let blocks = self.block(element, rels);
            sections[index].blocks.extend(blocks);
            let ends = element
                .descendants()
                .any(|n| n.parent() != Some(body) && ends.contains(&n.id()));
            if ends && index + 1 < sections.len() {
                let next = properties[index + 1];
                let kind = child(next, "type").and_then(|n| attr(n, "val"));
                index += 1;
                if kind != Some("continuous") {
                    sections[index].blocks.push(Block::PageBreak);
                }
                self.page = sections[index].page.clone();
            }
        }
        sections
    }

    /// Blocks of a header or footer part.
    fn part(&mut self, target: &str) -> Vec<Block> {
        let Some(xml) = self.package.text(target) else {
            return Vec::new();
        };
        let rels = relations(self.package, target);
        let Ok(doc) = self.package.parse(&xml) else {
            return Vec::new();
        };
        self.blocks(doc.root_element(), &rels)
    }

    fn blocks(&mut self, parent: Node, rels: &Rels) -> Vec<Block> {
        parent
            .children()
            .filter(Node::is_element)
            .flat_map(|n| self.block(n, rels))
            .collect()
    }

    fn block(&mut self, node: Node, rels: &Rels) -> Vec<Block> {
        if self.package.refused.is_some() {
            return Vec::new();
        }
        match node.tag_name().name() {
            "p" => self.paragraph(node, rels),
            "tbl" => vec![Block::Table(self.table(node, rels))],
            "sdt" => {
                let Some(content) = child(node, "sdtContent") else {
                    return Vec::new();
                };
                let gallery = path(node, &["sdtPr", "docPartObj", "docPartGallery"])
                    .and_then(|n| attr(n, "val"))
                    .unwrap_or("");
                let mut blocks = self.blocks(content, rels);
                if gallery == "Table of Contents" {
                    // Its title comes before the entries.
                    let entries = blocks
                        .iter()
                        .position(|b| matches!(b, Block::Par(p) if p.role == Role::Contents))
                        .unwrap_or(0);
                    blocks.truncate(entries);
                    blocks.push(Block::Par(Par {
                        role: Role::Contents,
                        ..Default::default()
                    }));
                    return blocks;
                }
                if gallery == "Cover Pages" && !blocks.contains(&Block::PageBreak) {
                    blocks.push(Block::PageBreak);
                }
                if let Some(field) = control_field(node) {
                    self.keep_value(&field, node);
                    replace_text(&mut blocks, &field);
                }
                blocks
            }
            "ins" | "customXml" | "smartTag" => self.blocks(node, rels),
            _ => Vec::new(),
        }
    }

    /// Keeps the text of a control that gives a setting, unless it is a
    /// placeholder.
    fn keep_value(&mut self, field: &str, control: Node) {
        let placeholder = path(control, &["sdtPr", "showingPlcHdr"]).is_some();
        let known = self.values.iter().any(|(name, _)| name == field);
        if placeholder || known || !KNOWN.contains(&field) {
            return;
        }
        let text: String = control
            .descendants()
            .filter(|n| n.has_tag_name_local("t"))
            .filter_map(|n| n.text())
            .flat_map(str::chars)
            .take(MAX_VALUE)
            .collect();
        self.values.push((field.to_string(), text));
    }

    fn paragraph(&mut self, node: Node, rels: &Rels) -> Vec<Block> {
        let properties = child(node, "pPr");
        let id = properties
            .and_then(|p| child(p, "pStyle"))
            .and_then(|n| attr(n, "val"))
            .map(str::to_string)
            .unwrap_or_else(|| self.default_par.clone());
        if !self.count_style(&id) {
            return Vec::new();
        }
        let (text, mut style) = self.style(&id);
        style.merge(&par_style(properties));
        self.package.count(style.tabs.len());
        if self.in_body && self.role(&id) == Role::Text {
            let list = properties.and_then(list_of);
            let list = list.or_else(|| self.chain(&id).iter().find_map(|s| s.numbering.clone()));
            // A paragraph leaves the list of its style with the number 0.
            if let Some((num, _)) = list.filter(|(num, _)| num != "0") {
                self.lists.count((num, id.clone()), 1);
            }
        }
        let mut mark = text.clone();
        mark.merge(&self.text_style(properties.and_then(|p| child(p, "rPr"))));
        let mut line = Inline {
            blocks: Vec::new(),
            par: Par {
                role: self.role(&id),
                mark,
                style,
                runs: Vec::new(),
            },
        };
        if line.par.style.page_break.take() == Some(true) {
            line.blocks.push(Block::PageBreak);
        }
        let mut text = Text {
            line,
            base: text,
            field: None,
        };
        self.inline(node, rels, &mut text);
        let mut line = text.line;
        line.blocks.push(Block::Par(line.par));
        line.blocks
    }

    /// Reads the runs of a paragraph.
    fn inline(&mut self, parent: Node, rels: &Rels, out: &mut Text) {
        for node in parent.children().filter(Node::is_element) {
            match node.tag_name().name() {
                "r" => self.run(node, rels, out),
                "sdt" => {
                    let Some(content) = child(node, "sdtContent") else {
                        continue;
                    };
                    let start = out.line.par.runs.len();
                    self.inline(content, rels, out);
                    if let Some(field) = control_field(node) {
                        self.keep_value(&field, node);
                        replace_runs(&mut out.line.par.runs, start, &field);
                    }
                }
                "fldSimple" => {
                    let start = out.line.par.runs.len();
                    self.inline(node, rels, out);
                    if let Some(field) = attr(node, "instr").and_then(field_name) {
                        replace_runs(&mut out.line.par.runs, start, &field);
                    }
                }
                "hyperlink" | "ins" | "smartTag" | "customXml" => self.inline(node, rels, out),
                _ => {}
            }
        }
    }

    fn run(&mut self, run: Node, rels: &Rels, out: &mut Text) {
        let properties = child(run, "rPr");
        let mut style = out.base.clone();
        if let Some(id) = properties
            .and_then(|p| child(p, "rStyle"))
            .and_then(|n| attr(n, "val"))
        {
            if !self.count_style(id) {
                return;
            }
            for s in self.chain(id).iter().rev() {
                style.merge(&s.text);
            }
        }
        style.merge(&self.text_style(properties));
        for node in run.children().filter(Node::is_element) {
            match node.tag_name().name() {
                "t" => {
                    let text = node.text().unwrap_or("").to_string();
                    out.line.par.runs.push(Run::Text(text, style.clone()));
                }
                "noBreakHyphen" => out.line.par.runs.push(Run::Text("-".into(), style.clone())),
                "tab" | "ptab" => out.line.par.runs.push(Run::Tab),
                "br" => match attr(node, "type") {
                    Some("page") => out.line.page_break(Block::PageBreak),
                    Some("column") => {}
                    _ => out.line.par.runs.push(Run::Break),
                },
                "lastRenderedPageBreak" => out.line.page_break(Block::SoftBreak),
                "fldChar" => match attr(node, "fldCharType") {
                    Some("begin") => {
                        out.field = Some((String::new(), out.line.par.runs.len()));
                    }
                    Some("separate") => {
                        if let Some(field) = &mut out.field {
                            field.1 = out.line.par.runs.len();
                        }
                    }
                    Some("end") => {
                        if let Some((instruction, start)) = out.field.take() {
                            if instruction.trim_start().to_uppercase().starts_with("TOC") {
                                out.line.par.role = Role::Contents;
                            } else if let Some(name) = field_name(&instruction) {
                                if out.line.par.runs.len() <= start {
                                    out.line
                                        .par
                                        .runs
                                        .push(Run::Text(String::new(), style.clone()));
                                }
                                replace_runs(&mut out.line.par.runs, start, &name);
                            }
                        }
                    }
                    _ => {}
                },
                "instrText" => {
                    if let Some(field) = &mut out.field {
                        field.0.push_str(node.text().unwrap_or(""));
                    }
                }
                "drawing" => self.drawing(node, rels, &mut out.line),
                "pict" | "object" => self.vml(node, rels, &mut out.line),
                // Word writes shapes twice: the first version is the modern one.
                "AlternateContent" => {
                    let choice = child(node, "Choice").or_else(|| child(node, "Fallback"));
                    for n in choice.into_iter().flat_map(|c| c.children()) {
                        match n.tag_name().name() {
                            "drawing" => self.drawing(n, rels, &mut out.line),
                            "pict" => self.vml(n, rels, &mut out.line),
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn drawing(&mut self, node: Node, rels: &Rels, line: &mut Inline) {
        let Some(holder) = node.first_element_child() else {
            return;
        };
        let size = child(holder, "extent").map(|n| {
            let get = |key| number(attr(n, key)).unwrap_or(0.0) / EMU;
            (get("cx"), get("cy"))
        });
        let (width, height) = size.unwrap_or_default();
        let Some(graphic) = path(holder, &["graphic", "graphicData"]) else {
            return;
        };
        let mut shapes = Vec::new();
        for content in graphic.children().filter(Node::is_element) {
            self.shapes(content, rels, (0.0, 0.0, width, height), &mut shapes);
        }
        describe(&mut shapes, alt_of(child(holder, "docPr")));
        if holder.has_tag_name_local("inline") {
            for shape in shapes {
                line.push_shape(shape);
            }
            return;
        }

        let page = self.page.clone();
        let (x, _) = position(child(holder, "positionH"), &page, width, true);
        let (y, fixed) = position(child(holder, "positionV"), &page, height, false);
        let (mut x, mut y) = (x, y);
        if let (Some("1"), Some(simple)) = (attr(holder, "simplePos"), child(holder, "simplePos")) {
            x = number(attr(simple, "x")).unwrap_or(0.0) / EMU;
            y = number(attr(simple, "y")).unwrap_or(0.0) / EMU;
        }
        let order = (
            !matches!(attr(holder, "behindDoc"), Some("1" | "true")),
            number(attr(holder, "relativeHeight")).unwrap_or(0.0) as i64,
        );
        for mut shape in shapes {
            shape.order = order;
            shape.x += x;
            shape.y += y;
            if fixed {
                line.blocks.push(Block::Placed(shape));
            } else {
                if child(holder, "wrapTopAndBottom").is_some() {
                    // The text goes below the drawing.
                    let above = line.par.style.above.get_or_insert(0.0);
                    *above = above.max(shape.y + shape.height);
                }
                // In the flow, horizontal positions start at the text.
                shape.x -= page.margins[3];
                line.par.runs.push(Run::Placed(shape));
            }
        }
    }

    /// Shapes of a drawing, placed in `area` (x, y, width, height).
    fn shapes(
        &mut self,
        node: Node,
        rels: &Rels,
        area: (f64, f64, f64, f64),
        out: &mut Vec<Placed>,
    ) {
        let (x, y, width, height) = area;
        match node.tag_name().name() {
            "pic" => {
                let Some(blip) = find(node, "blip") else {
                    return;
                };
                let vector = find(blip, "svgBlip").and_then(|n| attr(n, "embed"));
                let target = vector
                    .or_else(|| attr(blip, "embed"))
                    .and_then(|id| rels.get(id));
                let duotone: Vec<[u8; 3]> = child(blip, "duotone")
                    .into_iter()
                    .flat_map(|n| n.children().filter(Node::is_element))
                    .filter_map(|n| self.color_value(n))
                    .map(|(rgb, _)| rgb)
                    .collect();
                let file = target.and_then(|t| match duotone[..] {
                    [dark, light] => self.images.add_duotone(self.package, t, [dark, light]),
                    _ => self.images.add(self.package, t),
                });
                let Some(file) = file else {
                    return;
                };
                let transform = path(node, &["spPr", "xfrm"]);
                let mirrored = |key| transform.and_then(|t| attr(t, key)) == Some("1");
                let alpha = child(blip, "alphaModFix").and_then(|n| attr(n, "amt"));
                let crop = path(node, &["blipFill", "srcRect"]).map(|n| {
                    ["l", "t", "r", "b"]
                        .map(|k| (number(attr(n, k)).unwrap_or(0.0) / 100_000.0).clamp(-5.0, 0.95))
                });
                let image = Image {
                    file,
                    width,
                    height,
                    crop: crop.unwrap_or_default(),
                    flip: (mirrored("flipH"), mirrored("flipV")),
                    fade: 1.0 - number(alpha).unwrap_or(100_000.0) / 100_000.0,
                    alt: alt_of(path(node, &["nvPicPr", "cNvPr"])),
                };
                let mut placed = Placed::new(Shape::Image(image), x, y, width, height);
                placed.rotation = rotation(path(node, &["spPr", "xfrm"]));
                out.push(placed);
            }
            "wsp" | "sp" | "cxnSp" => {
                let properties = child(node, "spPr");
                let mut shape = geometry(properties, width.min(height));
                let transform = properties.and_then(|p| child(p, "xfrm"));
                let flipped = |key| transform.and_then(|t| attr(t, key)) == Some("1");
                shape.flip(flipped("flipH"), flipped("flipV"));
                let mut placed = Placed::new(shape, x, y, width, height);
                placed.rotation = rotation(transform);
                placed.fill = properties.and_then(|p| self.fill(p));
                if let Some(id) = properties
                    .and_then(|p| path(p, &["blipFill", "blip"]))
                    .and_then(|n| attr(n, "embed"))
                {
                    let file = rels.get(id).and_then(|t| self.images.add(self.package, t));
                    if let Some(file) = file {
                        placed.shape = whole_image(file, width, height);
                    }
                }
                let outline = properties.and_then(|p| child(p, "ln"));
                placed.stroke = outline
                    .filter(|n| child(*n, "noFill").is_none())
                    .and_then(|n| match self.fill(n)? {
                        Fill::Color(c) => Some((number(attr(n, "w")).unwrap_or(9525.0) / EMU, c)),
                        Fill::Gradient(..) => None,
                    });
                // Without their own colors, shapes take those of the theme.
                if let Some(style) = child(node, "style") {
                    let explicit = |names: &[&str]| {
                        properties.is_some_and(|p| names.iter().any(|n| child(p, n).is_some()))
                    };
                    let used = |n: Node| attr(n, "idx") != Some("0");
                    if !explicit(&["solidFill", "gradFill", "noFill", "blipFill"]) {
                        placed.fill = child(style, "fillRef")
                            .filter(|n| used(*n))
                            .and_then(|n| self.color(n))
                            .map(Fill::Color);
                    }
                    if !explicit(&["ln"]) {
                        placed.stroke = child(style, "lnRef")
                            .filter(|n| used(*n))
                            .and_then(|n| self.color(n))
                            .map(|c| (1.0, c));
                    }
                }
                if let Some(content) = find(node, "txbxContent") {
                    placed.text = self.blocks(content, rels);
                }
                let body = child(node, "bodyPr");
                let inset = |key: &str, default: f64| {
                    number(body.and_then(|n| attr(n, key))).unwrap_or(default) / EMU
                };
                placed.inset = [
                    inset("tIns", 45720.0),
                    inset("rIns", 91440.0),
                    inset("bIns", 45720.0),
                    inset("lIns", 91440.0),
                ];
                placed.valign = valign(body.and_then(|n| attr(n, "anchor")));
                if is_drawn(&placed) {
                    out.push(placed);
                }
            }
            "wgp" | "grpSp" => {
                let transform = path(node, &["grpSpPr", "xfrm"]);
                let point = |name: &str, a: &str, b: &str| {
                    transform
                        .and_then(|t| child(t, name))
                        .and_then(|n| Some((number(attr(n, a))? / EMU, number(attr(n, b))? / EMU)))
                };
                let (cx, cy) = point("chOff", "x", "y").unwrap_or_default();
                let (cw, ch) = point("chExt", "cx", "cy").unwrap_or((width, height));
                let scale = |size: f64, inner: f64| if inner > 0.0 { size / inner } else { 1.0 };
                let (sx, sy) = (scale(width, cw), scale(height, ch));
                for item in node.children().filter(Node::is_element) {
                    let transform =
                        find(item, "xfrm").filter(|_| !item.has_tag_name_local("grpSpPr"));
                    let Some(transform) = transform else { continue };
                    let pair = |name: &str, a: &str, b: &str| {
                        child(transform, name)
                            .map(|n| {
                                (
                                    number(attr(n, a)).unwrap_or(0.0) / EMU,
                                    number(attr(n, b)).unwrap_or(0.0) / EMU,
                                )
                            })
                            .unwrap_or_default()
                    };
                    let (ox, oy) = pair("off", "x", "y");
                    let (w, h) = pair("ext", "cx", "cy");
                    let area = (x + (ox - cx) * sx, y + (oy - cy) * sy, w * sx, h * sy);
                    self.shapes(item, rels, area, out);
                }
            }
            _ => {}
        }
    }

    fn fill(&self, node: Node) -> Option<Fill> {
        if let Some(solid) = child(node, "solidFill") {
            return self.color(solid).map(Fill::Color);
        }
        let gradient = child(node, "gradFill")?;
        let stops: Vec<(String, f64)> = child(gradient, "gsLst")?
            .children()
            .filter_map(|n| {
                Some((
                    self.color(n)?,
                    number(attr(n, "pos")).unwrap_or(0.0) / 100_000.0,
                ))
            })
            .take(MAX_STOPS)
            .collect();
        let angle = child(gradient, "lin")
            .and_then(|n| number(attr(n, "ang")))
            .unwrap_or(0.0);
        match stops.len() {
            0 => None,
            1 => Some(Fill::Color(stops[0].0.clone())),
            _ => Some(Fill::Gradient(angle / 60_000.0, stops)),
        }
    }

    /// Color held by a drawing element, with its lighter and darker variants.
    fn color(&self, node: Node) -> Option<String> {
        let color = node.children().find(|n| {
            n.is_element()
                && matches!(
                    n.tag_name().name(),
                    "srgbClr" | "schemeClr" | "sysClr" | "prstClr"
                )
        })?;
        let ([r, g, b], alpha) = self.color_value(color)?;
        let mut out = format!("#{r:02x}{g:02x}{b:02x}");
        if alpha < 1.0 {
            out.push_str(&format!("{:02x}", (alpha * 255.0) as u8));
        }
        Some(out)
    }

    /// Red, green and blue, then opacity from 0 to 1.
    fn color_value(&self, color: Node) -> Option<([u8; 3], f64)> {
        let value = attr(color, "val")?;
        let base = match color.tag_name().name() {
            "srgbClr" => hex(value)?,
            "sysClr" => hex(attr(color, "lastClr")?)?,
            "prstClr" => match value {
                "white" => "#ffffff",
                "black" => "#000000",
                _ => return None,
            }
            .to_string(),
            _ => {
                let key = match value {
                    "tx1" => "dk1",
                    "tx2" => "dk2",
                    "bg1" => "lt1",
                    "bg2" => "lt2",
                    key => key,
                };
                self.theme.colors.get(key)?.clone()
            }
        };
        let mut rgb = [1, 3, 5].map(|i| u8::from_str_radix(&base[i..i + 2], 16).unwrap_or(0));
        let mut alpha = 1.0;
        for change in color.children().filter(Node::is_element) {
            let amount = number(attr(change, "val")).unwrap_or(100_000.0) / 100_000.0;
            match change.tag_name().name() {
                "alpha" => alpha = amount,
                "shade" => rgb = rgb.map(|c| (f64::from(c) * amount) as u8),
                "tint" => rgb = rgb.map(|c| (255.0 - (255.0 - f64::from(c)) * amount) as u8),
                "lumMod" => rgb = luminance(rgb, |l| l * amount),
                "lumOff" => rgb = luminance(rgb, |l| l + amount),
                _ => {}
            }
        }
        Some((rgb, alpha))
    }

    /// Older drawings: watermarks, and images of converted documents.
    fn vml(&mut self, node: Node, rels: &Rels, line: &mut Inline) {
        for shape in node
            .descendants()
            .filter(|n| matches!(n.tag_name().name(), "shape" | "rect"))
        {
            if let Some(text) = child(shape, "textpath").and_then(|n| attr(n, "string")) {
                self.watermark = Some(text.to_string());
                continue;
            }
            let css: HashMap<&str, &str> = attr(shape, "style")
                .unwrap_or("")
                .split(';')
                .filter_map(|rule| rule.split_once(':'))
                .map(|(k, v)| (k.trim(), v.trim()))
                .collect();
            let size = |key: &str| css.get(key).and_then(|v| length(v));
            let (Some(width), Some(height)) = (size("width"), size("height")) else {
                continue;
            };
            let Some(target) = child(shape, "imagedata")
                .and_then(|n| attr(n, "id"))
                .and_then(|id| rels.get(id))
            else {
                continue;
            };
            let Some(file) = self.images.add(self.package, target) else {
                continue;
            };
            let shape_of = whole_image(file, width, height);
            let mut image = Placed::new(shape_of, 0.0, 0.0, width, height);
            let alt = description(attr(shape, "alt"));
            describe(std::slice::from_mut(&mut image), alt);
            if css.get("position") != Some(&"absolute") {
                line.push_shape(image);
                continue;
            }
            let page = &self.page;
            let place = |side: &str, offset: &str, total: f64, size_: f64, margin: f64| {
                let relative = css
                    .get(format!("mso-position-{side}-relative").as_str())
                    .copied();
                match css.get(format!("mso-position-{side}").as_str()) {
                    Some(&"center") => (total - size_) / 2.0,
                    _ => {
                        let start = if relative == Some("page") {
                            0.0
                        } else {
                            margin
                        };
                        start + size(offset).unwrap_or(0.0)
                    }
                }
            };
            let x = place(
                "horizontal",
                "margin-left",
                page.width,
                width,
                page.margins[3],
            );
            let y = place(
                "vertical",
                "margin-top",
                page.height,
                height,
                page.margins[0],
            );
            line.blocks.push(Block::Placed(Placed { x, y, ..image }));
        }
    }

    fn table(&mut self, node: Node, rels: &Rels) -> Table {
        let properties = child(node, "tblPr");
        let style = properties
            .and_then(|p| child(p, "tblStyle"))
            .and_then(|n| attr(n, "val"))
            .unwrap_or("")
            .to_string();
        let mut borders: [Stroke; 6] = Default::default();
        let mut look = TableStyle::default();
        for s in self.chain(&style).iter().rev() {
            for (to, from) in borders.iter_mut().zip(&s.borders) {
                if from.is_some() {
                    *to = from.clone();
                }
            }
            if s.table.header_fill.is_some() {
                look.header_fill = s.table.header_fill.clone();
                look.header_text = s.table.header_text.clone();
            }
        }
        if let Some(own) = properties.and_then(|p| child(p, "tblBorders")) {
            borders = table_borders(Some(own));
        }
        look.border = borders.iter().flatten().next().cloned();

        let widths: Vec<f64> = child(node, "tblGrid")
            .into_iter()
            .flat_map(|g| g.children().collect::<Vec<_>>())
            .filter_map(|n| twips(attr(n, "w")))
            .collect();
        let rows: Vec<Node> = node
            .children()
            .filter(|n| n.has_tag_name_local("tr"))
            .collect();
        let mut table = Table {
            widths,
            rows: Vec::new(),
            inset: properties
                .and_then(|p| path(p, &["tblCellMar", "left"]))
                .and_then(|n| twips(attr(n, "w"))),
        };
        for (y, row) in rows.iter().enumerate() {
            let cells: Vec<Node> = row
                .children()
                .flat_map(|n| match child(n, "sdtContent") {
                    Some(content) => content.children().collect::<Vec<_>>(),
                    None => vec![n],
                })
                .filter(|n| n.has_tag_name_local("tc"))
                .collect();
            let last = cells.len().saturating_sub(1);
            let mut line = Vec::new();
            for (x, cell) in cells.iter().enumerate() {
                let p = child(*cell, "tcPr");
                let own = p.and_then(|p| child(p, "tcBorders"));
                let side = |names: [&str; 2], outer: usize, inner: usize, edge: bool| {
                    let direct = own.and_then(|b| names.iter().find_map(|n| child(b, n)));
                    match direct {
                        Some(node) => border(Some(node)),
                        None => borders[if edge { outer } else { inner }].clone(),
                    }
                };
                let strokes = [
                    side(["top", "top"], 0, 4, y == 0),
                    side(["right", "end"], 1, 5, x == last),
                    side(["bottom", "bottom"], 2, 4, y + 1 == rows.len()),
                    side(["left", "start"], 3, 5, x == 0),
                ];
                let mut fill = shading(p);
                if y == 0 {
                    fill = fill.or_else(|| look.header_fill.clone());
                }
                line.push(Cell {
                    blocks: self.blocks(*cell, rels),
                    fill,
                    strokes,
                    valign: valign(
                        p.and_then(|p| child(p, "vAlign"))
                            .and_then(|n| attr(n, "val")),
                    ),
                    span: number(
                        p.and_then(|p| child(p, "gridSpan"))
                            .and_then(|n| attr(n, "val")),
                    )
                    .map_or(1, |v| v as usize)
                    .max(1),
                });
            }
            table.rows.push(line);
        }
        self.images.check_table(&mut table);
        if self.in_body && self.table.is_none() {
            self.table = table_look(&table)
                .map(|own| TableStyle {
                    header_text: own.header_text.or(look.header_text),
                    ..own
                })
                .filter(has_look);
        }
        table
    }
}

/// Paragraph being read, and what its next runs depend on.
struct Text {
    line: Inline,
    base: TextStyle,
    /// Field being read: instruction and index of its first result run.
    field: Option<(String, usize)>,
}

/// Replaces the runs from `start` with a field that keeps their look.
fn replace_runs(runs: &mut Vec<Run>, start: usize, field: &str) {
    let start = start.min(runs.len());
    let style = runs[start..].iter().find_map(|r| match r {
        Run::Text(_, style) | Run::Field(_, style) => Some(style.clone()),
        _ => None,
    });
    if let Some(style) = style {
        runs.truncate(start);
        runs.push(Run::Field(field.to_string(), style));
    }
}

/// Replaces the first text paragraph with a field and drops the others.
fn replace_text(blocks: &mut [Block], field: &str) {
    let mut done = false;
    for block in blocks {
        match block {
            Block::Par(par) if done => par.runs.clear(),
            Block::Par(par) => {
                replace_runs(&mut par.runs, 0, field);
                done = matches!(par.runs.first(), Some(Run::Field(..)));
            }
            _ => {}
        }
    }
}

fn read_page(node: Node) -> Page {
    let size = child(node, "pgSz");
    let margin = child(node, "pgMar");
    let get = |n: Option<Node>, key: &str, default: f64| {
        twips(n.and_then(|n| attr(n, key))).unwrap_or(default)
    };
    // A negative margin is a fixed one.
    let side = |key: &str| get(margin, key, 72.0).abs();
    let (mut width, mut height) = (get(size, "w", 595.3), get(size, "h", 841.9));
    let mut margins = [side("top"), side("right"), side("bottom"), side("left")];
    if width > height {
        // The template starts from portrait pages.
        (width, height) = (height, width);
        margins.rotate_right(1);
    }
    margins[3] += get(margin, "gutter", 0.0);
    Page {
        width,
        height,
        margins,
        header: get(margin, "header", 35.4),
        footer: get(margin, "footer", 35.4),
    }
}

/// Position on the page, and whether it is fixed (or follows the text).
fn position(node: Option<Node>, page: &Page, size: f64, horizontal: bool) -> (f64, bool) {
    let Some(node) = node else {
        return (0.0, false);
    };
    let relative = attr(node, "relativeFrom").unwrap_or("");
    let [top, right, bottom, left] = page.margins;
    let (total, before, after) = if horizontal {
        (page.width, left, right)
    } else {
        (page.height, top, bottom)
    };
    let (start, length) = match relative {
        "page" => (0.0, total),
        "leftMargin" | "topMargin" | "insideMargin" => (0.0, before),
        "rightMargin" | "bottomMargin" | "outsideMargin" => (total - after, after),
        _ => (before, total - before - after),
    };
    let fixed = horizontal || !matches!(relative, "paragraph" | "line" | "");
    let offset = |name: &str| child(node, name).and_then(|n| number(n.text()));
    let place = if let Some(name) = child(node, "align").and_then(|n| n.text()) {
        start
            + match name.trim() {
                "center" => (length - size) / 2.0,
                "right" | "bottom" | "outside" => length - size,
                _ => 0.0,
            }
    } else if let Some(percent) = offset("pctPosHOffset").or_else(|| offset("pctPosVOffset")) {
        start + length * percent / 100_000.0
    } else {
        // Relative to the text, the start is the paragraph itself.
        (if fixed { start } else { 0.0 }) + offset("posOffset").unwrap_or(0.0) / EMU
    };
    (place, fixed)
}

fn rotation(transform: Option<Node>) -> f64 {
    number(transform.and_then(|n| attr(n, "rot"))).unwrap_or(0.0) / 60_000.0
}

fn geometry(properties: Option<Node>, side: f64) -> Shape {
    if let Some(custom) = properties.and_then(|p| path(p, &["custGeom", "pathLst", "path"])) {
        let get = |key| number(attr(custom, key)).filter(|v| *v > 0.0);
        let (Some(w), Some(h)) = (get("w"), get("h")) else {
            return Shape::Rect;
        };
        let mut segments = Vec::new();
        for command in custom.children().filter(Node::is_element) {
            let points: Vec<Point> = command
                .children()
                .filter_map(|p| Some((number(attr(p, "x"))? / w, number(attr(p, "y"))? / h)))
                .collect();
            match (command.tag_name().name(), points.as_slice()) {
                ("moveTo", [p]) => segments.push(Segment::Move(*p)),
                ("lnTo", [p]) => segments.push(Segment::Line(*p)),
                ("cubicBezTo", [a, b, c]) => segments.push(Segment::Cubic(*a, *b, *c)),
                ("quadBezTo", [a, b]) => segments.push(Segment::Cubic(*a, *a, *b)),
                ("close", _) => segments.push(Segment::Close),
                // Points computed by formulas are not evaluated.
                _ => return Shape::Rect,
            }
        }
        return Shape::Path(segments);
    }
    let preset = properties
        .and_then(|p| child(p, "prstGeom"))
        .and_then(|n| attr(n, "prst"))
        .unwrap_or("rect");
    known_shape(preset, side).unwrap_or(Shape::Rect)
}

/// Top, right, bottom, left, inner horizontal, inner vertical.
fn table_borders(node: Option<Node>) -> [Stroke; 6] {
    let get = |a: &str, b: &str| border(node.and_then(|n| child(n, a).or_else(|| child(n, b))));
    [
        get("top", "top"),
        get("right", "end"),
        get("bottom", "bottom"),
        get("left", "start"),
        get("insideH", "insideH"),
        get("insideV", "insideV"),
    ]
}

/// Changes the luminance of a color, as Office does for theme variants.
fn luminance(rgb: [u8; 3], change: impl Fn(f64) -> f64) -> [u8; 3] {
    let [r, g, b] = rgb.map(|c| f64::from(c) / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    let d = max - min;
    let s = if d == 0.0 {
        0.0
    } else {
        d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-6)
    };
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    let l = change(l).clamp(0.0, 1.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match h as u8 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [r, g, b].map(|v| ((v + m) * 255.0).round() as u8)
}

/// Fonts embedded in the document. Their first 32 bytes are masked with a key.
fn embedded_fonts(package: &mut Package, xml: &str, rels: &Rels) -> Vec<(String, Vec<u8>)> {
    let Ok(doc) = package.parse(xml) else {
        return Vec::new();
    };
    let mut fonts = Vec::new();
    for font in doc.descendants().filter(|n| n.has_tag_name_local("font")) {
        let name = attr(font, "name").and_then(slug).unwrap_or_default();
        for kind in ["Regular", "Bold", "Italic", "BoldItalic"] {
            let Some(node) = child(font, &format!("embed{kind}")) else {
                continue;
            };
            let key: Vec<u8> = attr(node, "fontKey")
                .unwrap_or("")
                .chars()
                .filter(char::is_ascii_hexdigit)
                .filter_map(|c| c.to_digit(16).map(|d| d as u8))
                .collect::<Vec<_>>()
                .chunks(2)
                .map(|pair| pair[0] * 16 + pair.get(1).copied().unwrap_or(0))
                .rev()
                .collect();
            let data = attr(node, "id")
                .and_then(|id| rels.get(id))
                .and_then(|target| package.bytes(target));
            let (Some(mut data), 16) = (data, key.len()) else {
                continue;
            };
            for (i, byte) in data.iter_mut().take(32).enumerate() {
                *byte ^= key[i % 16];
            }
            fonts.push((format!("fonts/{name}-{}.ttf", kind.to_lowercase()), data));
        }
    }
    fonts
}

trait LocalName {
    fn has_tag_name_local(&self, name: &str) -> bool;
}

impl LocalName for Node<'_, '_> {
    fn has_tag_name_local(&self, name: &str) -> bool {
        self.is_element() && self.tag_name().name() == name
    }
}
