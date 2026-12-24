//! Bitmaps of Windows (DIB), and the image files that a drawing holds.

use std::io::Cursor;

use image::{DynamicImage, ImageFormat, RgbaImage};

use super::geometry::Matrix;
use super::read::Reader;
use super::svg::Budget;

/// Longest side of an image.
const MAX_SIDE: usize = 20_000;

pub struct Picture {
    pub image: RgbaImage,
    /// The file that it comes from, when it is a JPEG: writing it again as PNG
    /// would make it much larger.
    jpeg: Option<Vec<u8>>,
}

/// Bitmap whose header is in `info` and pixels in `bits`. `alpha`: the fourth byte
/// of the pixels is their opacity, already applied to the colors.
pub fn read(info: &[u8], bits: &[u8], alpha: bool, budget: &mut Budget) -> Option<Picture> {
    let header = Header::read(info)?;
    match header.compression {
        // A JPEG or a PNG. A BMP could hold itself without end.
        4 | 5 if bits.starts_with(b"BM") => return None,
        4 | 5 => return file(bits, budget),
        _ if !budget.pixels(header.width, header.height) => return None,
        _ => {}
    }
    let mut image = RgbaImage::new(header.width as u32, header.height as u32);
    let palette = header.palette(info);
    match header.compression {
        1 | 2 => header.run_lengths(bits, &palette, &mut image),
        _ => header.rows(bits, &palette, alpha, &mut image)?,
    }
    Some(Picture { image, jpeg: None })
}

/// Bitmap with its pixels right after its header and colors.
pub fn read_packed(data: &[u8], budget: &mut Budget) -> Option<Picture> {
    let header = Header::read(data)?;
    read(data, data.get(header.pixels()..)?, false, budget)
}

/// PNG, JPEG, GIF, WebP or BMP file.
pub fn file(data: &[u8], budget: &mut Budget) -> Option<Picture> {
    if data.starts_with(b"BM") {
        let start = Reader::at(data, 10)?.size()?;
        return read(data.get(14..)?, data.get(start..)?, false, budget);
    }
    let size = imagesize::blob_size(data).ok()?;
    if size.width > MAX_SIDE || size.height > MAX_SIDE {
        return None;
    }
    // The same file can be drawn many times: its length counts too.
    if !budget.pixels(size.width, size.height) || !budget.pixels(data.len() / 4 + 1, 1) {
        return None;
    }
    let mut reader = image::ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(size.width as u32);
    limits.max_image_height = Some(size.height as u32);
    limits.max_alloc = Some(400 << 20);
    reader.limits(limits);
    let is_jpeg = reader.format() == Some(ImageFormat::Jpeg);
    let image = reader.decode().ok()?;
    let plain = matches!(
        image,
        DynamicImage::ImageRgb8(_) | DynamicImage::ImageLuma8(_)
    );
    Some(Picture {
        image: image.into_rgba8(),
        jpeg: (is_jpeg && plain).then(|| data.to_vec()),
    })
}

impl Picture {
    pub fn plain(image: RgbaImage) -> Self {
        Self { image, jpeg: None }
    }

    /// The image as an address that holds it.
    pub fn uri(&self) -> Option<String> {
        if let Some(jpeg) = &self.jpeg {
            return Some(format!("data:image/jpeg;base64,{}", base64(jpeg)));
        }
        let mut png = Cursor::new(Vec::new());
        // An opacity, even full, is refused by some kinds of PDF.
        if self.image.pixels().all(|p| p[3] == 255) {
            let image = DynamicImage::ImageRgba8(self.image.clone()).into_rgb8();
            image.write_to(&mut png, ImageFormat::Png).ok()?;
        } else {
            self.image.write_to(&mut png, ImageFormat::Png).ok()?;
        }
        Some(format!(
            "data:image/png;base64,{}",
            base64(&png.into_inner())
        ))
    }

    /// Changes the pixels.
    pub fn each(&mut self, change: impl Fn([u8; 4]) -> [u8; 4]) {
        self.jpeg = None;
        for pixel in self.image.pixels_mut() {
            pixel.0 = change(pixel.0);
        }
    }

    /// Shows the image only where the mask, of the same size, is black.
    pub fn mask(&mut self, mask: &Self) {
        self.jpeg = None;
        for (pixel, mask) in self.image.pixels_mut().zip(mask.image.pixels()) {
            pixel[3] = 255 - mask[0].min(mask[1]).min(mask[2]);
        }
    }

