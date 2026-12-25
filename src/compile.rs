//! Compiles Typst source to PDF with the typst, typst-pdf and typst-kit crates.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use anyhow::{anyhow, Result};
use typst::diag::{FileError, FileResult, PackageError, SourceDiagnostic, Warned};
use typst::foundations::{Bytes, Datetime, Duration as TypstDuration};
use typst::syntax::{DiagSpan, FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook, FontInfo};
use typst::utils::LazyHash;
use typst::{compile, Library, LibraryExt, World, WorldExt};
use typst_kit::fonts::{embedded, scan, system, FontSource, FontStore};
use typst_layout::PagedDocument;
use typst_pdf::pdf;

use crate::access::{Access, Refusal};
use crate::disk;
use crate::document::Document;
use crate::source::{self, Use};
use crate::standards::{self, Standards};
use crate::template::{embedded_fonts, Template};
use crate::{remote, watch};

/// Fonts of the program and of the system. They are the same for all the
/// documents, and searching the system takes time: this is done once.
fn shared_fonts() -> &'static FontStore {
    static FONTS: OnceLock<FontStore> = OnceLock::new();
    FONTS.get_or_init(|| {
        let mut fonts = FontStore::new();
        for data in embedded_fonts() {
            for font in Font::iter(Bytes::new(data)) {
                let info: FontInfo = font.info().clone();
                fonts.push((font, info));
            }
        }
        fonts.extend(embedded());
        fonts.extend(system().filter(|(_, info)| !is_last_resort(info)));
        fonts
    })
}

/// Font of macOS that has an empty box for every character. Typst would choose it
/// for a sign that another font can really show.
fn is_last_resort(info: &FontInfo) -> bool {
    info.family.trim_start_matches('.') == "LastResort"
}

/// Font of `shared_fonts`, by its index.
struct SharedFont(usize);

impl FontSource for SharedFont {
    fn load(&self) -> Option<Font> {
        shared_fonts().font(self.0)
    }
}

/// Minimal Typst world: one main source file (`main.typ`), the local file
/// system for images and includes, and embedded and system fonts. Files are
/// read again on demand to locate diagnostics.
struct MdWorld {
    source: Source,
    access: Access,
    template: Template,
    fonts: FontStore,
    library: LazyHash<Library>,
    /// Files of the disk that were read.
    used: Mutex<BTreeSet<PathBuf>>,
}

