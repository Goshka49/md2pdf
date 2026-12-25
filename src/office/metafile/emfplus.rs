//! Records of the EMF+ format ([MS-EMFPLUS]), written in the comments of an EMF.

use std::collections::HashMap;
use std::rc::Rc;

use super::dib;
use super::gdi::{glyph_char, simple};
use super::geometry::*;
use super::read::{Reader, MAX_LIST};
use super::svg::*;

/// States kept by the records that save them.
const MAX_SAVED: usize = 4096;
/// Bytes of an object cut in several records.
const MAX_OBJECT: usize = 64 << 20;
/// Parts of a region, and depth of its tree.
const MAX_PARTS: usize = 256;
/// Drawings inside each other.
const MAX_DEPTH: u32 = 3;
/// Times that a gradient repeats.
const MAX_REPEATS: f64 = 32.0;
/// Stops of a gradient.
const MAX_STOPS: usize = 256;

#[derive(Clone)]
enum Object {
    Brush(Rc<Brush>),
    Pen(Rc<Pen>),
    /// Points, and whether the parts that overlap are holes.
    Path(Rc<(Path, bool)>),
    Region(Rc<Region>),
    Image(Rc<Image>),
    Font(Rc<Font>),
    Format(Format),
}

enum Brush {
    Solid(Color),
    Hatch(u32, Color, Color),
    Linear {
        /// From the unit square, where the gradient goes to the right.
        matrix: Matrix,
        stops: Vec<(f64, Color)>,
        /// 0: repeats, 1 to 3: repeats with every other one reversed, 4: does not.
        wrap: u32,
    },
    Radial {
        /// From the circle of radius 1.
        matrix: Matrix,
        stops: Vec<(f64, Color)>,
    },
    /// Defined in the SVG.
    Pattern(Paint),
}

struct Pen {
    brush: Rc<Brush>,
    width: f64,
    unit: u32,
    cap: Cap,
    join: Join,
    miter: f64,
    /// In widths of the pen.
    dashes: Vec<f64>,
    offset: f64,
    /// Arrows at the start and at the end.
    arrows: [bool; 2],
}

struct Font {
    size: f64,
    unit: u32,
    style: u32,
    family: String,
}

/// Alignments of a text: 0 at the start, 1 at the center, 2 at the end.
#[derive(Clone, Copy, Default)]
struct Format {
    across: u32,
    down: u32,
}

enum Image {
    Bitmap(Bitmap),
    /// A drawing, already converted to an address that holds it.
    Drawing(String),
}

struct Bitmap {
    data: Vec<u8>,
    /// Header of the pixels, when `data` is not a file.
    raw: Option<Raw>,
}

struct Raw {
    width: u32,
    height: u32,
    stride: usize,
    format: u32,
}

/// Shapes combined in order, from the whole plane.
type Region = Vec<(Combine, Path, bool)>;

#[derive(Clone)]
struct State {
    world: Matrix,
    page: Matrix,
    base: Matrix,
    clip: Clip,
}

pub struct Plus {
    state: State,
    objects: HashMap<u8, Object>,
    saved: HashMap<u32, State>,
    /// Object whose records are not all read: type and number, bytes.
    partial: Option<(u16, Vec<u8>)>,
    /// Pixels in one inch.
    density: f64,
    /// The next EMF records belong to the drawing.
    pub older: bool,
    /// How many drawings hold this one as an image.
    depth: u32,
}

/// Records with their type, flags and content.
fn records(data: &[u8]) -> impl Iterator<Item = (u16, u16, &[u8])> {
    let mut rest = data;
    std::iter::from_fn(move || {
        let mut r = Reader::new(rest);
        let (kind, flags, size, used) = (r.u16()?, r.u16()?, r.size()?, r.size()?);
        let content = rest.get(12..size.max(12))?;
        rest = &rest[size.max(12)..];
        Some((kind, flags, &content[..used.min(content.len())]))
    })
}

/// Color written as 0xaarrggbb.
fn argb(value: u32) -> Color {
    let [b, g, r, a] = value.to_le_bytes();
    [r, g, b, a]
}

fn matrix(r: &mut Reader) -> Option<Matrix> {
    r.floats().map(Matrix)
}

/// Rectangles as corner, width and height.
fn rect(r: &mut Reader, short: bool) -> Option<[f64; 4]> {
    if short {
        r.shorts()
    } else {
        r.floats()
    }
}

fn corners([x, y, width, height]: [f64; 4]) -> Rect {
    [x, y, x + width, y + height]
}

fn points(r: &mut Reader, flags: u16, count: usize) -> Option<Vec<Point>> {
    if flags & 0x0800 != 0 {
        // Each point is given from the one before.
        let (mut x, mut y) = (0.0, 0.0);
        // Two bytes at least, so that a false count reserves nothing.
        if count > MAX_LIST || count.checked_mul(2)? > r.rest().len() {
            return None;
        }
        return (0..count)
            .map(|_| {
                x += variable(r)?;
                y += variable(r)?;
                Some((x, y))
            })
            .collect();
    }
    if flags & 0x4000 != 0 {
        return r.points(count, true);
    }
    if count > MAX_LIST {
        return None;
    }
    let mut list = Reader::new(r.items(count, 8)?);
    (0..count)
        .map(|_| Some((list.float()?, list.float()?)))
        .collect()
}

/// Integer in one or two bytes, by its first bit.
fn variable(r: &mut Reader) -> Option<f64> {
    let first = r.u8()?;
    if first & 0x80 == 0 {
        return Some(f64::from((first << 1) as i8 >> 1));
    }
    let value = u16::from_be_bytes([first, r.u8()?]);
    Some(f64::from((value << 1) as i16 >> 1))
}

fn combination(flags: u16) -> Combine {
    match flags >> 8 & 15 {
        1 => Combine::And,
        2 => Combine::Or,
        3 => Combine::Xor,
        4 => Combine::Exclude,
        _ => Combine::Replace,
    }
}

