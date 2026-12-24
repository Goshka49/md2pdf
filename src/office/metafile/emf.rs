//! Records of the EMF format ([MS-EMF]).

use std::rc::Rc;

use super::dib::{self, Picture};
use super::emfplus::Plus;
use super::gdi::*;
use super::geometry::*;
use super::read::{utf16, Reader, MAX_LIST};
use super::svg::*;

/// Records read. A drawing of an office has a few thousands.
const MAX_RECORDS: usize = 1_000_000;
/// Largest side of a picture in points, that of a PDF page.
const MAX_SIZE: f64 = 14_400.0;

const EOF: u32 = 14;
const MOVE_TO: u32 = 27;
const LINE_TO: u32 = 54;
const COMMENT: u32 = 70;

pub fn is_emf(data: &[u8]) -> bool {
    data.starts_with(&[1, 0, 0, 0]) && data.get(40..44) == Some(b" EMF")
}

/// Part of the file that is drawn. Newer programs write the same drawing twice, in
/// the older records and in the newer ones, or only in the newer ones.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    Older,
    Newer,
}

struct Header {
    /// Around the drawing, in pixels.
    bounds: Rect,
    /// The picture, in hundredths of millimeter.
    frame: Rect,
    /// Pixels in one hundredth of millimeter.
    density: Point,
}

/// `depth`: how many drawings hold this one as an image.
pub fn to_svg(data: &[u8], depth: u32) -> Option<Vec<u8>> {
    let header = Header::read(data)?;
    let Some(only_newer) = find_newer(data) else {
        return play(data, &header, Part::Older, depth)?.finish();
    };
    let newer = play(data, &header, Part::Newer, depth);
    // Everything was understood.
    let exact = matches!(&newer, Some(canvas) if canvas.missing == 0);
    if only_newer || exact {
        return newer?.finish();
    }
    let older = play(data, &header, Part::Older, depth);
    // `play` gives nothing when nothing is drawn.
    [older, newer]
        .into_iter()
        .flatten()
        .min_by_key(|canvas| canvas.missing)?
        .finish()
}

/// Records with their type and content. Stops at the first wrong size: what comes
/// before can be shown.
fn records(data: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    let mut rest = data;
    std::iter::from_fn(move || {
        let mut r = Reader::new(rest);
        let (kind, size) = (r.u32()?, r.size()?);
        let content = rest.get(8..size)?;
        rest = &rest[size..];
        Some((kind, content))
    })
    .take_while(|(kind, _)| *kind != EOF)
    .take(MAX_RECORDS)
}

/// Newer records of a comment.
fn newer_records(content: &[u8]) -> Option<&[u8]> {
    let mut r = Reader::new(content);
    let len = r.size()?;
    let comment = r.take(len.min(r.rest().len()))?;
    comment.strip_prefix(b"EMF+")
}

/// Whether the drawing is only in the newer records. `None` without any.
fn find_newer(data: &[u8]) -> Option<bool> {
    let first = records(data)
        .filter(|(kind, _)| *kind == COMMENT)
        .find_map(|(_, content)| newer_records(content))?;
    let mut r = Reader::new(first);
    let is_header = r.u16()? == 0x4001;
    is_header.then_some(r.u16()? & 1 == 0)
}

impl Header {
    fn read(data: &[u8]) -> Option<Self> {
        let mut r = Reader::at(data, 8)?;
        let bounds = r.longs()?;
        let frame = r.longs()?;
        let mut r = Reader::at(data, 72)?;
        let [width, height] = r.longs()?;
        let [mut across, mut down] = r.longs()?;
        // Added later, more precise: micrometers.
        let more = Reader::at(data, 100).and_then(|mut r| r.longs::<2>());
        let size = Reader::at(data, 4)?.size()?;
        if let (Some([x, y]), 108..) = (more, size) {
            let close = |fine: f64, rough: f64| (fine / 1000.0 - rough).abs() <= 1.0;
            if close(x, across) && close(y, down) {
                (across, down) = (x / 1000.0, y / 1000.0);
            }
        }
        let density = if width > 0.0 && height > 0.0 && across > 0.0 && down > 0.0 {
            (width / across / 100.0, height / down / 100.0)
        } else {
            // A screen.
            (96.0 / 2540.0, 96.0 / 2540.0)
        };
        Some(Self {
            bounds,
            frame,
            density,
        })
    }

