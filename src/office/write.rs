//! Writes the template folder: settings in `template.yaml`, and one Typst file
//! for each part that keeps the exact layout of the model.

use std::fmt::Write;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use super::lists;
use super::model::{
    height, plain, weight, Align, Bands, Block, Fill, Heading, Image, Line, Model, Page, Par,
    ParStyle, Placed, Role, Run, Segment, Shape, Stroke, Table, TextStyle,
};
use super::xml::clean;
use crate::compile::{substitute, Fonts};
use crate::escape::{escape_string, escape_text};

const FOLDER_NOTE: &str = "// Created by md2pdf from an office document. This file can be edited:
// fields such as title are written between two dollar signs, and each document
// fills them in.
";

/// Elements of the header, footer, cover and last page. Real ones have less than
/// a thousand.
const MAX_WRITTEN: usize = 100_000;

pub fn write(mut model: Model, dir: &Path) -> Result<Vec<String>> {
    // A title style that the model does not use is only the default one: the
    // title then follows the first heading level.
    let title_used = model
        .sections
        .iter()
        .flat_map(|s| &s.blocks)
        .any(|b| matches!(b, Block::Par(p) if p.role == Role::Title));
    if !title_used {
        model.title_style = model.headings.first().cloned().map(|mut look| {
            look.text.size = look.text.size.map(|size| (size * 1.3).round());
            look
        });
    }
    let pages = split(&mut model);
    if pages.weight() > MAX_WRITTEN {
        bail!("the header, the footer, the cover or the last page of the model is too large");
    }
    // Unused heading levels are often missing: they follow the last known one.
    if let Some(last) = model.headings.last().cloned() {
        let body = model.text.size.unwrap_or(11.0);
        let mut size = last.text.size.unwrap_or(body);
        while model.headings.len() < 6 {
            size = (size * 0.88).max(body).min(size);
            let mut next = last.clone();
            next.text.size = Some((size * 2.0).round() / 2.0);
            model.headings.push(next);
        }
    }
    let mut files: Vec<(String, Vec<u8>)> = std::mem::take(&mut model.files);
    // Fonts of the model come first: they give its line heights.
    let folder =
        NewFolder::create(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    save(&files, dir)?;
    let installed = Fonts::load(&dir.join("fonts"));
    let line = |font: &str| {
        installed
            .line(font)
            .or_else(|| installed.line(substitute(font)?))
    };
    let line = model.text.font.as_deref().and_then(line);
    let line = line.unwrap_or((0.94, 0.23));
    let writer = Writer {
        base: model.text.clone(),
        line,
        page: pages.page.clone(),
        in_text: false,
    };
    files.clear();
    let mut notes = std::mem::take(&mut model.warnings);
    let mut add = |name: &str, text: Option<String>| {
        let found = text.is_some();
        if let Some(text) = text {
            files.push((name.to_string(), text.into_bytes()));
        }
        found
    };

    let mut parts = Parts {
        background: add(
            "background.typ",
            writer.by_page(&pages, |(header, footer)| {
                writer.fixed(&[header, footer], &pages.page)
            }),
        ),
        header: add("header.typ", writer.band(&pages, true)),
        footer: add("footer.typ", writer.band(&pages, false)),
        ..Default::default()
    };
    if let Some(sheet) = &pages.cover {
        parts.cover_background = add("cover-background.typ", writer.sheet_background(sheet));
        parts.cover = add("cover.typ", Some(writer.sheet(sheet)));
    }
    if let Some(sheet) = &pages.last {
        parts.last_background = add("last-page-background.typ", writer.sheet_background(sheet));
        parts.last = add("last-page.typ", Some(writer.sheet(sheet)));
    }
    if pages.cover.is_none() {
        notes.push(
            "no cover found in the model: set `cover` in template.yaml to add one".to_string(),
        );
    }
    notes.extend(pages.notes.iter().cloned());

    let settings = settings(&model, &pages, &parts, line, &mut notes);
    files.push(("template.yaml".to_string(), settings.into_bytes()));

    save(&files, dir)?;
    for font in fonts(&model) {
        if installed.line(&font).is_some() {
            continue;
        }
        let copy = format!(
            "install it, or copy its files to {}",
            dir.join("fonts").display()
        );
        notes.push(
            match substitute(&font).filter(|f| installed.line(f).is_some()) {
                Some(other) => {
                    format!("font {font} is not installed here, {other} replaces it: {copy}")
                }
                None => format!("font {font} is not installed here: {copy}"),
            },
        );
    }
    folder.keep();
    Ok(notes)
}

/// Folder created by the import, removed if the import fails midway.
struct NewFolder {
    /// The folder, once created.
    dir: Option<PathBuf>,
    /// Folders created to hold it, nearest first.
    parents: Vec<PathBuf>,
}

impl NewFolder {
    /// Fails if the folder exists.
    fn create(dir: &Path) -> std::io::Result<Self> {
        let missing = |p: &&Path| !p.as_os_str().is_empty() && !p.exists();
        let mut folder = NewFolder {
            dir: None,
            parents: (dir.ancestors().skip(1).take_while(missing))
                .map(Path::to_path_buf)
                .collect(),
        };
        if let Some(parent) = folder.parents.first() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::create_dir(dir)?;
        folder.dir = Some(dir.to_path_buf());
        Ok(folder)
    }

    fn keep(mut self) {
        self.dir = None;
        self.parents.clear();
    }
}

impl Drop for NewFolder {
    fn drop(&mut self) {
        if let Some(dir) = &self.dir {
            let _ = std::fs::remove_dir_all(dir);
        }
        for parent in &self.parents {
            // Fails if something else is there now.
            let _ = std::fs::remove_dir(parent);
        }
    }
}

fn save(files: &[(String, Vec<u8>)], dir: &Path) -> Result<()> {
    for (name, data) in files {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, data).with_context(|| format!("cannot write {name}"))?;
    }
    Ok(())
}

/// Generated files that exist.
#[derive(Default)]
struct Parts {
    background: bool,
    header: bool,
    footer: bool,
    cover: bool,
    cover_background: bool,
    last: bool,
    last_background: bool,
}

/// Cover or last page.
struct Sheet {
    page: Page,
    header: Vec<Block>,
    footer: Vec<Block>,
    blocks: Vec<Block>,
    valign: &'static str,
}

struct Pages {
    page: Page,
    bands: Bands,
    /// Those of the first page and of the even pages, when they differ.
    first: Option<Bands>,
    even: Option<Bands>,
    cover: Option<Sheet>,
    last: Option<Sheet>,
    contents: bool,
    /// Text and look of the title of the table of contents.
    contents_title: Option<(String, Heading)>,
    /// Text of the subtitle in the model, used by default.
    subtitle: Option<String>,
    notes: Vec<String>,
}

impl Pages {
    fn weight(&self) -> usize {
        let sheets = [&self.cover, &self.last].into_iter().flatten();
        let sheets = sheets.flat_map(|s| [&s.header, &s.footer, &s.blocks]);
        let bands = [Some(&self.bands), self.first.as_ref(), self.even.as_ref()];
        let bands = bands.into_iter().flatten().flat_map(|(h, f)| [h, f]);
        let parts = bands.chain(sheets);
        parts.map(|blocks| weight(blocks)).sum()
    }
}

