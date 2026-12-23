//! Compilation d'un source Typst en PDF via les crates typst / typst-pdf / typst-kit.

use std::path::Path;

use anyhow::Result;
use typst::diag::{FileError, FileResult, Warned};
use typst::foundations::{Bytes, Datetime, Duration as TypstDuration};
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{compile, Library, LibraryExt, World};
use typst_kit::fonts::{embedded, system, FontStore};
use typst_layout::PagedDocument;
use typst_pdf::{pdf, PdfOptions};

/// Monde Typst minimal : un seul fichier source principal (`main.typ`) plus
/// le système de fichiers local pour les images, et les polices embarquées
/// + système.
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
        id.get().vpath().realize(&self.root).ok()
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
            Ok(Source::new(id, self.source.clone()))
        } else {
            Err(FileError::Other(Some("fichier source inconnu".into())))
        }
    }

    fn file(&self, id: FileId) -> FileResult<Bytes> {
        match self.path_for(id) {
            Some(path) => std::fs::read(&path)
                .map(Bytes::new)
                .map_err(|e| FileError::from_io(e, &path)),
            None => Err(FileError::Other(Some("chemin absolu non supporté".into()))),
        }
    }

    fn font(&self, index: usize) -> Option<Font> {
        self.fonts.font(index)
    }

    fn today(&self, _offset: Option<TypstDuration>) -> Option<Datetime> {
        None
    }
}

/// Compile un source Typst en document paginé, en signalant les avertissements
/// sur stderr (messages français).
pub fn compile_doc(source: &str, root: &Path) -> Result<PagedDocument> {
    let world = MdWorld::new(source.to_string(), root);
    let Warned { output, warnings } = compile::<PagedDocument>(&world);
    for warning in warnings {
        eprintln!("avertissement Typst : {}", warning.message);
    }
    output.map_err(|diags| anyhow::anyhow!("échec de la compilation Typst :\n{diags:?}"))
}

/// Compile un source Typst et produit le PDF (octets).
pub fn compile_pdf(source: &str, root: &Path) -> Result<Vec<u8>> {
    let doc = compile_doc(source, root)?;
    let bytes = pdf(&doc, &PdfOptions::default()).map_err(|diags| {
        let message = format!("{diags:?}");
        anyhow::anyhow!("échec de la génération PDF :\n{message}")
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
    fn compile_pdf_emits_pdf_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let bytes = compile_pdf("= Bonjour\n\nMonde éàœ.", dir.path()).unwrap();
        assert!(bytes.starts_with(b"%PDF-"), "pas de magic PDF");
    }
}