    /// Bounds of the drawing in hundredths of millimeter.
    fn drawn(&self) -> Rect {
        let (x, y) = self.density;
        let [left, top, right, bottom] = self.bounds;
        // The last pixels are in it.
        [left / x, top / y, (right + 1.0) / x, (bottom + 1.0) / y]
    }
}

/// Draws in the frame of the header, or around the drawing when the frame is wrong.
fn play(data: &[u8], header: &Header, part: Part, depth: u32) -> Option<Canvas> {
    let pages = [header.frame, header.drawn()];
    let mut pages = pages.into_iter().filter(|p| p[0] < p[2] && p[1] < p[3]);
    pages.find_map(|page| {
        let canvas = play_in(data, page, header.density, part, depth);
        (canvas.drawn > 0 || canvas.budget.exceeded).then_some(canvas)
    })
}

fn play_in(data: &[u8], page: Rect, density: Point, part: Part, depth: u32) -> Canvas {
    let point = 72.0 / 2540.0;
    let (width, height) = ((page[2] - page[0]) * point, (page[3] - page[1]) * point);
    let scale = (MAX_SIZE / width.max(height)).min(1.0);
    let canvas = Canvas::new((width * scale, height * scale), depth);
    let unit = canvas.point() * scale * point;
    let base = Matrix::shift(-page[0] * density.0, -page[1] * density.1)
        .then(&Matrix::scale(unit / density.0, unit / density.1));
    let mut player = Player::new(canvas, base, (density.0 * 100.0, density.1 * 100.0));
    let mut plus = Plus::new(base, depth);
    for (kind, content) in records(data) {
        if player.canvas.budget.exceeded {
            break;
        }
        if part == Part::Newer {
            if let Some(records) = (kind == COMMENT).then(|| newer_records(content)).flatten() {
                player.flush();
                player.canvas.muted = false;
                plus.play(records, &mut player.canvas);
            }
            // The older records are only drawn where the newer ones ask for it.
            player.canvas.muted = !plus.older;
        }
        if !matches!(kind, MOVE_TO | LINE_TO) {
            player.flush_line();
        }
        // A record that is too short is skipped.
        let _ = record(&mut player, kind, content);
    }
    player.flush();
    player.canvas.muted = false;
    player.canvas
}

/// Combination of clipping regions.
fn combination(mode: u32) -> Combine {
    match mode {
        1 => Combine::And,
        2 => Combine::Or,
        3 => Combine::Xor,
        4 => Combine::Exclude,
        _ => Combine::Replace,
    }
}