/// Finds the cover, the body and the last page of the model.
fn split(model: &mut Model) -> Pages {
    struct Part {
        section: usize,
        first: bool,
        blocks: Vec<Block>,
    }
    for section in &mut model.sections {
        let page = section.page.clone();
        pin(&mut section.header, &page, true);
        pin(&mut section.footer, &page, false);
        for (header, footer) in [&mut section.first, &mut section.even]
            .into_iter()
            .flatten()
        {
            pin(header, &page, true);
            pin(footer, &page, false);
        }
        // Whatever its style, a text bound to the title is the title.
        for block in &mut section.blocks {
            let Block::Par(par) = block else { continue };
            for run in &par.runs {
                match run {
                    Run::Field(name, _) if name == "title" => par.role = Role::Title,
                    Run::Field(name, _) if name == "subtitle" => par.role = Role::Subtitle,
                    _ => {}
                }
            }
        }
    }
    // Without any page break on the first pages, those computed when the file
    // was saved tell where the cover ends.
    let hard = model
        .sections
        .iter()
        .any(|s| s.blocks.contains(&Block::PageBreak));
    let mut parts: Vec<Part> = Vec::new();
    for (section, s) in model.sections.iter_mut().enumerate() {
        let mut current = Part {
            section,
            first: true,
            blocks: Vec::new(),
        };
        for block in std::mem::take(&mut s.blocks) {
            match block {
                Block::SoftBreak if hard => {}
                Block::PageBreak | Block::SoftBreak => {
                    // The break that opens a section belongs to the previous one.
                    if !current.blocks.is_empty() || !current.first {
                        parts.push(std::mem::replace(
                            &mut current,
                            Part {
                                section,
                                first: false,
                                blocks: Vec::new(),
                            },
                        ));
                    }
                }
                block => current.blocks.push(block),
            }
        }
        parts.push(current);
    }
    parts.retain(|p| !is_blank(&p.blocks));

    let has = |blocks: &[Block], test: fn(Role) -> bool| {
        blocks
            .iter()
            .any(|b| matches!(b, Block::Par(p) if test(p.role)))
    };
    let heading = |r: Role| matches!(r, Role::Heading(_));
    let contents = parts
        .iter()
        .any(|p| has(&p.blocks, |r| r == Role::Contents));
    // A sample text, unlike a cover or a last page, has headings or is long.
    let special = |p: &Part| {
        !has(&p.blocks, heading)
            && !has(&p.blocks, |r| r == Role::Contents)
            && plain(&p.blocks).chars().count() < 1500
    };
    let decorated = |p: &Part| {
        has(&p.blocks, |r| r == Role::Title) || p.blocks.iter().any(has_drawing) || {
            let s = &model.sections[p.section];
            s.first.is_some() || s.valign != "top"
        }
    };
    // Title written above the table of contents.
    let contents_title = parts.iter().find_map(|p| {
        let toc = p
            .blocks
            .iter()
            .position(|b| matches!(b, Block::Par(p) if p.role == Role::Contents))?;
        let par = p.blocks[..toc].iter().rev().find_map(|b| match b {
            Block::Par(p) if !par_text(p).is_empty() => Some(p),
            _ => None,
        })?;
        let text = par.runs.iter().find_map(|r| match r {
            Run::Text(_, s) => Some(s.clone()),
            _ => None,
        })?;
        let look = Heading {
            text,
            par: par.style.clone(),
        };
        Some((par_text(par), look))
    });
    let cover =
        (parts.len() > 1 && special(&parts[0]) && (decorated(&parts[0]) || parts.len() > 2))
            .then(|| parts.remove(0));
    let last = (parts.len() > 1 && parts.last().is_some_and(special))
        .then(|| parts.pop())
        .flatten();

    let body = parts
        .first()
        .map_or(model.sections.len().saturating_sub(1), |p| p.section);
    let sample: Vec<Block> = parts.iter().flat_map(|p| p.blocks.clone()).collect();
    if let Some((text, par)) = body_style(&sample) {
        model.text = text;
        model.par = par;
    }
    let mut notes = Vec::new();
    let sheet = |part: Part| {
        let s = &model.sections[part.section];
        let (header, footer) = match &s.first {
            Some(first) if part.first => first.clone(),
            _ => (s.header.clone(), s.footer.clone()),
        };
        Sheet {
            page: s.page.clone(),
            header,
            footer,
            blocks: part.blocks,
            valign: if s.valign.is_empty() { "top" } else { s.valign },
        }
    };
    let mut cover = cover.map(sheet);
    let last = last.map(sheet);
    let section = model.sections.get(body).cloned().unwrap_or_default();
    let mut page = section.page.clone();
    if page.width == 0.0 {
        page = Page {
            width: 595.3,
            height: 841.9,
            margins: [72.0; 4],
            header: 36.0,
            footer: 36.0,
        };
    }
    // The first page of the documents is only like the one of the model when
    // this one is not the cover.
    let bands = (section.header, section.footer);
    let mut first = section.first.filter(|f| cover.is_none() && *f != bands);
    let mut even = section.even.filter(|e| *e != bands);
    // A tall header or footer pushes the text.
    let push = |margins: &mut [f64; 4], (header, footer): &Bands| {
        margins[0] = margins[0].max(page.header + height(header));
        margins[2] = margins[2].max(page.footer + height(footer));
    };
    let mut margins = page.margins;
    push(&mut margins, &bands);
    even.iter().for_each(|e| push(&mut margins, e));
    let usual = margins;
    first.iter().for_each(|f| push(&mut margins, f));
    if margins != usual {
        notes.push(
            "the first page of the model has a taller header or footer: all the pages leave room \
             for it, see page.margins in template.yaml"
                .to_string(),
        );
    }
    page.margins = margins;

    let mut titles: Vec<String> = model.title.iter().cloned().collect();
    let mut subtitle = None;
    if let Some(sheet) = &mut cover {
        subtitle = fill_fields(sheet, model, &mut titles, &mut notes);
    }
    let mut bands = bands;
    if let (None, Some(body)) = (&cover, parts.first()) {
        // Letters often hold their logo in a frame of the first page.
        let in_margin = |p: &&Placed| {
            let [top, right, bottom, left] = page.margins;
            p.x + p.width <= left + 1.0
                || p.y + p.height <= top + 1.0
                || p.x >= page.width - right - 1.0
                || p.y >= page.height - bottom - 1.0
        };
        let frames = body.blocks.iter().filter_map(|b| match b {
            Block::Placed(p) => Some(p),
            _ => None,
        });
        let frames = frames.filter(in_margin).cloned().map(Block::Placed);
        match (&mut first, &mut even) {
            (Some((header, _)), _) => header.extend(frames),
            (None, Some((header, _))) => {
                let frames: Vec<Block> = frames.collect();
                header.extend(frames.iter().cloned());
                bands.0.extend(frames);
            }
            _ => bands.0.extend(frames),
        }
    }
    if subtitle.is_none() {
        let value = model.values.iter().find(|(name, _)| name == "subtitle");
        subtitle = value.map(|(_, text)| text.clone());
    }
    let mut pages = Pages {
        page,
        bands,
        first,
        even,
        cover,
        last,
        contents,
        contents_title,
        subtitle,
        notes,
    };
    let bands = [
        Some(&mut pages.bands),
        pages.first.as_mut(),
        pages.even.as_mut(),
    ];
    for blocks in bands.into_iter().flatten().flat_map(|(h, f)| [h, f]) {
        each_par(blocks, &mut |par| {
            if titles.contains(&par_text(par)) {
                set_field(par, "title");
            }
        });
    }
    pages
}

