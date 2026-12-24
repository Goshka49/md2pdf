//! State of a drawing and its operations, common to EMF and WMF.

use std::collections::{BTreeSet, HashMap};
use std::f64::consts::TAU;
use std::rc::Rc;

use super::charset;
use super::dib::Picture;
use super::geometry::*;
use super::svg::*;

/// States kept by the records that save them.
const MAX_SAVED: usize = 4096;
/// Objects at the same time.
const MAX_OBJECTS: usize = 70_000;

#[derive(Clone)]
pub struct Pen {
    /// In units of the drawing. 0 for the thinnest line.
    pub width: f64,
    pub color: Option<Color>,
    pub cap: Cap,
    pub join: Join,
    pub dashes: Vec<f64>,
}

#[derive(Clone)]
pub enum Brush {
    None,
    Solid(Color),
    Hatch(u32, Color),
    /// Small image in black and white, whose colors are those of the text.
    Mono(Rc<Picture>),
    /// A pattern already defined in the SVG.
    Pattern(Paint),
}

#[derive(Clone)]
pub struct Font {
    /// Under 0: size of the characters. Over 0: height of a line.
    pub height: f64,
    /// Tenths of degree, counterclockwise.
    pub angle: f64,
    pub weight: u32,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub charset: u8,
    pub family: String,
}

#[derive(Clone)]
pub enum Object {
    Pen(Rc<Pen>),
    Brush(Brush),
    Font(Rc<Font>),
    Region(Rc<Path>),
    /// Colors that other records give by their number.
    Palette(Rc<Vec<Color>>),
    /// An object that is not understood.
    Other,
}

#[derive(Clone)]
pub struct State {
    pub world: Matrix,
    pub mode: u32,
    pub window: (Point, Point),
    pub view: (Point, Point),
    pub pen: Rc<Pen>,
    pub brush: Brush,
    pub font: Rc<Font>,
    pub text_color: Color,
    pub back_color: Color,
    pub back_opaque: bool,
    pub even_odd: bool,
    pub raster: u32,
    pub align: u32,
    pub miter: f64,
    pub clockwise: bool,
    pub position: Point,
    pub clip: Clip,
    pub palette: Rc<Vec<Color>>,
}

/// Which part of an ellipse is drawn.
#[derive(Clone, Copy, PartialEq)]
pub enum Arc {
    Open,
    /// Joined to the current point, which it moves.
    Joined,
    Chord,
    Pie,
}

/// A text at a point.
pub struct Run {
    pub at: Point,
    pub text: Vec<char>,
    /// Distance from each character to the next one.
    pub advances: Option<Vec<f64>>,
    pub options: u32,
    pub rect: Option<Rect>,
}

struct Waiting {
    raster: u32,
    matrix: Matrix,
    picture: Picture,
    clip: Clip,
}

pub struct Player {
    pub canvas: Canvas,
    pub state: State,
    saved: Vec<State>,
    /// From the pixels of the device to the SVG.
    pub base: Matrix,
    /// Pixels in one millimeter.
    pub density: Point,
    /// Thinnest line, in the SVG.
    pub hairline: f64,
    pub objects: HashMap<u32, Object>,
    /// Numbers of the deleted objects.
    free: BTreeSet<u32>,
    /// Path between its first and last records, or after them.
    pub path: Path,
    pub recording: bool,
    /// Lines drawn one by one, which make one path.
    line: Path,
    /// Image that waits for the next one, which can complete it.
    waiting: Option<Waiting>,
}

pub const SRC_COPY: u32 = 0x00cc_0020;
const SRC_AND: u32 = 0x0088_00c6;
const SRC_PAINT: u32 = 0x00ee_0086;
const SRC_INVERT: u32 = 0x0066_0046;