fn record(p: &mut Player, kind: u32, content: &[u8]) -> Option<()> {
    let mut r = Reader::new(content);
    match kind {
        2..=6 | 85..=89 => {
            let short = kind >= 85;
            r.take(16)?;
            let count = r.size()?;
            let points = r.points(count, short)?;
            match if short { kind - 83 } else { kind } {
                2 => p.draw(Path::beziers(&points), false, true),
                3 => p.draw(Path::polyline(&points, true), true, true),
                4 => p.draw(Path::polyline(&points, false), false, true),
                5 => {
                    let curves = points.chunks_exact(3);
                    let segments = curves.map(|c| Segment::Curve([c[0], c[1], c[2]])).collect();
                    p.draw_to(Path { segments });
                }
                _ => {
                    let segments = points.into_iter().map(Segment::Line).collect();
                    p.draw_to(Path { segments });
                }
            }
        }
        7 | 8 | 90 | 91 => {
            r.take(16)?;
            let (count, total) = (r.size()?, r.size()?);
            let mut counts = Reader::new(r.items(count, 4)?);
            let points = r.points(total, kind >= 90)?;
            let (closed, mut rest) = (matches!(kind, 8 | 91), &points[..]);
            let mut path = Path::default();
            for _ in 0..count {
                let (one, others) = rest.split_at_checked(counts.size()?)?;
                path.add_polyline(one, closed);
                rest = others;
            }
            p.draw(path, closed, true);
        }
        9 => p.set_extent(true, r.points(1, false)?[0]),
        10 => p.state.window.0 = r.points(1, false)?[0],
        11 => p.set_extent(false, r.points(1, false)?[0]),
        12 => p.state.view.0 = r.points(1, false)?[0],
        15 => {
            let [x, y] = r.longs()?;
            let brush = Brush::Solid(p.color(r.u32()?));
            p.fill_region(Path::rect([x, y, x + 1.0, y + 1.0]), &brush);
        }
        17 => p.state.mode = r.u32()?,
        18 => p.state.back_opaque = r.u32()? == 2,
        19 => p.state.even_odd = r.u32()? != 2,
        20 => p.state.raster = r.u32()?,
        22 => p.state.align = r.u32()?,
        24 => p.state.text_color = p.color(r.u32()?),
        25 => p.state.back_color = p.color(r.u32()?),
        26 => p.canvas.missing += 1,
        27 => p.state.position = r.points(1, false)?[0],
        29 => p.clip_with(Combine::Exclude, Path::rect(r.longs()?)),
        30 => p.clip_with(Combine::And, Path::rect(r.longs()?)),
        31 => p.scale_extent(false, r.longs()?),
        32 => p.scale_extent(true, r.longs()?),
        33 => p.save(),
        34 => p.restore(r.i32()?),
        35 => p.state.world = Matrix(r.floats()?),
        36 => {
            let change = Matrix(r.floats()?);
            p.state.world = match r.u32()? {
                1 => Matrix::IDENTITY,
                2 => change.then(&p.state.world),
                3 => p.state.world.then(&change),
                4 => change,
                _ => return None,
            };
        }
        37 => match r.u32()? {
            index if index & 0x8000_0000 != 0 => {
                p.select_object(stock(index & 0x7fff_ffff)?);
            }
            index => p.select(index),
        },
        38 => {
            let (index, style) = (r.u32()?, r.u32()?);
            let [width, _] = r.longs()?;
            let pen = Pen::styled(style & 15, width.abs(), p.color(r.u32()?));
            p.create(index, Object::Pen(Rc::new(pen)));
        }
        39 => {
            let index = r.u32()?;
            let brush = Brush::styled(r.u32()?, p.color(r.u32()?), r.u32()?);
            p.create(index, Object::Brush(brush));
        }
        40 => p.delete(r.u32()?),
        41 => {
            let [x, y] = r.longs()?;
            let radius = f64::from(r.u32()?);
            let [start, sweep] = r.floats()?;
            let area = [x - radius, y - radius, x + radius, y + radius];
            // The angles turn counterclockwise.
            p.sector(area, -start.to_radians(), -sweep.to_radians(), Arc::Joined);
        }
        42 => p.draw(Path::ellipse(r.longs()?), true, true),
        43 => p.draw(Path::rect(r.longs()?), true, true),
        44 => {
            let area = r.longs()?;
            let corner = r.points(1, false)?[0];
            p.draw(Path::round_rect(area, corner), true, true);
        }
        45 | 46 | 47 | 55 => {
            let area = r.longs()?;
            let ends = r.points(2, false)?;
            let arc = match kind {
                45 => Arc::Open,
                46 => Arc::Chord,
                47 => Arc::Pie,
                _ => Arc::Joined,
            };
            p.arc(area, ends[0], ends[1], arc);
        }
        48 => p.select(r.u32()?),
        49 => {
            let index = r.u32()?;
            r.u16()?;
            let count = usize::from(r.u16()?);
            p.create(index, Player::palette(r.items(count, 4)?));
        }
        54 => {
            let segments = vec![Segment::Line(r.points(1, false)?[0])];
            p.draw_to(Path { segments });
        }
        56 | 92 => {
            r.take(16)?;
            let count = r.size()?;
            let points = r.points(count, kind == 92)?;
            poly_draw(p, &points, r.take(count)?);
        }
        57 => p.state.clockwise = r.u32()? == 2,
        58 => p.state.miter = f64::from(r.u32()?),
        59 => p.begin_path(),
        60 => p.recording = false,
        61 => p.close_figure(),
        62 => p.draw_path(true, false),
        63 => p.draw_path(true, true),
        64 => p.draw_path(false, true),
        66 => p.canvas.missing += 1,
        67 => p.clip_path(combination(r.u32()?)),
        68 => {
            p.recording = false;
            p.path = Path::default();
        }
        71 | 72 | 74 => {
            r.take(16)?;
            let size = r.size()?;
            let mut brush = p.state.brush.clone();
            if kind != 74 {
                if let Some(Object::Brush(b)) = p.objects.get(&r.u32()?) {
                    brush = b.clone();
                }
            }
            if kind == 72 {
                r.take(8)?;
                p.canvas.missing += 1;
            }
            let path = region(r.take(size)?)?;
            p.fill_region(path, &brush);
        }
        75 => {
            let (size, mode) = (r.size()?, r.u32()?);
            if size == 0 {
                p.state.clip = Clip::default();
            } else {
                p.clip_region(combination(mode), region(r.take(size)?)?);
            }
        }
        76 | 77 | 78 | 114 | 116 => bitmap(p, kind, content)?,
        79 => slanted_bitmap(p, content)?,
        80 | 81 => {
            r.take(16)?;
            let [x, y, src_x, src_y, src_width, src_height] = r.longs()?;
            let source = Source::read(&mut r)?;
            r.u32()?;
            let (raster, width, height) = if kind == 81 {
                let raster = r.u32()?;
                (raster, r.long()?, r.long()?)
            } else {
                (SRC_COPY, src_width, src_height)
            };
            let area = [x, y, width, height];
            if source.is_empty() {
                p.flush();
                p.blank(area, raster);
                return Some(());
            }
            let Some(picture) = source.picture(content, false, &mut p.canvas.budget) else {
                p.canvas.missing += 1;
                return None;
            };
            // The part is given from the lowest row.
            let total = f64::from(picture.image.height());
            let top = if source.is_bottom_up(content) {
                total - src_y - src_height
            } else {
                src_y
            };
            let (picture, part) = picture.crop([src_x, top, src_width, src_height])?;
            let place = part.then(&Matrix::unit_to(area));
            p.picture(picture, place, raster, 1.0);
        }
        82 => {
            let index = r.u32()?;
            let [height, _, angle, _, bold] = r.longs()?;
            let flags = r.take(8)?;
            let font = Font {
                height,
                angle,
                weight: weight(bold),
                italic: flags[0] != 0,
                underline: flags[1] != 0,
                strike: flags[2] != 0,
                charset: flags[3],
                family: utf16(r.take(64.min(r.rest().len()))?),
            };
            p.create(index, Object::Font(Rc::new(font.known())));
        }
        83 | 84 | 96 | 97 => {
            r.take(16)?;
            r.take(12)?;
            let count = if kind >= 96 { r.size()? } else { 1 };
            for _ in 0..count.min(MAX_RECORDS) {
                text(p, &mut r, content, matches!(kind, 84 | 97))?;
            }
        }
        93 | 94 => {
            let index = r.u32()?;
            r.u32()?;
            let source = Source::read(&mut r)?;
            let picture = source.picture(content, false, &mut p.canvas.budget);
            let brush = pattern(&mut p.canvas, picture, kind == 93);
            p.create(index, brush);
        }
        95 => {
            let index = r.u32()?;
            r.take(16)?;
            let (style, width) = (r.u32()?, r.u32()?);
            let (brush, color) = (r.u32()?, p.color(r.u32()?));
            r.u32()?;
            let mut pen = Pen::styled(style, f64::from(width), color);
            if style & 0x10000 == 0 {
                pen.width = 0.0;
            }
            if brush == 1 {
                pen.color = None;
            }
            if style & 15 == 7 {
                let count = r.size()?.min(16);
                let lengths = Reader::new(r.items(count, 4)?);
                let mut lengths = lengths;
                pen.dashes = (0..count)
                    .map_while(|_| lengths.u32())
                    .map(f64::from)
                    .collect();
            }
            p.create(index, Object::Pen(Rc::new(pen)));
        }
        108 => small_text(p, &mut r)?,
        118 => gradient(p, &mut r)?,
        _ => {}
    }
    Some(())
}

