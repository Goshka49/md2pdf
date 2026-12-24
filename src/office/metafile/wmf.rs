//! Records of the WMF format ([MS-WMF]), older than EMF.

use std::rc::Rc;

use super::charset;
use super::dib::{self, Picture};
use super::emf::{self, pattern};
use super::gdi::*;
use super::geometry::*;
use super::read::{Reader, MAX_LIST};
use super::svg::*;

const MAX_RECORDS: usize = 1_000_000;
const EOF: u16 = 0;
const LINE_TO: u16 = 0x0213;
const MOVE_TO: u16 = 0x0214;

/// Side given to a picture without size, when its units are unknown.
const DEFAULT_SIZE: f64 = 400.0;

pub fn to_svg(data: &[u8], depth: u32) -> Option<Vec<u8>> {
    let mut placed = None;
    let mut rest = data;
    if data.starts_with(&[0xd7, 0xcd, 0xc6, 0x9a]) {
        let mut r = Reader::at(data, 6)?;
        let area = r.shorts::<4>()?;
        let inch = f64::from(r.u16()?);
        placed = Some((area, if inch > 0.0 { inch } else { 1440.0 }));
        rest = data.get(22..)?;
    }
    let mut r = Reader::new(rest);
    let (kind, header) = (r.u16()?, r.u16()?);
    if !matches!(kind, 1 | 2) || header != 9 {
        return None;
    }
    let rest = rest.get(18..)?;

    // Some programs hide the same picture as EMF in the comments.
    if let Some(newer) = embedded_emf(rest) {
        if let Some(svg) = emf::is_emf(&newer)
            .then(|| emf::to_svg(&newer, depth))
            .flatten()
        {
            return Some(svg);
        }
    }

    let page = match placed {
        Some((area, inch)) if area[0] != area[2] && area[1] != area[3] => Page {
            area,
            unit: 72.0 / inch,
            depth,
        },
        _ => Page::find(rest, depth)?,
    };
    let canvas = page.play(rest);
    if canvas.drawn > 0 || canvas.budget.exceeded {
        return canvas.finish();
    }
    // The size of the header can be wrong.
    Page::around(rest, page.unit, depth)?.play(rest).finish()
}

/// Records with their function and content.
fn records(data: &[u8]) -> impl Iterator<Item = (u16, &[u8])> {
    let mut rest = data;
    std::iter::from_fn(move || {
        let mut r = Reader::new(rest);
        let size = r.size()?.checked_mul(2)?;
        let function = r.u16()?;
        // The last record can be cut, or its size wrong.
        let content = rest.get(6..size.min(rest.len()))?;
        rest = rest.get(size..).unwrap_or_default();
        Some((function, content))
    })
    .take_while(|(function, _)| *function != EOF)
    .take(MAX_RECORDS)
}

/// EMF file cut in the comments of a WMF.
fn embedded_emf(data: &[u8]) -> Option<Vec<u8>> {
    let mut file = Vec::new();
    for (function, content) in records(data) {
        let mut r = Reader::new(content);
        if function != 0x0626 || r.u16() != Some(15) {
            continue;
        }
        r.u16()?;
        if r.u32()? != 0x4346_4d57 {
            continue;
        }
        // Type, version, checksum, flags, count of the parts.
        r.take(4 + 4 + 2 + 4 + 4)?;
        let (len, left) = (r.size()?, r.size()?);
        r.size()?;
        file.extend_from_slice(r.take(len)?);
        if left == 0 {
            return Some(file);
        }
    }
    None
}

/// The picture in units of the drawing: two opposite corners, which tell the
/// direction of the axes.
#[derive(Clone, Copy)]
struct Page {
    area: Rect,
    /// Points in one unit.
    unit: f64,
    depth: u32,
}