impl Player {
    pub fn new(canvas: Canvas, base: Matrix, density: Point) -> Self {
        let hairline = base.size().max(0.35 * canvas.point());
        Self {
            canvas,
            state: State {
                world: Matrix::IDENTITY,
                mode: 1,
                window: ((0.0, 0.0), (1.0, 1.0)),
                view: ((0.0, 0.0), (1.0, 1.0)),
                pen: Rc::new(Pen::plain(Some(BLACK))),
                brush: Brush::Solid(WHITE),
                font: Rc::new(Font::default()),
                text_color: BLACK,
                back_color: WHITE,
                back_opaque: true,
                even_odd: true,
                raster: 13,
                align: 0,
                miter: 10.0,
                clockwise: false,
                position: (0.0, 0.0),
                clip: Clip::default(),
                palette: Rc::default(),
            },
            saved: Vec::new(),
            base,
            density,
            hairline,
            objects: HashMap::new(),
            free: BTreeSet::new(),
            path: Path::default(),
            recording: false,
            line: Path::default(),
            waiting: None,
        }
    }

    // --- Transforms ---

    /// Scale from the units of the drawing to the pixels.
    fn page_scale(&self) -> Point {
        let State {
            mode, window, view, ..
        } = &self.state;
        let metric = |unit: f64| (self.density.0 * unit, -self.density.1 * unit);
        match mode {
            2 => metric(0.1),
            3 => metric(0.01),
            4 => metric(0.254),
            5 => metric(0.0254),
            6 => metric(25.4 / 1440.0),
            7 | 8 => {
                let (x, y) = (view.1 .0 / window.1 .0, view.1 .1 / window.1 .1);
                if *mode == 8 {
                    return (x, y);
                }
                let least = x.abs().min(y.abs());
                (least.copysign(x), least.copysign(y))
            }
            _ => (1.0, 1.0),
        }
    }

    fn page(&self) -> Matrix {
        let (x, y) = self.page_scale();
        let (window, view) = (self.state.window.0, self.state.view.0);
        Matrix([x, 0.0, 0.0, y, view.0 - window.0 * x, view.1 - window.1 * y])
    }

    /// From the units of the drawing to the SVG.
    pub fn matrix(&self) -> Matrix {
        self.state.world.then(&self.page()).then(&self.base)
    }

    /// Changes the extent of the window or of the view. 0 would hide everything.
    pub fn set_extent(&mut self, window: bool, (x, y): Point) {
        if x != 0.0 && y != 0.0 && matches!(self.state.mode, 7 | 8) {
            let target = if window {
                &mut self.state.window
            } else {
                &mut self.state.view
            };
            target.1 = (x, y);
        }
    }

    pub fn scale_extent(&mut self, window: bool, [xn, xd, yn, yd]: [f64; 4]) {
        let (x, y) = if window {
            self.state.window.1
        } else {
            self.state.view.1
        };
        if xd != 0.0 && yd != 0.0 {
            self.set_extent(window, (x * xn / xd, y * yn / yd));
        }
    }

    // --- State and objects ---

    pub fn save(&mut self) {
        if self.saved.len() < MAX_SAVED {
            self.saved.push(self.state.clone());
        } else {
            self.canvas.budget.exceeded = true;
        }
    }

    /// Goes back to a saved state: the last ones under 0, or by its number.
    pub fn restore(&mut self, which: i32) {
        let len = self.saved.len();
        let number = which.unsigned_abs() as usize;
        let index = if which < 0 {
            len.checked_sub(number)
        } else {
            number.checked_sub(1)
        };
        if let Some(index) = index.filter(|i| *i < len) {
            self.saved.truncate(index + 1);
            if let Some(state) = self.saved.pop() {
                self.state = state;
            }
        }
    }

    pub fn create(&mut self, index: u32, object: Object) {
        if self.objects.len() < MAX_OBJECTS {
            self.objects.insert(index, object);
        } else {
            self.canvas.budget.exceeded = true;
        }
    }

    /// Creates an object at the first free number, as WMF wants.
    pub fn create_next(&mut self, object: Object) {
        let next = self.objects.len() as u32;
        let index = self.free.pop_first().unwrap_or(next);
        self.create(index, object);
    }

    pub fn delete(&mut self, index: u32) {
        if self.objects.remove(&index).is_some() {
            self.free.insert(index);
        }
    }

    /// Color written as 0x00bbggrr, or as a number in the palette.
    pub fn color(&self, value: u32) -> Color {
        if value >> 24 == 1 {
            let index = (value & 0xffff) as usize;
            return self.state.palette.get(index).copied().unwrap_or(BLACK);
        }
        plain_color(value)
    }

