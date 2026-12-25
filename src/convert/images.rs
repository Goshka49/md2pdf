//! Images: search, checks and markup.

use std::io::Read;

use super::*;
use crate::watch;

impl<'e> TypstWriter<'_, 'e> {
    pub(super) fn images(&mut self, images: Vec<(Image, usize)>) {
        for (mut image, line) in images {
            self.line = line;
            let found = self.find_image(&mut image);
            let wide = image.width.is_none()
                && image.height.is_none()
                && found
                    .as_ref()
                    .ok()
                    .and_then(|found| found.size)
                    .is_some_and(|(width, height)| needs_landscape(width, height));
            if wide {
                // One page per image: it fills the remaining height.
                self.close_landscape();
            }
            self.orient(wide);
            self.sep();
            let source = match found {
                Ok(found) => found.source,
                Err(problem) => {
                    self.no_image("block", &image, problem);
                    self.pending_sep = true;
                    continue;
                }
            };
            let caption = std::mem::take(&mut image.caption);
            if image.alt.trim().is_empty() {
                // Without any text, the image is a decoration: its caption tells
                // that it is not one.
                image.alt.clone_from(&caption);
            }
            if wide && self.landscape_open {
                let size = "width: 100%, height: 100%, fit: \"contain\"";
                let markup = image_call(&source, &image, size);
                self.out
                    .push_str(&format!("#block(width: 100%, height: 1fr, {markup})"));
                if !caption.is_empty() {
                    // The flexible block cannot live inside a figure: the
                    // figure only holds the caption.
                    self.out.push_str(&format!(
                        "\n#figure({NOTHING}, kind: image, caption: [{}])",
                        escape_text(&caption)
                    ));
                }
            } else {
                let markup = sized_image(&source, &image);
                self.out.push_str(&if caption.is_empty() {
                    format!("#align({}, {markup})", self.align.unwrap_or("center"))
                } else {
                    format!(
                        "#figure({markup}, kind: image, caption: [{}])",
                        escape_text(&caption)
                    )
                });
            }
            self.pending_sep = true;
        }
    }

    /// Image inside running text.
    pub(super) fn inline_image(&mut self, mut image: Image) {
        /// Below this width, in points, an image fits on any page.
        pub(super) const SMALL: f64 = 200.0;
        let source = match self.find_image(&mut image) {
            Ok(found) => found.source,
            Err(problem) => {
                self.no_image("box", &image, problem);
                return;
            }
        };
        let width = image.width.as_deref().and_then(|w| w.strip_suffix("pt"));
        let large = width.is_some_and(|w| w.parse().is_ok_and(|w: f64| w > SMALL));
        let markup = if large {
            sized_image(&source, &image)
        } else {
            image_call(&source, &image, &size_of(&image))
        };
        self.out.push_str(&format!("#box({markup});"));
    }

    /// Image that Typst can read, or what is wrong with it.
    pub(super) fn find_image(&mut self, image: &mut Image) -> Result<Found, Problem> {
        if let Some(width) = image.bad_width.take() {
            self.warn(format!(
                "image width ignored: {width} ({})",
                short_url(&image.dest)
            ));
        }
        if let Some(data) = strip_scheme(&image.dest, "data:") {
            return Ok(data_image(data)?);
        }
        if ["https://", "http://"]
            .iter()
            .any(|scheme| strip_scheme(&image.dest, scheme).is_some())
        {
            let found = self.opts.remote.image(&image.dest, check_content);
            return found
                .map(|found| Found {
                    source: format!("\"{}\"", escape_string(&found.path)),
                    size: found.size,
                })
                .map_err(Problem::Remote);
        }
        let access = self.opts.access.with(&self.opts.base_dir);
        let (source, path) = self.image_path(&image.dest, &access)?;
        check_image(&source, &path, &access)?;
        Ok(Found {
            source: format!("\"{}\"", escape_string(&source)),
            size: imagesize::size(path).ok().map(|s| (s.width, s.height)),
        })
    }

    /// Document image: path for Typst and path on disk.
    pub(super) fn image_path(
        &self,
        dest: &str,
        access: &Access,
    ) -> Result<(String, PathBuf), &'static str> {
        let mut problem = "missing image";
        for candidate in [dest.to_string(), decode(dest)] {
            // `join` keeps an absolute path as is.
            let path = self.opts.base_dir.join(&candidate);
            let resolved = access.resolve(&path);
            if resolved != Err(Refusal::Outside) {
                // A missing image can appear later.
                watch::note(&path);
            }
            let full = match resolved {
                Ok(full) if full.is_file() => full,
                Err(Refusal::Outside) => {
                    problem = OUTSIDE;
                    continue;
                }
                _ => continue,
            };
            // Typst reads neither `\` nor what is above the document folder. The
            // names that start with `@` are those of the program.
            let outside = Path::new(&candidate).is_absolute()
                || candidate.contains('\\')
                || Path::new(&candidate).components().any(|part| match part {
                    Component::ParentDir => true,
                    Component::Normal(name) => name.to_string_lossy().starts_with('@'),
                    _ => false,
                });
            let source = if outside || self.opts.absolute_images {
                disk::virtual_path(&full)
            } else {
                candidate
            };
            return Ok((source, full));
        }
        Err(problem)
    }

    /// Visible placeholder of an image that cannot be shown, in a `block` or a
    /// `box`.
    pub(super) fn no_image(&mut self, element: &str, image: &Image, problem: Problem) {
        let dest = short_url(&image.dest);
        let (shown, warning) = match problem {
            Problem::Local(problem) => {
                let hint = if problem == OUTSIDE {
                    " (to accept it, add --allow with its folder)"
                } else {
                    ""
                };
                let text = format!("{problem}: {dest}");
                (text.clone(), format!("{text}{hint}"))
            }
            // The reader of the PDF needs what the image says, and not what the
            // network of its author answered.
            Problem::Remote(reason) => {
                let shown = match image.alt.trim() {
                    "" => dest.to_string(),
                    alt => alt.to_string(),
                };
                let warning = format!("remote image not downloaded: {dest} ({reason})");
                (shown, warning)
            }
        };
        self.out.push_str(&format!(
            "#{element}(stroke: 0.5pt, inset: 8pt)[⚠ {}]",
            escape_text(&shown)
        ));
        self.warn(warning);
    }
}

