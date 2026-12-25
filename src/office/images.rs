//! Images copied from the office document to the template folder.

use std::collections::HashMap;
use std::io::Cursor;
use std::time::{Duration, Instant};

use image::{DynamicImage, ImageDecoder, ImageReader};
use roxmltree::{Document, ParsingOptions};
use typst::foundations::Bytes;
use typst::visualize::{ExchangeFormat, SvgImage};

use super::metafile;
use super::model::Table;
use super::package::{
    is_deeper, is_reasonable, Package, MAX_COLUMNS, MAX_DEPTH, MAX_DRAWINGS, MAX_DRAWING_TIME,
    MAX_DRAWN, MAX_IMAGE, MAX_IMAGES, MAX_NAME, MAX_PIXELS,
};
use super::xml::clean;

/// Images copied to the template folder.
#[derive(Default)]
pub struct Images {
    names: HashMap<String, Option<String>>,
    pub files: Vec<(String, Vec<u8>)>,
    pub warnings: Vec<String>,
    /// Pixels recolored so far.
    pixels: u64,
    /// Pixels read so far.
    read: u64,
    /// EMF and WMF images converted so far, bytes written for them and time taken.
    drawings: usize,
    drawn: usize,
    spent: Duration,
}

impl Images {
    /// Applies the limits to a table that was just read.
    pub(super) fn check_table(&mut self, table: &mut Table) {
        let warning =
            format!("a table has more than {MAX_COLUMNS} columns: the last ones are left out");
        if table.limit_columns() && !self.warnings.contains(&warning) {
            self.warnings.push(warning);
        }
    }

    /// Copies an image and returns its path in the template folder, or `None`
    /// if Typst cannot display it.
    pub(super) fn add(&mut self, package: &mut Package, path: &str) -> Option<String> {
        // Longer than any path of a document.
        if path.len() > MAX_NAME {
            return None;
        }
        if let Some(name) = self.names.get(path) {
            return name.clone();
        }
        let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
        // Drawings of Windows, which Typst cannot display.
        let name = if ["emf", "wmf", "emz", "wmz"].contains(&ext.as_str()) {
            let svg = self.convert(package, path, &ext);
            svg.map(|svg| {
                let name = format!("images/image-{}.svg", self.files.len() + 1);
                self.files.push((name.clone(), svg));
                name
            })
        } else if !["png", "jpg", "jpeg", "gif", "svg", "webp"].contains(&ext.as_str()) {
            self.warnings.push(format!(
                "image skipped, {} format is not supported: save it as PNG or SVG in the model",
                clean(&ext).to_uppercase()
            ));
            None
        } else if let Some(data) = package.bytes(path) {
            if let Some(ext) = extension(&data, &mut self.read) {
                let name = format!("images/image-{}.{ext}", self.files.len() + 1);
                self.files.push((name.clone(), data));
                Some(name)
            } else {
                self.warnings.push(unreadable(&ext));
                None
            }
        } else {
            self.warnings
                .push("a linked image is not in the file".to_string());
            None
        };
        self.names.insert(path.to_string(), name.clone());
        name
    }

    /// SVG of an EMF or WMF image.
    fn convert(&mut self, package: &mut Package, path: &str, ext: &str) -> Option<Vec<u8>> {
        self.drawings += 1;
        if self.drawings > MAX_DRAWINGS {
            if self.drawings == MAX_DRAWINGS + 1 {
                self.warnings.push(format!(
                    "the model has more than {MAX_DRAWINGS} EMF or WMF images: the others are \
                     skipped"
                ));
            }
            return None;
        }
        let start = Instant::now();
        let svg = package.bytes(path).and_then(|data| metafile::to_svg(&data));
        self.spent += start.elapsed();
        self.drawn += svg.as_ref().map_or(0, Vec::len);
        if self.spent > MAX_DRAWING_TIME || self.drawn > MAX_DRAWN {
            self.drawings = MAX_DRAWINGS + 1;
            self.warnings.push(
                "the EMF and WMF images of the model are too large: the others are skipped"
                    .to_string(),
            );
        } else if svg.is_none() {
            self.warnings.push(unreadable(ext));
        }
        svg
    }

    /// Copies an image with its shades replaced with those between two colors,
    /// from the darkest to the lightest.
    pub(super) fn add_duotone(
        &mut self,
        package: &mut Package,
        path: &str,
        colors: [[u8; 3]; 2],
    ) -> Option<String> {
        let key = format!("{path} {colors:?}");
        if let Some(name) = self.names.get(&key) {
            return name.clone();
        }
        let Some(png) = package
            .bytes(path)
            .and_then(|data| duotone(&data, colors, &mut self.pixels))
        else {
            return self.add(package, path);
        };
        let name = format!("images/image-{}.png", self.files.len() + 1);
        self.files.push((name.clone(), png));
        self.names.insert(key, Some(name.clone()));
        Some(name)
    }
}

fn unreadable(ext: &str) -> String {
    let format = ext.to_uppercase();
    format!("{format} image skipped, it cannot be read: save it as PNG or SVG in the model")
}