/// Objects that are not in the file.
fn stock(index: u32) -> Option<Object> {
    let brush = |shade: u8| Object::Brush(Brush::Solid([shade, shade, shade, 255]));
    Some(match index {
        0 => brush(255),
        1 => brush(192),
        2 => brush(128),
        3 => brush(64),
        4 => brush(0),
        5 => Object::Brush(Brush::None),
        6 => Object::Pen(Rc::new(Pen::plain(Some(WHITE)))),
        7 => Object::Pen(Rc::new(Pen::plain(Some(BLACK)))),
        8 => Object::Pen(Rc::new(Pen::plain(None))),
        10 | 11 | 16 => Object::Font(Rc::new(Font {
            family: "Courier New".into(),
            ..Font::default()
        })),
        12..=14 | 17 => Object::Font(Rc::new(Font::default())),
        _ => return None,
    })
}

/// Brush that repeats an image. `mono`: its black and white are replaced with the
/// colors of the text and of its background.
pub fn pattern(canvas: &mut Canvas, picture: Option<Picture>, mono: bool) -> Object {
    let Some(picture) = picture else {
        canvas.missing += 1;
        return Object::Other;
    };
    let size = picture.image.dimensions();
    if mono && size.0 <= 64 && size.1 <= 64 {
        return Object::Brush(Brush::Mono(Rc::new(picture)));
    }
    let Some(uri) = picture.uri() else {
        return Object::Other;
    };
    Object::Brush(Brush::Pattern(canvas.tiles(&uri, size)))
}

