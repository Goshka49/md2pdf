//! Images copied from the office document to the template folder.

use std::collections::HashMap;

use super::metafile;
use super::model::Table;
use super::package::{Package, MAX_COLUMNS, MAX_DRAWINGS, MAX_PIXELS};
use super::xml::clean;

/// Images copied to the template folder.
#[derive(Default)]
pub struct Images {
    names: HashMap<String, Option<String>>,
    pub files: Vec<(String, Vec<u8>)>,
    pub warnings: Vec<String>,
    /// Pixels recolored so far.
    pixels: u64,
    /// EMF and WMF images converted so far.
    drawings: usize,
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
        if let Some(name) = self.names.get(path) {
            return name.clone();
        }
        let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
        // Drawings of Windows, which Typst cannot display.
        let name = if ["emf", "wmf", "emz", "wmz"].contains(&ext.as_str()) {
            self.drawings += 1;
            let svg = (self.drawings <= MAX_DRAWINGS)
                .then(|| package.bytes(path))
                .flatten()
                .and_then(|data| metafile::to_svg(&data));
            if self.drawings == MAX_DRAWINGS + 1 {
                self.warnings.push(format!(
                    "the model has more than {MAX_DRAWINGS} EMF or WMF images: the others are \
                     skipped"
                ));
            } else if svg.is_none() && self.drawings <= MAX_DRAWINGS {
                self.warnings.push(format!(
                    "{} image skipped, it cannot be read: save it as PNG or SVG in the model",
                    ext.to_uppercase()
                ));
            }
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
            let name = format!("images/image-{}.{ext}", self.files.len() + 1);
            self.files.push((name.clone(), data));
            Some(name)
        } else {
            self.warnings
                .push("a linked image is not in the file".to_string());
            None
        };
        self.names.insert(path.to_string(), name.clone());
        name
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
    use super::*;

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