impl Plus {
    pub fn new(base: Matrix, depth: u32) -> Self {
        Self {
            state: State {
                world: Matrix::IDENTITY,
                page: Matrix::IDENTITY,
                base,
                clip: Clip::default(),
            },
            objects: HashMap::new(),
            saved: HashMap::new(),
            partial: None,
            density: 96.0,
            older: false,
            depth,
        }
    }

    pub fn play(&mut self, data: &[u8], canvas: &mut Canvas) {
        self.older = false;
        for (kind, flags, content) in records(data) {
            if canvas.budget.exceeded {
                return;
            }
            // A record that cannot be read is left out.
            if self.record(kind, flags, content, canvas).is_none() {
                canvas.missing += 1;
            }
        }
    }

    fn matrix(&self) -> Matrix {
        self.state
            .world
            .then(&self.state.page)
            .then(&self.state.base)
    }

    /// Pixels in one unit of these.
    fn unit(&self, unit: u32) -> f64 {
        match unit {
            3 => self.density / 72.0,
            4 => self.density,
            5 => self.density / 300.0,
            6 => self.density / 25.4,
            _ => 1.0,
        }
    }

    fn record(&mut self, kind: u16, flags: u16, content: &[u8], c: &mut Canvas) -> Option<()> {
        let mut r = Reader::new(content);
        let r = &mut r;
        let short = flags & 0x4000 != 0;
        let id = flags as u8;
        // The parts of an object follow each other.
        if kind != 0x4008 {
            self.partial = None;
        }
        match kind {
            0x4001 => {
                r.take(8)?;
                let density = f64::from(r.u32()?);
                if (10.0..=20_000.0).contains(&density) {
                    self.density = density;
                }
            }
            0x4004 => self.older = true,
            0x4008 => self.object(flags, content, c)?,
            0x4009 => {
                let color = argb(r.u32()?);
                if color[3] > 0 {
                    let (page, clip) = (Path::rect(c.page), self.state.clip.clone());
                    c.path(&page, false, Some(&Paint::Color(color)), None, &clip);
                }
            }
            0x400a => {
                let brush = self.brush(flags, r.u32()?)?;
                let path = rects(r, short)?;
                self.fill(path, false, &brush, c);
            }
            0x400b => self.draw(rects(r, short)?, id, c)?,
            0x400c => {
                let brush = self.brush(flags, r.u32()?)?;
                let count = r.size()?;
                let path = Path::polyline(&points(r, flags, count)?, true);
                self.fill(path, flags & 0x2000 == 0, &brush, c);
            }
            0x400d => {
                let count = r.size()?;
                let path = Path::polyline(&points(r, flags, count)?, flags & 0x2000 != 0);
                self.draw(path, id, c)?;
            }
            0x400e => {
                let brush = self.brush(flags, r.u32()?)?;
                self.fill(Path::ellipse(corners(rect(r, short)?)), false, &brush, c);
            }
            0x400f => self.draw(Path::ellipse(corners(rect(r, short)?)), id, c)?,
            0x4010 => {
                let brush = self.brush(flags, r.u32()?)?;
                self.fill(arc(r, short, true)?, false, &brush, c);
            }
            0x4011 => self.draw(arc(r, short, true)?, id, c)?,
            0x4012 => self.draw(arc(r, short, false)?, id, c)?,
            0x4013 => {
                let brush = self.brush(flags, r.u32()?)?;
                let Some(Object::Region(region)) = self.objects.get(&id).cloned() else {
                    return None;
                };
                // The region limits a page filled with the brush.
                let clip = self.state.clip.clone();
                self.combine_region(Combine::And, &region, c);
                let back = self.matrix().inverse()?;
                self.fill(Path::rect(c.page).map(&back), false, &brush, c);
                self.state.clip = clip;
            }
            0x4014 => {
                let brush = self.brush(flags, r.u32()?)?;
                let path = self.path(id, c)?;
                self.fill(path.0, path.1, &brush, c);
            }
            0x4015 => {
                let pen = r.u32()? as u8;
                let path = self.path(id, c)?.0;
                self.draw(path, pen, c)?;
            }
            0x4016 => {
                let brush = self.brush(flags, r.u32()?)?;
                let (tension, count) = (r.float()?, r.size()?);
                let path = Path::spline(&points(r, flags, count)?, tension, true);
                self.fill(path, flags & 0x2000 == 0, &brush, c);
            }
            0x4017 => {
                let (tension, count) = (r.float()?, r.size()?);
                let path = Path::spline(&points(r, flags, count)?, tension, true);
                self.draw(path, id, c)?;
            }
            0x4018 => {
                let tension = r.float()?;
                let (first, parts, count) = (r.size()?, r.size()?, r.size()?);
                let list = points(r, flags, count)?;
                let mut path = Path::spline(&list, tension, false);
                if first > 0 || parts.saturating_add(1) < count {
                    let start = *list.get(first)?;
                    let end = first.checked_add(1)?.checked_add(parts)?;
                    let curves = path.segments.get(first + 1..end)?.to_vec();
                    path.segments = vec![Segment::Move(start)];
                    path.segments.extend(curves);
                }
                self.draw(path, id, c)?;
            }
            0x4019 => {
                let count = r.size()?;
                self.draw(Path::beziers(&points(r, flags, count)?), id, c)?;
            }
            0x401a | 0x401b => self.draw_image(kind, flags, r, c)?,
            0x401c => self.string(flags, r, c)?,
            0x4025 | 0x4028 => {
                self.save(r.u32()?, c);
                if kind == 0x4028 {
                    self.enter(Matrix::IDENTITY);
                }
            }
            0x4026 | 0x4029 => {
                let state = self.saved.get(&r.u32()?)?;
                self.state = state.clone();
            }
            0x4027 => {
                let (to, from) = (r.floats::<4>()?, r.floats::<4>()?);
                self.save(r.u32()?, c);
                let unit = self.unit(u32::from(flags & 0xff));
                let back = Matrix::unit_to(from).inverse()?;
                self.enter(
                    Matrix::scale(unit, unit)
                        .then(&back)
                        .then(&Matrix::unit_to(to)),
                );
            }
            0x402a => self.state.world = matrix(r)?,
            0x402b => self.state.world = Matrix::IDENTITY,
            0x402c..=0x402f => {
                let change = match kind {
                    0x402c => matrix(r)?,
                    0x402d => Matrix::shift(r.float()?, r.float()?),
                    0x402e => Matrix::scale(r.float()?, r.float()?),
                    _ => Matrix::turn(r.float()?.to_radians()),
                };
                let world = self.state.world;
                self.state.world = if flags & 0x2000 != 0 {
                    world.then(&change)
                } else {
                    change.then(&world)
                };
            }
            0x4030 => {
                let scale = r.float()? * self.unit(u32::from(flags & 0xff));
                self.state.page = Matrix::scale(scale, scale);
            }
            0x4031 => self.state.clip = Clip::default(),
            0x4032 => {
                let path = Path::rect(corners(r.floats()?));
                self.combine(combination(flags), path, false, c);
            }
            0x4033 => {
                let (path, even_odd) = self.path(id, c)?;
                self.combine(combination(flags), path, even_odd, c);
            }
            0x4034 => {
                let Some(Object::Region(region)) = self.objects.get(&id).cloned() else {
                    return None;
                };
                self.combine_region(combination(flags), &region, c);
            }
            0x4035 => {
                r.take(8)?;
                c.missing += usize::from(!self.state.clip.is_none());
            }
            0x4036 => self.driver_string(flags, r, c)?,
            // Records without effect here: end, comments, quality of the drawing.
            0x4002 | 0x4003 | 0x401d..=0x4024 | 0x4039 | 0x403a => {}
            _ => return None,
        }
        Some(())
    }

