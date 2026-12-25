//! What the Word and LibreOffice readers do in the same way.

use super::model::{
    Align, Block, Image, Par, ParStyle, Placed, Point, Run, Segment, Shape, Stroke, Table,
    TableStyle,
};
use super::xml::clean;

/// Paragraph being read. A page break splits it.
#[derive(Default)]
pub struct Inline {
    pub blocks: Vec<Block>,
    pub par: Par,
}

impl Inline {
    pub fn page_break(&mut self, kind: Block) {
        if !self.par.runs.is_empty() {
            let runs = std::mem::take(&mut self.par.runs);
            self.blocks.push(Block::Par(Par {
                runs,
                ..self.par.clone()
            }));
        }
        self.blocks.push(kind);
    }

    /// Adds a shape placed like a character of the text.
    pub fn push_shape(&mut self, shape: Placed) {
        self.par.runs.push(match shape.shape {
            Shape::Image(image) if shape.fill.is_none() => Run::Image(image),
            _ => Run::Placed(shape),
        });
    }
}

/// A style, then those that it is based on, nearest first.
pub fn chain<'s, S>(first: Option<&'s S>, parent: impl Fn(&'s S) -> Option<&'s S>) -> Vec<&'s S> {
    let mut chain = Vec::new();
    let mut next = first;
    while let Some(style) = next {
        chain.push(style);
        // A loop in a damaged file must not hang.
        if chain.len() > 20 {
            break;
        }
        next = parent(style);
    }
    chain
}

/// Work to resolve a style of a chain, for each paragraph that uses it: next to
/// nothing in a real document. `names` are those that the style holds.
pub fn style_work<'s>(par: &ParStyle, names: impl IntoIterator<Item = &'s String>) -> usize {
    let names: usize = names.into_iter().map(String::len).sum();
    1 + names / 64 + par.tabs.len() + par.cleared_tabs.as_ref().map_or(0, Vec::len)
}

/// Line that is drawn, even when it is very thin or its color is automatic.
pub fn line(width: f64, color: Option<String>) -> Stroke {
    Some((
        width.max(0.25),
        color.unwrap_or_else(|| "#000000".to_string()),
    ))
}

pub fn align(value: &str) -> Option<Align> {
    Some(match value {
        "left" | "start" => Align::Left,
        "center" => Align::Center,
        "right" | "end" => Align::Right,
        "both" | "distribute" | "justify" => Align::Justify,
        _ => return None,
    })
}

pub fn valign(value: Option<&str>) -> &'static str {
    match value {
        Some("center" | "ctr" | "middle") => "horizon",
        Some("bottom" | "b") => "bottom",
        _ => "top",
    }
}

/// Whole image, as it is in the file.
pub fn whole_image(file: String, width: f64, height: f64) -> Shape {
    Shape::Image(Image {
        file,
        width,
        height,
        crop: [0.0; 4],
        flip: (false, false),
        fade: 0.0,
        alt: None,
    })
}

/// Longest description of an image, in characters.
const MAX_ALT: usize = 1000;

/// Description of an image, on one line.
pub fn description(text: Option<&str>) -> Option<String> {
    let text: String = clean(text?).trim().chars().take(MAX_ALT).collect();
    (!text.is_empty()).then_some(text)
}

/// Gives the description of a drawing to its first image, unless one of them
/// has its own.
pub fn describe(shapes: &mut [Placed], alt: Option<String>) {
    let images = shapes.iter_mut().filter_map(|s| match &mut s.shape {
        Shape::Image(image) => Some(image),
        _ => None,
    });
    let images: Vec<&mut Image> = images.collect();
    if images.iter().all(|image| image.alt.is_none()) {
        if let Some(first) = images.into_iter().next() {
            first.alt = alt;
        }
    }
}

/// Whether a shape shows something.
pub fn is_drawn(placed: &Placed) -> bool {
    placed.fill.is_some()
        || placed.stroke.is_some()
        || !placed.text.is_empty()
        || matches!(placed.shape, Shape::Image(_))
}

/// Shape known by its name. `side` is the smallest one of its box. LibreOffice
/// has names of its own for some of them.
pub fn known_shape(name: &str, side: f64) -> Option<Shape> {
    let polygon = |points: &[Point]| {
        let mut path = vec![Segment::Move(points[0])];
        path.extend(points[1..].iter().map(|p| Segment::Line(*p)));
        path.push(Segment::Close);
        Shape::Path(path)
    };
    Some(match name {
        "rect" | "rectangle" => Shape::Rect,
        "ellipse" => Shape::Ellipse,
        "roundRect" | "round-rectangle" => Shape::Round(side / 6.0),
        "line" | "straightConnector1" => {
            Shape::Path(vec![Segment::Move((0.0, 0.0)), Segment::Line((1.0, 1.0))])
        }
        "triangle" | "isosceles-triangle" => polygon(&[(0.5, 0.0), (1.0, 1.0), (0.0, 1.0)]),
        "rtTriangle" | "right-triangle" => polygon(&[(0.0, 0.0), (1.0, 1.0), (0.0, 1.0)]),
        "diamond" => polygon(&[(0.5, 0.0), (1.0, 0.5), (0.5, 1.0), (0.0, 0.5)]),
        "homePlate" | "pentagon-right" => {
            polygon(&[(0.0, 0.0), (0.85, 0.0), (1.0, 0.5), (0.85, 1.0), (0.0, 1.0)])
        }
        "parallelogram" => polygon(&[(0.25, 0.0), (1.0, 0.0), (0.75, 1.0), (0.0, 1.0)]),
        _ => return None,
    })
}

/// Look of a table as its first cell shows it. `None` for a table without a
/// second row, which is often there only to place its content.
pub fn table_look(table: &Table) -> Option<TableStyle> {
    let first = table.rows.first().filter(|_| table.rows.len() > 1)?;
    let first = first.first()?;
    let color = first.blocks.iter().find_map(|b| match b {
        Block::Par(par) => par.runs.iter().find_map(|r| match r {
            Run::Text(_, s) => s.color.clone(),
            _ => None,
        }),
        _ => None,
    });
    Some(TableStyle {
        header_fill: first.fill.clone(),
        header_text: color.filter(|_| first.fill.is_some()),
        border: first.strokes.iter().flatten().next().cloned(),
    })
}

/// Whether a table gives the look of those of the template.
pub fn has_look(look: &TableStyle) -> bool {
    look.header_fill.is_some() || look.border.is_some()
}