fn poly_draw(p: &mut Player, points: &[Point], kinds: &[u8]) {
    let mut path = Path::default();
    let mut i = 0;
    while let (Some(point), Some(kind)) = (points.get(i), kinds.get(i)) {
        let mut last = *kind;
        match kind & 6 {
            6 => path.segments.push(Segment::Move(*point)),
            2 => path.segments.push(Segment::Line(*point)),
            4 => {
                let (Some(curve), Some(kind)) = (points.get(i..i + 3), kinds.get(i + 2)) else {
                    break;
                };
                path.segments
                    .push(Segment::Curve([curve[0], curve[1], curve[2]]));
                last = *kind;
                i += 2;
            }
            _ => {}
        }
        if last & 1 != 0 {
            path.segments.push(Segment::Close);
        }
        i += 1;
    }
    if !matches!(path.segments.first(), Some(Segment::Move(_))) {
        path.segments.insert(0, Segment::Move(p.state.position));
    }
    if let Some(end) = points.last() {
        p.state.position = *end;
    }
    p.draw(path, false, true);
}

/// Rectangles of a region.
fn region(data: &[u8]) -> Option<Path> {
    let mut r = Reader::new(data);
    let header = r.size()?;
    r.u32()?;
    let count = r.size().filter(|count| *count <= MAX_LIST / 5)?;
    let mut rects = Reader::at(data, header)?;
    let mut rects = Reader::new(rects.items(count, 16)?);
    let mut path = Path::default();
    for _ in 0..count {
        path.segments.extend(Path::rect(rects.longs()?).segments);
    }
    Some(path)
}

/// Places of a bitmap in its record.
struct Source {
    header: (usize, usize),
    bits: (usize, usize),
}

impl Source {
    fn read(r: &mut Reader) -> Option<Self> {
        Some(Self {
            header: (r.size()?, r.size()?),
            bits: (r.size()?, r.size()?),
        })
    }

    fn is_empty(&self) -> bool {
        self.header.1 == 0
    }

    /// Part of a record. The places are counted from its type and size, which are
    /// not in the content.
    fn part(content: &[u8], (offset, len): (usize, usize)) -> Option<&[u8]> {
        let start = offset.checked_sub(8)?;
        content.get(start..start.checked_add(len)?)
    }

    fn picture(&self, content: &[u8], alpha: bool, budget: &mut Budget) -> Option<Picture> {
        let header = Self::part(content, self.header)?;
        dib::read(header, Self::part(content, self.bits)?, alpha, budget)
    }

    fn is_bottom_up(&self, content: &[u8]) -> bool {
        let header = Self::part(content, self.header).unwrap_or_default();
        let height = Reader::at(header, 8).and_then(|mut r| r.i32());
        header.starts_with(&[12]) || height.unwrap_or(0) > 0
    }
}