    // --- State ---

    fn save(&mut self, index: u32, c: &mut Canvas) {
        self.saved.insert(index, self.state.clone());
        c.budget.exceeded |= self.saved.len() > MAX_SAVED;
    }

    /// Starts a drawing inside the drawing, with its own transforms.
    fn enter(&mut self, matrix: Matrix) {
        self.state.base = matrix.then(&self.matrix());
        self.state.world = Matrix::IDENTITY;
        self.state.page = Matrix::IDENTITY;
    }

    fn combine(&mut self, how: Combine, path: Path, even_odd: bool, c: &mut Canvas) {
        let path = path.map(&self.matrix());
        self.state.clip.combine(how, &path, even_odd, c);
    }

    fn combine_region(&mut self, how: Combine, region: &Region, c: &mut Canvas) {
        let mut clip = Clip::default();
        let matrix = self.matrix();
        for (how, path, even_odd) in region {
            if !c.budget.points(path.segments.len()) {
                return;
            }
            clip.combine(*how, &path.clone().map(&matrix), *even_odd, c);
        }
        match how {
            Combine::Replace => self.state.clip = clip,
            Combine::And => self.state.clip.and(&clip, c),
            _ => c.missing += 1,
        }
    }

    // --- Shapes ---

    fn brush(&self, flags: u16, value: u32) -> Option<Rc<Brush>> {
        if flags & 0x8000 != 0 {
            return Some(Rc::new(Brush::Solid(argb(value))));
        }
        match self.objects.get(&(value as u8)) {
            Some(Object::Brush(brush)) => Some(brush.clone()),
            _ => None,
        }
    }

    fn path(&self, id: u8, c: &mut Canvas) -> Option<(Path, bool)> {
        match self.objects.get(&id) {
            Some(Object::Path(path)) => c
                .budget
                .points(path.0.segments.len())
                .then(|| (**path).clone()),
            _ => None,
        }
    }

    fn fill(&self, path: Path, even_odd: bool, brush: &Brush, c: &mut Canvas) {
        let path = path.map(&self.matrix());
        if let Some(paint) = self.paint(brush, &path, c) {
            c.path(&path, even_odd, Some(&paint), None, &self.state.clip);
        }
    }

    /// Draws the lines of a path with the pen of this number.
    fn draw(&self, path: Path, pen: u8, c: &mut Canvas) -> Option<()> {
        let Some(Object::Pen(pen)) = self.objects.get(&pen) else {
            return None;
        };
        let path = path.map(&self.matrix());
        // The width is in the units of the drawing, or of the page.
        let scale = match pen.unit {
            0 => self.matrix().size(),
            1 => self.state.page.then(&self.state.base).size(),
            unit => self.unit(unit) * self.state.base.size(),
        };
        let least = self.state.base.size().max(0.35 * c.point());
        let width = (pen.width * scale).max(least);
        let paint = self.paint(&pen.brush, &path, c)?;
        for (i, _) in pen.arrows.iter().enumerate().filter(|(_, a)| **a) {
            if let Some(arrow) = arrow(&path, i == 0, width) {
                c.path(&arrow, false, Some(&paint), None, &self.state.clip);
            }
        }
        let stroke = Stroke {
            paint,
            width,
            cap: pen.cap,
            join: pen.join,
            miter: pen.miter,
            dashes: pen.dashes.iter().map(|d| d * width).collect(),
            offset: pen.offset * width,
        };
        c.path(&path, false, None, Some(&stroke), &self.state.clip);
        Some(())
    }

