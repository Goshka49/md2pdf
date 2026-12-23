//! Compiles Typst source to PDF with the typst, typst-pdf and typst-kit crates.

use std::borrow::Cow;
use std::path::Path;

use anyhow::Result;
use typst::diag::{FileError, FileResult, SourceDiagnostic, Warned};
use typst::foundations::{Bytes, Datetime, Duration as TypstDuration};
use typst::syntax::{DiagSpanKind, FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook, FontInfo};
use typst::utils::LazyHash;
use typst::{compile, Library, LibraryExt, World};
use typst_kit::fonts::{embedded, scan, system, FontStore};
use typst_layout::PagedDocument;
use typst_pdf::{pdf, PdfOptions};

use crate::access::{Access, Refusal};
use crate::disk;
use crate::template::{embedded_fonts, Template};

/// Minimal Typst world: one main source file (`main.typ`), the local file
/// system for images and includes, and embedded and system fonts. Files are
/// read again on demand to locate diagnostics.
struct MdWorld {
    source: String,
    access: Access,
    template: Template,
    fonts: FontStore,
    library: LazyHash<Library>,
}

impl MdWorld {
    fn new(source: String, access: &Access, template: &Template) -> Self {
        let mut fonts = FontStore::new();
        // Template fonts come before system fonts.
        if let Some(dir) = template.font_dir() {
            fonts.extend(scan(&dir));
        }
        for data in embedded_fonts() {
            for font in Font::iter(Bytes::new(data)) {
                let info: FontInfo = font.info().clone();
                fonts.push((font, info));
            }
        }
        fonts.extend(embedded());
        fonts.extend(system());
        Self {
            source,
            access: access.clone(),
            template: template.clone(),
            fonts,
            library: LazyHash::new(Library::default()),
        }
    }

    /// Identifier of the main source file.
    fn main_id() -> FileId {
        RootedPath::new(
            VirtualRoot::Project,
            VirtualPath::new("main.typ").expect("valid path"),
        )
        .intern()
    }

    /// Content of a virtual file: template, file of the disk, file from the
    /// document folder, or else absolute path on disk (such as `/tmp/x.png`).
    /// Typst code also goes through here: this is what limits the files it reads.
    fn read(&self, id: FileId) -> FileResult<Bytes> {
        let vpath = id.get().vpath();
        let raw = vpath.get_with_slash();
        if let Some(data) = self.template.read(raw) {
            return match data {
                Ok(Cow::Borrowed(data)) => Ok(Bytes::new(data)),
                Ok(Cow::Owned(data)) => Ok(Bytes::new(data)),
                Err(e) => Err(FileError::from_io(e, Path::new(raw))),
            };
        }
        let asked = match disk::real_path(raw) {
            Some(path) => path,
            None => vpath
                .realize(self.access.base())
                .map_err(|_| FileError::AccessDenied)?,
        };
        let path = match self.access.resolve(&asked) {
            Ok(path) => path,
            Err(refusal) => match self.access.resolve(Path::new(raw)) {
                Ok(path) => path,
                Err(_) if refusal == Refusal::Missing => return Err(FileError::NotFound(asked)),
                Err(_) => {
                    let message = "file outside the folders that the document can read \
                                   (see --allow)";
                    return Err(FileError::Other(Some(message.into())));
                }
            },
        };
        match std::fs::read(&path) {
            Ok(data) => Ok(Bytes::new(data)),
            Err(e) => Err(FileError::from_io(e, &path)),
        }
    }

    fn read_text(&self, id: FileId) -> FileResult<String> {
        let data = self.read(id)?;
        let text = std::str::from_utf8(&data).map_err(|_| FileError::InvalidUtf8)?;
        Ok(text.to_string())
    }
}

impl World for MdWorld {
    fn library(&self) -> &LazyHash<Library> {
        &self.library
    }

    fn book(&self) -> &LazyHash<FontBook> {
        self.fonts.book()
    }

    fn main(&self) -> FileId {
        Self::main_id()
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.main() {
            return Ok(Source::new(id, self.source.clone()));
        }
        // Included or imported files (#include, #import).
        Ok(Source::new(id, self.read_text(id)?))
    }

    fn file(&self, id: FileId) -> FileResult<Bytes> {
        self.read(id)
    }

    fn font(&self, index: usize) -> Option<Font> {
        self.fonts.font(index)
    }

    fn today(&self, _offset: Option<TypstDuration>) -> Option<Datetime> {
        None
    }
}