    /// Keeps a part, from its corner and size in pixels. A part that goes out of
    /// the image is cut: the transform tells where what is left is in a unit square
    /// that has the whole part. `None` when nothing is left.
    pub fn crop(self, [x, y, width, height]: [f64; 4]) -> Option<(Self, Matrix)> {
        if width == 0.0 || height == 0.0 {
            return None;
        }
        let (w, h) = (self.image.width(), self.image.height());
        // Conversions of real numbers to integers stop at the limits.
        let edge = |value: f64, end: u32| (value.round() as u32).min(end);
        // A size under 0 reverses the image.
        let (left, right) = (edge(x.min(x + width), w), edge(x.max(x + width), w));
        let (top, bottom) = (edge(y.min(y + height), h), edge(y.max(y + height), h));
        let place = |from: u32, to: u32, start: f64, size: f64| {
            // Without the difference due to the rounding.
            let near = |v: f64| {
                if (v - v.round()).abs() * size.abs() < 1.0 {
                    v.round()
                } else {
                    v
                }
            };
            let from = near((f64::from(from) - start) / size);
            (from, near((f64::from(to) - start) / size) - from)
        };
        let ((ax, aw), (ay, ah)) = (place(left, right, x, width), place(top, bottom, y, height));
        let place = Matrix::unit_to([ax, ay, aw, ah]);
        if (left, top, right, bottom) == (0, 0, w, h) {
            return Some((self, place));
        }
        // A part of a pixel is a color.
        let (right, bottom) = (right.max(left + 1).min(w), bottom.max(top + 1).min(h));
        if left >= right || top >= bottom {
            return None;
        }
        let image = image::imageops::crop_imm(&self.image, left, top, right - left, bottom - top);
        let place = if aw == 0.0 || ah == 0.0 {
            Matrix::IDENTITY
        } else {
            place
        };
        let part = Self {
            image: image.to_image(),
            jpeg: None,
        };
        Some((part, place))
    }
}

struct Header {
    /// Bytes of the header.
    size: usize,
    width: usize,
    height: usize,
    /// The first row is the lowest one.
    bottom_up: bool,
    depth: usize,
    compression: u32,
    colors: usize,
    /// Bits of the red, green and blue in a pixel.
    masks: [u32; 3],
}

impl Header {
    fn read(info: &[u8]) -> Option<Self> {
        let mut r = Reader::new(info);
        let size = r.size()?;
        let (width, height, depth, compression, colors);
        if size == 12 {
            (width, height) = (i32::from(r.i16()?), i32::from(r.i16()?));
            r.u16()?;
            depth = usize::from(r.u16()?);
            (compression, colors) = (0, 0);
        } else if (40..=1024).contains(&size) {
            (width, height) = (r.i32()?, r.i32()?);
            r.u16()?;
            depth = usize::from(r.u16()?);
            compression = r.u32()?;
            r.take(12)?;
            colors = r.size()?;
        } else {
            return None;
        }
        let masks = match (compression, depth) {
            (3 | 6, 16 | 32) => {
                let mut masks = Reader::at(info, 40)?;
                [masks.u32()?, masks.u32()?, masks.u32()?]
            }
            (_, 16) => [0x7c00, 0x03e0, 0x001f],
            _ => [0xff_0000, 0xff00, 0xff],
        };
        let header = Self {
            size,
            width: usize::try_from(width).ok()?,
            height: usize::try_from(height.unsigned_abs()).ok()?,
            bottom_up: height > 0,
            depth,
            compression,
            colors: match (depth, colors) {
                (1 | 4 | 8, 0) => 1 << depth,
                (1 | 4 | 8, n) => n.min(1 << depth),
                (_, n) => n.min(256),
            },
            masks,
        };
        let known = match compression {
            0 | 3 | 6 => matches!(depth, 1 | 4 | 8 | 16 | 24 | 32),
            1 => depth == 8,
            2 => depth == 4,
            4 | 5 => true,
            _ => false,
        };
        let sized =
            (1..=MAX_SIDE).contains(&header.width) && (1..=MAX_SIDE).contains(&header.height);
        (known && (sized || matches!(compression, 4 | 5))).then_some(header)
    }

    /// Start of the colors.
    fn colors_start(&self) -> usize {
        let masks = match self.compression {
            3 if self.size == 40 => 12,
            6 if self.size == 40 => 16,
            _ => 0,
        };
        self.size + masks
    }

    fn color_size(&self) -> usize {
        if self.size == 12 {
            3
        } else {
            4
        }
    }

    /// Start of the pixels in a packed bitmap.
    fn pixels(&self) -> usize {
        self.colors_start() + self.colors * self.color_size()
    }

    /// Colors of the numbers in the pixels. The missing ones are black.
    fn palette(&self, info: &[u8]) -> Vec<[u8; 4]> {
        if self.depth > 8 {
            return Vec::new();
        }
        let table = info.get(self.colors_start()..).unwrap_or_default();
        let mut colors: Vec<[u8; 4]> = table
            .chunks_exact(self.color_size())
            .take(self.colors)
            .map(|c| [c[2], c[1], c[0], 255])
            .collect();
        if colors.is_empty() {
            let last = (1u32 << self.depth) - 1;
            colors = (0..=last)
                .map(|i| (i * 255 / last) as u8)
                .map(|shade| [shade, shade, shade, 255])
                .collect();
        }
        colors.resize(1 << self.depth, [0, 0, 0, 255]);
        colors
    }

