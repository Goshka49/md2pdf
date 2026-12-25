//! The SVG being written. Every coordinate received here is already one of the
//! SVG: its origin is the corner of the picture.

use std::cell::Cell;
use std::collections::HashMap;
use std::fmt::Write;
use std::rc::Rc;

use super::geometry::*;

/// Longest side of the view box: two decimals are then enough.
pub const SIDE: f64 = 1000.0;
/// Largest SVG.
const MAX_OUTPUT: usize = 20 << 20;
/// Typst refuses an SVG with too many elements.
const MAX_ELEMENTS: usize = 200_000;
/// Points handled, those of a path drawn twice counted twice.
const MAX_POINTS: usize = 4_000_000;
/// Pixels of all the images.
const MAX_PIXELS: u64 = 25_000_000;
/// Shapes that clip the same element.
const MAX_CLIPS: usize = 12;
/// Drawings used as images in the first one. Four times less in each of them.
const MAX_DRAWINGS: usize = 32;
/// Characters of the texts.
pub const MAX_TEXT: usize = 200_000;

/// What the drawing can still use. Once over, nothing is drawn any more and there
/// is no SVG.
pub struct Budget {
    points: usize,
    pixels: u64,
    elements: usize,
    text: usize,
    drawings: usize,
    pub exceeded: bool,
}

impl Budget {
    /// A drawing held by another one has much less than it.
    fn new(depth: u32) -> Self {
        let share = 8usize.pow(depth);
        Self {
            points: MAX_POINTS / share,
            pixels: MAX_PIXELS / 4u64.pow(depth),
            elements: MAX_ELEMENTS / share,
            text: MAX_TEXT / share,
            drawings: MAX_DRAWINGS / 4usize.pow(depth),
            exceeded: false,
        }
    }

    pub fn points(&mut self, count: usize) -> bool {
        let left = self.points.checked_sub(count);
        self.exceeded |= left.is_none();
        self.points = left.unwrap_or(0);
        !self.exceeded
    }

    pub fn pixels(&mut self, width: usize, height: usize) -> bool {
        let count = (width as u64).saturating_mul(height as u64);
        // Even an image of one pixel takes time.
        let left = self.pixels.checked_sub(count.max(256));
        self.exceeded |= left.is_none();
        self.pixels = left.unwrap_or(0);
        !self.exceeded && count > 0
    }

    /// Whether one more drawing can be held as an image.
    pub fn drawing(&mut self) -> bool {
        let left = self.drawings.checked_sub(1);
        self.drawings = left.unwrap_or(0);
        left.is_some()
    }

    fn element(&mut self) -> bool {
        let left = self.elements.checked_sub(1);
        self.exceeded |= left.is_none();
        self.elements = left.unwrap_or(0);
        !self.exceeded
    }

    pub fn text(&mut self, count: usize) -> bool {
        let left = self.text.checked_sub(count);
        self.exceeded |= left.is_none();
        self.text = left.unwrap_or(0);
        !self.exceeded
    }
}

/// Red, green, blue, opacity.
pub type Color = [u8; 4];

pub const BLACK: Color = [0, 0, 0, 255];
pub const WHITE: Color = [255; 4];