/// Why an image is not shown.
pub(super) enum Problem {
    Local(&'static str),
    Remote(String),
}

impl From<&'static str> for Problem {
    fn from(problem: &'static str) -> Self {
        Self::Local(problem)
    }
}

/// Image that Typst can read.
pub(super) struct Found {
    /// Typst expression: a path, or bytes.
    pub(super) source: String,
    /// Size in pixels, if it is known.
    pub(super) size: Option<(usize, usize)>,
}

/// An image only turns to landscape when it really benefits: at least twice as
/// wide as it is tall, and too detailed to be shrunk. Ordinary screenshots stay
/// in the text flow.
pub(super) fn needs_landscape(width: usize, height: usize) -> bool {
    width >= 1400 && width >= 2 * height
}

/// Body of a figure that only holds a caption. A figure without anything would
/// need a text that describes it.
pub(super) const NOTHING: &str = "pdf.artifact([])";

/// Image, as Typst code. One without a text that describes it is a decoration:
/// screen readers skip it.
pub(super) fn image_call(source: &str, image: &Image, size: &str) -> String {
    let mut args = source.to_string();
    let decorative = image.alt.trim().is_empty();
    if !decorative {
        args.push_str(&format!(", alt: \"{}\"", escape_string(&image.alt)));
    }
    if !size.is_empty() {
        args.push_str(&format!(", {size}"));
    }
    if decorative {
        format!("pdf.artifact(image({args}))")
    } else {
        format!("image({args})")
    }
}

/// Size requested for an image, as arguments.
pub(super) fn size_of(image: &Image) -> String {
    match (&image.width, &image.height) {
        (Some(width), _) => format!("width: {width}"),
        (None, Some(height)) => format!("height: {height}"),
        (None, None) => String::new(),
    }
}

/// Image with its size. A fixed width does not exceed the width of the page.
pub(super) fn sized_image(source: &str, image: &Image) -> String {
    match image.width.as_deref().filter(|w| !w.ends_with('%')) {
        None => image_call(source, image, &size_of(image)),
        Some(w) => {
            let width = format!("width: calc.min({w}, area.width)");
            format!("layout(area => {})", image_call(source, image, &width))
        }
    }
}