    /// Creates a palette. Its entries hold a red, a green, a blue and options.
    pub fn palette(entries: &[u8]) -> Object {
        let colors = entries.chunks_exact(4);
        Object::Palette(Rc::new(colors.map(|c| [c[0], c[1], c[2], 255]).collect()))
    }

    pub fn select(&mut self, index: u32) {
        if let Some(object) = self.objects.get(&index).cloned() {
            self.select_object(object);
        }
    }

    pub fn select_object(&mut self, object: Object) {
        match object {
            Object::Pen(pen) => self.state.pen = pen,
            Object::Brush(brush) => self.state.brush = brush,
            Object::Font(font) => self.state.font = font,
            Object::Region(path) => self.clip_with(Combine::Replace, (*path).clone()),
            Object::Palette(colors) => self.state.palette = colors,
            Object::Other => {}
        }
    }

    // --- Shapes ---

    /// Color changed by the raster operation. `None` when it draws nothing.
    fn raster_paint(&self, paint: Paint) -> Option<Paint> {
        match self.state.raster {
            1 => Some(Paint::Color(BLACK)),
            16 => Some(Paint::Color(WHITE)),
            11 => None,
            _ => Some(paint),
        }
    }

    fn fill(&mut self, brush: &Brush) -> Option<Paint> {
        let paint = match brush {
            Brush::None => return None,
            Brush::Solid(color) => Paint::Color(*color),
            Brush::Hatch(style, color) => {
                let back = self.state.back_opaque.then_some(self.state.back_color);
                self.canvas.hatch(*style, *color, back)
            }
            Brush::Mono(picture) => {
                let (text, back) = (self.state.text_color, self.state.back_color);
                let size = picture.image.dimensions();
                if !self.canvas.budget.pixels(size.0 as usize, size.1 as usize) {
                    return None;
                }
                let mut picture = Picture::plain(picture.image.clone());
                picture.each(|c| if c[0] == 0 { text } else { back });
                self.canvas.tiles(&picture.uri()?, size)
            }
            Brush::Pattern(paint) => paint.clone(),
        };
        self.raster_paint(paint)
    }

    fn stroke(&self) -> Option<Stroke> {
        let pen = &self.state.pen;
        let paint = self.raster_paint(Paint::Color(pen.color?))?;
        let scale = self.matrix().size();
        let width = (pen.width * scale).max(self.hairline);
        // The dashes of the thinnest lines are in pixels of a screen.
        let unit = if pen.width == 0.0 {
            0.75 * self.canvas.point()
        } else {
            scale
        };
        Some(Stroke {
            paint,
            width,
            cap: pen.cap,
            join: pen.join,
            miter: self.state.miter,
            dashes: pen.dashes.iter().map(|d| d * unit).collect(),
            offset: 0.0,
        })
    }

    /// Draws a path given in units of the drawing, or adds it to the current one.
    pub fn draw(&mut self, path: Path, fill: bool, stroke: bool) {
        if !self.canvas.budget.points(path.segments.len()) {
            return;
        }
        let path = path.map(&self.matrix());
        if self.recording {
            self.path.segments.extend(path.segments);
        } else {
            self.paint(&path, fill, stroke);
        }
    }

    /// Draws a path given in the SVG.
    fn paint(&mut self, path: &Path, fill: bool, stroke: bool) {
        self.flush();
        let brush = self.state.brush.clone();
        let fill = if fill { self.fill(&brush) } else { None };
        let stroke = if stroke { self.stroke() } else { None };
        self.canvas.path(
            path,
            self.state.even_odd,
            fill.as_ref(),
            stroke.as_ref(),
            &self.state.clip,
        );
    }

    /// Continues from the current point, and moves it.
    pub fn draw_to(&mut self, mut path: Path) {
        let Some(end) = path.end() else { return };
        path.segments.insert(0, Segment::Move(self.state.position));
        self.state.position = end;
        if !self.canvas.budget.points(path.segments.len()) {
            return;
        }
        let path = path.map(&self.matrix());
        if self.waiting.is_some() {
            self.flush();
        }
        let target = if self.recording {
            &mut self.path
        } else {
            &mut self.line
        };
        let joined = target.end().map(Segment::Move) == path.segments.first().copied();
        target
            .segments
            .extend(path.segments.into_iter().skip(usize::from(joined)));
    }