#[derive(Debug, Clone, PartialEq)]
pub enum Paint {
    Color(Color),
    /// Gradient or pattern, by its number.
    Defined(u32),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cap {
    Butt,
    Round,
    Square,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Join {
    Miter,
    Round,
    Bevel,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    pub paint: Paint,
    pub width: f64,
    pub cap: Cap,
    pub join: Join,
    pub miter: f64,
    pub dashes: Vec<f64>,
    pub offset: f64,
}

pub struct Shape {
    data: Rc<str>,
    even_odd: bool,
    /// When the shape is a plain rectangle.
    rect: Option<Rect>,
    bounds: Rect,
    /// Its number in the definitions, or 0.
    id: Cell<u32>,
}

/// Shapes that all limit what is drawn.
#[derive(Clone, Default)]
pub struct Clip(Vec<Rc<Shape>>);

pub struct Text {
    /// From the system of the text, where it is horizontal, to the SVG.
    pub matrix: Matrix,
    /// Start of each character, or of the text.
    pub x: Vec<f64>,
    pub y: f64,
    pub size: f64,
    pub family: String,
    pub weight: u32,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// Value of `text-anchor`.
    pub anchor: &'static str,
    pub paint: Paint,
    pub text: String,
}

pub struct Canvas {
    /// The picture, from its corner: also the view box.
    pub page: Rect,
    /// Width and height in points.
    size: Point,
    defs: String,
    body: String,
    /// Numbers given to what is defined, by its text.
    defined: HashMap<String, u32>,
    /// Clipping groups that are open.
    open: Vec<u32>,
    pub budget: Budget,
    /// Elements that can be seen.
    pub drawn: usize,
    /// Parts of the picture that were left out or are only close.
    pub missing: usize,
    /// Around all that is drawn, even out of the page.
    pub extent: Rect,
    /// Corners of the last plain shape, in hundredths.
    last: Vec<(i64, i64)>,
    /// Ignores what is drawn.
    pub muted: bool,
}

impl Canvas {
    /// `size` is that of the picture in points, `depth` how many drawings hold it.
    pub fn new(size: Point, depth: u32) -> Self {
        let scale = SIDE / size.0.max(size.1);
        Self {
            page: [
                0.0,
                0.0,
                (size.0 * scale).max(0.01),
                (size.1 * scale).max(0.01),
            ],
            size,
            defs: String::new(),
            body: String::new(),
            defined: HashMap::new(),
            open: Vec::new(),
            budget: Budget::new(depth),
            drawn: 0,
            missing: 0,
            extent: NOWHERE,
            last: Vec::new(),
            muted: false,
        }
    }

    /// Units of the SVG in one point.
    pub fn point(&self) -> f64 {
        self.page[2].max(self.page[3]) / self.size.0.max(self.size.1)
    }

    /// Records an element of these bounds. Returns whether it can be seen.
    fn see(&mut self, bounds: Rect, clip: &Clip) -> bool {
        if self.muted {
            return false;
        }
        let clipped = clip
            .0
            .iter()
            .fold(bounds, |bounds, shape| intersect(bounds, shape.bounds));
        if !touches(clipped, clipped) {
            return false;
        }
        let e = self.extent;
        self.extent = [
            e[0].min(clipped[0]),
            e[1].min(clipped[1]),
            e[2].max(clipped[2]),
            e[3].max(clipped[3]),
        ];
        let seen = touches(clipped, self.page) && self.budget.element();
        self.drawn += usize::from(seen);
        seen
    }

    fn check_output(&mut self) {
        self.budget.exceeded |= self.body.len() + self.defs.len() > MAX_OUTPUT;
    }

    /// Number of a definition, given with `@` in place of its number.
    fn define(&mut self, text: String) -> u32 {
        if let Some(id) = self.defined.get(&text) {
            return *id;
        }
        let id = self.defined.len() as u32 + 1;
        if !self.budget.element() {
            return id;
        }
        self.defs.push_str(&text.replacen('@', &id.to_string(), 1));
        self.check_output();
        self.defined.insert(text, id);
        id
    }

    /// Opens the groups that clip the next element. They are nested because one
    /// clipping path inside another needs transparency in a PDF.
    fn enter(&mut self, clip: &Clip) {
        let ids: Vec<u32> = clip
            .0
            .iter()
            .map(|shape| {
                if shape.id.get() > 0 {
                    return shape.id.get();
                }
                let rule = if shape.even_odd {
                    " clip-rule=\"evenodd\""
                } else {
                    ""
                };
                let id = self.define(format!(
                    "<clipPath id=\"d@\"><path{rule} d=\"{}\"/></clipPath>\n",
                    shape.data
                ));
                shape.id.set(id);
                id
            })
            .collect();
        let common = self
            .open
            .iter()
            .zip(&ids)
            .take_while(|(a, b)| a == b)
            .count();
        self.leave(common);
        // A PDF has the whole shape again at each group.
        let again = clip.0[common..].iter().map(|s| s.data.len() / 8).sum();
        self.budget.points(again);
        for id in &ids[common..] {
            let _ = write!(self.body, "<g clip-path=\"url(#d{id})\">");
        }
        self.open = ids;
    }

    /// Closes groups until this many are left.
    fn leave(&mut self, count: usize) {
        for _ in count..self.open.len() {
            self.body.push_str("</g>\n");
        }
        self.open.truncate(count);
    }

    pub fn path(
        &mut self,
        path: &Path,
        even_odd: bool,
        fill: Option<&Paint>,
        stroke: Option<&Stroke>,
        clip: &Clip,
    ) {
        if fill.is_none() && stroke.is_none() || !self.budget.points(path.segments.len()) {
            return;
        }
        let mut bounds = path.bounds();
        if let Some(stroke) = stroke {
            let half = stroke.width / 2.0;
            bounds = [
                bounds[0] - half,
                bounds[1] - half,
                bounds[2] + half,
                bounds[3] + half,
            ];
        }
        if !self.see(bounds, clip) {
            return;
        }
        let joint = match (fill, stroke) {
            (Some(Paint::Color(color)), None) if color[3] == 255 => self.joint(path, *color),
            _ => None,
        };
        let stroke = stroke.or(joint.as_ref());
        self.enter(clip);
        self.body.push_str("<path");
        match fill {
            Some(paint) => {
                self.paint("fill", paint);
                if even_odd {
                    self.body.push_str(" fill-rule=\"evenodd\"");
                }
            }
            None => self.body.push_str(" fill=\"none\""),
        }
        if let Some(stroke) = stroke {
            self.stroke(stroke);
        }
        let _ = write!(self.body, " d=\"{}\"/>", path.data());
        self.body.push('\n');
        self.check_output();
    }

    /// Thin line around a shape that has an edge of the one before, as the strips of
    /// a gradient do: the background would be seen between them.
    fn joint(&mut self, path: &Path, color: Color) -> Option<Stroke> {
        if path.segments.len() > 32 {
            self.last.clear();
            return None;
        }
        let round = |v: f64| (v * 100.0).round() as i64;
        let corners: Vec<_> = path.points().map(|p| (round(p.0), round(p.1))).collect();
        let shared = corners.iter().filter(|p| self.last.contains(p)).count();
        self.last = corners;
        (shared >= 2).then(|| Stroke {
            paint: Paint::Color(color),
            width: 1.6,
            cap: Cap::Butt,
            join: Join::Bevel,
            miter: 4.0,
            dashes: Vec::new(),
            offset: 0.0,
        })
    }

    fn attribute(&mut self, name: &str, value: f64) {
        let _ = write!(self.body, " {name}=\"");
        precise(&mut self.body, value, 3);
        self.body.push('"');
    }

    fn paint(&mut self, name: &str, paint: &Paint) {
        match paint {
            Paint::Color(color) => {
                let _ = write!(self.body, " {name}=\"{}\"", hex(*color));
                if color[3] < 255 {
                    self.attribute(&format!("{name}-opacity"), f64::from(color[3]) / 255.0);
                }
            }
            Paint::Defined(id) => {
                let _ = write!(self.body, " {name}=\"url(#d{id})\"");
            }
        }
    }

    fn stroke(&mut self, stroke: &Stroke) {
        self.paint("stroke", &stroke.paint);
        self.attribute("stroke-width", stroke.width);
        match stroke.cap {
            Cap::Butt => {}
            Cap::Round => self.body.push_str(" stroke-linecap=\"round\""),
            Cap::Square => self.body.push_str(" stroke-linecap=\"square\""),
        }
        match stroke.join {
            Join::Miter => self.attribute("stroke-miterlimit", stroke.miter.max(1.0)),
            Join::Round => self.body.push_str(" stroke-linejoin=\"round\""),
            Join::Bevel => self.body.push_str(" stroke-linejoin=\"bevel\""),
        }
        // Dashes too short to be seen would only cost time.
        let length: f64 = stroke.dashes.iter().sum();
        if length > 0.2 {
            self.body.push_str(" stroke-dasharray=\"");
            for (i, dash) in stroke.dashes.iter().enumerate() {
                if i > 0 {
                    self.body.push(' ');
                }
                number(&mut self.body, dash.max(0.0));
            }
            self.body.push('"');
            if stroke.offset != 0.0 {
                self.attribute("stroke-dashoffset", stroke.offset);
            }
        }
    }

    /// Draws an image file, given as a `data:` address, in the unit square seen
    /// through a transform.
    pub fn image(&mut self, uri: &str, matrix: &Matrix, opacity: f64, clip: &Clip) {
        let square = Path::rect([0.0, 0.0, 1.0, 1.0]).map(matrix);
        if !self.see(square.bounds(), clip) {
            return;
        }
        self.enter(clip);
        self.body
            .push_str("<image width=\"1\" height=\"1\" preserveAspectRatio=\"none\"");
        self.transform("transform", matrix);
        if opacity < 1.0 {
            self.attribute("opacity", opacity);
        }
        let _ = writeln!(self.body, " xlink:href=\"{uri}\"/>");
        self.check_output();
    }

    fn transform(&mut self, name: &str, matrix: &Matrix) {
        let _ = write!(self.body, " {name}=\"{}\"", matrix_text(matrix));
    }

    pub fn text(&mut self, text: &Text, clip: &Clip) {
        // The width of the glyphs is not known: half of the size is common.
        let count = text.text.chars().count();
        if !self.budget.text(count) || text.size <= 0.0 {
            return;
        }
        let first = text.x.first().copied().unwrap_or(0.0);
        let last = text.x.last().copied().unwrap_or(0.0);
        let width = text.size * if text.x.len() > 1 { 1.0 } else { count as f64 };
        let area = [
            first - if text.anchor == "start" { 0.0 } else { width },
            text.y - text.size,
            last + width,
            text.y + text.size / 2.0,
        ];
        if !self.see(Path::rect(area).map(&text.matrix).bounds(), clip) {
            return;
        }
        self.enter(clip);
        self.body.push_str("<text xml:space=\"preserve\"");
        if text.matrix != Matrix::IDENTITY {
            self.transform("transform", &text.matrix);
        }
        let _ = write!(
            self.body,
            " font-family=\"{}\"",
            families(&text.family).replace('"', "")
        );
        self.attribute("font-size", text.size);
        if text.weight != 400 {
            let _ = write!(self.body, " font-weight=\"{}\"", text.weight);
        }
        if text.italic {
            self.body.push_str(" font-style=\"italic\"");
        }
        match (text.underline, text.strike) {
            (false, false) => {}
            (true, false) => self.body.push_str(" text-decoration=\"underline\""),
            (false, true) => self.body.push_str(" text-decoration=\"line-through\""),
            (true, true) => self
                .body
                .push_str(" text-decoration=\"underline line-through\""),
        }
        if text.anchor != "start" {
            let _ = write!(self.body, " text-anchor=\"{}\"", text.anchor);
        }
        self.paint("fill", &text.paint);
        self.body.push_str(" x=\"");
        for (i, x) in text.x.iter().enumerate() {
            if i > 0 {
                self.body.push(' ');
            }
            number(&mut self.body, *x);
        }
        self.body.push('"');
        self.attribute("y", text.y);
        self.body.push('>');
        escape(&mut self.body, &text.text);
        self.body.push_str("</text>\n");
        self.check_output();
    }

    /// Gradient between two points of its own system. The stops are in order.
    pub fn linear_gradient(
        &mut self,
        [from, to]: [Point; 2],
        matrix: &Matrix,
        stops: &[(f64, Color)],
    ) -> Paint {
        let mut text = String::from("<linearGradient id=\"d@\" gradientUnits=\"userSpaceOnUse\"");
        for (name, value) in [("x1", from.0), ("y1", from.1), ("x2", to.0), ("y2", to.1)] {
            let _ = write!(text, " {name}=\"");
            precise(&mut text, value, 4);
            text.push('"');
        }
        self.gradient(text, "linearGradient", matrix, stops)
    }

    /// Gradient from a center: the circle of radius 1 seen through a transform.
    pub fn radial_gradient(&mut self, matrix: &Matrix, stops: &[(f64, Color)]) -> Paint {
        let text = String::from(
            "<radialGradient id=\"d@\" gradientUnits=\"userSpaceOnUse\" cx=\"0\" cy=\"0\" r=\"1\"",
        );
        self.gradient(text, "radialGradient", matrix, stops)
    }

    fn gradient(
        &mut self,
        mut text: String,
        name: &str,
        matrix: &Matrix,
        stops: &[(f64, Color)],
    ) -> Paint {
        self.budget.points(stops.len());
        let _ = write!(text, " gradientTransform=\"{}\">", matrix_text(matrix));
        for (offset, color) in stops {
            text.push_str("<stop offset=\"");
            precise(&mut text, offset.clamp(0.0, 1.0), 4);
            let _ = write!(text, "\" stop-color=\"{}\"", hex(*color));
            if color[3] < 255 {
                text.push_str(" stop-opacity=\"");
                precise(&mut text, f64::from(color[3]) / 255.0, 3);
                text.push('"');
            }
            text.push_str("/>");
        }
        let _ = writeln!(text, "</{name}>");
        Paint::Defined(self.define(text))
    }

    /// Lines of a hatched brush, over a background or not.
    pub fn hatch(&mut self, style: u32, color: Color, back: Option<Color>) -> Paint {
        // Eight pixels of a screen, whatever the resolution of the picture.
        let side = 6.0 * self.point();
        let mut data = String::new();
        let mut line = |ends: [f64; 4]| {
            for (letter, at) in [('M', 0), ('L', 2)] {
                data.push(letter);
                number(&mut data, ends[at] * side);
                data.push(' ');
                number(&mut data, ends[at + 1] * side);
            }
        };
        if matches!(style, 0 | 4) {
            line([0.0, 0.5, 1.0, 0.5]);
        }
        if matches!(style, 1 | 4) {
            line([0.5, 0.0, 0.5, 1.0]);
        }
        // The corners that the neighbors also cross are drawn by both.
        if matches!(style, 2 | 5) {
            line([-0.25, -0.25, 1.25, 1.25]);
            line([0.75, -0.25, 1.25, 0.25]);
            line([-0.25, 0.75, 0.25, 1.25]);
        }
        if matches!(style, 3 | 5) {
            line([-0.25, 1.25, 1.25, -0.25]);
            line([-0.25, 0.25, 0.25, -0.25]);
            line([0.75, 1.25, 1.25, 0.75]);
        }
        let mut text = self.pattern_start(side, side, side);
        if let Some(back) = back {
            let _ = write!(
                text,
                "<path fill=\"{}\" fill-opacity=\"{:.3}\" d=\"M0 0H{side}V{side}H0Z\"/>",
                hex(back),
                f64::from(back[3]) / 255.0
            );
        }
        let _ = writeln!(
            text,
            "<path fill=\"none\" stroke=\"{}\" stroke-opacity=\"{:.3}\" stroke-width=\"{:.2}\" d=\"{data}\"/></pattern>",
            hex(color),
            f64::from(color[3]) / 255.0,
            side / 8.0
        );
        Paint::Defined(self.define(text))
    }

    /// Repeats an image of this size in pixels.
    pub fn tiles(&mut self, uri: &str, (width, height): (u32, u32)) -> Paint {
        let pixel = 0.75 * self.point();
        let (w, h) = (f64::from(width) * pixel, f64::from(height) * pixel);
        let mut text = self.pattern_start(w, h, 1.0);
        let _ = writeln!(
            text,
            "<image width=\"{w:.2}\" height=\"{h:.2}\" preserveAspectRatio=\"none\" xlink:href=\"{uri}\"/></pattern>"
        );
        Paint::Defined(self.define(text))
    }

    fn pattern_start(&self, width: f64, height: f64, least: f64) -> String {
        format!(
            "<pattern id=\"d@\" patternUnits=\"userSpaceOnUse\" width=\"{:.2}\" height=\"{:.2}\">",
            width.max(least),
            height.max(least)
        )
    }

    /// The whole SVG. `None` when it shows nothing, or is too large.
    pub fn finish(mut self) -> Option<Vec<u8>> {
        self.leave(0);
        if self.drawn == 0 || self.budget.exceeded {
            return None;
        }
        let mut size = [String::new(), String::new()];
        let mut view = [String::new(), String::new()];
        // A side of 0 is not valid.
        precise(&mut size[0], self.size.0.max(0.001), 3);
        precise(&mut size[1], self.size.1.max(0.001), 3);
        number(&mut view[0], self.page[2]);
        number(&mut view[1], self.page[3]);
        let ([width, height], [right, bottom]) = (size, view);
        // The group cuts what is out of the picture, for all the readers.
        let mut out = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" \
             xmlns:xlink=\"http://www.w3.org/1999/xlink\" width=\"{width}pt\" \
             height=\"{height}pt\" viewBox=\"0 0 {right} {bottom}\">\n<defs>\n\
             <clipPath id=\"page\"><path d=\"M0 0H{right}V{bottom}H0Z\"/></clipPath>\n"
        );
        out.push_str(&self.defs);
        out.push_str("</defs>\n<g clip-path=\"url(#page)\">\n");
        out.push_str(&self.body);
        out.push_str("</g>\n</svg>\n");
        Some(out.into_bytes())
    }
}

impl Shape {
    pub fn new(path: &Path, even_odd: bool) -> Rc<Self> {
        Rc::new(Self {
            data: path.data().into(),
            even_odd,
            rect: path.as_rect(),
            bounds: path.bounds(),
            id: Cell::new(0),
        })
    }