/// Fixes on the page the drawings attached to the lines of a header or footer.
fn pin(blocks: &mut Vec<Block>, page: &Page, header: bool) {
    let mut y = if header {
        page.header
    } else {
        page.height - page.footer - height(blocks)
    };
    let mut fixed = Vec::new();
    for block in blocks.iter_mut() {
        let tall = height(std::slice::from_ref(block));
        if let Block::Par(par) = block {
            par.runs.retain(|run| {
                let Run::Placed(placed) = run else {
                    return true;
                };
                let mut placed = placed.clone();
                placed.x += page.margins[3];
                placed.y += y;
                fixed.push(Block::Placed(placed));
                false
            });
        }
        y += tall;
    }
    blocks.extend(fixed);
}

/// Look of most of the sample text, which is not always the default style.
fn body_style(blocks: &[Block]) -> Option<(TextStyle, ParStyle)> {
    let mut looks: Vec<(TextStyle, ParStyle, usize)> = Vec::new();
    let mut rare = 0;
    for block in blocks {
        let Block::Par(par) = block else { continue };
        let size = par_text(par).chars().count();
        if par.role != Role::Text || size == 0 {
            continue;
        }
        let full = looks.len() == 1000;
        match looks
            .iter_mut()
            .find(|(t, p, _)| *t == par.mark && *p == par.style)
        {
            Some(look) => look.2 += size,
            // Enough to find the one of most of the text.
            None if full => rare += size,
            None => looks.push((par.mark.clone(), par.style.clone(), size)),
        }
    }
    let total = rare + looks.iter().map(|l| l.2).sum::<usize>();
    let (text, par, size) = looks.into_iter().max_by_key(|l| l.2)?;
    (size * 2 > total).then_some((text, par))
}

fn is_blank(blocks: &[Block]) -> bool {
    !blocks.iter().any(|b| match b {
        Block::Par(p) => {
            p.role == Role::Contents
                || p.runs.iter().any(|r| match r {
                    Run::Text(t, _) => !t.trim().is_empty(),
                    Run::Tab | Run::Break => false,
                    _ => true,
                })
        }
        Block::Table(_) | Block::Placed(_) => true,
        _ => false,
    })
}

fn has_drawing(block: &Block) -> bool {
    match block {
        Block::Placed(_) => true,
        Block::Par(p) => p
            .runs
            .iter()
            .any(|r| matches!(r, Run::Placed(_) | Run::Image(_))),
        _ => false,
    }
}

/// Runs `action` on every paragraph, including those of tables and text boxes.
fn each_par(blocks: &mut [Block], action: &mut dyn FnMut(&mut Par)) {
    for block in blocks {
        match block {
            Block::Par(par) => {
                action(par);
                for run in &mut par.runs {
                    if let Run::Placed(placed) = run {
                        each_par(&mut placed.text, action);
                    }
                }
            }
            Block::Table(table) => {
                for cell in table.rows.iter_mut().flatten() {
                    each_par(&mut cell.blocks, action);
                }
            }
            Block::Placed(placed) => each_par(&mut placed.text, action),
            _ => {}
        }
    }
}

fn par_text(par: &Par) -> String {
    let text: String = par
        .runs
        .iter()
        .map(|r| match r {
            Run::Text(t, _) => t.as_str(),
            Run::Break | Run::Tab => " ",
            _ => "",
        })
        .collect();
    text.trim().to_string()
}

/// Replaces the text of a paragraph with a field.
fn set_field(par: &mut Par, name: &str) {
    let style = par.runs.iter().find_map(|r| match r {
        Run::Text(_, s) => Some(s.clone()),
        _ => None,
    });
    par.runs
        .retain(|r| matches!(r, Run::Image(_) | Run::Placed(_)));
    par.runs.push(Run::Field(
        name.to_string(),
        style.unwrap_or_else(|| par.mark.clone()),
    ));
}

/// `23/12/2026`, `2026-12-23`…
fn is_date(text: &str) -> bool {
    let parts: Vec<&str> = text.split(['/', '-', '.']).collect();
    parts.len() == 3
        && text.len() <= 10
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
}

/// `Author: ` when the text is a label followed by a sample name.
fn author_label(text: &str) -> Option<String> {
    let (label, name) = text.split_once(':')?;
    let known = [
        "author",
        "auteur",
        "autor",
        "autore",
        "verfasser",
        "auteurs",
        "rédacteur",
    ];
    let matches = known.contains(&label.trim().to_lowercase().as_str());
    (matches && !name.trim().is_empty()).then(|| format!("{label}: "))
}

/// Replaces the sample texts of the cover with fields. Returns the subtitle.
fn fill_fields(
    sheet: &mut Sheet,
    model: &Model,
    titles: &mut Vec<String>,
    notes: &mut Vec<String>,
) -> Option<String> {
    let mut has_title = false;
    let mut subtitle = None;
    let mut largest: f64 = 0.0;
    each_par(&mut sheet.blocks, &mut |par| {
        has_title |= par.role == Role::Title && !par_text(par).is_empty();
        has_title |= par
            .runs
            .iter()
            .any(|r| matches!(r, Run::Field(n, _) if n == "title"));
        for run in &par.runs {
            if let Run::Text(t, s) = run {
                if !t.trim().is_empty() {
                    largest = largest.max(s.size.unwrap_or(0.0));
                }
            }
        }
    });
    let mut titled = false;
    each_par(&mut sheet.blocks, &mut |par| {
        let text = par_text(par);
        let field = par
            .runs
            .iter()
            .any(|r| matches!(r, Run::Field(n, _) if n == "title"));
        titled |= field;
        if text.is_empty() {
            return;
        }
        let size = par
            .runs
            .iter()
            .find_map(|r| match r {
                Run::Text(t, s) if !t.trim().is_empty() => s.size,
                _ => None,
            })
            .unwrap_or(0.0);
        let is_title = if has_title {
            par.role == Role::Title && !field
        } else {
            // No title style: the largest text is the title.
            largest >= 16.0 && size == largest && Some(&text) != model.organization.as_ref()
        };
        if is_title || Some(&text) == model.title.as_ref() {
            if titled {
                // A title written on several lines is one field.
                par.runs.clear();
            } else {
                titled = true;
                titles.push(text.clone());
                if !has_title {
                    notes.push(format!(
                        "cover: \"{}\" is now the title of each document",
                        clean(&text)
                    ));
                }
                set_field(par, "title");
            }
        } else if par.role == Role::Subtitle && subtitle.is_none() {
            subtitle = Some(text);
            set_field(par, "subtitle");
        } else if Some(&text) == model.author.as_ref() {
            set_field(par, "author");
        } else if let Some(label) = author_label(&text) {
            let style = par.mark.clone();
            set_field(par, "author");
            let at = par.runs.len() - 1;
            par.runs.insert(at, Run::Text(label, style));
        } else if is_date(&text) {
            set_field(par, "date");
        }
    });
    if !titled {
        notes.push(
            "cover: no title found, write \\$title\\$ where it goes in cover.typ".to_string(),
        );
    }
    subtitle
}