    /// Draws the lines that wait. To call before the state changes.
    pub fn flush_line(&mut self) {
        if self.line.segments.is_empty() {
            return;
        }
        let line = std::mem::take(&mut self.line);
        if let Some(stroke) = self.stroke() {
            self.canvas
                .path(&line, false, None, Some(&stroke), &self.state.clip);
        }
    }

    /// Draws all that waits. To call before something else is drawn.
    pub fn flush(&mut self) {
        self.flush_line();
        let Some(mut waiting) = self.waiting.take() else {
            return;
        };
        if waiting.raster == SRC_AND {
            // White changes nothing, black hides.
            waiting.picture.each(|[r, g, b, a]| {
                let alpha = 255 - r.min(g).min(b);
                let [r, g, b, _] = unmix_white([r, g, b, a], alpha);
                [r, g, b, alpha.min(a)]
            });
        }
        self.place(&waiting.picture, &waiting.matrix, 1.0, &waiting.clip);
    }

    pub fn arc(&mut self, rect: Rect, start: Point, end: Point, kind: Arc) {
        let [left, top, right, bottom] = rect;
        let (cx, cy) = ((left + right) / 2.0, (top + bottom) / 2.0);
        let (rx, ry) = ((right - left) / 2.0, (bottom - top) / 2.0);
        if rx == 0.0 || ry == 0.0 {
            return;
        }
        let angle = |(x, y): Point| ((y - cy) / ry).atan2((x - cx) / rx);
        let (from, to) = (angle(start), angle(end));
        // The direction is that seen on the page, where axes can be reversed.
        let reversed = (self.matrix().det() < 0.0) != (rx * ry < 0.0);
        let clockwise = self.state.clockwise != reversed;
        let mut sweep = if clockwise { to - from } else { from - to }.rem_euclid(TAU);
        if sweep < 1e-9 {
            sweep = TAU;
        }
        self.sector(rect, from, if clockwise { sweep } else { -sweep }, kind);
    }

    pub fn sector(&mut self, rect: Rect, start: f64, sweep: f64, kind: Arc) {
        let mut path = Path::default();
        path.arc(rect, start, sweep, kind == Arc::Joined);
        let [left, top, right, bottom] = rect;
        match kind {
            Arc::Joined => return self.draw_to(path),
            Arc::Open => return self.draw(path, false, true),
            Arc::Pie => path
                .segments
                .push(Segment::Line(((left + right) / 2.0, (top + bottom) / 2.0))),
            Arc::Chord => {}
        }
        path.segments.push(Segment::Close);
        self.draw(path, true, true);
    }

    pub fn begin_path(&mut self) {
        self.flush();
        self.path = Path::default();
        self.recording = true;
    }

    pub fn close_figure(&mut self) {
        if self.recording && self.path.end().is_some() {
            self.path.segments.push(Segment::Close);
        }
    }

    /// Draws the current path, and forgets it.
    pub fn draw_path(&mut self, fill: bool, stroke: bool) {
        self.recording = false;
        let mut path = std::mem::take(&mut self.path);
        if fill && stroke {
            path.close_all();
        }
        self.paint(&path, fill, stroke);
    }

    // --- Clipping ---

    pub fn clip_path(&mut self, how: Combine) {
        self.recording = false;
        let path = std::mem::take(&mut self.path);
        let even_odd = self.state.even_odd;
        self.state
            .clip
            .combine(how, &path, even_odd, &mut self.canvas);
    }

    /// Changes the clipping with a path in units of the drawing.
    pub fn clip_with(&mut self, how: Combine, path: Path) {
        let path = path.map(&self.matrix());
        self.state.clip.combine(how, &path, false, &mut self.canvas);
    }

    /// Changes the clipping with a path in pixels.
    pub fn clip_region(&mut self, how: Combine, path: Path) {
        let path = path.map(&self.base);
        self.state.clip.combine(how, &path, false, &mut self.canvas);
    }

    /// Fills a region, in units of the drawing, with a brush.
    pub fn fill_region(&mut self, path: Path, brush: &Brush) {
        self.flush();
        let path = path.map(&self.matrix());
        let fill = self.fill(brush);
        self.canvas
            .path(&path, false, fill.as_ref(), None, &self.state.clip);
    }