impl MdWorld {
    fn new(source: Source, access: &Access, template: &Template) -> Self {
        let mut fonts = FontStore::new();
        // Template fonts come before system fonts.
        if let Some(dir) = template.font_dir() {
            fonts.extend(scan(&dir));
        }
        let shared =
            (0..).map_while(|i| Some((SharedFont(i), shared_fonts().book().info(i)?.clone())));
        fonts.extend(shared);
        Self {
            source,
            access: access.clone(),
            template: template.clone(),
            fonts,
            library: LazyHash::new(Library::default()),
            used: Mutex::default(),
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

    /// Content of a virtual file: template, downloaded image, file of the disk,
    /// file from the document folder, or else absolute path on disk (such as `/tmp/x.png`).
    /// Typst code also goes through here: this is what limits the files it reads.
    fn read(&self, id: FileId) -> FileResult<Bytes> {
        // Its files are not those of the document with the same names.
        if let VirtualRoot::Package(_) = id.get().root() {
            let message = "the packages of Typst are not available here";
            return Err(FileError::Package(PackageError::Other(Some(
                message.into(),
            ))));
        }
        let vpath = id.get().vpath();
        let raw = vpath.get_with_slash();
        if let Some(data) = self.template.read(raw) {
            return match data {
                Ok(Cow::Borrowed(data)) => Ok(Bytes::new(data)),
                Ok(Cow::Owned(data)) => Ok(Bytes::new(data)),
                Err(e) => Err(FileError::from_io(e, Path::new(raw))),
            };
        }
        if let Some(data) = remote::file(raw) {
            return Ok(data);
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
                Err(_) if refusal == Refusal::Missing => {
                    watch::note(&asked);
                    return Err(FileError::NotFound(asked));
                }
                Err(_) => {
                    let message = "file outside the folders that the document can read \
                                   (see --allow)";
                    return Err(FileError::Other(Some(message.into())));
                }
            },
        };
        watch::note(&path);
        match disk::read(&path) {
            Ok(data) => {
                let mut used = self.used.lock().unwrap_or_else(|e| e.into_inner());
                used.insert(path);
                Ok(Bytes::new(data))
            }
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
            return Ok(self.source.clone());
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
        fonts.extend(system().filter(|(_, info)| !is_last_resort(info)));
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

/// Compiles a document. Messages give the lines of its Markdown.
pub struct Compiler {
    world: MdWorld,
    standards: Standards,
    /// Name of the document in the messages.
    name: String,
    /// See `Document::lines`.
    lines: Vec<(usize, usize)>,
    /// See `Document::chapters`.
    chapters: Vec<(usize, String)>,
}

impl Compiler {
    pub fn new(document: &Document, name: &str) -> Self {
        let source = source::open(MdWorld::main_id(), &document.source, Use::Final);
        Self {
            world: MdWorld::new(source, &document.access, &document.template),
            standards: document.standards.clone(),
            name: name.to_string(),
            lines: document.lines.clone(),
            chapters: document.chapters.clone(),
        }
    }

    /// Laid out document, and the warnings of Typst.
    pub fn compile(&self) -> (Result<PagedDocument>, Vec<String>) {
        let Warned { output, warnings } = compile::<PagedDocument>(&self.world);
        let mut unknown_fonts = HashSet::new();
        let mut messages = Vec::new();
        for warning in &warnings {
            // A substitute with the same widths gives the same layout.
            let replaced = warning
                .message
                .strip_prefix("unknown font family: ")
                .and_then(substitute)
                .is_some_and(|f| self.world.book().contains_family(&f.to_lowercase()));
            // One line for each missing font is enough.
            let repeated = warning.message.starts_with("unknown font family")
                && !unknown_fonts.insert(warning.message.clone());
            if !replaced && !repeated {
                messages.push(self.describe(warning));
            }
        }
        let output =
            output.map_err(|diags| anyhow!("Typst compilation failed:\n{}", self.join(&diags)));
        (output, messages)
    }

    /// Whether the document shows or holds this file of the disk.
    pub fn uses(&self, file: &Path) -> bool {
        let used = self.world.used.lock().unwrap_or_else(|e| e.into_inner());
        let file = disk::identity(file);
        used.iter().any(|path| disk::identity(path) == file)
    }

    /// PDF of a document given by `compile`.
    pub fn pdf(&self, doc: &PagedDocument) -> Result<Vec<u8>> {
        pdf(doc, &self.standards.options())
            .map_err(|diags| anyhow!("PDF generation failed:\n{}", self.join(&diags)))
    }

    /// Joins diagnostics into a multi-line message.
    fn join(&self, diags: &[SourceDiagnostic]) -> String {
        let messages: Vec<String> = diags.iter().map(|d| self.describe(d)).collect();
        messages.join("\n")
    }

    /// Message of a diagnostic, with its place: `report.md:12: message`.
    fn describe(&self, diag: &SourceDiagnostic) -> String {
        let main = self.world.main();
        let own = self.place(diag.span);
        // An error of a template can come from a call or from an element of the
        // document: the trace starts with the nearest one.
        let line = own
            .iter()
            .cloned()
            .chain(diag.trace.iter().filter_map(|p| self.place(p.span)))
            .filter(|(id, _)| *id == main)
            .find_map(|(_, range)| Some((line_at(&self.lines, range.start)?, range.start)));
        let file = own
            .as_ref()
            .filter(|(id, _)| *id != main)
            .and_then(|(id, range)| self.place_in_file(*id, range.start));
        let name = match line {
            Some((_, at)) => self.name_at(at),
            None => &self.name,
        };
        let line = line.map(|(line, _)| line);
        let (message, hints) = standards::reword(&diag.message).unwrap_or_else(|| {
            let hints = diag.hints.iter().map(|hint| hint.v.to_string());
            (diag.message.to_string(), hints.collect())
        });
        let mut text = match (line, file, own) {
            (Some(line), Some(file), _) => format!("{name}:{line}: {message} (in {file})"),
            (Some(line), None, _) => format!("{name}:{line}: {message}"),
            (None, Some(file), _) => format!("{file}: {message}"),
            // Before the first line of the Markdown.
            (None, None, Some((id, range))) if id == main && !self.lines.is_empty() => {
                let code = excerpt(self.world.source.text(), range);
                format!("{name}: {message} (in the settings or the style, near `{code}`)")
            }
            _ => format!("{name}: {message}"),
        };
        for hint in &hints {
            // Option of the `typst` program, which does not exist here.
            if !hint.contains("--root") {
                text.push_str(&format!("\n  hint: {hint}"));
            }
        }
        text
    }

    /// Name of the input that wrote this place of the source.
    fn name_at(&self, offset: usize) -> &str {
        let next = self.chapters.partition_point(|(start, _)| *start <= offset);
        match next.checked_sub(1).and_then(|i| self.chapters.get(i)) {
            Some((_, name)) => name,
            None => &self.name,
        }
    }

    /// File and bytes that a span leads to.
    fn place(&self, span: impl Into<DiagSpan>) -> Option<(FileId, Range<usize>)> {
        let span = span.into();
        Some((span.id()?, self.world.range(span)?))
    }

    /// `file:line:column` in a file other than the main source.
    fn place_in_file(&self, id: FileId, offset: usize) -> Option<String> {
        let raw = id.get().vpath().get_with_slash();
        let name =
            disk::real_path(raw).map_or_else(|| raw.to_string(), |path| path.display().to_string());
        let (line, col) = line_col(&self.world.read_text(id).ok()?, offset);
        Some(format!("{name}:{line}:{col}"))
    }
}

/// Line of an offset: the one of the last entry at or before it.
fn line_at(lines: &[(usize, usize)], offset: usize) -> Option<usize> {
    let next = lines.partition_point(|(start, _)| *start <= offset);
    Some(lines[next.checked_sub(1)?].1)
}

/// Start of some code, short enough for a message.
fn excerpt(text: &str, range: Range<usize>) -> String {
    const MAX: usize = 60;
    let code = text.get(range).unwrap_or_default();
    let line = code.lines().next().unwrap_or_default();
    let mut short: String = line.chars().take(MAX).collect();
    if short.len() < code.len() {
        short.push_str("...");
    }
    short
}

/// Number of times that results were forgotten.
static CLEARED: AtomicUsize = AtomicUsize::new(0);

/// Forgets the results that Typst keeps in memory for the next compilation.
pub fn clear_cache() {
    source::forget();
    evict(0);
}

/// Frees the memory in the middle of a conversion: the files have not changed.
pub fn free_memory() {
    source::forget();
    typst::comemo::evict(0);
}

/// Forgets the results that the last conversion did not use. The others make the
/// next conversion of the same document faster, and do not add up.
pub fn trim_cache() {
    evict(1);
}

fn evict(max_age: usize) {
    typst::comemo::evict(max_age);
    CLEARED.fetch_add(1, Ordering::Relaxed);
}

/// Changes each time the results are forgotten: what is known about the files has
/// to be forgotten too.
pub fn generation() -> usize {
    CLEARED.load(Ordering::Relaxed)
}

/// Compiles Typst source to a paged document, without its warnings.
pub fn compile_doc(source: &str, access: &Access, template: &Template) -> Result<PagedDocument> {
    let source = Source::new(MdWorld::main_id(), source.to_string());
    lay_out(source, access, template)
}

/// Whether a document can be written as a PDF.
pub fn can_export(source: &str, access: &Access) -> bool {
    let doc = compile_doc(source, access, &Template::default());
    doc.is_ok_and(|doc| pdf(&doc, &Standards::default().options()).is_ok())
}

/// `compile_doc` for the source of a step of the conversion. What the next step has in
/// common with it is not laid out again.
pub fn compile_step(
    source: &str,
    goal: Use,
    access: &Access,
    template: &Template,
) -> Result<PagedDocument> {
    let source = source::open(MdWorld::main_id(), source, goal);
    lay_out(source, access, template)
}

fn lay_out(source: Source, access: &Access, template: &Template) -> Result<PagedDocument> {
    let compiler = Compiler {
        world: MdWorld::new(source, access, template),
        standards: Standards::default(),
        name: "input.typ".to_string(),
        lines: Vec::new(),
        chapters: Vec::new(),
    };
    compiler.compile().0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Compiler of a source whose `lines` are given by the text they start with.
    fn compiler(dir: &Path, source: &str, lines: &[(&str, usize)]) -> Compiler {
        let offset = |start: &str| source.find(start).unwrap();
        Compiler {
            world: MdWorld::new(
                Source::new(MdWorld::main_id(), source.to_string()),
                &Access::new(dir),
                &Template::default(),
            ),
            standards: Standards::default(),
            name: "report.md".to_string(),
            lines: lines.iter().map(|(s, l)| (offset(s), *l)).collect(),
            chapters: Vec::new(),
        }
    }

    fn error(dir: &Path, source: &str, lines: &[(&str, usize)]) -> String {
        let err = compiler(dir, source, lines).compile().0.unwrap_err();
        format!("{err:#}")
            .strip_prefix("Typst compilation failed:\n")
            .unwrap()
            .to_string()
    }

    #[test]
    fn compile_doc_single_page() {
        let dir = tempfile::tempdir().unwrap();
        let doc = compile_doc("= Bonjour", &Access::new(dir.path()), &Template::default()).unwrap();
        assert_eq!(doc.pages().len(), 1);
    }

    #[test]
    fn a_line_starts_at_its_offset() {
        let lines = [(10, 1), (20, 3), (20, 4), (30, 9)];
        let found = [0, 9, 10, 19, 20, 29, 30, 999].map(|at| line_at(&lines, at));
        let expected = [
            None,
            None,
            Some(1),
            Some(1),
            Some(4),
            Some(4),
            Some(9),
            Some(9),
        ];
        assert_eq!(found, expected);
        assert_eq!(line_at(&[], 5), None);
    }

    #[test]
    fn an_error_gives_the_line_of_the_markdown() {
        let dir = tempfile::tempdir().unwrap();
        let source = "#let a = 1\n\nOne\n\nTwo #nope\n\nThree\n";
        let lines = [("One", 5), ("Two", 12), ("Three", 14)];
        let msg = error(dir.path(), source, &lines);
        assert_eq!(msg, "report.md:12: unknown variable: nope");
        // A syntax error is located in another way by Typst.
        let msg = error(dir.path(), "One\n\nTwo #(1 +\n", &[("One", 5), ("Two", 12)]);
        assert!(msg.starts_with("report.md:12: "), "{msg}");
        // Without lines, only the name is known.
        let msg = error(dir.path(), source, &[]);
        assert_eq!(msg, "report.md: unknown variable: nope");
    }

    #[test]
    fn an_error_of_the_settings_has_no_line() {
        let dir = tempfile::tempdir().unwrap();
        let msg = error(dir.path(), "#set text(sise: 1pt)\n\nOne\n", &[("One", 5)]);
        assert!(!msg.contains("report.md:5"), "{msg}");
        assert!(msg.contains("unexpected argument: sise"), "{msg}");
        assert!(
            msg.contains("in the settings or the style, near `sise: 1pt`"),
            "{msg}"
        );
    }

    #[test]
    fn an_error_of_another_file_gives_the_line_that_leads_to_it() {
        let dir = tempfile::tempdir().unwrap();
        let code = "#let f(x) = {\n  x + none + 1pt\n}\n#let g(it) = { panic(\"no\") }\n";
        std::fs::write(dir.path().join("lib.typ"), code).unwrap();
        let head = "#import \"lib.typ\": *\n#show heading: g\n\n";
        let lines = [("One", 5), ("Two", 12)];
        let msg = error(dir.path(), &format!("{head}One\n\nTwo #f(1)\n"), &lines);
        assert!(msg.starts_with("report.md:12: cannot add"), "{msg}");
        assert!(msg.contains("(in /lib.typ:2:"), "{msg}");
        // An element shown by the template.
        let msg = error(dir.path(), &format!("{head}One\n\n= Two\n"), &lines[..1]);
        assert!(msg.starts_with("report.md:5: "), "{msg}");
        assert!(msg.contains("(in /lib.typ:4:"), "{msg}");
        // Nothing in the Markdown leads to it.
        let msg = error(dir.path(), &format!("{head}#f(1)\n\nOne\n"), &[("One", 5)]);
        assert!(msg.starts_with("/lib.typ:2:"), "{msg}");
    }

    #[test]
    fn a_package_is_not_searched_in_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let import = "One #import \"@preview/a:0.1.0\"\n";
        for _ in 0..2 {
            let msg = error(dir.path(), import, &[("One", 5)]);
            assert!(msg.contains("packages of Typst are not available"), "{msg}");
            // Files of the document, with the names of those of a package.
            let manifest = "[package]\nname = \"a\"\nversion = \"0.1.0\"\nentrypoint = \"a.typ\"\n";
            std::fs::write(dir.path().join("typst.toml"), manifest).unwrap();
            std::fs::write(dir.path().join("a.typ"), "").unwrap();
        }
    }

    #[test]
    fn hints_are_kept_without_the_options_of_typst() {
        let dir = tempfile::tempdir().unwrap();
        let msg = error(dir.path(), "One #a-b\n", &[("One", 5)]);
        assert_eq!(
            msg.lines().next(),
            Some("report.md:5: unknown variable: a-b")
        );
        assert!(msg.contains("\n  hint: "), "{msg}");
        let msg = error(dir.path(), "One #read(\"../a\")\n", &[("One", 5)]);
        assert!(!msg.contains("--root"), "{msg}");
    }

    #[test]
    fn warnings_are_returned_with_their_line() {
        let dir = tempfile::tempdir().unwrap();
        let source = "One\n\n#text(font: \"No such font\")[a]\n#text(font: \"No such font\")[b]\n";
        let (doc, warnings) = compiler(dir.path(), source, &[("One", 5), ("#text", 7)]).compile();
        assert!(doc.is_ok());
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        let expected = "report.md:7: unknown font family: no such font";
        assert!(warnings[0].starts_with(expected), "{warnings:?}");
    }

    #[test]
    fn a_compiled_document_gives_pdf_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("abs.png");
        std::fs::write(&png, include_bytes!("../tests/fixtures/1x1.png")).unwrap();
        // With an image named by its absolute path.
        let path = crate::disk::virtual_path(&png.canonicalize().unwrap());
        let source = format!("= Bonjour\n\nMonde éàœ.\n#image(\"{path}\")");
        let compiler = compiler(dir.path(), &source, &[]);
        let bytes = compiler.pdf(&compiler.compile().0.unwrap()).unwrap();
        assert!(bytes.starts_with(b"%PDF-"), "not a PDF");
    }
}
