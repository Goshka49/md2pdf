//! EMF and WMF images, the vector formats of Windows, converted to SVG.
//!
//! `emf` and `wmf` read the records and call `gdi`, which holds the state of the
//! drawing (pens, brushes, scales, clipping). `emfplus` does both for the records
//! that newer programs put in the comments of an EMF. All draw on `svg`.
//!
//! The files are hostile input: sizes and counts are checked before anything is
//! reserved, and what the whole drawing may use is limited by `svg::Budget`.

mod charset;
mod dib;
mod emf;
mod emfplus;
mod gdi;
mod geometry;
mod read;
mod svg;
#[cfg(test)]
mod tests;
mod wmf;

use std::io::Read;

/// Largest file, once decompressed.
const MAX_INPUT: usize = 64 << 20;

/// SVG of an EMF or WMF image, or of their compressed forms (EMZ, WMZ). `None`
/// when it cannot be read, or shows nothing.
pub fn to_svg(data: &[u8]) -> Option<Vec<u8>> {
    if data.starts_with(&[0x1f, 0x8b]) {
        let mut plain = Vec::new();
        let limit = MAX_INPUT as u64 + 1;
        // What was read before an error can still be shown.
        let _ = flate2::read::GzDecoder::new(data)
            .take(limit)
            .read_to_end(&mut plain);
        return convert(&plain, 0);
    }
    convert(data, 0)
}

/// `depth`: how many drawings hold this one as an image.
fn convert(data: &[u8], depth: u32) -> Option<Vec<u8>> {
    if data.len() > MAX_INPUT {
        return None;
    }
    if emf::is_emf(data) {
        emf::to_svg(data, depth)
    } else {
        wmf::to_svg(data, depth)
    }
}
