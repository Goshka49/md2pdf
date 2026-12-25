//! Creates a template folder from a Word or LibreOffice document.
//!
//! `docx` and `odt` read the file into a `Model`; `write` turns the model into
//! a template folder that stays editable. No office suite is needed.

mod docx;
mod fields;
mod images;
mod lists;
mod metafile;
mod model;
mod numbering;
mod odt;
mod package;
mod read;
mod write;
mod xml;

use std::path::Path;

use anyhow::{anyhow, bail, Context, Result};

use package::Package;

/// Creates the template folder `dir` from an office document. Returns the
/// remarks to show to the user.
pub fn import(file: &Path, dir: &Path) -> Result<Vec<String>> {
    let ext = file
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let read = match ext.as_str() {
        "docx" | "dotx" | "docm" | "dotm" => docx::read,
        "odt" | "ott" => odt::read,
        "doc" | "dot" | "rtf" | "fodt" | "sxw" => {
            bail!("{ext} files are not supported: save the document as .docx or .odt first")
        }
        _ => bail!("expected a .docx, .dotx, .odt or .ott file"),
    };
    if dir.exists() {
        bail!("{} already exists", dir.display());
    }
    let mut package = Package::open(file)?;
    let model = read(&mut package);
    // A refused part explains the errors that follow from it.
    let model = match package.refused.take() {
        Some(reason) => Err(anyhow!(reason)),
        None => model,
    };
    let model = model.with_context(|| format!("cannot read {}", file.display()))?;
    write::write(model, dir)
}