/// Records that copy a part of an image.
fn bitmap(p: &mut Player, kind: u32, content: &[u8]) -> Option<()> {
    let mut r = Reader::new(content);
    r.take(16)?;
    let area @ [_, _, width, height] = r.longs()?;
    let raster = r.u32()?;
    let [src_x, src_y] = r.longs()?;
    let source_matrix = Matrix(r.floats()?);
    r.take(8)?;
    let source = Source::read(&mut r)?;
    let [src_width, src_height] = match kind {
        77 | 114 | 116 => r.longs()?,
        _ => [width, height],
    };
    if source.is_empty() {
        p.flush();
        p.blank(area, raster);
        return Some(());
    }
    // The part is given in units that a transform can change.
    let source_scale = source_matrix.linear();
    let (x, y) = source_matrix.apply((src_x, src_y));
    let (w, h) = source_scale.apply((src_width, src_height));

    let [_, _, opacity, format] = raster.to_le_bytes();
    let alpha = kind == 114 && format == 1;
    let Some(picture) = source.picture(content, alpha, &mut p.canvas.budget) else {
        p.canvas.missing += 1;
        return None;
    };
    let (w, h) = if kind == 76 || kind == 78 {
        (w.abs(), h.abs())
    } else {
        (w, h)
    };
    let (mut picture, part) = picture.crop([x, y, w, h])?;
    let place = part.then(&Matrix::unit_to(area));
    match kind {
        114 => p.picture(picture, place, SRC_COPY, f64::from(opacity) / 255.0),
        116 => {
            let [r, g, b, _] = plain_color(raster);
            picture.each(|c| if c[..3] == [r, g, b] { [0; 4] } else { c });
            p.picture(picture, place, SRC_COPY, 1.0);
        }
        78 => {
            // The mask is not applied.
            p.canvas.missing += 1;
            p.picture(picture, place, SRC_COPY, 1.0);
        }
        _ => p.picture(picture, place, raster, 1.0),
    }
    Some(())
}

/// Image in a parallelogram.
fn slanted_bitmap(p: &mut Player, content: &[u8]) -> Option<()> {
    let mut r = Reader::new(content);
    r.take(16)?;
    let corners = r.points(3, false)?;
    let part = r.longs()?;
    r.take(24 + 8)?;
    let source = Source::read(&mut r)?;
    let picture = source.picture(content, false, &mut p.canvas.budget)?;
    let (picture, part) = picture.crop(part)?;
    let [a, b, c] = corners[..] else { return None };
    let place = Matrix([b.0 - a.0, b.1 - a.1, c.0 - a.0, c.1 - a.1, a.0, a.1]);
    p.picture(picture, part.then(&place), SRC_COPY, 1.0);
    Some(())
}

/// One text, described at the start of `r`. Its characters are further in the
/// record.
fn text(p: &mut Player, r: &mut Reader, content: &[u8], wide: bool) -> Option<()> {
    let at = r.points(1, false)?[0];
    let (count, offset, options) = (r.size()?, r.size()?, r.u32()?);
    let rect = r.longs()?;
    let spaces = r.size()?;
    let unit = if wide { 2 } else { 1 };
    let bytes = Source::part(content, (offset, count.checked_mul(unit)?))?;
    if !p.canvas.budget.text(count) {
        return None;
    }
    let mut lengths: Vec<f64> = Vec::new();
    // Two lengths for each character, across and down.
    let pairs = options & 0x2000 != 0;
    if spaces != 0 {
        let size = count.checked_mul(if pairs { 8 } else { 4 })?;
        if let Some(list) = Source::part(content, (spaces, size)) {
            let step = if pairs { 8 } else { 4 };
            lengths = list
                .chunks_exact(step)
                .filter_map(|c| Reader::new(c).long())
                .collect();
        }
    }
    let run = run_of(p, at, bytes, wide, lengths, options, Some(rect));
    p.text(run);
    Some(())
}

/// Text from its bytes, and the length of each of its units.
fn run_of(
    p: &mut Player,
    at: Point,
    bytes: &[u8],
    wide: bool,
    lengths: Vec<f64>,
    options: u32,
    rect: Option<Rect>,
) -> Run {
    let font = p.state.font.clone();
    let mut text: Vec<char> = Vec::new();
    let mut advances: Vec<f64> = Vec::new();
    let mut lengths_left = lengths.iter().copied();
    if !wide {
        text = super::charset::decode(bytes, font.charset);
        advances = lengths;
    } else {
        let units = bytes
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]));
        if options & 0x10 != 0 {
            for index in units {
                let known = glyph_char(index, &font.family);
                p.canvas.missing += usize::from(known.is_none());
                text.push(known.unwrap_or(' '));
            }
            advances = lengths;
        } else {
            for c in char::decode_utf16(units) {
                let c = c.unwrap_or(' ');
                text.push(c);
                advances.extend(
                    lengths_left
                        .by_ref()
                        .take(c.len_utf16())
                        .reduce(|a, b| a + b),
                );
            }
        }
    }
    let known =
        !advances.is_empty() && advances.len() == text.len() && advances.iter().any(|a| *a != 0.0);
    Run {
        at,
        advances: known.then_some(advances),
        text,
        options,
        rect,
    }
}

