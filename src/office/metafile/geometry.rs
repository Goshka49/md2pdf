//! Transforms and paths.

use std::f64::consts::{FRAC_PI_2, TAU};
use std::fmt::Write;

pub type Point = (f64, f64);

/// Left, top, right, bottom.
pub type Rect = [f64; 4];

/// Affine transform: x' = a x + c y + e, y' = b x + d y + f.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Matrix(pub [f64; 6]);

impl Matrix {
    pub const IDENTITY: Self = Self([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    pub fn scale(x: f64, y: f64) -> Self {
        Self([x, 0.0, 0.0, y, 0.0, 0.0])
    }

    pub fn shift(x: f64, y: f64) -> Self {
        Self([1.0, 0.0, 0.0, 1.0, x, y])
    }

    /// Clockwise on a page where y goes down.
    pub fn turn(angle: f64) -> Self {
        let (sin, cos) = angle.sin_cos();
        Self([cos, sin, -sin, cos, 0.0, 0.0])
    }

    /// Transform of the unit square into this rectangle.
    pub fn unit_to([x, y, width, height]: [f64; 4]) -> Self {
        Self([width, 0.0, 0.0, height, x, y])
    }

    pub fn apply(&self, (x, y): Point) -> Point {
        let [a, b, c, d, e, f] = self.0;
        (a * x + c * y + e, b * x + d * y + f)
    }

    /// This transform, followed by another one.
    pub fn then(&self, next: &Self) -> Self {
        let [a, b, c, d, e, f] = self.0;
        let [na, nb, nc, nd, ne, nf] = next.0;
        Self([
            na * a + nc * b,
            nb * a + nd * b,
            na * c + nc * d,
            nb * c + nd * d,
            na * e + nc * f + ne,
            nb * e + nd * f + nf,
        ])
    }

    pub fn inverse(&self) -> Option<Self> {
        let [a, b, c, d, e, f] = self.0;
        let det = self.det();
        (det != 0.0 && det.is_finite()).then(|| {
            Self([
                d / det,
                -b / det,
                -c / det,
                a / det,
                (c * f - d * e) / det,
                (b * e - a * f) / det,
            ])
        })
    }

    pub fn det(&self) -> f64 {
        let [a, b, c, d, ..] = self.0;
        a * d - b * c
    }

    /// Mean factor applied to lengths.
    pub fn size(&self) -> f64 {
        self.det().abs().sqrt()
    }

    /// The same without its shift.
    pub fn linear(&self) -> Self {
        let [a, b, c, d, ..] = self.0;
        Self([a, b, c, d, 0.0, 0.0])
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Segment {
    Move(Point),
    Line(Point),
    Curve([Point; 3]),
    Close,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Path {
    pub segments: Vec<Segment>,
}

impl Path {
    pub fn polyline(points: &[Point], close: bool) -> Self {
        let mut path = Self::default();
        path.add_polyline(points, close);
        path
    }

    pub fn add_polyline(&mut self, points: &[Point], close: bool) {
        let Some((first, others)) = points.split_first() else {
            return;
        };
        self.segments.push(Segment::Move(*first));
        self.segments
            .extend(others.iter().map(|p| Segment::Line(*p)));
        if close {
            self.segments.push(Segment::Close);
        }
    }

    /// Curves from the first point: each one takes the next three.
    pub fn beziers(points: &[Point]) -> Self {
        let mut path = Self::default();
        if let Some((first, others)) = points.split_first() {
            path.segments.push(Segment::Move(*first));
            path.segments.extend(
                others
                    .chunks_exact(3)
                    .map(|c| Segment::Curve([c[0], c[1], c[2]])),
            );
        }
        path
    }

    pub fn rect([left, top, right, bottom]: Rect) -> Self {
        let corners = [(left, top), (right, top), (right, bottom), (left, bottom)];
        Self::polyline(&corners, true)
    }

    pub fn ellipse(rect: Rect) -> Self {
        let mut path = Self::default();
        path.arc(rect, 0.0, TAU, false);
        path.segments.push(Segment::Close);
        path
    }

    /// Rectangle with corners of this width and height.
    pub fn round_rect([left, top, right, bottom]: Rect, (width, height): Point) -> Self {
        let (left, right) = (left.min(right), left.max(right));
        let (top, bottom) = (top.min(bottom), top.max(bottom));
        let w = width.abs().min(right - left);
        let h = height.abs().min(bottom - top);
        if w == 0.0 || h == 0.0 {
            return Self::rect([left, top, right, bottom]);
        }
        let mut path = Self::default();
        for (i, corner) in [
            [right - w, bottom - h, right, bottom],
            [left, bottom - h, left + w, bottom],
            [left, top, left + w, top + h],
            [right - w, top, right, top + h],
        ]
        .into_iter()
        .enumerate()
        {
            path.arc(corner, i as f64 * FRAC_PI_2, FRAC_PI_2, i > 0);
        }
        path.segments.push(Segment::Close);
        path
    }

    /// Arc of the ellipse in a rectangle, from an angle, in radians. It starts a
    /// figure, or is joined to the last point.
    pub fn arc(&mut self, [left, top, right, bottom]: Rect, start: f64, sweep: f64, join: bool) {
        let (cx, cy) = ((left + right) / 2.0, (top + bottom) / 2.0);
        let (rx, ry) = ((right - left) / 2.0, (bottom - top) / 2.0);
        if !start.is_finite() || !sweep.is_finite() {
            return;
        }
        let sweep = sweep.clamp(-TAU, TAU);
        let steps = (sweep.abs() / FRAC_PI_2 - 1e-9).ceil().max(1.0);
        let step = sweep / steps;
        let pull = 4.0 / 3.0 * (step / 4.0).tan();
        let on = |angle: f64, out: f64| {
            let (sin, cos) = angle.sin_cos();
            (cx + rx * (cos - out * sin), cy + ry * (sin + out * cos))
        };
        self.segments.push(if join {
            Segment::Line(on(start, 0.0))
        } else {
            Segment::Move(on(start, 0.0))
        });
        for i in 0..steps as u32 {
            let from = start + step * f64::from(i);
            let to = from + step;
            self.segments
                .push(Segment::Curve([on(from, pull), on(to, -pull), on(to, 0.0)]));
        }
    }

    /// Smooth curve through points.
    pub fn spline(points: &[Point], tension: f64, close: bool) -> Self {
        let count = points.len();
        if count < 2 {
            return Self::default();
        }
        let at = |i: isize| {
            points[if close {
                i.rem_euclid(count as isize) as usize
            } else {
                i.clamp(0, count as isize - 1) as usize
            }]
        };
        let slope = |i: isize| {
            let (before, after) = (at(i - 1), at(i + 1));
            let part = tension / 3.0;
            ((after.0 - before.0) * part, (after.1 - before.1) * part)
        };
        let mut path = Self::default();
        path.segments.push(Segment::Move(points[0]));
        let last = if close { count } else { count - 1 };
        for i in 0..last as isize {
            let (from, to) = (at(i), at(i + 1));
            let (out, into) = (slope(i), slope(i + 1));
            path.segments.push(Segment::Curve([
                (from.0 + out.0, from.1 + out.1),
                (to.0 - into.0, to.1 - into.1),
                to,
            ]));
        }
        if close {
            path.segments.push(Segment::Close);
        }
        path
    }

    pub fn map(mut self, m: &Matrix) -> Self {
        for segment in &mut self.segments {
            match segment {
                Segment::Move(p) | Segment::Line(p) => *p = m.apply(*p),
                Segment::Curve(points) => *points = points.map(|p| m.apply(p)),
                Segment::Close => {}
            }
        }
        self
    }

    /// Last point, when the figure is still open.
    pub fn end(&self) -> Option<Point> {
        match self.segments.last()? {
            Segment::Move(p) | Segment::Line(p) | Segment::Curve([_, _, p]) => Some(*p),
            Segment::Close => None,
        }
    }

    /// Closes every figure.
    pub fn close_all(&mut self) {
        let mut closed = Vec::with_capacity(self.segments.len() + 1);
        for segment in self.segments.drain(..) {
            let open = !matches!(closed.last(), None | Some(Segment::Close));
            if open && matches!(segment, Segment::Move(_)) {
                closed.push(Segment::Close);
            }
            closed.push(segment);
        }
        if !matches!(closed.last(), None | Some(Segment::Close)) {
            closed.push(Segment::Close);
        }
        self.segments = closed;
    }

    /// All the points, control points included.
    pub fn points(&self) -> impl Iterator<Item = Point> + '_ {
        self.segments.iter().flat_map(|segment| {
            let (points, count) = match *segment {
                Segment::Move(p) | Segment::Line(p) => ([p; 3], 1),
                Segment::Curve(points) => (points, 3),
                Segment::Close => ([(0.0, 0.0); 3], 0),
            };
            points.into_iter().take(count)
        })
    }

    /// Rectangle around the points, control points included. Its left is over its
    /// right when there are none.
    pub fn bounds(&self) -> Rect {
        self.points().fold(NOWHERE, |r, (x, y)| {
            [r[0].min(x), r[1].min(y), r[2].max(x), r[3].max(y)]
        })
    }

    /// The rectangle that this path draws, when it is one along the axes.
    pub fn as_rect(&self) -> Option<Rect> {
        let [Segment::Move(a), Segment::Line(b), Segment::Line(c), Segment::Line(d), Segment::Close] =
            self.segments[..]
        else {
            return None;
        };
        let same = |a: f64, b: f64| (a - b).abs() < 1e-6;
        let along = |a: Point, b: Point, c: Point, d: Point| {
            same(a.0, b.0) && same(b.1, c.1) && same(c.0, d.0) && same(d.1, a.1)
        };
        (along(a, b, c, d) || along(b, c, d, a)).then(|| self.bounds())
    }

    /// Value of the `d` attribute.
    pub fn data(&self) -> String {
        let mut out = String::with_capacity(self.segments.len() * 12);
        let mut pairs = |letter: char, points: &[Point]| {
            out.push(letter);
            for (i, (x, y)) in points.iter().enumerate() {
                if i > 0 {
                    out.push(' ');
                }
                number(&mut out, *x);
                out.push(' ');
                number(&mut out, *y);
            }
        };
        for segment in &self.segments {
            match segment {
                Segment::Move(p) => pairs('M', &[*p]),
                Segment::Line(p) => pairs('L', &[*p]),
                Segment::Curve(points) => pairs('C', points),
                Segment::Close => pairs('Z', &[]),
            }
        }
        out
    }
}

/// Bounds of nothing.
pub const NOWHERE: Rect = [
    f64::INFINITY,
    f64::INFINITY,
    f64::NEG_INFINITY,
    f64::NEG_INFINITY,
];

pub fn intersect(a: Rect, b: Rect) -> Rect {
    [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ]
}

/// Whether two rectangles touch. A line has an empty rectangle, which counts.
pub fn touches(a: Rect, b: Rect) -> bool {
    let [left, top, right, bottom] = intersect(a, b);
    left <= right && top <= bottom
}

/// Writes a number with two decimals, without exponent.
pub fn number(out: &mut String, value: f64) {
    precise(out, value, 2);
}

/// Writes a number with at most this many decimals. The renderers hold numbers in
/// 32 bits: what is far out of the page is brought closer.
pub fn precise(out: &mut String, value: f64, decimals: usize) {
    let value = if value.is_finite() { value } else { 0.0 };
    let start = out.len();
    let _ = write!(out, "{:.decimals$}", value.clamp(-1e6, 1e6));
    if out[start..].contains('.') {
        let kept = out.trim_end_matches('0').trim_end_matches('.').len();
        out.truncate(kept);
    }
    if &out[start..] == "-0" {
        out.replace_range(start.., "0");
    }
}