pub(super) fn pt(value: f64) -> String {
    // Longer than any page: a damaged value.
    let value = if value.is_nan() {
        0.0
    } else {
        value.clamp(-1e5, 1e5)
    };
    let text = format!("{value:.2}");
    format!("{}pt", text.trim_end_matches('0').trim_end_matches('.'))
}

fn color(value: &str) -> String {
    format!("rgb(\"{value}\")")
}

fn stroke(stroke: &Stroke) -> String {
    match stroke {
        Some((width, c)) => format!("{} + {}", pt(*width), color(c)),
        None => "none".to_string(),
    }
}

/// The font, then those that replace it where it is not installed.
fn with_fallback(font: &str) -> Vec<String> {
    let mut fonts = vec![font.to_string()];
    fonts.extend(substitute(font).map(str::to_string));
    let name = font.to_lowercase();
    let serif = [
        "times",
        "georgia",
        "cambria",
        "garamond",
        "serif",
        "roman",
        "book",
        "palatino",
        "baskerville",
        "constantia",
        "courier",
        "mono",
        "consolas",
    ];
    let sans = name.contains("sans") || !serif.iter().any(|s| name.contains(s));
    if fonts.len() == 1 && sans {
        // Shipped with md2pdf.
        fonts.push("IBM Plex Sans".to_string());
    }
    fonts.dedup();
    fonts
}

fn font_list(font: &str) -> String {
    let fonts = with_fallback(font);
    let names: Vec<String> = fonts
        .iter()
        .map(|f| format!("\"{}\"", escape_string(f)))
        .collect();
    match &names[..] {
        [one] => one.clone(),
        _ => format!("({})", names.join(", ")),
    }
}

/// Text settings of `style` that differ from `base`.
fn look(style: &TextStyle, base: &TextStyle) -> Vec<String> {
    let mut out = Vec::new();
    if style.font != base.font {
        if let Some(font) = &style.font {
            out.push(format!("font: {}", font_list(font)));
        }
    }
    if style.size != base.size {
        if let Some(size) = style.size {
            out.push(format!("size: {}", pt(size)));
        }
    }
    if style.color != base.color {
        let value = style.color.as_deref().unwrap_or("#000000");
        out.push(format!("fill: {}", color(value)));
    }
    let set = |v: Option<bool>| v == Some(true);
    if set(style.bold) != set(base.bold) {
        let weight = if set(style.bold) { "bold" } else { "regular" };
        out.push(format!("weight: \"{weight}\""));
    }
    if set(style.italic) != set(base.italic) {
        let italic = if set(style.italic) {
            "italic"
        } else {
            "normal"
        };
        out.push(format!("style: \"{italic}\""));
    }
    out
}

/// Gradient stops as Typst wants them: in order, from 0 to 1.
fn ordered(stops: &[(String, f64)]) -> Vec<(String, f64)> {
    let mut stops: Vec<_> = (stops.iter())
        .map(|(c, at)| (c.clone(), at.clamp(0.0, 1.0)))
        .collect();
    stops.sort_by(|a, b| a.1.total_cmp(&b.1));
    if let [first, .., last] = &mut stops[..] {
        (first.1, last.1) = (0.0, 1.0);
    }
    stops
}

/// Adds markup after another one. After a call, `(`, `[`, `.` and `;` would be
/// read as code. The others would make a sign with the end of the text before, as
/// `-1`, `-?` and `...` do, or a list, as `1.` does.
fn append(out: &mut String, piece: &str) {
    let first = piece.chars().next().unwrap_or(' ');
    let joined = match out.chars().next_back() {
        Some(']' | ')') => matches!(first, '(' | '[' | '.' | ';'),
        Some('-') => first == '?' || first.is_numeric(),
        Some(last) => first == '.' && (last == '.' || last.is_ascii_digit()),
        None => false,
    };
    if joined {
        out.push('\\');
    }
    out.push_str(piece);
}

struct Writer {
    base: TextStyle,
    /// Height of a line above and below the baseline, for a size of 1.
    line: (f64, f64),
    /// Page of the body.
    page: Page,
    /// In the text, where a reader of the PDF finds each image. Headers, footers
    /// and backgrounds are only decoration.
    in_text: bool,
}

impl Writer {
    fn file(&self, body: &str) -> String {
        let mut settings = look(&self.base, &TextStyle::default());
        // The defaults do not depend on the settings of the document.
        if self.base.color.is_none() {
            settings.push("fill: black".to_string());
        }
        let (top, bottom) = self.line;
        settings.push(format!("top-edge: {top:.3}em"));
        settings.push(format!("bottom-edge: -{bottom:.3}em"));
        format!(
            "{FOLDER_NOTE}#import \"/@templates/report/office.typ\": *\n\n\
             #let page(meta) = {{\n  show: layout.with({})\n  [\n{}  ]\n}}\n",
            settings.join(", "),
            indent(body, 4)
        )
    }

    /// File whose content depends on the page when the first one or the even
    /// ones have their own header and footer.
    fn by_page(&self, pages: &Pages, content: impl Fn(&Bands) -> Option<String>) -> Option<String> {
        let usual = content(&pages.bands);
        let first = pages.first.as_ref().map(&content);
        let even = pages.even.as_ref().map(&content);
        let first = first.filter(|own| *own != usual);
        let even = even.filter(|own| *own != usual);
        let all = [Some(&usual), first.as_ref(), even.as_ref()];
        if all.into_iter().flatten().all(Option::is_none) {
            return None;
        }
        let block = |body: Option<String>| format!("[\n{}]", indent(&body.unwrap_or_default(), 2));
        let mut out = String::new();
        if let Some(body) = first {
            let _ = write!(out, "if here().page() == 1 {} else ", block(body));
        }
        if let Some(body) = even {
            // `page` is the function of the file.
            let test = "calc.even(counter(std.page).get().first())";
            let _ = write!(out, "if {test} {} else ", block(body));
        }
        if out.is_empty() {
            return usual.map(|body| self.file(&body));
        }
        Some(self.file(&format!("#context {out}{}\n", block(usual))))
    }

    /// Elements at a fixed place on the page.
    fn fixed(&self, parts: &[&[Block]], page: &Page) -> Option<String> {
        let mut out = String::new();
        for part in parts {
            let mut drawings: Vec<&Placed> = part
                .iter()
                .filter_map(|block| match block {
                    Block::Placed(placed) => Some(placed),
                    _ => None,
                })
                .collect();
            drawings.sort_by_key(|placed| placed.order);
            for placed in drawings {
                out.push_str(&self.on_page(placed, page));
            }
        }
        (!out.is_empty()).then_some(out)
    }

    fn sheet_background(&self, sheet: &Sheet) -> Option<String> {
        let parts: [&[Block]; 3] = [&sheet.header, &sheet.footer, &sheet.blocks];
        self.fixed(&parts, &sheet.page).map(|body| self.file(&body))
    }

    /// Element drawn from the nearest edges, so that it also suits landscape
    /// pages.
    fn on_page(&self, placed: &Placed, page: &Page) -> String {
        let axis = |start: f64, size: f64, total: f64, names: [&'static str; 2]| {
            if size >= total * 0.97 && start.abs() < total * 0.03 {
                (names[0], 0.0, "100%".to_string())
            } else if start + size / 2.0 > total / 2.0 + 1.0 {
                (names[1], start + size - total, pt(size))
            } else {
                (names[0], start, pt(size))
            }
        };
        let (h, dx, width) = axis(placed.x, placed.width, page.width, ["left", "right"]);
        let (v, dy, height) = axis(placed.y, placed.height, page.height, ["top", "bottom"]);
        format!(
            "#place({v} + {h}, dx: {}, dy: {}, {})\n",
            pt(dx),
            pt(dy),
            self.shape(placed, &width, &height)
        )
    }