    /// Paint of a brush, for a path given in the SVG.
    fn paint(&self, brush: &Brush, path: &Path, c: &mut Canvas) -> Option<Paint> {
        Some(match brush {
            Brush::Solid(color) => Paint::Color(*color),
            Brush::Hatch(style, color, back) => {
                let back = (back[3] > 0).then_some(*back);
                match style {
                    0 | 28 | 29 => c.hatch(0, *color, back),
                    1 | 26 | 27 => c.hatch(1, *color, back),
                    2 | 18 | 20 | 22 => c.hatch(2, *color, back),
                    3 | 19 | 21 | 23 => c.hatch(3, *color, back),
                    4 | 5 => c.hatch(*style, *color, back),
                    // Fine points: a plain color is close.
                    style => {
                        const PARTS: [u16; 12] = [5, 10, 20, 25, 30, 40, 50, 60, 70, 75, 80, 90];
                        let index = usize::try_from(*style).ok()?.checked_sub(6)?;
                        let part = PARTS.get(index).copied().unwrap_or(50);
                        let back = back.unwrap_or([color[0], color[1], color[2], 0]);
                        let mut mixed = [0; 4];
                        for (i, value) in mixed.iter_mut().enumerate() {
                            let sum =
                                u16::from(color[i]) * part + u16::from(back[i]) * (100 - part);
                            *value = (sum / 100) as u8;
                        }
                        Paint::Color(mixed)
                    }
                }
            }
            Brush::Linear {
                matrix,
                stops,
                wrap,
            } => {
                let matrix = matrix.then(&self.matrix());
                let (from, to, stops) = repeat(stops, *wrap, &matrix, path)?;
                c.linear_gradient([(from, 0.0), (to, 0.0)], &matrix, &stops)
            }
            Brush::Radial { matrix, stops } => {
                c.radial_gradient(&matrix.then(&self.matrix()), stops)
            }
            Brush::Pattern(paint) => paint.clone(),
        })
    }

    // --- Images and texts ---

    fn draw_image(&self, kind: u16, flags: u16, r: &mut Reader, c: &mut Canvas) -> Option<()> {
        let Some(Object::Image(image)) = self.objects.get(&(flags as u8)) else {
            return None;
        };
        r.take(8)?;
        let part = r.floats::<4>()?;
        let place = if kind == 0x401a {
            Matrix::unit_to(rect(r, flags & 0x4000 != 0)?)
        } else {
            let count = r.size()?;
            let list = points(r, flags, count)?;
            let [a, b, d] = list[..] else { return None };
            Matrix([b.0 - a.0, b.1 - a.1, d.0 - a.0, d.1 - a.1, a.0, a.1])
        };
        let matrix = place.then(&self.matrix());
        match &**image {
            Image::Bitmap(bitmap) => {
                let (picture, part) = bitmap.read(&mut c.budget)?.crop(part)?;
                let uri = picture.uri()?;
                c.image(&uri, &part.then(&matrix), 1.0, &self.state.clip);
            }
            Image::Drawing(uri) => c.image(uri, &matrix, 1.0, &self.state.clip),
        }
        Some(())
    }

    fn font(&self, flags: u16) -> Option<Rc<Font>> {
        match self.objects.get(&(flags as u8)) {
            Some(Object::Font(font)) => Some(font.clone()),
            _ => None,
        }
    }

    /// Draws a line of text whose baseline starts at a point, in units of the
    /// drawing. `x` holds the start of each character, from that point.
    #[allow(clippy::too_many_arguments)]
    fn line(
        &self,
        font: &Font,
        extra: &Matrix,
        at: Point,
        x: &[f64],
        anchor: &'static str,
        text: String,
        paint: Paint,
        c: &mut Canvas,
    ) {
        let matrix = extra.then(&self.matrix());
        let scale = matrix.0[2].hypot(matrix.0[3]);
        if !(scale > 1e-9 && scale.is_finite()) {
            return;
        }
        let start = matrix.apply(at);
        let matrix = matrix
            .linear()
            .then(&Matrix::scale(1.0 / scale, 1.0 / scale))
            .then(&Matrix::shift(start.0, start.1));
        c.text(
            &simple(Text {
                matrix,
                x: x.iter().map(|x| x * scale).collect(),
                y: 0.0,
                size: self.em(font) * scale,
                family: font.family.clone(),
                weight: if font.style & 1 != 0 { 700 } else { 400 },
                italic: font.style & 2 != 0,
                underline: font.style & 4 != 0,
                strike: font.style & 8 != 0,
                anchor,
                paint,
                text,
            }),
            &self.state.clip,
        );
    }

    /// Size of a font in units of the drawing.
    fn em(&self, font: &Font) -> f64 {
        let page = self.state.page.size();
        match font.unit {
            0 => font.size,
            1 | 2 => font.size / page.max(1e-9),
            unit => font.size * self.unit(unit) / page.max(1e-9),
        }
    }