    fn put(&self, image: &mut RgbaImage, x: usize, row: usize, color: [u8; 4]) {
        if x < self.width && row < self.height {
            let y = if self.bottom_up {
                self.height - 1 - row
            } else {
                row
            };
            image.put_pixel(x as u32, y as u32, image::Rgba(color));
        }
    }

    fn rows(
        &self,
        bits: &[u8],
        palette: &[[u8; 4]],
        alpha: bool,
        image: &mut RgbaImage,
    ) -> Option<()> {
        // Each row fills a multiple of four bytes.
        let stride = (self.width * self.depth).div_ceil(32) * 4;
        // Some programs leave out the end of the last row.
        if bits.len() < (stride * self.height).checked_sub(3)? {
            return None;
        }
        for (y, row) in bits.chunks(stride).take(self.height).enumerate() {
            let byte = |i: usize| row.get(i).copied().unwrap_or(0);
            for x in 0..self.width {
                let color = match self.depth {
                    1 => palette[usize::from(byte(x / 8) >> (7 - x % 8) & 1)],
                    4 => palette[usize::from(byte(x / 2) >> (4 - x % 2 * 4) & 15)],
                    8 => palette[usize::from(byte(x))],
                    16 => self.masked(u32::from(byte(2 * x)) | u32::from(byte(2 * x + 1)) << 8),
                    24 => [byte(3 * x + 2), byte(3 * x + 1), byte(3 * x), 255],
                    _ => {
                        let at = |i| byte(4 * x + i);
                        let value = u32::from_le_bytes([at(0), at(1), at(2), at(3)]);
                        let color = self.masked(value);
                        if alpha {
                            straight(color, at(3))
                        } else {
                            color
                        }
                    }
                };
                self.put(image, x, y, color);
            }
        }
        Some(())
    }

    /// Color of a pixel whose parts are found with masks.
    fn masked(&self, value: u32) -> [u8; 4] {
        let part = |mask: u32| {
            if mask == 0 {
                return 0;
            }
            let shift = mask.trailing_zeros();
            let (value, most) = ((value & mask) >> shift, mask >> shift);
            (u64::from(value) * 255 / u64::from(most)).min(255) as u8
        };
        let [red, green, blue] = self.masks;
        [part(red), part(green), part(blue), 255]
    }

    /// Pixels written as repeated values. What is not written stays transparent.
    fn run_lengths(&self, bits: &[u8], palette: &[[u8; 4]], image: &mut RgbaImage) {
        let (mut x, mut y) = (0usize, 0usize);
        let mut r = Reader::new(bits);
        let nibbles = self.depth == 4;
        let index = |byte: u8, i: usize| {
            usize::from(match (nibbles, i % 2) {
                (false, _) => byte,
                (true, 0) => byte >> 4,
                (true, _) => byte & 15,
            })
        };
        while let (Some(count), Some(value)) = (r.u8(), r.u8()) {
            if y >= self.height {
                break;
            }
            match (count, value) {
                (0, 0) => (x, y) = (0, y + 1),
                (0, 1) => break,
                (0, 2) => {
                    let (Some(right), Some(up)) = (r.u8(), r.u8()) else {
                        break;
                    };
                    x = (x + usize::from(right)).min(self.width);
                    y += usize::from(up);
                }
                (0, count) => {
                    let count = usize::from(count);
                    let len = if nibbles { count.div_ceil(2) } else { count };
                    let Some(values) = r.take(len) else { break };
                    // Filled to two bytes.
                    if len % 2 == 1 {
                        r.u8();
                    }
                    for i in 0..count {
                        let byte = values[if nibbles { i / 2 } else { i }];
                        self.put(image, x + i, y, palette[index(byte, i)]);
                    }
                    x = (x + count).min(self.width);
                }
                (count, value) => {
                    for i in 0..usize::from(count) {
                        self.put(image, x + i, y, palette[index(value, i)]);
                    }
                    x = (x + usize::from(count)).min(self.width);
                }
            }
        }
    }
}

/// Color before its opacity was applied.
pub fn straight([r, g, b, _]: [u8; 4], alpha: u8) -> [u8; 4] {
    if alpha == 0 {
        return [0; 4];
    }
    let part = |c: u8| (u32::from(c) * 255 / u32::from(alpha)).min(255) as u8;
    [part(r), part(g), part(b), alpha]
}

pub fn base64(data: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let byte = |i: usize| u32::from(chunk.get(i).copied().unwrap_or(0));
        let bits = byte(0) << 16 | byte(1) << 8 | byte(2);
        for i in 0..4 {
            out.push(if i <= chunk.len() {
                char::from(DIGITS[(bits >> (18 - 6 * i) & 63) as usize])
            } else {
                '='
            });
        }
    }
    out
}