/// Images of a paragraph that holds nothing else, with their lines.
pub(super) fn standalone_images(items: &[Item]) -> Option<Vec<(Image, usize)>> {
    let mut images = Vec::new();
    for (event, line) in items {
        match event {
            Event::Image(image) => images.push((image.clone(), *line)),
            Event::Text(t) if t.trim().is_empty() => {}
            Event::SoftBreak | Event::HardBreak => {}
            _ => return None,
        }
    }
    (!images.is_empty()).then_some(images)
}

/// Text after the scheme of an address, in any case.
pub(super) fn strip_scheme<'u>(url: &'u str, scheme: &str) -> Option<&'u str> {
    let start = url.get(..scheme.len())?;
    start
        .eq_ignore_ascii_case(scheme)
        .then(|| &url[scheme.len()..])
}

/// Address of an image for a message: the one that holds the image is cut.
pub(super) fn short_url(url: &str) -> Cow<'_, str> {
    pub(super) const MAX: usize = 40;
    match url.char_indices().nth(MAX) {
        Some((end, _)) if strip_scheme(url, "data:").is_some() => {
            format!("{}...", &url[..end]).into()
        }
        _ => url.into(),
    }
}

pub(super) const UNREADABLE: &str = "unreadable image";

pub(super) const TOO_LARGE: &str = "image too large";

pub(super) const UNSUPPORTED: &str = "unsupported image format";

/// The size limit of a JPEG only appears when the PDF is written.
pub(super) const MAX_JPEG: u32 = 16_384;

/// Content of an address, after `data:`.
fn data_bytes(url: &str) -> Result<Vec<u8>, &'static str> {
    const MAX: usize = remote::MAX_SIZE;

    let (kind, content) = url.split_once(',').ok_or(UNREADABLE)?;
    let base64 = kind.trim_end().to_ascii_lowercase().ends_with(";base64");
    // Each byte takes 4/3 characters, or three with `%`.
    if content.len() > 4 * MAX {
        return Err(TOO_LARGE);
    }
    let mut data: Vec<u8> = percent_encoding::percent_decode_str(content).collect();
    if base64 {
        data = decode_base64(&data).ok_or(UNREADABLE)?;
    }
    if data.len() > MAX {
        return Err(TOO_LARGE);
    }
    Ok(data)
}

/// Image written in its address, after `data:`.
pub(super) fn data_image(url: &str) -> Result<Found, &'static str> {
    let data = data_bytes(url)?;
    let data = Bytes::new(data);
    let checked = check_content(&data)?;
    let Some(ImageFormat::Raster(RasterFormat::Exchange(format))) = ImageFormat::detect(&data)
    else {
        let svg = std::str::from_utf8(&data).map_err(|_| UNREADABLE)?;
        let source = format!("bytes(\"{}\")", escape_string(&svg.replace(MARK, "")));
        return Ok(Found { source, size: None });
    };
    let encoded = encode_base64(&data);
    let image = RasterImage::plain(data, format).map_err(|_| UNREADABLE)?;
    let mime = match format {
        ExchangeFormat::Jpg => "jpeg",
        _ => checked.extension,
    };
    // Typst does not decode Base64, and a list of numbers would be far longer. An
    // SVG file can hold the image as it is. Its unit is 1/96 inch, and Typst shows
    // an image at 72 pixels per inch by default.
    let scale = 96.0 / image.dpi().unwrap_or(72.0);
    let width = f64::from(image.width()) * scale;
    let height = f64::from(image.height()) * scale;
    let svg = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='{width}' height='{height}'>\
         <image width='{width}' height='{height}' \
         href='data:image/{mime};base64,{encoded}'/></svg>"
    );
    Ok(Found {
        source: format!("bytes(\"{svg}\")"),
        size: checked.size,
    })
}