    fn string(&self, flags: u16, r: &mut Reader, c: &mut Canvas) -> Option<()> {
        let brush = self.brush(flags, r.u32()?)?;
        let format = match self.objects.get(&(r.u32()? as u8)) {
            Some(Object::Format(format)) => *format,
            _ => Format::default(),
        };
        let count = r.size()?;
        let [x, y, width, height] = r.floats()?;
        let text = r.items(count, 2)?;
        let font = self.font(flags)?;
        // The width of the letters is unknown: the lines are not exact.
        c.missing += 1;
        if !c.budget.text(count) {
            return None;
        }
        let text = String::from_utf16_lossy(
            &text
                .chunks_exact(2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .collect::<Vec<_>>(),
        );
        let em = self.em(&font);
        let lines = wrap(
            &text,
            if width > 0.0 {
                width / em
            } else {
                f64::INFINITY
            },
        );
        let step = em * 1.15;
        let total = step * lines.len() as f64;
        let top = match format.down {
            1 => y + (height - total) / 2.0,
            2 => y + height - total,
            _ => y,
        };
        // A margin of a sixth of the size is left on each side.
        let (start, anchor) = match format.across {
            1 => (x + width / 2.0, "middle"),
            2 => (x + width - em / 6.0, "end"),
            _ => (x + em / 6.0, "start"),
        };
        let area = Path::rect([x, y, x + width.max(em), y + height.max(em)]).map(&self.matrix());
        let paint = self.paint(&brush, &area, c)?;
        for (i, line) in lines.into_iter().enumerate() {
            let at = (start, top + step * i as f64 + 0.92 * em);
            self.line(
                &font,
                &Matrix::IDENTITY,
                at,
                &[0.0],
                anchor,
                line,
                paint.clone(),
                c,
            );
        }
        Some(())
    }

    /// Characters whose places are given.
    fn driver_string(&self, flags: u16, r: &mut Reader, c: &mut Canvas) -> Option<()> {
        let brush = self.brush(flags, r.u32()?)?;
        let options = r.u32()?;
        let has_matrix = r.u32()? != 0;
        let count = r.size()?;
        if count > MAX_TEXT {
            return None;
        }
        let glyphs = r.items(count, 2)?;
        let places = points(r, 0, count)?;
        let extra = if has_matrix {
            matrix(r)?
        } else {
            Matrix::IDENTITY
        };
        let font = self.font(flags)?;
        let units = glyphs
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]));
        let start = *places.first()?;
        let mut text = String::new();
        let mut x = Vec::new();
        let is_text = options & 1 != 0;
        let mut index = 0;
        let characters: Vec<(char, usize)> = if is_text {
            char::decode_utf16(units)
                .map(|c| c.unwrap_or(' '))
                .map(|c| (c, c.len_utf16()))
                .collect()
        } else {
            units
                .map(|glyph| {
                    let known = glyph_char(glyph, &font.family);
                    c.missing += usize::from(known.is_none());
                    (known.unwrap_or(' '), 1)
                })
                .collect()
        };
        let flat = places.iter().all(|p| (p.1 - start.1).abs() < 1e-3);
        let area = Path::polyline(&places, false).map(&self.matrix());
        let paint = self.paint(&brush, &area, c)?;
        for (character, len) in characters {
            let place = *places.get(index)?;
            index += len;
            if flat {
                text.push(character);
                x.push(place.0 - start.0);
            } else {
                let one = character.to_string();
                self.line(&font, &extra, place, &[0.0], "start", one, paint.clone(), c);
            }
        }
        // Only the first place counts when the font gives the others.
        if options & 4 != 0 {
            x.truncate(1);
        }
        if flat {
            self.line(&font, &extra, start, &x, "start", text, paint, c);
        }
        Some(())
    }

    // --- Objects ---

    fn object(&mut self, flags: u16, content: &[u8], c: &mut Canvas) -> Option<()> {
        let key = flags & 0x7fff;
        if flags & 0x8000 != 0 {
            // A part of a large object, after its whole size.
            let total = Reader::new(content).size()?;
            let (known, data) = self.partial.get_or_insert((key, Vec::new()));
            if *known != key {
                (*known, *data) = (key, Vec::new());
            }
            data.extend_from_slice(content.get(4..)?);
            if data.len() > MAX_OBJECT {
                c.budget.exceeded = true;
                return None;
            }
            // The last part may come without the flag, or not.
            if data.len() < total {
                return Some(());
            }
            let (_, data) = self.partial.take()?;
            return self.create(key, &data, c);
        }
        match self.partial.take() {
            Some((known, mut data)) if known == key => {
                data.extend_from_slice(content);
                self.create(key, &data, c)
            }
            _ => self.create(key, content, c),
        }
    }

    fn create(&mut self, key: u16, data: &[u8], c: &mut Canvas) -> Option<()> {
        let id = key as u8;
        // An older object must not be used in place of one that is not read.
        self.objects.remove(&id);
        let mut r = Reader::new(data);
        let r = &mut r;
        r.u32()?;
        let object = match key >> 8 {
            1 => Object::Brush(Rc::new(read_brush(r, c)?)),
            2 => Object::Pen(Rc::new(read_pen(r, c)?)),
            3 => Object::Path(Rc::new(read_path(r, c)?)),
            4 => Object::Region(Rc::new(read_region(r, c)?)),
            5 => Object::Image(Rc::new(read_image(r, self.depth, c)?)),
            6 => {
                let (size, unit, style) = (r.float()?, r.u32()?, r.u32()?);
                r.u32()?;
                let count = r.size()?;
                // The longest name in Windows. It is copied for each line of text.
                let name = r.items(count, 2)?;
                Object::Font(Rc::new(Font {
                    size: size.abs(),
                    unit,
                    style,
                    family: super::read::utf16(&name[..name.len().min(64)]),
                }))
            }
            7 => {
                r.take(8)?;
                Object::Format(Format {
                    across: r.u32()?,
                    down: r.u32()?,
                })
            }
            // Attributes of the images and ends of the lines are not read.
            _ => return Some(()),
        };
        self.objects.insert(id, object);
        Some(())
    }
}

fn rects(r: &mut Reader, short: bool) -> Option<Path> {
    let count = r.size().filter(|count| *count <= MAX_LIST / 5)?;
    let mut list = Reader::new(r.items(count, if short { 8 } else { 16 })?);
    let mut path = Path::default();
    for _ in 0..count {
        let one = corners(rect(&mut list, short)?);
        path.segments.extend(Path::rect(one).segments);
    }
    Some(path)
}

/// Part of an ellipse, from its angles in degrees.
fn arc(r: &mut Reader, short: bool, pie: bool) -> Option<Path> {
    let [start, sweep] = r.floats()?;
    let [x, y, width, height] = rect(r, short)?;
    if width == 0.0 || height == 0.0 {
        return None;
    }
    // The angles are those seen from the center: a flat ellipse changes them.
    let inner = |degrees: f64| {
        let angle = degrees.to_radians();
        let turns = (angle / std::f64::consts::TAU).round() * std::f64::consts::TAU;
        turns + (angle.sin() * width).atan2(angle.cos() * height)
    };
    let from = inner(start);
    let sweep = if sweep.abs() >= 360.0 {
        std::f64::consts::TAU
    } else {
        inner(start + sweep) - from
    };
    let mut path = Path::default();
    path.arc(corners([x, y, width, height]), from, sweep, false);
    if pie {
        let center = (x + width / 2.0, y + height / 2.0);
        path.segments.push(Segment::Line(center));
        path.segments.push(Segment::Close);
    }
    Some(path)
}