    /// All but the inside of a path.
    fn outside(path: &Path, page: Rect) -> Rc<Self> {
        let [left, top, right, bottom] = page;
        let around = [left - 10.0, top - 10.0, right + 10.0, bottom + 10.0];
        let mut data = Path::rect(around).data();
        data.push_str(&path.data());
        Rc::new(Self {
            data: data.into(),
            even_odd: true,
            rect: None,
            bounds: around,
            id: Cell::new(0),
        })
    }
}

/// How a shape changes the clipping.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Combine {
    Replace,
    And,
    Or,
    Xor,
    Exclude,
}

impl Clip {
    /// Changes the clipping with a shape.
    pub fn combine(&mut self, how: Combine, path: &Path, even_odd: bool, canvas: &mut Canvas) {
        // Checked here because the shapes are kept as text.
        let old: usize = self.0.iter().map(|s| s.data.len() / 8).sum();
        if canvas.budget.points(path.segments.len() + old) {
            let exact = self.combined(how, path, even_odd, canvas.page);
            canvas.missing += usize::from(!exact);
        }
    }

    /// Returns whether the result is exact.
    fn combined(&mut self, how: Combine, path: &Path, even_odd: bool, page: Rect) -> bool {
        match how {
            Combine::Replace => {
                self.0.clear();
                self.add(Shape::new(path, even_odd), page)
            }
            Combine::And => self.add(Shape::new(path, even_odd), page),
            Combine::Exclude => {
                !touches(path.bounds(), page) || self.add(Shape::outside(path, page), page)
            }
            // Without clipping, the union changes nothing.
            Combine::Or if self.0.is_empty() => true,
            Combine::Xor if self.0.is_empty() => self.add(Shape::outside(path, page), page),
            Combine::Or | Combine::Xor => {
                let Some(old) = self.0.pop() else { return true };
                let new = Shape::new(path, even_odd);
                let exact = self.0.is_empty()
                    && (old.even_odd == new.even_odd || new.rect.is_some())
                    && !(how == Combine::Or && old.even_odd && touches(old.bounds, new.bounds));
                self.0.clear();
                let (a, b) = (old.bounds, new.bounds);
                self.0.push(Rc::new(Shape {
                    data: format!("{}{}", old.data, new.data).into(),
                    even_odd: how == Combine::Xor || old.even_odd,
                    rect: None,
                    bounds: [
                        a[0].min(b[0]),
                        a[1].min(b[1]),
                        a[2].max(b[2]),
                        a[3].max(b[3]),
                    ],
                    id: Cell::new(0),
                }));
                exact
            }
        }
    }

