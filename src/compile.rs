//! Compilation d'un source Typst en PDF via les crates typst / typst-pdf / typst-kit.

use std::path::Path;

use anyhow::Result;
use typst::diag::{FileError, FileResult, SourceDiagnostic, Warned};
use typst::foundations::{Bytes, Datetime, Duration as TypstDuration};
use typst::syntax::{DiagSpanKind, FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{compile, Library, LibraryExt, World};
use typst_kit::fonts::{embedded, system, FontStore};
use typst_layout::PagedDocument;
use typst_pdf::{pdf, PdfOptions};

/// Monde Typst minimal : un seul fichier source principal (`main.typ`) plus
/// le système de fichiers local pour les images/inclus, et les polices
/// embarquées + système. Les diagnostics sont localisés en relisant les fichiers
/// (principal ou inclus) à la volée.
struct MdWorld {
    source: String,
    root: std::path::PathBuf,
    fonts: FontStore,
    library: LazyHash<Library>,
}

impl MdWorld {
    fn new(source: String, root: &Path) -> Self {
        let mut fonts = FontStore::new();
        fonts.extend(embedded());
        fonts.extend(system());
        Self {
            source,
            root: root.to_path_buf(),
            fonts,
            library: LazyHash::new(Library::default()),
        }
    }

    /// Identifiant du fichier source principal.
    fn main_id() -> FileId {
        RootedPath::new(
            VirtualRoot::Project,
            VirtualPath::new("main.typ").expect("chemin valide"),
        )
        .intern()
    }

    /// Chemin réel du fichier virtuel, relatif à la racine du document.
    fn path_for(&self, id: FileId) -> Option<std::path::PathBuf> {
        let vpath = id.get().vpath();
        // Chemin absolu (ex. image /tmp/x.png) : le conserver tel quel,
        // sinon le faire revenir sous la racine du projet.
        let raw = vpath.get_with_slash();
        if raw.starts_with('/') {
            let abs = std::path::PathBuf::from(raw);
            if abs.exists() {
                return Some(abs);
            }
        }
        vpath.realize(&self.root).ok()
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
        // Fichiers inclus/importés (#include, #import) : servis depuis le disque.
        let Some(path) = self.path_for(id) else {
            return Err(FileError::Other(Some("chemin absolu non supporté".into())));
        };
        let text = std::fs::read_to_string(&path).map_err(|e| FileError::from_io(e, &path))?;
        Ok(Source::new(id, text))
    }

    fn file(&self, id: FileId) -> FileResult<Bytes> {
        let Some(path) = self.path_for(id) else {
            return Err(FileError::Other(Some("chemin absolu non supporté".into())));
        };
        match std::fs::read(&path) {
            Ok(data) => Ok(Bytes::new(data)),
            Err(e) => Err(FileError::from_io(e, &path)),
        }
    }

    fn font(&self, index: usize) -> Option<Font> {
        self.fonts.font(index)
    }

    fn today(&self, _offset: Option<TypstDuration>) -> Option<Datetime> {
        None
    }
}

/// Compte la ligne et la colonne (1-indexées) d'un décalage octet.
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

/// Formate un diagnostic Typst en `fichier:ligne:colonne : message` (français).
impl MdWorld {
    fn format_diag(&self, diag: &SourceDiagnostic) -> String {
        let (id, offset) = match diag.span.get() {
            DiagSpanKind::Range { id, range } => (id, range.start),
            DiagSpanKind::Number { id, .. } => (id, 0),
            DiagSpanKind::Detached => return format!("erreur Typst : {}", diag.message),
        };
        let (name, text) = if id == self.main() {
            ("input.typ".to_string(), self.source.clone())
        } else {
            let Some(path) = self.path_for(id) else {
                return format!("erreur Typst : {}", diag.message);
            };
            let Ok(text) = std::fs::read_to_string(&path) else {
                return format!("erreur Typst : {}", diag.message);
            };
            (path.display().to_string(), text)
        };
        let (line, col) = line_col(&text, offset);
        format!("{name}:{line}:{col} : {}", diag.message)
    }
}

/// Join les diagnostics en un message multiligne (français).
fn fmt_diags(world: &MdWorld, diags: &typst::diag::EcoVec<SourceDiagnostic>) -> String {
    diags
        .iter()
        .map(|d| world.format_diag(d))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Compile un source Typst en document paginé, en signalant les avertissements
/// sur stderr (messages français et localisés).
pub fn compile_doc(source: &str, root: &Path) -> Result<PagedDocument> {
    let world = MdWorld::new(source.to_string(), root);
    let Warned { output, warnings } = compile::<PagedDocument>(&world);
    for warning in &warnings {
        eprintln!("avertissement Typst : {}", world.format_diag(warning));
    }
    output.map_err(|diags| {
        anyhow::anyhow!(
            "échec de la compilation Typst :\n{}",
            fmt_diags(&world, &diags)
        )
    })
}

/// Compile un source Typst et produit le PDF (octets).
pub fn compile_pdf(source: &str, root: &Path) -> Result<Vec<u8>> {
    let world = MdWorld::new(source.to_string(), root);
    let Warned { output, warnings } = compile::<PagedDocument>(&world);
    for warning in &warnings {
        eprintln!("avertissement Typst : {}", world.format_diag(warning));
    }
    let doc = output.map_err(|diags| {
        anyhow::anyhow!(
            "échec de la compilation Typst :\n{}",
            fmt_diags(&world, &diags)
        )
    })?;
    let bytes = pdf(&doc, &PdfOptions::default()).map_err(|diags| {
        anyhow::anyhow!(
            "échec de la génération PDF :\n{}",
            fmt_diags(&world, &diags)
        )
    })?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::{compile_doc, compile_pdf};

    #[test]
    fn compile_doc_single_page() {
        let dir = tempfile::tempdir().unwrap();
        let doc = compile_doc("= Bonjour", dir.path()).unwrap();
        assert_eq!(doc.pages().len(), 1);
    }

    #[test]
    fn compile_error_is_localized_and_french() {
        let dir = tempfile::tempdir().unwrap();
        let err = compile_pdf("#let x = (", dir.path()).unwrap_err();
        let msg = format!("{err:#}");
        assert!(
            msg.contains("input.typ"),
            "diagnostic non localisé au fichier : {msg}"
        );
        assert!(
            !msg.contains("SourceDiagnostic"),
            "format Debug au lieu d'un message lisible : {msg}"
        );
        assert!(
            msg.contains(":"),
            "pas de localisation ligne:colonne : {msg}"
        );
    }

    #[test]
    fn compile_pdf_emits_pdf_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let bytes = compile_pdf("= Bonjour\n\nMonde éàœ.", dir.path()).unwrap();
        assert!(bytes.starts_with(b"%PDF-"), "pas de magic PDF");
    }

    #[test]
    fn absolute_image_path_compiles() {
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("abs.png");
        std::fs::write(&png, include_bytes!("../tests/fixtures/1x1.png")).unwrap();
        let source = format!("#image(\"{}\")", png.display());
        let bytes = compile_pdf(&source, dir.path()).expect("image absolue");
        assert!(bytes.starts_with(b"%PDF-"), "pas de magic PDF");
    }
}