/// Stops of a gradient repeated as far as the path goes, with the first and last
/// places on its axis. The repeated gradients of SVG are not used, because some
/// kinds of PDF do not accept them.
#[allow(clippy::type_complexity)]
fn repeat(
    stops: &[(f64, Color)],
    wrap: u32,
    matrix: &Matrix,
    path: &Path,
) -> Option<(f64, f64, Vec<(f64, Color)>)> {
    let [left, _, right, _] = path.clone().map(&matrix.inverse()?).bounds();
    let (first, last) = ((left + 1e-3).floor(), (right - 1e-3).ceil());
    if wrap > 3 || first >= last || (first >= 0.0 && last <= 1.0) {
        return Some((0.0, 1.0, stops.to_vec()));
    }
    let count = last - first;
    if count > MAX_REPEATS {
        return Some((0.0, 1.0, stops.to_vec()));
    }
    let mut all = Vec::new();
    for i in 0..count as u32 {
        let tile = first + f64::from(i);
        // The vertical flip alone does not change this direction.
        let flipped = matches!(wrap, 1 | 3) && tile.rem_euclid(2.0) == 1.0;
        let place = |at: f64| (f64::from(i) + at) / count;
        if flipped {
            all.extend(stops.iter().rev().map(|(at, c)| (place(1.0 - at), *c)));
        } else {
            all.extend(stops.iter().map(|(at, c)| (place(*at), *c)));
        }
    }
    Some((first, last, all))
}

/// Arrow at an end of a path.
fn arrow(path: &Path, start: bool, width: f64) -> Option<Path> {
    let points: Vec<Point> = path
        .segments
        .iter()
        .flat_map(|segment| match *segment {
            Segment::Move(p) | Segment::Line(p) => vec![p],
            Segment::Curve(points) => points.to_vec(),
            Segment::Close => vec![],
        })
        .collect();
    let (tip, before) = if start {
        (*points.first()?, *points.get(1)?)
    } else {
        (*points.last()?, *points.get(points.len().checked_sub(2)?)?)
    };
    let (dx, dy) = (tip.0 - before.0, tip.1 - before.1);
    let length = dx.hypot(dy);
    if length < 1e-6 {
        return None;
    }
    let (dx, dy) = (dx / length * width, dy / length * width);
    // The line reaches the tip: the arrow goes a little further to hide its end.
    let at = |along: f64, side: f64| {
        (
            tip.0 + dx * along - dy * side,
            tip.1 + dy * along + dx * side,
        )
    };
    Some(Path::polyline(
        &[at(1.0, 0.0), at(-2.0, 1.5), at(-2.0, -1.5)],
        true,
    ))
}

/// Lines of a text for a width in sizes of the letters, whose own width is
/// guessed. Only a text that is clearly too long is cut.
fn wrap(text: &str, width: f64) -> Vec<String> {
    let mut lines = Vec::new();
    let most = if width.is_finite() {
        (width / 0.45).max(1.0) as usize
    } else {
        usize::MAX
    };
    for line in text.trim_end_matches(['\r', '\n', '\0']).split('\n') {
        let line = line.trim_end_matches('\r');
        let mut current = String::new();
        let mut len = 0;
        for word in line.split_inclusive(' ') {
            let count = word.chars().count();
            if len > 0 && len + count > most {
                lines.push(std::mem::take(&mut current));
                len = 0;
            }
            current.push_str(word);
            len += count;
        }
        lines.push(current);
    }
    lines
}

fn read_brush(r: &mut Reader, c: &mut Canvas) -> Option<Brush> {
    match r.u32()? {
        0 => Some(Brush::Solid(argb(r.u32()?))),
        1 => Some(Brush::Hatch(r.u32()?, argb(r.u32()?), argb(r.u32()?))),
        2 => {
            let flags = r.u32()?;
            r.u32()?;
            if flags & 2 != 0 {
                matrix(r)?;
                c.missing += 1;
            }
            // The image is written as an object, with its version.
            r.u32()?;
            if r.u32()? != 1 {
                return None;
            }
            let picture = read_bitmap(r)?.read(&mut c.budget)?;
            let uri = picture.uri()?;
            Some(Brush::Pattern(c.tiles(&uri, picture.image.dimensions())))
        }
        3 => read_radial(r, c),
        4 => {
            let flags = r.u32()?;
            let wrap = r.u32()?;
            let area = r.floats::<4>()?;
            let (start, end) = (argb(r.u32()?), argb(r.u32()?));
            r.take(8)?;
            let own = if flags & 2 != 0 {
                matrix(r)?
            } else {
                Matrix::IDENTITY
            };
            let mut stops = vec![(0.0, start), (1.0, end)];
            if flags & 4 != 0 {
                stops = read_colors(r)?;
            } else if flags & 8 != 0 {
                stops = read_factors(r, start, end)?;
            }
            Some(Brush::Linear {
                matrix: Matrix::unit_to(area).then(&own),
                stops,
                wrap,
            })
        }
        _ => None,
    }
}

/// Places and colors of a gradient.
fn read_colors(r: &mut Reader) -> Option<Vec<(f64, Color)>> {
    let count = r.size()?;
    let places = r.float_list(count)?;
    let mut colors = Reader::new(r.items(count, 4)?);
    ordered(
        places
            .into_iter()
            .map_while(|at| Some((at, argb(colors.u32()?))))
            .collect(),
    )
}