    fn shape(&self, placed: &Placed, width: &str, height: &str) -> String {
        let fill = match &placed.fill {
            Some(Fill::Color(c)) => color(c),
            Some(Fill::Gradient(angle, stops)) => {
                let stops: Vec<String> = ordered(stops)
                    .iter()
                    .map(|(c, at)| format!("({}, {:.0}%)", color(c), at * 100.0))
                    .collect();
                format!("gradient.linear({}, angle: {angle}deg)", stops.join(", "))
            }
            None => "none".to_string(),
        };
        let paint = format!("fill: {fill}, stroke: {}", stroke(&placed.stroke));
        let size = format!("width: {width}, height: {height}");
        let text = if placed.text.is_empty() {
            String::new()
        } else {
            format!(
                ", align({}, [\n{}])",
                placed.valign,
                indent(&self.blocks(&placed.text), 2)
            )
        };
        let [top, right, bottom, left] = placed.inset;
        let inset = if text.is_empty() {
            "inset: 0pt".to_string()
        } else {
            format!(
                "inset: (top: {}, right: {}, bottom: {}, left: {})",
                pt(top),
                pt(right),
                pt(bottom),
                pt(left)
            )
        };
        let shape = match &placed.shape {
            Shape::Image(i) if text.is_empty() => self.image(i, width, height),
            Shape::Image(i) => format!(
                "block({size}, {{ place({}); block({size}, {inset}{text}) }})",
                self.image(i, width, height)
            ),
            Shape::Rect => format!("rect({size}, {paint}, {inset}{text})"),
            Shape::Round(radius) => {
                format!(
                    "rect({size}, radius: {}, {paint}, {inset}{text})",
                    pt(*radius)
                )
            }
            Shape::Ellipse if text.is_empty() => format!("ellipse({size}, {paint})"),
            Shape::Ellipse => format!(
                "block({size}, {{ place(ellipse({size}, {paint})); block({size}, {inset}{text}) }})"
            ),
            Shape::Path(segments) => {
                let point = |p: &(f64, f64)| {
                    format!("({}, {})", pt(p.0 * placed.width), pt(p.1 * placed.height))
                };
                let steps: Vec<String> = segments
                    .iter()
                    .map(|s| match s {
                        Segment::Move(p) => format!("curve.move({})", point(p)),
                        Segment::Line(p) => format!("curve.line({})", point(p)),
                        Segment::Cubic(a, b, c) => {
                            format!("curve.cubic({}, {}, {})", point(a), point(b), point(c))
                        }
                        Segment::Close => "curve.close()".to_string(),
                    })
                    .collect();
                format!(
                    "block({size}, {{\n  place(curve({paint},\n    {},\n  ))\n  block({size}, {inset}{text})\n}})",
                    steps.join(",\n    ")
                )
            }
        };
        if placed.rotation == 0.0 {
            shape
        } else {
            format!("rotate({}deg, {shape})", placed.rotation)
        }
    }

    /// Header or footer, in the whole margin.
    fn band(&self, pages: &Pages, header: bool) -> Option<String> {
        self.by_page(pages, |(top, bottom)| {
            let blocks = if header { top } else { bottom };
            let flow: Vec<Block> = blocks
                .iter()
                .filter(|b| !matches!(b, Block::Placed(_)))
                .cloned()
                .collect();
            if is_blank(&flow) {
                return None;
            }
            let side = if header {
                format!("top: {}", pt(self.page.header))
            } else {
                format!("bottom: {}", pt(self.page.footer))
            };
            let body = indent(&self.blocks(&flow), 2);
            Some(format!("#pad({side})[\n{body}]\n"))
        })
    }

    /// Cover or last page. The content never flows onto a second page.
    fn sheet(&self, sheet: &Sheet) -> String {
        let writer = Writer {
            base: self.base.clone(),
            page: self.page.clone(),
            in_text: true,
            ..*self
        };
        writer.sheet_text(sheet)
    }

    fn sheet_text(&self, sheet: &Sheet) -> String {
        let page = &sheet.page;
        let mut out = String::new();
        for (blocks, header) in [(&sheet.header, true), (&sheet.footer, false)] {
            let flow = self.blocks(blocks);
            if is_blank(
                &blocks
                    .iter()
                    .filter(|b| !matches!(b, Block::Placed(_)))
                    .cloned()
                    .collect::<Vec<_>>(),
            ) {
                continue;
            }
            let (side, dy) = if header {
                ("top", page.header - page.margins[0])
            } else {
                ("bottom", page.margins[2] - page.footer)
            };
            let _ = write!(
                out,
                "#place({side} + left, dy: {}, block(width: 100%)[\n{}])\n",
                pt(dy),
                indent(&flow, 2)
            );
        }
        let mut blocks = &sheet.blocks[..];
        // Empty lines at the end only fill the page.
        while let [rest @ .., Block::Par(par)] = blocks {
            if !par.runs.iter().all(|r| matches!(r, Run::Break | Run::Tab)) {
                break;
            }
            blocks = rest;
        }
        let _ = write!(
            out,
            "#block(width: 100%, height: 100%, align({}, [\n{}]))\n",
            sheet.valign,
            indent(&self.blocks(blocks), 2)
        );
        self.file(&out)
    }

    fn blocks(&self, blocks: &[Block]) -> String {
        let mut parts: Vec<(String, usize)> = Vec::new();
        for block in blocks {
            let mut part = String::new();
            match block {
                Block::Par(par) => self.paragraph(par, &mut part),
                Block::Table(table) => self.table(table, &mut part),
                _ => {}
            }
            // A line about information that the document does not give is left out.
            let text = plain(std::slice::from_ref(block));
            let fields = crate::pages::fields(&text);
            let always = |name: &&str| name == &"title" || crate::pages::COMPUTED.contains(name);
            if !fields.is_empty() && !fields.iter().any(always) && !part.contains("image(") {
                let names: Vec<String> = fields.iter().map(|name| quoted(name)).collect();
                part = format!("#if-set(meta, {})[{}]\n", names.join(", "), part.trim_end());
            }
            match parts.last_mut() {
                // Empty lines are often used to place a text on the page.
                Some((last, count)) if *last == part && part.ends_with("[~]\n") => *count += 1,
                _ => parts.push((part, 1)),
            }
        }
        parts
            .into_iter()
            .map(|(part, count)| match count {
                1 => part,
                _ => format!("#repeated({count})[{}]\n", part.trim_end()),
            })
            .collect()
    }