impl Page {
    /// Page of a file without the header that gives it: its first window, or what
    /// is around the drawing.
    fn find(data: &[u8], depth: u32) -> Option<Self> {
        let (mut origin, mut extent, mut mode) = ((0.0, 0.0), None, 1);
        for (function, content) in records(data) {
            let mut r = Reader::new(content);
            match function {
                0x0103 => mode = r.u16()?,
                0x020b => {
                    let [y, x] = r.shorts()?;
                    origin = (x, y);
                }
                0x020c if extent.is_none() => {
                    let [y, x] = r.shorts()?;
                    extent = (x != 0.0 && y != 0.0).then_some((x, y));
                }
                _ => {}
            }
            if extent.is_some() {
                break;
            }
        }
        // Points in one unit, when the units have a size.
        let unit = match mode {
            2 => 72.0 / 254.0,
            3 => 72.0 / 2540.0,
            4 => 0.72,
            5 => 0.072,
            6 => 0.05,
            _ => 0.0,
        };
        match extent {
            Some((x, y)) => Some(Self {
                area: [origin.0, origin.1, origin.0 + x, origin.1 + y],
                unit,
                depth,
            }),
            None => {
                let mut page = Self::around(data, unit, depth)?;
                if unit > 0.0 {
                    // The vertical axis of these units goes up.
                    let [left, top, right, bottom] = page.area;
                    page.area = [left, bottom, right, top];
                }
                Some(page)
            }
        }
    }

    /// Page around all that is drawn.
    fn around(data: &[u8], unit: f64, depth: u32) -> Option<Self> {
        // One unit of the drawing is one unit of this page, whatever its window.
        let area = [0.0, 0.0, SIDE, SIDE];
        let extent = Self { area, unit, depth }.draw(data, false).extent;
        let [left, top, right, bottom] = extent;
        (left < right && top < bottom).then_some(Self {
            area: extent,
            unit,
            depth,
        })
    }

    fn play(&self, data: &[u8]) -> Canvas {
        self.draw(data, true)
    }

    fn draw(&self, data: &[u8], windows: bool) -> Canvas {
        let [left, top, right, bottom] = self.area;
        let (width, height) = (right - left, bottom - top);
        let longest = width.abs().max(height.abs());
        // Without units, pixels of a screen are likely, unless there are too many.
        let unit = match self.unit {
            0.0 if longest <= 1000.0 => 0.75,
            0.0 => DEFAULT_SIZE / longest,
            unit => unit,
        };
        let unit = unit.min(14_400.0 / longest);
        let canvas = Canvas::new((width.abs() * unit, height.abs() * unit), self.depth);
        let base = Matrix::scale(SIDE / longest, SIDE / longest);
        let mut player = Player::new(canvas, base, (1.0, 1.0));
        player.hairline = 0.5 * player.canvas.point();
        player.state.mode = 8;
        player.state.window = ((left, top), (width, height));
        player.state.view = ((0.0, 0.0), (width.abs(), height.abs()));
        for (function, content) in records(data) {
            if player.canvas.budget.exceeded {
                break;
            }
            if !matches!(function, LINE_TO | MOVE_TO) {
                player.flush_line();
            }
            if !windows && matches!(function, 0x020b | 0x020c | 0x020f | 0x0410) {
                continue;
            }
            // A record that is too short is skipped.
            let _ = record(&mut player, function, content);
        }
        player.flush();
        player.canvas
    }
}

fn swap([y, x]: [f64; 2]) -> Point {
    (x, y)
}

/// Rectangle from its bottom, right, top and left.
fn area([bottom, right, top, left]: [f64; 4]) -> Rect {
    [left, top, right, bottom]
}