    // --- Images ---

    /// Rectangle of the drawing (corner, width, height) painted without an image.
    pub fn blank(&mut self, area: [f64; 4], raster: u32) {
        let brush = match raster {
            0x42 => Brush::Solid(BLACK),
            0x00ff_0062 => Brush::Solid(WHITE),
            0x00f0_0021 | 0x00a0_00c9 => self.state.brush.clone(),
            // Those that change what is under them have no equivalent.
            _ => {
                self.canvas.missing += usize::from(raster != 0x00aa_0029);
                return;
            }
        };
        let [x, y, width, height] = area;
        self.fill_region(Path::rect([x, y, x + width, y + height]), &brush);
    }

    /// Draws an image in the unit square seen through a transform, then through
    /// those of the drawing.
    pub fn picture(&mut self, mut picture: Picture, place: Matrix, raster: u32, opacity: f64) {
        let matrix = place.then(&self.matrix());
        // A mask, then the image on the black part that it left: this is how
        // images with holes are drawn.
        let size = picture.image.dimensions();
        let same = |other: &mut Waiting| {
            other.matrix == matrix && other.picture.image.dimensions() == size
        };
        let clip = self.state.clip.clone();
        let waiting = |picture| Waiting {
            raster,
            matrix,
            picture,
            clip: clip.clone(),
        };
        match raster {
            SRC_AND => {
                // The image may also come first, and be drawn again after the mask.
                self.waiting.take_if(|w| w.raster == SRC_INVERT && same(w));
                self.flush();
                self.waiting = Some(waiting(picture));
                return;
            }
            SRC_PAINT | SRC_INVERT => {
                let mask = self.waiting.take_if(|w| w.raster == SRC_AND && same(w));
                if let Some(mask) = mask {
                    picture.mask(&mask.picture);
                    self.place(&picture, &matrix, opacity, &clip);
                    return;
                }
                self.flush();
                if raster == SRC_INVERT {
                    self.waiting = Some(waiting(picture));
                    return;
                }
                // Black changes nothing.
                picture.each(|c| super::dib::straight(c, c[0].max(c[1]).max(c[2])));
            }
            0x0033_0008 => picture.each(|[r, g, b, a]| [255 - r, 255 - g, 255 - b, a]),
            _ => {}
        }
        self.flush();
        self.place(&picture, &matrix, opacity, &clip);
    }

    fn place(&mut self, picture: &Picture, matrix: &Matrix, opacity: f64, clip: &Clip) {
        match picture.uri() {
            Some(uri) => self.canvas.image(&uri, matrix, opacity, clip),
            None => self.canvas.missing += 1,
        }
    }

    // --- Text ---

    pub fn text(&mut self, mut run: Run) {
        self.flush();
        if let Some([left, top, right, bottom]) = run.rect {
            if run.options & 2 != 0 {
                let color = Brush::Solid(self.state.back_color);
                self.fill_region(Path::rect([left, top, right, bottom]), &color);
            }
        }
        let clipped = run
            .rect
            .filter(|r| run.options & 4 != 0 && r[0] < r[2] && r[1] < r[3]);
        let clip = self.state.clip.clone();
        if let Some(rect) = clipped {
            self.clip_with(Combine::And, Path::rect(rect));
        }
        self.symbols(&mut run);
        if !run.text.is_empty() {
            self.glyphs(&run);
        }
        self.state.clip = clip;
    }

    /// Replaces the codes of the symbol fonts with real characters.
    fn symbols(&mut self, run: &mut Run) {
        let font = &self.state.font;
        let family = font.family.trim();
        let private = |c: &char| ('\u{f000}'..='\u{f0ff}').contains(c);
        if font.charset != charset::SYMBOL && !run.text.iter().any(private) {
            return;
        }
        for c in &mut run.text {
            let (known, code) = (charset::symbol(family, *c), *c);
            *c = match known {
                Some(c) => c,
                None if charset::is_known(family) => ' ',
                None if ('\u{f020}'..='\u{f07e}').contains(&code) => {
                    char::from_u32(u32::from(code) - 0xf000).unwrap_or(' ')
                }
                None => code,
            };
            self.canvas.missing += usize::from(known.is_none());
        }
    }