/// Checks an image that is not a file of the disk. Its format comes from its
/// content, whatever its name or its server says.
pub(super) fn check_content(data: &Bytes) -> Result<remote::Checked, &'static str> {
    /// Largest image, in pixels: a small file can hold a huge one.
    const MAX_PIXELS: usize = 100_000_000;

    match ImageFormat::detect(data) {
        Some(ImageFormat::Raster(RasterFormat::Exchange(format))) => {
            let size = imagesize::blob_size(data).map_err(|_| UNREADABLE)?;
            if size.width.saturating_mul(size.height) > MAX_PIXELS {
                return Err(TOO_LARGE);
            }
            let image = RasterImage::plain(data.clone(), format).map_err(|_| UNREADABLE)?;
            if format == ExchangeFormat::Jpg && image.width().max(image.height()) > MAX_JPEG {
                return Err(UNREADABLE);
            }
            Ok(remote::Checked {
                extension: match format {
                    ExchangeFormat::Png => "png",
                    ExchangeFormat::Jpg => "jpg",
                    ExchangeFormat::Gif => "gif",
                    ExchangeFormat::Webp => "webp",
                },
                size: Some((image.width() as usize, image.height() as usize)),
            })
        }
        Some(ImageFormat::Vector(VectorFormat::Svg)) => {
            let svg = std::str::from_utf8(data).map_err(|_| UNREADABLE)?;
            // It has no folder: it cannot show any file.
            if !is_self_contained(svg) {
                return Err(UNREADABLE);
            }
            // Nor can it use the access of a document.
            let source = || format!("bytes(\"{}\")", escape_string(&svg.replace(MARK, "")));
            check_svg(data, source, None, &Access::default())?;
            Ok(remote::Checked {
                extension: "svg",
                size: None,
            })
        }
        _ => Err(UNSUPPORTED),
    }
}

/// Whether an SVG only shows what it holds. A link that a reader can click is
/// not a file that it shows.
fn is_self_contained(svg: &str) -> bool {
    // Entities can hide an address, or make a small file huge.
    if svg.contains("<!ENTITY") {
        return false;
    }
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    let Ok(document) = roxmltree::Document::parse_with_options(svg, options) else {
        return false;
    };
    let shows_file = |node: roxmltree::Node| {
        matches!(node.tag_name().name(), "image" | "feImage" | "use")
            && node
                .attributes()
                .filter(|attribute| attribute.name() == "href")
                .map(|attribute| attribute.value().trim_start())
                .any(|to| !to.starts_with('#') && strip_scheme(to, "data:").is_none())
    };
    !document.descendants().any(shows_file)
}

pub(super) const BASE64: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Decodes Base64. Spaces are accepted, the final `=` can be missing.
pub(super) fn decode_base64(text: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut count) = (0u32, 0);
    let text = text.trim_ascii_end();
    let text = text.strip_suffix(b"=").unwrap_or(text);
    let text = text.strip_suffix(b"=").unwrap_or(text);
    for byte in text.iter().filter(|b| !b.is_ascii_whitespace()) {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | u32::from(value);
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
            bits &= (1 << count) - 1;
        }
    }
    Some(out)
}