fn record(p: &mut Player, function: u16, content: &[u8]) -> Option<()> {
    let mut r = Reader::new(content);
    match function {
        0x001e => p.save(),
        0x0127 => p.restore(i32::from(r.i16()?)),
        0x0102 => p.state.back_opaque = r.u16()? == 2,
        0x0104 => p.state.raster = u32::from(r.u16()?),
        0x0106 => p.state.even_odd = r.u16()? != 2,
        0x012e => p.state.align = u32::from(r.u16()?),
        0x0201 => p.state.back_color = p.color(r.u32()?),
        0x0209 => p.state.text_color = p.color(r.u32()?),
        0x020b => p.state.window.0 = swap(r.shorts()?),
        0x020c => p.set_extent(true, swap(r.shorts()?)),
        0x020f => {
            let (x, y) = swap(r.shorts()?);
            p.state.window.0 .0 += x;
            p.state.window.0 .1 += y;
        }
        0x0410 => {
            let [yd, yn, xd, xn] = r.shorts()?;
            p.scale_extent(true, [xn, xd, yn, yd]);
        }
        0x0415 => p.clip_with(Combine::Exclude, Path::rect(area(r.shorts()?))),
        0x0416 => p.clip_with(Combine::And, Path::rect(area(r.shorts()?))),
        0x012c => match p.objects.get(&u32::from(r.u16()?)) {
            Some(Object::Region(path)) => {
                let path = (**path).clone();
                p.clip_with(Combine::Replace, path);
            }
            _ => p.state.clip = Clip::default(),
        },
        0x012b => {
            if let Some(Object::Region(path)) = p.objects.get(&u32::from(r.u16()?)) {
                let (path, brush) = ((**path).clone(), p.state.brush.clone());
                p.fill_region(path, &brush);
            }
        }
        0x0228 => {
            let (region, brush) = (u32::from(r.u16()?), u32::from(r.u16()?));
            let found = (p.objects.get(&region), p.objects.get(&brush));
            if let (Some(Object::Region(path)), Some(Object::Brush(brush))) = found {
                let (path, brush) = ((**path).clone(), brush.clone());
                p.fill_region(path, &brush);
            }
        }
        0x012d => p.select(u32::from(r.u16()?)),
        0x01f0 => p.delete(u32::from(r.u16()?)),
        0x02fa => {
            let style = u32::from(r.u16()?);
            let [width, _] = r.shorts()?;
            let pen = Pen::styled(style, width.abs(), p.color(r.u32()?));
            p.create_next(Object::Pen(Rc::new(pen)));
        }
        0x02fb => {
            let [height, _, angle, _, bold] = r.shorts()?;
            let flags = r.take(8)?;
            let name = r.rest();
            let name = name.split(|b| *b == 0).next().unwrap_or(name);
            let family = charset::decode(name, 0);
            let font = Font {
                height,
                angle,
                weight: weight(bold),
                italic: flags[0] != 0,
                underline: flags[1] != 0,
                strike: flags[2] != 0,
                charset: flags[3],
                family: family.into_iter().take(32).collect(),
            };
            p.create_next(Object::Font(Rc::new(font.known())));
        }
        0x02fc => {
            let style = u32::from(r.u16()?);
            let brush = Brush::styled(style, p.color(r.u32()?), u32::from(r.u16()?));
            p.create_next(Object::Brush(brush));
        }
        0x0142 => {
            let mono = r.u16()? == 3 && Reader::at(content, 18)?.u16()? == 1;
            r.u16()?;
            let picture = dib::read_packed(r.rest(), &mut p.canvas.budget);
            let object = pattern(&mut p.canvas, picture, mono);
            p.create_next(object);
        }
        0x01f9 => {
            // A bitmap that depends on the screen: 32 bytes of header, 18 unused.
            let picture = old_bitmap(content, 32, &mut p.canvas.budget);
            let object = pattern(&mut p.canvas, picture, content.get(9) == Some(&1));
            p.create_next(object);
        }
        0x00f7 => {
            r.u16()?;
            let count = usize::from(r.u16()?);
            p.create_next(Player::palette(r.items(count, 4)?));
        }
        0x0234 => p.select(u32::from(r.u16()?)),
        0x06ff => {
            let path = region(content).unwrap_or_default();
            // It is kept, even if nothing uses it.
            p.canvas.budget.points(path.segments.len());
            p.create_next(Object::Region(Rc::new(path)));
        }
        0x0213 => {
            let segments = vec![Segment::Line(swap(r.shorts()?))];
            p.draw_to(Path { segments });
        }
        0x0214 => p.state.position = swap(r.shorts()?),
        0x0324 | 0x0325 => {
            let count = usize::from(r.u16()?);
            let points = r.points(count, true)?;
            let closed = function == 0x0324;
            p.draw(Path::polyline(&points, closed), closed, true);
        }
        0x0538 => {
            let count = usize::from(r.u16()?);
            let mut counts = Reader::new(r.items(count, 2)?);
            let mut path = Path::default();
            for _ in 0..count {
                let points = r.points(usize::from(counts.u16()?), true)?;
                path.add_polyline(&points, true);
                if path.segments.len() > MAX_LIST {
                    return None;
                }
            }
            p.draw(path, true, true);
        }
        0x0418 => p.draw(Path::ellipse(area(r.shorts()?)), true, true),
        0x041b => p.draw(Path::rect(area(r.shorts()?)), true, true),
        0x061c => {
            let corner = swap(r.shorts()?);
            p.draw(Path::round_rect(area(r.shorts()?), corner), true, true);
        }
        0x0817 | 0x081a | 0x0830 => {
            let (end, start) = (swap(r.shorts()?), swap(r.shorts()?));
            let kind = match function {
                0x0817 => Arc::Open,
                0x081a => Arc::Pie,
                _ => Arc::Chord,
            };
            p.arc(area(r.shorts()?), start, end, kind);
        }
        0x041f => {
            let brush = Brush::Solid(p.color(r.u32()?));
            let (x, y) = swap(r.shorts()?);
            p.fill_region(Path::rect([x, y, x + 1.0, y + 1.0]), &brush);
        }
        0x061d => {
            let raster = r.u32()?;
            let [height, width, y, x] = r.shorts()?;
            p.blank([x, y, width, height], raster);
        }
        0x0521 => {
            let count = usize::from(r.u16()?);
            let bytes = r.take(count)?;
            if count % 2 == 1 {
                r.u8()?;
            }
            let at = swap(r.shorts()?);
            text(p, at, bytes, None, 0, None);
        }
        0x0a32 => {
            let at = swap(r.shorts()?);
            let count = usize::from(r.u16()?);
            let options = u32::from(r.u16()?);
            let rect = if options & 6 != 0 {
                Some(r.shorts()?)
            } else {
                None
            };
            let bytes = r.take(count)?;
            if count % 2 == 1 {
                r.u8();
            }
            // Two lengths for each character, across and down.
            let step = if options & 0x2000 != 0 { 4 } else { 2 };
            let advances = (0..count).map(|_| Reader::new(r.take(step)?).short());
            let advances = advances.collect();
            text(p, at, bytes, advances, options, rect);
        }
        0x0922 | 0x0940 | 0x0b23 | 0x0b41 | 0x0f43 | 0x0d33 => bitmap(p, function, content)?,
        // The view belongs to who shows the picture, except its moves.
        0x0211 => {
            let (x, y) = swap(r.shorts()?);
            p.state.view.0 .0 += x;
            p.state.view.0 .1 += y;
        }
        _ => {}
    }
    Some(())
}