/// Places of a gradient, and the part of the second color at each one.
fn read_factors(r: &mut Reader, start: Color, end: Color) -> Option<Vec<(f64, Color)>> {
    let count = r.size()?;
    let places = r.float_list(count)?;
    let parts = r.float_list(count)?;
    let mix = |part: f64| {
        let part = part.clamp(0.0, 1.0);
        let mut color = [0; 4];
        for (i, value) in color.iter_mut().enumerate() {
            let sum = f64::from(start[i]) * (1.0 - part) + f64::from(end[i]) * part;
            *value = sum.round() as u8;
        }
        color
    };
    ordered(
        places
            .into_iter()
            .zip(parts)
            .map(|(at, part)| (at, mix(part)))
            .collect(),
    )
}

fn ordered(mut stops: Vec<(f64, Color)>) -> Option<Vec<(f64, Color)>> {
    if stops.is_empty() || stops.len() > MAX_STOPS {
        return None;
    }
    stops.sort_by(|a, b| a.0.total_cmp(&b.0));
    Some(stops)
}

/// Gradient from a center to the edges of a shape, drawn as an ellipse.
fn read_radial(r: &mut Reader, c: &mut Canvas) -> Option<Brush> {
    let flags = r.u32()?;
    r.u32()?;
    let center_color = argb(r.u32()?);
    let center = (r.float()?, r.float()?);
    let count = r.size()?;
    let mut around = Reader::new(r.items(count, 4)?);
    let edge = argb(around.u32()?);
    let bounds = if flags & 1 != 0 {
        let len = r.size()?;
        let mut path = Reader::new(r.take(len)?);
        path.u32()?;
        read_path(&mut path, c)?.0.bounds()
    } else {
        let count = r.size()?;
        let list = points(r, 0, count)?;
        Path::polyline(&list, true).bounds()
    };
    let own = if flags & 2 != 0 {
        matrix(r)?
    } else {
        Matrix::IDENTITY
    };
    // The places go from the edge to the center.
    let mut stops = vec![(0.0, edge), (1.0, center_color)];
    if flags & 4 != 0 {
        stops = read_colors(r)?;
    } else if flags & 8 != 0 {
        stops = read_factors(r, edge, center_color)?;
    }
    let stops = stops.iter().rev().map(|(at, c)| (1.0 - at, *c)).collect();
    // Exact for an ellipse only.
    c.missing += 1;
    let [left, top, right, bottom] = bounds;
    let radius = ((right - left) / 2.0, (bottom - top) / 2.0);
    if !(radius.0 > 0.0 && radius.1 > 0.0) {
        return None;
    }
    Some(Brush::Radial {
        matrix: Matrix([radius.0, 0.0, 0.0, radius.1, center.0, center.1]).then(&own),
        stops,
    })
}

fn read_pen(r: &mut Reader, c: &mut Canvas) -> Option<Pen> {
    r.u32()?;
    let (flags, unit, width) = (r.u32()?, r.u32()?, r.float()?);
    let mut pen = Pen {
        brush: Rc::new(Brush::Solid(BLACK)),
        width: width.abs(),
        unit,
        cap: Cap::Butt,
        join: Join::Miter,
        miter: 10.0,
        dashes: Vec::new(),
        offset: 0.0,
        arrows: [false; 2],
    };
    if flags & 0x01 != 0 {
        pen.width *= matrix(r)?.size();
    }
    let is_arrow = |cap: u32| matches!(cap, 0x13 | 0x14);
    for (bit, end) in [(0x02, 0), (0x04, 1)] {
        if flags & bit != 0 {
            let cap = r.u32()?;
            pen.arrows[end] = is_arrow(cap);
            pen.cap = match cap {
                1 | 0x11 => Cap::Square,
                2 | 0x12 => Cap::Round,
                _ => pen.cap,
            };
        }
    }
    if flags & 0x08 != 0 {
        pen.join = match r.u32()? {
            1 => Join::Bevel,
            2 => Join::Round,
            _ => Join::Miter,
        };
    }
    if flags & 0x10 != 0 {
        pen.miter = r.float()?;
    }
    if flags & 0x20 != 0 {
        let dashes: &[f64] = match r.u32()? {
            1 => &[3.0, 1.0],
            2 => &[1.0, 1.0],
            3 => &[3.0, 1.0, 1.0, 1.0],
            4 => &[3.0, 1.0, 1.0, 1.0, 1.0, 1.0],
            _ => &[],
        };
        pen.dashes = dashes.to_vec();
    }
    if flags & 0x40 != 0 {
        r.u32()?;
    }
    if flags & 0x80 != 0 {
        pen.offset = r.float()?;
    }
    if flags & 0x100 != 0 {
        let count = r.size()?;
        pen.dashes = r.float_list(count)?;
        pen.dashes.truncate(16);
    }
    if flags & 0x200 != 0 {
        c.missing += usize::from(r.u32()? != 0);
    }
    if flags & 0x400 != 0 {
        // A line made of several ones is drawn as one.
        let count = r.size()?;
        r.float_list(count)?;
        c.missing += 1;
    }
    for (bit, end) in [(0x800, 0), (0x1000, 1)] {
        if flags & bit != 0 {
            let len = r.size()?;
            r.take(len)?;
            pen.arrows[end] = true;
        }
    }
    r.u32()?;
    pen.brush = Rc::new(read_brush(r, c)?);
    Some(pen)
}