pub(super) fn encode_base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let byte = |i: usize| u32::from(chunk.get(i).copied().unwrap_or(0));
        let bits = byte(0) << 16 | byte(1) << 8 | byte(2);
        for i in 0..4 {
            out.push(if i <= chunk.len() {
                BASE64[(bits >> (18 - 6 * i) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    out
}

/// Checks that Typst can read an image: it would refuse the whole document. A
/// document is converted twice, and can repeat an image: each file is checked
/// once.
pub(crate) fn check_image(source: &str, path: &Path, access: &Access) -> Result<(), &'static str> {
    type File = (PathBuf, u64, Option<SystemTime>, Access);
    type Results = BTreeMap<File, Result<(), &'static str>>;
    /// Results, and when they were found: a file that an SVG shows can change
    /// between two conversions.
    static CHECKED: Mutex<(usize, Results)> = Mutex::new((0, BTreeMap::new()));

    let info = path.metadata().ok();
    let file = (
        path.to_path_buf(),
        info.as_ref().map_or(0, |i| i.len()),
        info.and_then(|i| i.modified().ok()),
        // An SVG can use files that another document cannot read.
        access.clone(),
    );
    let checked = || {
        let mut checked = CHECKED.lock().unwrap_or_else(|e| e.into_inner());
        let now = compile::generation();
        if checked.0 != now {
            *checked = (now, BTreeMap::new());
        }
        checked
    };
    if let Some(result) = checked().1.get(&file) {
        return *result;
    }
    let result = load_image(source, path, access);
    checked().1.insert(file, result);
    result
}

/// Loads an image as Typst does. Typst remembers it: the compilation does not
/// decode it again.
pub(super) fn load_image(source: &str, path: &Path, access: &Access) -> Result<(), &'static str> {
    let data = Bytes::new(disk::read(path).map_err(|_| UNREADABLE)?);
    // As in Typst, the extension comes first.
    let format = match source.rsplit_once('.').map_or("", |(_, ext)| ext) {
        "png" => ExchangeFormat::Png.into(),
        "jpg" | "jpeg" => ExchangeFormat::Jpg.into(),
        "gif" => ExchangeFormat::Gif.into(),
        "webp" => ExchangeFormat::Webp.into(),
        "svg" | "svgz" => VectorFormat::Svg.into(),
        "pdf" => VectorFormat::Pdf.into(),
        _ => ImageFormat::detect(&data).ok_or(UNSUPPORTED)?,
    };
    let typst_source = || format!("\"{}\"", escape_string(source));
    if matches!(format, ImageFormat::Raster(_)) && is_huge(&data) {
        return Err(TOO_LARGE);
    }
    let readable = match format {
        ImageFormat::Raster(RasterFormat::Exchange(format)) => RasterImage::plain(data, format)
            .is_ok_and(|image| {
                format != ExchangeFormat::Jpg || image.width().max(image.height()) <= MAX_JPEG
            }),
        ImageFormat::Raster(_) => false,
        // A PDF can only be read by a compilation.
        ImageFormat::Vector(VectorFormat::Pdf) => {
            let image = format!("#image({})", typst_source());
            compile::compile_doc(&image, access, &Template::default()).is_ok()
        }
        ImageFormat::Vector(VectorFormat::Svg) => {
            return check_svg(&data, typst_source, path.parent(), access);
        }
    };
    readable.then_some(()).ok_or(UNREADABLE)
}

/// Checks an SVG, whose Typst expression is `source`. One that is a file can show
/// others of its `folder`.
fn check_svg(
    data: &Bytes,
    source: impl Fn() -> String,
    folder: Option<&Path>,
    access: &Access,
) -> Result<(), &'static str> {
    let text = inflate(data)?;
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    let text = std::str::from_utf8(&text).map_err(|_| UNREADABLE)?;
    let document =
        roxmltree::Document::parse_with_options(text, options).map_err(|_| UNREADABLE)?;
    let mut shows_images = false;
    for node in document.descendants() {
        if !matches!(node.tag_name().name(), "image" | "feImage") {
            continue;
        }
        shows_images = true;
        for address in node.attributes().filter(|a| a.name() == "href") {
            let address = address.value().trim_start();
            let shown = if let Some(url) = strip_scheme(address, "data:") {
                data_bytes(url)?
            } else {
                // Typst tells what is wrong with a file that cannot be read.
                let file = address.strip_prefix("file://").unwrap_or(address);
                let file = folder.and_then(|folder| access.resolve(&folder.join(file)).ok());
                file.and_then(|file| disk::read(&file).ok())
                    .unwrap_or_default()
            };
            // An SVG in this one can be compressed too.
            inflate(&shown)?;
            if is_huge(&shown) {
                return Err(TOO_LARGE);
            }
        }
    }
    drop(document);
    SvgImage::new(data.clone()).map_err(|_| UNREADABLE)?;
    // The files that it links to are only read by a compilation, and the images
    // that it shows are only decoded when the PDF is written.
    if shows_images && !compile::can_export(&format!("#image({})", source()), access) {
        return Err(UNREADABLE);
    }
    Ok(())
}

/// Content of an SVG that can be compressed. A few bytes can hold gigabytes.
fn inflate(data: &[u8]) -> Result<Cow<'_, [u8]>, &'static str> {
    const MAX: usize = 50 << 20;

    if !data.starts_with(&[0x1f, 0x8b]) {
        return Ok(data.into());
    }
    let mut content = Vec::new();
    flate2::read::GzDecoder::new(data)
        .take(MAX as u64 + 1)
        .read_to_end(&mut content)
        .map_err(|_| UNREADABLE)?;
    if content.len() > MAX {
        return Err(TOO_LARGE);
    }
    Ok(content.into())
}

/// Whether an image of the disk takes gigabytes once decoded: a few bytes can say
/// so. The author can need a larger one than those that come from elsewhere.
fn is_huge(data: &[u8]) -> bool {
    const MAX_PIXELS: u64 = 16_384 * 16_384;

    let reader = image::ImageReader::new(std::io::Cursor::new(data)).with_guessed_format();
    let size = reader.ok().and_then(|reader| reader.into_dimensions().ok());
    size.is_some_and(|(width, height)| u64::from(width) * u64::from(height) > MAX_PIXELS)
}

/// An image that exists or not, but that the document has no right to read.
pub(super) const OUTSIDE: &str = "image outside the document folder";