    fn add(&mut self, shape: Rc<Shape>, page: Rect) -> bool {
        if let Some(rect) = shape.rect {
            // Two rectangles make one, and one around the page is useless.
            let old = self.0.iter().position(|s| s.rect.is_some());
            let rect = match old.map(|i| self.0.remove(i)) {
                Some(old) => intersect(rect, old.rect.unwrap_or(rect)),
                None => rect,
            };
            if intersect(rect, page) == page {
                return true;
            }
            let path = if touches(rect, rect) {
                Path::rect(rect)
            } else {
                Path::default()
            };
            self.0.insert(0, Shape::new(&path, false));
            return true;
        }
        if self.0.len() >= MAX_CLIPS {
            return false;
        }
        self.0.push(shape);
        true
    }

    /// Adds all the shapes of another clipping.
    pub fn and(&mut self, other: &Self, canvas: &mut Canvas) {
        for shape in &other.0 {
            let exact = self.add(shape.clone(), canvas.page);
            canvas.missing += usize::from(!exact);
        }
    }

    pub fn is_none(&self) -> bool {
        self.0.is_empty()
    }
}

fn hex([r, g, b, _]: Color) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn matrix_text(matrix: &Matrix) -> String {
    let mut out = String::from("matrix(");
    for (i, value) in matrix.0.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        precise(&mut out, *value, if i < 4 { 6 } else { 3 });
    }
    out.push(')');
    out
}

/// Value of `font-family`: the font, then one that has the same widths.
fn families(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))
        .take(64)
        .collect();
    let name = name.trim();
    let same = match name.to_ascii_lowercase().as_str() {
        "arial" | "helvetica" => "'Liberation Sans'",
        "times new roman" | "times" | "tms rmn" => "'Liberation Serif'",
        "courier new" | "courier" => "'Liberation Mono'",
        "calibri" => "Carlito",
        "cambria" => "Caladea",
        _ => "",
    };
    let list = [
        if name.is_empty() {
            String::new()
        } else {
            format!("'{name}'")
        },
        same.to_string(),
        "sans-serif".to_string(),
    ];
    let list: Vec<&str> = list
        .iter()
        .map(String::as_str)
        .filter(|s| !s.is_empty())
        .collect();
    list.join(", ")
}

/// Writes a text. What XML forbids is replaced with a space, to keep the places of
/// the characters.
fn escape(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\u{0}'..='\u{1f}' | '\u{7f}'..='\u{9f}' | '\u{fffe}' | '\u{ffff}' => out.push(' '),
            c => out.push(c),
        }
    }
}