fn small_text(p: &mut Player, r: &mut Reader) -> Option<()> {
    let at = r.points(1, false)?[0];
    let (count, options) = (r.size()?, r.u32()?);
    r.take(12)?;
    let rect = if options & 0x100 == 0 {
        Some(r.longs()?)
    } else {
        None
    };
    let wide = options & 0x200 == 0;
    let bytes = r.items(count, if wide { 2 } else { 1 })?;
    if p.canvas.budget.text(count) {
        let run = run_of(p, at, bytes, wide, Vec::new(), options, rect);
        p.text(run);
    }
    Some(())
}

fn gradient(p: &mut Player, r: &mut Reader) -> Option<()> {
    r.take(16)?;
    let (corners, count, mode) = (r.size()?, r.size()?, r.u32()?);
    let mut list = Reader::new(r.items(corners, 16)?);
    let mut points: Vec<(Point, Color)> = Vec::with_capacity(corners);
    for _ in 0..corners {
        let at = (list.long()?, list.long()?);
        let mut part = || Some((list.u16()? >> 8) as u8);
        let color = [part()?, part()?, part()?, 255];
        part()?;
        points.push((at, color));
    }
    let matrix = p.matrix();
    let clip = p.state.clip.clone();
    for _ in 0..count {
        let mut corner = || points.get(r.size()?).copied();
        let (a, b) = (corner()?, corner()?);
        if mode < 2 {
            let along = if mode == 0 {
                (b.0 .0, a.0 .1)
            } else {
                (a.0 .0, b.0 .1)
            };
            let stops = [(0.0, a.1), (1.0, b.1)];
            let paint = p.canvas.linear_gradient([a.0, along], &matrix, &stops);
            let path = Path::rect([a.0 .0, a.0 .1, b.0 .0, b.0 .1]).map(&matrix);
            p.canvas.path(&path, false, Some(&paint), None, &clip);
        } else {
            let c = corner()?;
            // A few plain triangles, less when there are many of them.
            triangle(p, [a, b, c], if count > 200 { 1 } else { 12 });
        }
        if p.canvas.budget.exceeded {
            break;
        }
    }
    Some(())
}

/// Triangle with a color at each corner, cut in `steps` on each side.
fn triangle(p: &mut Player, corners: [(Point, Color); 3], steps: u32) {
    let clip = p.state.clip.clone();
    let matrix = p.matrix();
    let corners = corners.map(|(at, color)| (matrix.apply(at), color));
    let side = f64::from(steps);
    let mix = |i: f64, j: f64| {
        let parts = [1.0 - (i + j) / side, i / side, j / side];
        let sum =
            |value: &dyn Fn(usize) -> f64| -> f64 { (0..3).map(|k| parts[k] * value(k)).sum() };
        let at = (sum(&|k| corners[k].0 .0), sum(&|k| corners[k].0 .1));
        let color = [0, 1, 2].map(|c| sum(&|k| f64::from(corners[k].1[c])).round() as u8);
        (at, [color[0], color[1], color[2], 255])
    };
    for i in 0..steps {
        for j in 0..steps - i {
            let (i, j) = (f64::from(i), f64::from(j));
            let mut one = |a: Point, b: Point, c: Point| {
                let points = [a, b, c].map(|(i, j)| mix(i, j).0);
                let middle = mix((a.0 + b.0 + c.0) / 3.0, (a.1 + b.1 + c.1) / 3.0).1;
                let paint = Paint::Color(middle);
                // The line hides the gaps between the triangles.
                let stroke = Stroke {
                    paint: paint.clone(),
                    width: 0.3,
                    cap: Cap::Round,
                    join: Join::Round,
                    miter: 4.0,
                    dashes: Vec::new(),
                    offset: 0.0,
                };
                let path = Path::polyline(&points, true);
                p.canvas
                    .path(&path, false, Some(&paint), Some(&stroke), &clip);
            };
            one((i, j), (i + 1.0, j), (i, j + 1.0));
            if i + j + 1.5 < side {
                one((i + 1.0, j), (i + 1.0, j + 1.0), (i, j + 1.0));
            }
        }
    }
}