fn text(
    p: &mut Player,
    at: Point,
    bytes: &[u8],
    advances: Option<Vec<f64>>,
    options: u32,
    rect: Option<Rect>,
) {
    if !p.canvas.budget.text(bytes.len()) {
        return;
    }
    let mut text = charset::decode(bytes, p.state.font.charset);
    // Two bytes make one character in the scripts of Asia, not read here.
    if matches!(p.state.font.charset, 128..=136) && !bytes.is_ascii() {
        p.canvas.missing += 1;
        text.iter_mut()
            .filter(|c| !c.is_ascii())
            .for_each(|c| *c = ' ');
    }
    p.text(Run {
        at,
        text,
        advances: advances.filter(|a| a.iter().any(|a| *a != 0.0)),
        options,
        rect,
    });
}

/// Rows of a region, each one with its left and right edges.
fn region(content: &[u8]) -> Option<Path> {
    let mut r = Reader::new(content);
    r.take(10)?;
    let count = r.u16()?;
    r.take(10)?;
    let mut path = Path::default();
    for _ in 0..count {
        let edges = r.u16()?;
        let [top, bottom] = r.shorts()?;
        for _ in 0..edges / 2 {
            let [left, right] = r.shorts()?;
            path.segments
                .extend(Path::rect([left, top, right, bottom]).segments);
            if path.segments.len() > MAX_LIST {
                return None;
            }
        }
        r.u16()?;
    }
    Some(path)
}