    fn paragraph(&self, par: &Par, out: &mut String) {
        for run in &par.runs {
            if let Run::Placed(placed) = run {
                let _ = writeln!(
                    out,
                    "#place(dx: {}, dy: {}, {})",
                    pt(placed.x),
                    pt(placed.y),
                    self.shape(placed, &pt(placed.width), &pt(placed.height))
                );
            }
        }
        // The look of the first text is the one of the paragraph.
        let main = par
            .runs
            .iter()
            .find_map(|r| match r {
                Run::Text(t, s) if !t.trim().is_empty() => Some(s),
                Run::Field(_, s) => Some(s),
                _ => None,
            })
            .unwrap_or(&par.mark);
        let style = &par.style;
        let mut options = Vec::new();
        match style.align {
            Some(Align::Center) => options.push("align: center".to_string()),
            Some(Align::Right) => options.push("align: right".to_string()),
            _ => {}
        }
        let mut length = |name: &str, value: Option<f64>| {
            if let Some(v) = value.filter(|v| v.abs() > 0.01) {
                options.push(format!("{name}: {}", pt(v)));
            }
        };
        length("above", style.above);
        length("below", style.below);
        length("left", style.left);
        length("right", style.right);
        length("top", style.rule_above.as_ref().and(style.gap_above));
        length("bottom", style.rule_below.as_ref().and(style.gap_below));
        match style.line {
            Some(Line::Times(n)) if (n - 1.0).abs() > 0.001 => {
                options.push(format!("line: {}", (n * 1000.0).round() / 1000.0))
            }
            // A line that holds an image grows with it.
            Some(Line::Exact(h)) if !par.runs.iter().any(|r| matches!(r, Run::Image(_))) => {
                options.push(format!("line: {}", pt(h)))
            }
            _ => {}
        }
        if let Some(fill) = &style.fill {
            options.push(format!("fill: {}", color(fill)));
        }
        if style.rule_above.is_some() || style.rule_below.is_some() {
            options.push(format!(
                "stroke: (top: {}, bottom: {})",
                stroke(&style.rule_above),
                stroke(&style.rule_below)
            ));
        }
        let text = look(main, &self.base);
        if !text.is_empty() {
            options.push(format!("look: ({},)", text.join(", ")));
        }
        let options = if options.is_empty() {
            String::new()
        } else {
            format!("({})", options.join(", "))
        };

        let runs: Vec<&Run> = par
            .runs
            .iter()
            .filter(|r| !matches!(r, Run::Placed(_)))
            .collect();
        let parts: Vec<&[&Run]> = runs.split(|r| **r == Run::Tab).collect();
        let mut stops = style.tabs.clone();
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Stops close to each other are the same one, adjusted by hand.
        stops.dedup_by(|a, b| a.0 - b.0 < 20.0 && a.1 == b.1);
        let zoned = stops
            .iter()
            .any(|(_, a)| matches!(a, Align::Center | Align::Right));
        let body = if parts.len() > 1 && zoned {
            let mut zones = [String::new(), String::new(), String::new()];
            for (i, part) in parts.iter().enumerate() {
                let stop = i.checked_sub(1).and_then(|i| stops.get(i));
                let zone = match (i, stop) {
                    (0, _) => 0,
                    (_, Some((_, Align::Center))) => 1,
                    (_, Some((_, Align::Left))) => 0,
                    _ => 2,
                };
                append(&mut zones[zone], &self.runs(part, main));
            }
            let [left, center, right] = zones;
            format!("#zones[{left}][{center}][{right}]")
        } else {
            let mut texts = String::new();
            for (i, part) in parts.iter().enumerate() {
                if i > 0 {
                    texts.push_str("#h(2em)");
                }
                append(&mut texts, &self.runs(part, main));
            }
            texts
        };
        let body = if body.trim().is_empty() { "~" } else { &body };
        let _ = writeln!(out, "#paragraph{options}[{body}]");
    }

    fn runs(&self, runs: &[&Run], main: &TextStyle) -> String {
        let mut out = String::new();
        let mut i = 0;
        while i < runs.len() {
            let (text, style) = match runs[i] {
                Run::Text(t, s) => {
                    // Office suites cut a sentence into many pieces.
                    let mut text = t.clone();
                    while let Some(Run::Text(t, next)) = runs.get(i + 1) {
                        if next != s {
                            break;
                        }
                        text.push_str(t);
                        i += 1;
                    }
                    let caps = s.caps == Some(true);
                    let text = if caps { text.to_uppercase() } else { text };
                    (escape_text(&clean(&text)), s)
                }
                Run::Field(name, s) => {
                    let field = format!("\\${name}\\$");
                    let caps = s.caps == Some(true);
                    (
                        if caps {
                            format!("#upper[{field}]")
                        } else {
                            field
                        },
                        s,
                    )
                }
                Run::Image(img) => {
                    out.push_str(&format!(
                        "#box({})",
                        self.image(img, &pt(img.width), &pt(img.height))
                    ));
                    i += 1;
                    continue;
                }
                Run::Break => {
                    out.push_str("#linebreak()");
                    i += 1;
                    continue;
                }
                _ => {
                    i += 1;
                    continue;
                }
            };
            i += 1;
            let mut piece = text;
            if style.underline == Some(true) {
                piece = format!("#underline[{piece}]");
            }
            let options = look(style, main);
            if !options.is_empty() {
                piece = format!("#text({})[{piece}]", options.join(", "));
            }
            append(&mut out, &piece);
        }
        out
    }

    /// In the text, an image needs a description, or to be told apart as a
    /// decoration, for the PDF to be accessible.
    fn image(&self, i: &Image, width: &str, height: &str) -> String {
        match &i.alt {
            Some(alt) if self.in_text => image(i, width, height, Some(alt)),
            None if self.in_text => {
                format!("pdf.artifact({})", image(i, width, height, None))
            }
            _ => image(i, width, height, None),
        }
    }

    fn table(&self, table: &Table, out: &mut String) {
        let total: f64 = table.widths.iter().sum();
        let text = self.page.width - self.page.margins[1] - self.page.margins[3];
        let columns: Vec<String> = table
            .widths
            .iter()
            .map(|w| {
                if total > text * 0.85 {
                    format!("{}fr", w.round().max(1.0))
                } else {
                    pt(*w)
                }
            })
            .collect();
        let count = table.columns();
        let columns = if columns.len() == count {
            format!("({},)", columns.join(", "))
        } else {
            format!("(1fr,) * {count}")
        };
        let _ = writeln!(
            out,
            "#grid(\n  columns: {columns},\n  inset: (x: {}, y: 0pt),",
            pt(table.inset.unwrap_or(5.4))
        );
        for row in &table.rows {
            let mut used = 0;
            for cell in row {
                used += cell.span;
                let mut options = vec![format!("align: {}", cell.valign)];
                if cell.span > 1 {
                    options.push(format!("colspan: {}", cell.span));
                }
                if let Some(fill) = &cell.fill {
                    options.push(format!("fill: {}", color(fill)));
                }
                if cell.strokes.iter().any(Option::is_some) {
                    let sides = ["top", "right", "bottom", "left"];
                    let sides: Vec<String> = sides
                        .iter()
                        .zip(&cell.strokes)
                        .filter(|(_, s)| s.is_some())
                        .map(|(name, s)| format!("{name}: {}", stroke(s)))
                        .collect();
                    options.push(format!("stroke: ({})", sides.join(", ")));
                }
                let _ = writeln!(
                    out,
                    "  grid.cell({})[\n{}  ],",
                    options.join(", "),
                    indent(&self.blocks(&cell.blocks), 4)
                );
            }
            for _ in used..count {
                out.push_str("  [],\n");
            }
        }
        out.push_str(")\n");
    }
}