fn read_path(r: &mut Reader, c: &mut Canvas) -> Option<(Path, bool)> {
    let count = r.size()?;
    let flags = r.u32()? as u16;
    let list = points(r, flags, count)?;
    // It can be kept, even if nothing uses it.
    if !c.budget.points(count) {
        return None;
    }
    // The numbers of 16 bits in one and two bytes end on a multiple of four only
    // after the types.
    let mut kinds: Vec<u8> = Vec::with_capacity(count);
    if flags & 0x1000 != 0 {
        while kinds.len() < count {
            let (run, kind) = (r.u8()?, r.u8()?);
            let run = usize::from(run & 0x3f).min(count - kinds.len());
            if run == 0 {
                return None;
            }
            kinds.extend(std::iter::repeat_n(kind, run));
        }
    } else {
        kinds.extend_from_slice(r.take(count)?);
    }
    let mut path = Path::default();
    let mut i = 0;
    while i < count {
        let mut last = kinds[i];
        match last & 7 {
            0 => path.segments.push(Segment::Move(list[i])),
            1 => path.segments.push(Segment::Line(list[i])),
            3 => {
                let curve = list.get(i..i + 3)?;
                path.segments
                    .push(Segment::Curve([curve[0], curve[1], curve[2]]));
                i += 2;
                last = kinds[i];
            }
            _ => return None,
        }
        if last & 0x80 != 0 {
            path.segments.push(Segment::Close);
        }
        i += 1;
    }
    if !matches!(path.segments.first(), None | Some(Segment::Move(_))) {
        return None;
    }
    Some((path, flags & 0x2000 == 0))
}

/// Region, written as a tree of operations. Those whose second part is itself a
/// tree with unions are close, not exact.
fn read_region(r: &mut Reader, c: &mut Canvas) -> Option<Region> {
    r.u32()?;
    // Operations whose parts are not all read. The first part is known once it is
    // in the second place.
    let mut waiting: Vec<(Combine, Option<Region>)> = Vec::new();
    for _ in 0..MAX_PARTS {
        let mut found: Region = match r.u32()? {
            1 => {
                waiting.push((Combine::And, None));
                continue;
            }
            2 => {
                waiting.push((Combine::Or, None));
                continue;
            }
            3 => {
                waiting.push((Combine::Xor, None));
                continue;
            }
            4 => {
                waiting.push((Combine::Exclude, None));
                continue;
            }
            0x1000_0000 => {
                let path = Path::rect(corners(r.floats()?));
                vec![(Combine::Replace, path, false)]
            }
            0x1000_0001 => {
                let len = r.size()?;
                let mut path = Reader::new(r.take(len)?);
                path.u32()?;
                let (path, even_odd) = read_path(&mut path, c)?;
                vec![(Combine::Replace, path, even_odd)]
            }
            0x1000_0002 => vec![(Combine::Replace, Path::default(), false)],
            0x1000_0003 => Vec::new(),
            _ => return None,
        };
        loop {
            match waiting.pop() {
                None => return Some(found),
                Some((how, None)) => {
                    waiting.push((how, Some(found)));
                    break;
                }
                Some((how, Some(mut first))) => {
                    let whole = found.is_empty();
                    c.missing += usize::from(found.len() > 1 || whole && how != Combine::And);
                    if let Some(part) = found.first_mut() {
                        part.0 = how;
                    }
                    first.append(&mut found);
                    found = first;
                }
            }
        }
    }
    None
}

fn read_image(r: &mut Reader, depth: u32, c: &mut Canvas) -> Option<Image> {
    match r.u32()? {
        1 => read_bitmap(r).map(Image::Bitmap),
        2 if depth < MAX_DEPTH => {
            r.u32()?;
            let len = r.size()?;
            if !c.budget.drawing() {
                return None;
            }
            let svg = super::convert(r.take(len.min(r.rest().len()))?, depth + 1)?;
            Some(Image::Drawing(format!(
                "data:image/svg+xml;base64,{}",
                dib::base64(&svg)
            )))
        }
        _ => None,
    }
}

fn read_bitmap(r: &mut Reader) -> Option<Bitmap> {
    let (width, height, stride) = (r.u32()?, r.u32()?, r.i32()?);
    let (format, kind) = (r.u32()?, r.u32()?);
    let raw = match kind {
        0 => Some(Raw {
            width,
            height,
            stride: usize::try_from(stride).ok()?,
            format,
        }),
        _ => None,
    };
    Some(Bitmap {
        data: r.rest().to_vec(),
        raw,
    })
}

impl Bitmap {
    fn read(&self, budget: &mut Budget) -> Option<dib::Picture> {
        let Some(raw) = &self.raw else {
            return dib::file(&self.data, budget);
        };
        // Same pixels as in a DIB, with the first row at the top.
        let (depth, alpha) = match raw.format {
            0x0003_0101 => (1, false),
            0x0003_0402 => (4, false),
            0x0003_0803 => (8, false),
            0x0002_1005 => (16, false),
            0x0002_1808 => (24, false),
            0x0002_2009 => (32, false),
            0x0026_200a | 0x000e_200b => (32, true),
            _ => return None,
        };
        let mut data = &self.data[..];
        let mut header = 40u32.to_le_bytes().to_vec();
        header.extend(raw.width.to_le_bytes());
        header.extend(0i32.checked_sub_unsigned(raw.height)?.to_le_bytes());
        header.extend([1, 0, depth, 0]);
        header.extend([0; 24]);
        if depth <= 8 {
            let mut r = Reader::new(data);
            r.u32()?;
            let count = r.size()?;
            let colors = r.items(count, 4)?;
            header[32..36].copy_from_slice(&(count.min(256) as u32).to_le_bytes());
            header.extend_from_slice(colors);
            data = r.rest();
        }
        let row = (usize::try_from(raw.width).ok()?.checked_mul(depth.into())?).div_ceil(32) * 4;
        if raw.stride != row {
            return None;
        }
        // Colors already multiplied by their opacity, or not.
        let multiplied = raw.format == 0x000e_200b;
        let mut picture = dib::read(&header, data, alpha && multiplied, budget)?;
        if alpha && !multiplied {
            let alphas = data.chunks_exact(4).map(|p| p[3]);
            for (pixel, alpha) in picture.image.pixels_mut().zip(alphas) {
                pixel[3] = alpha;
            }
        }
        Some(picture)
    }
}