    fn glyphs(&mut self, run: &Run) {
        let font = self.state.font.clone();
        let (sx, sy) = self.page_scale();
        if sx == 0.0 || sy == 0.0 || !(sx / sy).is_finite() {
            return;
        }
        // Reversed axes do not reverse the letters, whose shape only follows the
        // vertical scale.
        let linear = self
            .state
            .world
            .linear()
            .then(&Matrix::scale(sy.abs(), sy.abs()))
            .then(&self.base.linear());
        let scale = linear.0[2].hypot(linear.0[3]);
        if !(scale > 1e-9 && scale.is_finite()) {
            return;
        }
        let mut em = match font.height {
            h if h < 0.0 => -h,
            h if h > 0.0 => h / 1.15,
            _ => 0.0,
        };
        if em == 0.0 {
            // Size chosen by the system.
            em = 9.0 * self.canvas.point() / scale;
        }
        let size = em * scale;
        let at = if self.state.align & 1 != 0 {
            self.state.position
        } else {
            run.at
        };
        let origin = self.matrix().apply(at);
        let matrix = Matrix::turn(-(font.angle / 10.0).to_radians())
            .then(&linear)
            .then(&Matrix::scale(1.0 / scale, 1.0 / scale))
            .then(&Matrix::shift(origin.0, origin.1));

        let stretch = sx.abs() / sy.abs() * scale;
        let starts = run.advances.as_ref().map(|advances| {
            let mut x = 0.0;
            let mut starts: Vec<f64> = Vec::with_capacity(advances.len() + 1);
            for advance in advances {
                starts.push(x);
                x += advance * stretch;
            }
            starts.push(x);
            starts
        });
        let width = starts.as_ref().and_then(|s| s.last()).copied();
        let side = self.state.align & 6;
        let shift = match (width, side) {
            (Some(width), 2) => -width,
            (Some(width), 6) => -width / 2.0,
            _ => 0.0,
        };
        let y = match self.state.align & 24 {
            24 => 0.0,
            8 => -0.212 * size,
            _ => 0.905 * size,
        };
        if let (Some(width), true, 0) = (width, self.state.back_opaque, run.options & 2) {
            let area = [shift, y - 0.905 * size, shift + width, y + 0.212 * size];
            let color = Paint::Color(self.state.back_color);
            let area = Path::rect(area).map(&matrix);
            self.canvas
                .path(&area, false, Some(&color), None, &self.state.clip);
        }
        if self.state.align & 1 != 0 {
            let width = width.unwrap_or(run.text.len() as f64 * size / 2.0);
            let end = matrix.apply((width, 0.0));
            if let Some(back) = self.matrix().inverse() {
                self.state.position = back.apply(end);
            }
        }
        // Letters that change with their neighbors, or that go to the left, are
        // placed by the renderer.
        let joined = |c: &char| matches!(c, '\u{590}'..='\u{109f}' | '\u{fb1d}'..='\u{fefc}');
        let x = match starts {
            Some(_) if run.text.iter().any(joined) => vec![shift],
            Some(mut starts) => {
                starts.pop();
                starts.iter().map(|x| x + shift).collect()
            }
            None => vec![0.0],
        };
        let anchor = match (width, side) {
            (None, 2) => "end",
            (None, 6) => "middle",
            _ => "start",
        };
        let Some(paint) = self.raster_paint(Paint::Color(self.state.text_color)) else {
            return;
        };
        self.canvas.text(
            &simple(Text {
                matrix,
                x,
                y,
                size,
                family: font.family.clone(),
                weight: font.weight,
                italic: font.italic,
                underline: font.underline,
                strike: font.strike,
                anchor,
                paint,
                text: run.text.iter().collect(),
            }),
            &self.state.clip,
        );
    }
}

/// Moves a text that is not turned to its place, without a transform.
pub fn simple(mut text: Text) -> Text {
    let [a, b, c, d, e, f] = text.matrix.0;
    let close = |value: f64, to: f64| (value - to).abs() < 1e-6;
    if close(a, 1.0) && close(b, 0.0) && close(c, 0.0) && close(d, 1.0) {
        for x in &mut text.x {
            *x += e;
        }
        text.y += f;
        text.matrix = Matrix::IDENTITY;
    }
    text
}