fn image(i: &Image, width: &str, height: &str, alt: Option<&str>) -> String {
    let [l, t, r, b] = i.crop;
    let alt = alt.map_or(String::new(), |alt| {
        format!(", alt: \"{}\"", escape_string(&clean(alt)))
    });
    // Nothing is left of an image cropped too much: the values are wrong.
    let mut out = if i.crop == [0.0; 4] || l + r > 0.99 || t + b > 0.99 {
        format!(
            "image(\"{}\", width: {width}, height: {height}, fit: \"stretch\"{alt})",
            i.file
        )
    } else if alt.is_empty() {
        format!(
            "cropped(read(\"{}\", encoding: none), {}, {}, ({l:.4}, {t:.4}, {r:.4}, {b:.4}))",
            i.file,
            pt(i.width),
            pt(i.height)
        )
    } else {
        // `cropped` takes no description.
        let (w, h) = (i.width / (1.0 - l - r), i.height / (1.0 - t - b));
        format!(
            "box(width: {}, height: {}, clip: true, place(dx: {}, dy: {}, \
             image(\"{}\", width: {}, height: {}, fit: \"stretch\"{alt})))",
            pt(i.width),
            pt(i.height),
            pt(-l * w),
            pt(-t * h),
            i.file,
            pt(w),
            pt(h)
        )
    };
    if i.flip != (false, false) {
        let side = |flip| if flip { "-100%" } else { "100%" };
        out = format!("scale(x: {}, y: {}, {out})", side(i.flip.0), side(i.flip.1));
    }
    if i.fade > 0.0 {
        out = format!("faded({:.0}%, {out})", i.fade.min(1.0) * 100.0);
    }
    out
}

fn indent(text: &str, by: usize) -> String {
    text.lines()
        .map(|l| format!("{}{l}\n", " ".repeat(by)))
        .collect()
}