/// 1-based line and column of a byte offset.
fn line_col(text: &str, offset: usize) -> (usize, usize) {
    let mut line = 1;
    let mut col = 1;
    for (i, ch) in text.char_indices() {
        if i >= offset {
            break;
        }
        if ch == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

/// Formats a Typst diagnostic as `file:line:column: message`.
impl MdWorld {
    fn format_diag(&self, diag: &SourceDiagnostic) -> String {
        let (id, offset) = match diag.span.get() {
            DiagSpanKind::Range { id, range } => (id, range.start),
            DiagSpanKind::Number { id, .. } => (id, 0),
            DiagSpanKind::Detached => return format!("Typst error: {}", diag.message),
        };
        let (name, text) = if id == self.main() {
            ("input.typ".to_string(), self.source.clone())
        } else {
            let raw = id.get().vpath().get_with_slash();
            let name = disk::real_path(raw)
                .map_or_else(|| raw.to_string(), |path| path.display().to_string());
            match self.read_text(id) {
                Ok(text) => (name, text),
                Err(_) => return format!("Typst error: {}", diag.message),
            }
        };
        let (line, col) = line_col(&text, offset);
        format!("{name}:{line}:{col}: {}", diag.message)
    }
}

/// Fonts with the same widths, used when the original is not installed.
pub fn substitute(font: &str) -> Option<&'static str> {
    Some(match font.to_lowercase().as_str() {
        "calibri" => "Carlito",
        "cambria" => "Caladea",
        "arial" | "helvetica" => "Liberation Sans",
        "times new roman" => "Liberation Serif",
        "courier new" => "Liberation Mono",
        _ => return None,
    })
}

/// Fonts available to a template whose fonts are in `dir`.
pub struct Fonts(FontStore);

impl Fonts {
    pub fn load(dir: &Path) -> Self {
        let mut fonts = FontStore::new();
        if dir.is_dir() {
            fonts.extend(scan(dir));
        }
        fonts.extend(embedded());
        for data in embedded_fonts() {
            for font in Font::iter(Bytes::new(data)) {
                let info: FontInfo = font.info().clone();
                fonts.push((font, info));
            }
        }
        fonts.extend(system());
        Fonts(fonts)
    }

    /// Height above and below the baseline of a line of text, for a size of 1,
    /// as office suites compute it. `None` if the font is not installed.
    pub fn line(&self, name: &str) -> Option<(f64, f64)> {
        let index = self
            .0
            .book()
            .select(&name.to_lowercase(), typst::text::FontVariant::default())?;
        let font = self.0.font(index)?;
        let face = ttf_parser::Face::parse(font.data(), font.index()).ok()?;
        let table = face.tables().hhea;
        let units = f64::from(face.units_per_em());
        let gap = f64::from(table.line_gap.max(0));
        Some((
            (f64::from(table.ascender) + gap) / units,
            -f64::from(table.descender) / units,
        ))
    }
}

/// Joins diagnostics into a multi-line message.
fn fmt_diags(world: &MdWorld, diags: &typst::diag::EcoVec<SourceDiagnostic>) -> String {
    diags
        .iter()
        .map(|d| world.format_diag(d))
        .collect::<Vec<_>>()
        .join("\n")
}

fn compile_in(world: &MdWorld, show_warnings: bool) -> Result<PagedDocument> {
    let Warned { output, warnings } = compile::<PagedDocument>(world);
    if show_warnings {
        let mut unknown_fonts = std::collections::HashSet::new();
        for warning in &warnings {
            // A substitute with the same widths gives the same layout.
            let replaced = warning
                .message
                .strip_prefix("unknown font family: ")
                .and_then(substitute)
                .is_some_and(|f| world.fonts.book().contains_family(&f.to_lowercase()));
            // One line for each missing font is enough.
            let repeated = warning.message.starts_with("unknown font family")
                && !unknown_fonts.insert(warning.message.clone());
            if replaced || repeated {
                continue;
            }
            eprintln!(
                "Typst warning: {}",
                crate::printable(&world.format_diag(warning))
            );
        }
    }
    output
        .map_err(|diags| anyhow::anyhow!("Typst compilation failed:\n{}", fmt_diags(world, &diags)))
}

/// First compilation, to measure blocks: warnings are left to the final one.
pub fn compile_quiet(source: &str, access: &Access, template: &Template) -> Result<PagedDocument> {
    compile_in(&MdWorld::new(source.to_string(), access, template), false)
}

/// Compiles Typst source to a paged document, printing warnings to stderr.
pub fn compile_doc(source: &str, access: &Access, template: &Template) -> Result<PagedDocument> {
    compile_in(&MdWorld::new(source.to_string(), access, template), true)
}

/// Compiles Typst source to PDF bytes.
pub fn compile_pdf(source: &str, access: &Access, template: &Template) -> Result<Vec<u8>> {
    let world = MdWorld::new(source.to_string(), access, template);
    let doc = compile_in(&world, true)?;
    pdf(&doc, &PdfOptions::default())
        .map_err(|diags| anyhow::anyhow!("PDF generation failed:\n{}", fmt_diags(&world, &diags)))
}

#[cfg(test)]
mod tests {
    use super::{compile_doc, compile_pdf, Access, Template};

    #[test]
    fn compile_doc_single_page() {
        let dir = tempfile::tempdir().unwrap();
        let doc = compile_doc("= Bonjour", &Access::new(dir.path()), &Template::default()).unwrap();
        assert_eq!(doc.pages().len(), 1);
    }

    #[test]
    fn compile_error_is_located() {
        let dir = tempfile::tempdir().unwrap();
        let err =
            compile_pdf("#let x = (", &Access::new(dir.path()), &Template::default()).unwrap_err();
        let msg = format!("{err:#}");
        assert!(
            msg.contains("input.typ"),
            "diagnostic without a location: {msg}"
        );
        assert!(
            !msg.contains("SourceDiagnostic"),
            "Debug format instead of a readable message: {msg}"
        );
        assert!(msg.contains(":"), "no line:column location: {msg}");
    }

    #[test]
    fn compile_pdf_emits_pdf_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let bytes = compile_pdf(
            "= Bonjour\n\nMonde éàœ.",
            &Access::new(dir.path()),
            &Template::default(),
        )
        .unwrap();
        assert!(bytes.starts_with(b"%PDF-"), "not a PDF");
    }

    #[test]
    fn absolute_image_path_compiles() {
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("abs.png");
        std::fs::write(&png, include_bytes!("../tests/fixtures/1x1.png")).unwrap();
        let path = crate::disk::virtual_path(&png.canonicalize().unwrap());
        let source = format!("#image(\"{path}\")");
        let bytes = compile_pdf(&source, &Access::new(dir.path()), &Template::default())
            .expect("absolute image");
        assert!(bytes.starts_with(b"%PDF-"), "not a PDF");
    }
}