/// Bitmap of the first versions of Windows, whose pixels start at `start`. Those
/// whose colors depend on the screen are not read.
fn old_bitmap(data: &[u8], start: usize, budget: &mut Budget) -> Option<Picture> {
    let mut r = Reader::new(data);
    r.u16()?;
    let (width, height) = (r.u16()?, r.u16()?);
    let stride = usize::from(r.u16()?);
    let (planes, depth) = (r.u8()?, r.u8()?);
    if planes != 1 || !matches!(depth, 1 | 16 | 24 | 32) {
        return None;
    }
    // Same rows as a DIB, but whose length is a multiple of four.
    let mut dib = 40u32.to_le_bytes().to_vec();
    dib.extend(u32::from(width).to_le_bytes());
    dib.extend((-i32::from(height)).to_le_bytes());
    dib.extend([1, 0, depth, 0]);
    dib.extend([0; 24]);
    if depth == 1 {
        dib.extend([0, 0, 0, 0, 255, 255, 255, 0]);
    }
    let row = (usize::from(width) * usize::from(depth)).div_ceil(8);
    let bits = data.get(start..)?;
    let bits = bits.get(..stride.checked_mul(usize::from(height))?)?;
    for line in bits.chunks_exact(stride.max(1)) {
        dib.extend_from_slice(line.get(..row)?);
        dib.extend(std::iter::repeat_n(0, row.next_multiple_of(4) - row));
    }
    dib::read_packed(&dib, budget)
}

fn bitmap(p: &mut Player, function: u16, content: &[u8]) -> Option<()> {
    let mut r = Reader::new(content);
    let has_part = matches!(function, 0x0b23 | 0x0b41 | 0x0f43);
    if function == 0x0d33 {
        // Usage, scans, first one, then the source and the place.
        r.take(6)?;
        let [src_y, src_x, height, width, y, x] = r.shorts()?;
        let picture = dib::read_packed(r.rest(), &mut p.canvas.budget)?;
        let (picture, part) = picture.crop([src_x, src_y, width, height])?;
        let place = part.then(&Matrix::unit_to([x, y, width, height]));
        p.picture(picture, place, SRC_COPY, 1.0);
        return Some(());
    }
    let raster = r.u32()?;
    if function == 0x0f43 {
        r.u16()?;
    }
    let part: Option<[f64; 2]> = if has_part { Some(r.shorts()?) } else { None };
    let [src_y, src_x] = r.shorts()?;
    let before = r;
    let [height, width, y, x] = r.shorts()?;
    // Without a bitmap, a word is left empty before the place.
    let old = matches!(function, 0x0922 | 0x0b23);
    let bare = function != 0x0f43 && r.rest().len() < if old { 10 } else { 12 };
    if bare {
        let mut r = before;
        r.u16()?;
        let [height, width, y, x] = r.shorts()?;
        p.flush();
        p.blank([x, y, width, height], raster);
        return Some(());
    }
    let picture = if old {
        old_bitmap(r.rest(), 10, &mut p.canvas.budget)
    } else {
        dib::read_packed(r.rest(), &mut p.canvas.budget)
    };
    let Some(picture) = picture else {
        p.canvas.missing += 1;
        return None;
    };
    let [src_height, src_width] = part.unwrap_or([height, width]);
    let (picture, part) = picture.crop([src_x, src_y, src_width, src_height])?;
    let place = part.then(&Matrix::unit_to([x, y, width, height]));
    p.picture(picture, place, raster, 1.0);
    Some(())
}