pub(super) fn quoted(text: &str) -> String {
    let text = clean(text);
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

const FORMATS: &[(&str, f64, f64)] = &[
    ("a4", 595.3, 841.9),
    ("letter", 612.0, 792.0),
    ("legal", 612.0, 1008.0),
    ("a3", 841.9, 1190.6),
    ("a5", 419.5, 595.3),
    ("a6", 297.6, 419.5),
    ("iso-b5", 498.9, 708.7),
    ("jis-b5", 515.9, 728.5),
    ("us-executive", 522.0, 756.0),
    ("us-tabloid", 792.0, 1224.0),
];

/// Fonts used by the text and the headings.
fn fonts(model: &Model) -> Vec<String> {
    let mut fonts: Vec<String> = model.text.font.iter().cloned().collect();
    for heading in &model.headings {
        if let Some(font) = heading.text.font.as_ref().filter(|f| !fonts.contains(f)) {
            fonts.push(font.clone());
        }
    }
    fonts
}

fn font_setting(font: &str) -> String {
    let names: Vec<String> = with_fallback(font).iter().map(|f| quoted(f)).collect();
    match &names[..] {
        [one] => one.clone(),
        _ => format!("[{}]", names.join(", ")),
    }
}

/// Image of the header, or first small image of the cover.
fn logo(pages: &Pages) -> Option<String> {
    fn search(blocks: &[Block], limit: f64) -> Option<String> {
        blocks.iter().find_map(|b| match b {
            Block::Par(p) => p.runs.iter().find_map(|r| match r {
                Run::Image(i) if i.width < limit => Some(i.file.clone()),
                Run::Placed(p) => placed(p, limit),
                _ => None,
            }),
            Block::Table(t) => t
                .rows
                .iter()
                .flatten()
                .find_map(|c| search(&c.blocks, limit)),
            Block::Placed(p) => placed(p, limit),
            _ => None,
        })
    }
    fn placed(p: &Placed, limit: f64) -> Option<String> {
        match &p.shape {
            Shape::Image(i) if p.width < limit => Some(i.file.clone()),
            _ => search(&p.text, limit),
        }
    }
    let limit = pages.page.width * 0.5;
    let bands = [Some(&pages.bands), pages.first.as_ref()];
    let mut bands = bands.into_iter().flatten();
    bands
        .find_map(|(header, footer)| search(header, limit).or_else(|| search(footer, limit)))
        .or_else(|| {
            let cover = pages.cover.as_ref()?;
            search(&cover.header, limit).or_else(|| search(&cover.blocks, limit))
        })
}

/// Settings of a heading level. `pitch` is the height of a line of text.
fn heading_look(heading: &Heading, model: &Model, pitch: f64) -> String {
    let text = &heading.text;
    let body = model.text.size.unwrap_or(11.0);
    let size = text.size.unwrap_or(body);
    let mut parts = Vec::new();
    if text.font != model.text.font {
        if let Some(font) = &text.font {
            parts.push(format!("font: {}", font_setting(font)));
        }
    }
    parts.push(format!("size: {}", pt(size)));
    parts.push(format!(
        "color: {}",
        quoted(text.color.as_deref().unwrap_or("#000000"))
    ));
    parts.push(format!("bold: {}", text.bold == Some(true)));
    for (name, value) in [
        ("italic", text.italic),
        ("underline", text.underline),
        ("uppercase", text.caps),
    ] {
        if value == Some(true) {
            parts.push(format!("{name}: true"));
        }
    }
    match heading.par.align {
        Some(Align::Center) => parts.push("align: center".to_string()),
        Some(Align::Right) => parts.push("align: right".to_string()),
        _ => {}
    }
    // Office suites measure spaces between lines, Typst between letters: from
    // the baseline to the top of the capitals.
    let before = heading.par.above.unwrap_or(0.0);
    let after = model.par.below.unwrap_or(0.0);
    let above = if model.adds_spaces {
        before + after
    } else {
        before.max(after)
    };
    parts.push(format!("above: {}", pt(above + 0.25 * body + 0.3 * size)));
    let below = heading.par.below.unwrap_or(0.0);
    parts.push(format!(
        "below: {}",
        pt(below + 0.25 * size + (pitch - 0.92 * body).max(0.0))
    ));
    parts.join(", ")
}

fn settings(
    model: &Model,
    pages: &Pages,
    parts: &Parts,
    line_height: (f64, f64),
    notes: &mut Vec<String>,
) -> String {
    let mut out = String::from(
        "# md2pdf template created from an office document. Every setting can be changed\n\
         # here, or in the header of a document. docs/templates.md, in the\n\
         # repository of md2pdf, lists them all.\n\n",
    );
    let mut line = |key: &str, value: String| {
        let _ = writeln!(out, "{key}: {value}");
    };
    if let Some(name) = &model.organization {
        line("organization", quoted(name));
    }
    let not_dark = |c: &&String| !matches!(c.as_str(), "#000000" | "#ffffff");
    let main = model
        .headings
        .iter()
        .filter_map(|h| h.text.color.as_ref())
        .find(not_dark)
        .or(model.table.header_fill.as_ref().filter(not_dark));
    line("color", quoted(main.map_or("#000000", String::as_str)));
    if let Some(file) = logo(pages) {
        line("logo", file);
    }
    line("sidebar", "false".to_string());
    line("toc", pages.contents.to_string());
    if let Some((text, look)) = &pages.contents_title {
        let lang = model.lang.as_deref().unwrap_or("en");
        let lang = lang.split('-').next().unwrap_or("en");
        line("toc-title", format!("{{ {lang}: {} }}", quoted(text)));
        let size = model.text.size.unwrap_or(11.0);
        line(
            "toc-style",
            format!("{{ {} }}", heading_look(look, model, size * 1.2)),
        );
    }
    if let Some((_, text)) = model.values.iter().find(|(name, _)| name == "confidential") {
        line("confidential", quoted(text));
    }
    if let Some(text) = &model.watermark {
        line("watermark", quoted(text));
    }
    if let Some(text) = &pages.subtitle {
        line("subtitle", quoted(text));
    }
    line(
        "# lang",
        format!(
            "{}   # detected from each document when not set",
            model.lang.as_deref().unwrap_or("en")
        ),
    );

    out.push_str("\n# Text\n");
    let mut line = |key: &str, value: String| {
        let _ = writeln!(out, "{key}: {value}");
    };
    if let Some(font) = &model.text.font {
        line("font", font_setting(font));
    }
    let size = model.text.size.unwrap_or(11.0);
    line("font-size", pt(size));
    if let Some(c) = &model.text.color {
        line("text-color", quoted(c));
    }
    let lines = match model.par.line {
        Some(Line::Times(n)) => n,
        Some(Line::Exact(h)) => h / (size * 1.2),
        None => 1.0,
    };
    // The setting counts lines 1.2 times as high as the text.
    let pitch = lines * (line_height.0 + line_height.1);
    line(
        "line-spacing",
        format!("{:.2}", (pitch / 1.2).clamp(0.8, 3.0)),
    );
    line(
        "paragraph-spacing",
        // Without space in the model, paragraphs still need to be told apart.
        pt((model.par.below.unwrap_or(0.0) + model.par.above.unwrap_or(0.0)).max(0.4 * size)),
    );
    if model.par.align == Some(Align::Justify) {
        line("justify", "true".to_string());
    }

    out.push_str("\n# Headings\n");
    if let Some(pattern) = &model.numbering {
        let _ = writeln!(out, "numbering: {}", quoted(pattern));
    }
    out.push_str("headings:\n  underline: false\n");
    for (i, heading) in model.headings.iter().enumerate() {
        let look = heading_look(heading, model, pitch * size);
        let _ = writeln!(out, "  level-{}: {{ {look} }}", i + 1);
    }
    if let (None, Some(title)) = (&pages.cover, &model.title_style) {
        let look = heading_look(title, model, pitch * size);
        let _ = writeln!(out, "title-style: {{ {look} }}");
    }

    let lists = lists::setting([&model.lists[0], &model.lists[1]], &model.text);
    if let Some(lines) = lists.filter(|lines| !lines.is_empty()) {
        let _ = write!(out, "\n# Lists: docs/lists.md\nlists:\n{lines}");
    }

    let table = &model.table;
    if *table != Default::default() {
        out.push_str("\n# Tables\ntable:\n");
        if let Some(c) = &table.header_fill {
            let _ = writeln!(out, "  header-color: {}", quoted(c));
        }
        if let Some(c) = &table.header_text {
            let _ = writeln!(out, "  header-text-color: {}", quoted(c));
        }
        match &table.border {
            Some((width, c)) => {
                let _ = writeln!(
                    out,
                    "  border: {}\n  border-width: {}",
                    quoted(c),
                    pt(*width)
                );
            }
            None => out.push_str("  border: false\n"),
        }
    }

    let page = &pages.page;
    let (format, off) = FORMATS
        .iter()
        .map(|(name, w, h)| (*name, (w - page.width).abs() + (h - page.height).abs()))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap_or(("a4", 0.0));
    if off > 6.0 {
        notes.push(format!(
            "the page size of the model ({} x {}) is replaced with {format}",
            pt(page.width),
            pt(page.height)
        ));
    }
    let margins = |page: &Page| {
        let [top, right, bottom, left] = page.margins.map(pt);
        format!("{{ top: {top}, right: {right}, bottom: {bottom}, left: {left} }}")
    };
    let _ = write!(
        out,
        "\n# Page\npage:\n  format: {format}\n  margins: {}\n",
        margins(page)
    );
    if parts.background {
        out.push_str("  background: background.typ\n  background-landscape: background.typ\n");
    }
    out.push_str(
        "\n# Each file keeps the layout of the model. It can be replaced with texts, as in\n\
         # header: { left: $logo$, right: $title$ }\n",
    );
    for (key, found) in [("header", parts.header), ("footer", parts.footer)] {
        let file = if found {
            format!("{key}.typ")
        } else {
            "false".to_string()
        };
        let _ = writeln!(out, "{key}: {file}");
    }
    out.push_str(
        "\n# Cover and last page. They can be replaced with a PDF or a Markdown file, as in\n\
         # cover: cover.pdf\n",
    );
    for (key, found, background, sheet) in [
        ("cover", parts.cover, parts.cover_background, &pages.cover),
        ("last-page", parts.last, parts.last_background, &pages.last),
    ] {
        let Some(sheet) = sheet.as_ref().filter(|_| found) else {
            let _ = writeln!(out, "{key}: false");
            continue;
        };
        let _ = writeln!(out, "{key}:");
        if background {
            let _ = writeln!(out, "  background: {key}-background.typ");
        }
        let _ = writeln!(
            out,
            "  content: {key}.typ\n  align: top left\n  margins: {}",
            margins(&sheet.page)
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spaces_around_headings_follow_the_setting_of_the_model() {
        let spaces = |above: f64, below: f64| ParStyle {
            above: Some(above),
            below: Some(below),
            ..Default::default()
        };
        let heading = Heading {
            par: spaces(8.0, 4.0),
            ..Default::default()
        };
        let mut model = Model {
            par: spaces(0.0, 6.0),
            ..Default::default()
        };
        // 6.05pt: from the lines to the letters, with a size of 11pt.
        assert!(heading_look(&heading, &model, 12.0).contains("above: 14.05pt"));
        model.adds_spaces = true;
        assert!(heading_look(&heading, &model, 12.0).contains("above: 20.05pt"));
    }

    #[test]
    fn texts_put_together_make_no_sign_nor_list() {
        for (out, piece, expected) in [
            ("1", ". a", "1\\. a"),
            ("a.", ".", "a.\\."),
            ("a -", "1", "a -\\1"),
            ("a -", "? b", "a -\\? b"),
            ("#f[a]", "(b)", "#f[a]\\(b)"),
            ("a", ". b", "a. b"),
            ("(a", ")", "(a)"),
            ("", ".", "."),
        ] {
            let mut out = out.to_string();
            append(&mut out, piece);
            assert_eq!(out, expected);
        }
    }

    #[test]
    fn a_failed_import_removes_only_what_it_created() {
        let dir = tempfile::tempdir().unwrap();
        // The second file cannot be written: its folder is a file.
        let model = || Model {
            files: ["a", "a/b"].map(|n| (n.to_string(), vec![1])).to_vec(),
            ..Default::default()
        };
        let folder = dir.path().join("new/deep/brand");
        write(model(), &folder).unwrap_err();
        assert!(!dir.path().join("new").exists());
        assert!(dir.path().exists());
        // A folder that was there stays, with its content.
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("mine"), "x").unwrap();
        write(model(), &folder).unwrap_err();
        assert!(folder.join("mine").exists());
        write(Model::default(), &dir.path().join("other")).unwrap();
        assert!(dir.path().join("other/template.yaml").exists());
    }
}