/// Color which, with this opacity on white, gives the first one.
fn unmix_white([r, g, b, a]: Color, alpha: u8) -> Color {
    if alpha == 0 {
        return [0, 0, 0, a];
    }
    let part = |c: u8| {
        let (c, alpha) = (i32::from(c), i32::from(alpha));
        ((c - (255 - alpha)) * 255 / alpha).clamp(0, 255) as u8
    };
    [part(r), part(g), part(b), a]
}

impl Pen {
    pub fn plain(color: Option<Color>) -> Self {
        Self {
            width: 0.0,
            color,
            cap: Cap::Round,
            join: Join::Round,
            dashes: Vec::new(),
        }
    }

    /// Pen of the numbered styles. `width` is in units of the drawing.
    pub fn styled(style: u32, width: f64, color: Color) -> Self {
        let geometric = style & 0x10000 != 0;
        let kind = style & 15;
        // A wide pen of this first kind is never dashed.
        let dashed = geometric || width <= 1.0;
        let dashes: &[f64] = match kind {
            1 => &[3.0, 1.0],
            2 => &[1.0, 1.0],
            3 => &[3.0, 1.0, 1.0, 1.0],
            4 => &[3.0, 1.0, 1.0, 1.0, 1.0, 1.0],
            8 => &[0.34, 0.34],
            _ => &[],
        };
        let unit = if geometric { width.max(1.0) } else { 3.0 };
        let mut pen = Self {
            width: if dashes.is_empty() || geometric {
                width
            } else {
                0.0
            },
            color: (kind != 5).then_some(color),
            cap: match style & 0xf00 {
                0x100 => Cap::Square,
                0x200 => Cap::Butt,
                _ => Cap::Round,
            },
            join: match style & 0xf000 {
                0x1000 => Join::Bevel,
                0x2000 => Join::Miter,
                _ => Join::Round,
            },
            dashes: Vec::new(),
        };
        if !dashes.is_empty() {
            if dashed {
                pen.dashes = dashes.iter().map(|d| d * unit).collect();
                if !geometric {
                    pen.cap = Cap::Butt;
                }
            } else {
                pen.width = width;
            }
        }
        pen
    }
}

impl Font {
    /// Marks the fonts known to have symbols, which some programs do not do.
    pub fn known(mut self) -> Self {
        if charset::is_known(self.family.trim()) {
            self.charset = charset::SYMBOL;
        }
        self
    }
}

impl Default for Font {
    fn default() -> Self {
        Self {
            height: 0.0,
            angle: 0.0,
            weight: 400,
            italic: false,
            underline: false,
            strike: false,
            charset: 0,
            family: "Arial".into(),
        }
    }
}

impl Brush {
    /// Brush of the numbered styles.
    pub fn styled(style: u32, color: Color, hatch: u32) -> Self {
        match style {
            0 => Self::Solid(color),
            2 if hatch < 6 => Self::Hatch(hatch, color),
            2 => Self::Solid(color),
            _ => Self::None,
        }
    }
}

/// Color written as 0x00bbggrr.
pub fn plain_color(value: u32) -> Color {
    let [r, g, b, _] = value.to_le_bytes();
    [r, g, b, 255]
}

/// Weight of a font. 0 is that of the system.
pub fn weight(value: f64) -> u32 {
    if value == 0.0 {
        400
    } else {
        (value.clamp(100.0, 900.0) / 100.0).round() as u32 * 100
    }
}

/// Characters at the numbered places of a font. The common fonts of Windows have
/// the same order for the basic ones.
pub fn glyph_char(index: u16, family: &str) -> Option<char> {
    const KNOWN: [&str; 14] = [
        "arial",
        "times new roman",
        "courier new",
        "verdana",
        "tahoma",
        "georgia",
        "trebuchet ms",
        "microsoft sans serif",
        "arial narrow",
        "arial black",
        "comic sans ms",
        "impact",
        "liberation sans",
        "liberation serif",
    ];
    let family = family.trim().to_lowercase();
    (KNOWN.contains(&family.as_str()) && (3..=97).contains(&index))
        .then(|| char::from(index as u8 + 29))
}