/// Extension of an image, from its content: the one of its name can be wrong.
/// `None` when Typst cannot display it. `read` counts the pixels.
fn extension(data: &[u8], read: &mut u64) -> Option<&'static str> {
    /// Largest side of a JPEG that a PDF can hold.
    const MAX_JPEG: u32 = 16_384;

    let Some(format) = ExchangeFormat::detect(data) else {
        return is_svg(data).then_some("svg");
    };
    let reader = ImageReader::new(Cursor::new(data)).with_guessed_format();
    let decoder = reader.ok()?.into_decoder().ok()?;
    let (width, height) = decoder.dimensions();
    let pixels = u64::from(width) * u64::from(height);
    *read = read.saturating_add(pixels);
    if pixels > MAX_IMAGE || *read > MAX_IMAGES {
        return None;
    }
    if format == ExchangeFormat::Jpg && width.max(height) > MAX_JPEG {
        return None;
    }
    DynamicImage::from_decoder(decoder).ok()?;
    Some(match format {
        ExchangeFormat::Png => "png",
        ExchangeFormat::Jpg => "jpg",
        ExchangeFormat::Gif => "gif",
        ExchangeFormat::Webp => "webp",
    })
}

/// Whether Typst can display this SVG. One that shows another file cannot be: this
/// file is not in the template.
fn is_svg(data: &[u8]) -> bool {
    let options = ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    let text = std::str::from_utf8(data).unwrap_or_default();
    if !is_reasonable(text) {
        return false;
    }
    let Ok(doc) = Document::parse_with_options(text, options) else {
        return false;
    };
    let shows_file = doc
        .descendants()
        .filter(|n| matches!(n.tag_name().name(), "image" | "feImage"))
        .flat_map(|n| n.attributes())
        .filter(|a| a.name() == "href")
        .any(|a| !a.value().starts_with('#') && !a.value().starts_with("data:"));
    !shows_file && !is_deeper(&doc, MAX_DEPTH) && SvgImage::new(Bytes::new(data.to_vec())).is_ok()
}

/// `None` when the image cannot be read, or would take too much memory.
pub(super) fn duotone(
    data: &[u8],
    [dark, light]: [[u8; 3]; 2],
    pixels: &mut u64,
) -> Option<Vec<u8>> {
    let size = imagesize::blob_size(data).ok()?;
    *pixels = pixels.saturating_add((size.width as u64).saturating_mul(size.height as u64));
    if *pixels > MAX_PIXELS {
        return None;
    }
    let mut picture = image::load_from_memory(data).ok()?.to_rgba8();
    for pixel in picture.pixels_mut() {
        let [r, g, b, alpha] = pixel.0.map(f64::from);
        let shade = (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255.0;
        let mix = |i: usize| {
            (f64::from(dark[i]) * (1.0 - shade) + f64::from(light[i]) * shade).round() as u8
        };
        pixel.0 = [mix(0), mix(1), mix(2), alpha as u8];
    }
    let mut png = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some(png.into_inner())
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    const EMF: &[u8] = include_bytes!("../../tests/fixtures/metafile/logo.emf");

    fn package(parts: &[(&str, &[u8])]) -> Package {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in parts {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(data).unwrap();
        }
        Package::new(zip.finish().unwrap().into_inner()).unwrap()
    }

    #[test]
    fn drawings_share_a_size_and_a_time() {
        let mut package = package(&[("a.emf", EMF), ("b.emf", EMF), ("c.emf", EMF)]);
        for used in [
            Images {
                drawn: MAX_DRAWN - 1,
                ..Default::default()
            },
            Images {
                spent: MAX_DRAWING_TIME,
                ..Default::default()
            },
        ] {
            let mut images = used;
            // The one that reaches the limit is there.
            assert!(images.add(&mut package, "a.emf").is_some());
            assert!(images.add(&mut package, "b.emf").is_none());
            assert!(images.add(&mut package, "c.emf").is_none());
            assert_eq!(images.warnings.len(), 1);
            assert!(images.warnings[0].contains("too large"));
        }
    }

    #[test]
    fn images_share_a_number_of_pixels() {
        let mut png = Cursor::new(Vec::new());
        let picture = image::GrayImage::new(20, 10);
        picture.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let png = png.into_inner();
        let mut read = MAX_IMAGES - 300;
        assert_eq!(extension(&png, &mut read), Some("png"));
        assert_eq!(extension(&png, &mut read), None);
    }

    #[test]
    fn an_svg_must_hold_all_that_it_shows() {
        let svg = |inside: &str| {
            format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:x=\"http://www.w3.org/1999/xlink\" \
                 width=\"9\" height=\"9\">{inside}</svg>"
            )
        };
        assert!(is_svg(
            svg("<rect id=\"a\" width=\"5\" height=\"5\"/><use x:href=\"#a\"/>").as_bytes()
        ));
        for address in ["a.png", "/etc/passwd", "https://example.org/a.png"] {
            let image = format!("<image width=\"5\" height=\"5\" x:href=\"{address}\"/>");
            assert!(!is_svg(svg(&image).as_bytes()), "{address}");
        }
        let deep = format!("{}{}", "<g>".repeat(5000), "</g>".repeat(5000));
        assert!(!is_svg(svg(&deep).as_bytes()));
        assert!(!is_svg(b"<html/>"));
    }

    #[test]
    fn huge_images_are_not_recolored() {
        let mut png = std::io::Cursor::new(Vec::new());
        let picture = image::GrayImage::new(20, 10);
        picture.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let png = png.into_inner();
        let mut pixels = 0;
        assert!(duotone(&png, [[0; 3], [255; 3]], &mut pixels).is_some());
        assert_eq!(pixels, 200);
        pixels = MAX_PIXELS - 100;
        assert!(duotone(&png, [[0; 3], [255; 3]], &mut pixels).is_none());
    }
}
