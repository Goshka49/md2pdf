//! Everything around the text: cover, last page, header and footer.
//!
//! A page (`cover` or `last-page`) is `false`, a file, or a group
//! `{ background, content, align, margins }`. A PDF or image file becomes the
//! background of the page, a `.md` or `.typ` file its content.
//!
//! A `.typ` file, which defines `#let page(meta) = …`, can also draw the
//! header, the footer and the backgrounds.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use crate::access::{normalize, Access, Refusal};
use crate::choices;
use crate::convert::{check_image, convert, ConvertOptions};
use crate::disk;
use crate::escape::escape_string;
use crate::meta::{Metadata, Value};
use crate::template::outside;
use crate::{attachments, bibliography};

const PAGES: [&str; 2] = ["cover", "last-page"];
const BANDS: [&str; 2] = ["header", "footer"];
/// `$name$` fields computed by the template.
pub const COMPUTED: [&str; 5] = ["notice", "page", "pages", "recipients", "revisions"];

/// Usual fields: a document can do without them.
const OPTIONAL: [&str; 11] = [
    "author",
    "confidential",
    "contact",
    "created",
    "date",
    "logo",
    "organization",
    "reference",
    "subtitle",
    "title",
    "version",
];

/// Who wrote some settings, and so which files they can name.
pub enum Origin {
    /// A document, or a folder that anyone can have prepared: only these files.
    Limited(Access),
    /// A template of the storage folder: the files written as inside its folder,
    /// even if they are links.
    Stored(Access),
    /// The user.
    Trusted,
}

/// Settings file: its folder, and who wrote it.
pub struct Place {
    pub dir: PathBuf,
    pub origin: Origin,
}

impl Place {
    /// Canonical path of a file named by the settings.
    fn file(&self, path: &str) -> Result<PathBuf> {
        let full = self.dir.join(path);
        let found = match &self.origin {
            Origin::Limited(access) => access.resolve(&full),
            Origin::Stored(_) if normalize(&full).starts_with(&self.dir) => Ok(full.clone()),
            Origin::Stored(access) => access.resolve(&full),
            Origin::Trusted => Ok(full.clone()),
        };
        match found {
            Err(Refusal::Outside) => bail!("{}", outside(&full)),
            Ok(found) if found.is_file() => Ok(found.canonicalize()?),
            _ => bail!("file not found: {}", full.display()),
        }
    }
}

/// Makes paths absolute, from the folder of the file that holds them, and
/// expands `cover` and `last-page` to their full form. The files are added to
/// `used`.
pub fn resolve_paths(meta: &mut Metadata, place: &Place, used: &mut Access) -> Result<()> {
    for (key, value) in &mut meta.0 {
        match (key.as_str(), value) {
            ("logo", Value::Text(path)) => absolute(path, place, used).context("logo")?,
            ("page", Value::Map(map)) => {
                for (k, v) in map {
                    if let (true, Value::Text(path)) = (k.starts_with("background"), v) {
                        absolute(path, place, used).context("page")?;
                    }
                }
            }
            (band, Value::Text(path)) if BANDS.contains(&band) && is_typst(path) => {
                absolute(path, place, used).with_context(|| band.to_string())?;
            }
            (attachments::KEY, value) => {
                for path in attachments::paths(value) {
                    absolute(path, place, used).context(attachments::KEY)?;
                }
            }
            (bibliography::KEY, value) => {
                for path in bibliography::paths(value) {
                    absolute(path, place, used).context(bibliography::KEY)?;
                }
            }
            (page, value) if PAGES.contains(&page) => {
                if let Value::Text(file) = value {
                    let part = if is_background(file) {
                        // An image alone is the whole page.
                        vec![
                            ("background".to_string(), Value::Text(file.clone())),
                            ("content".to_string(), Value::Bool(false)),
                        ]
                    } else {
                        vec![("content".to_string(), Value::Text(file.clone()))]
                    };
                    *value = Value::Map(part);
                }
                if let Value::Map(map) = value {
                    for (k, v) in map {
                        if let ("background" | "content", Value::Text(path)) = (k.as_str(), v) {
                            absolute(path, place, used).with_context(|| page.to_string())?;
                        }
                    }
                }
            }
            (choices::KEY, Value::Map(keys)) => {
                for (_, options) in keys {
                    let Value::Map(options) = options else {
                        continue;
                    };
                    for (_, option) in options {
                        if let Value::Map(map) = option {
                            let mut option = Metadata(std::mem::take(map));
                            resolve_paths(&mut option, place, used).context(choices::KEY)?;
                            *map = option.0;
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn absolute(path: &mut String, place: &Place, used: &mut Access) -> Result<()> {
    let full = place.file(path)?;
    used.allow_file(&full);
    // A page can use the files next to it. A link does not open where it leads.
    let is_page = matches!(full.extension(), Some(e) if e == "typ" || e == "md");
    let next = full.parent().filter(|parent| {
        let asked = place.dir.join(&*path);
        asked
            .parent()
            .and_then(|p| p.canonicalize().ok())
            .as_deref()
            == Some(*parent)
    });
    if let (true, Some(next)) = (is_page, next) {
        used.allow_folder(next);
    }
    *path = full.to_string_lossy().into_owned();
    Ok(())
}

fn is_typst(file: &str) -> bool {
    // A header can be a text: a file name holds no line break.
    file.ends_with(".typ") && !file.contains('\n')
}

fn is_background(file: &str) -> bool {
    let ext = Path::new(file)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase());
    matches!(
        ext.as_deref(),
        Some("pdf" | "png" | "jpg" | "jpeg" | "svg" | "webp" | "gif")
    )
}

/// Converts the content of the pages, header and footer to Typst. To be called
/// once all settings are merged. `optional` holds the fields, besides the usual
/// ones, that can be missing. `opts` is for the texts, and `access` for the
/// Markdown files, which also read their own folder.
pub fn render(
    meta: &mut Metadata,
    optional: &[String],
    opts: &ConvertOptions,
    access: &Access,
    warnings: &mut Vec<String>,
) -> Result<()> {
    let known: Vec<String> = meta.0.iter().map(|(k, _)| k.clone()).collect();
    let set = |field: &str| known.iter().any(|k| k == field);
    let mut check = |text: &str, place: &str| {
        for field in fields(text) {
            let can_miss = COMPUTED.contains(&field)
                || OPTIONAL.contains(&field)
                || optional.iter().any(|name| name == field);
            if !set(field) && !can_miss {
                warnings.push(format!("{place}: field ${field}$ is not set"));
            }
        }
    };
    let mut notes = Vec::new();
    for (key, value) in &mut meta.0 {
        if let ("logo", Value::Text(path)) = (key.as_str(), &mut *value) {
            *path = picture(path, opts).context("logo")?;
        } else if PAGES.contains(&key.as_str()) {
            let Value::Map(map) = value else { continue };
            for (k, v) in map {
                let Value::Text(path) = &*v else { continue };
                if k == "content" || (k == "background" && is_typst(path)) {
                    *v = Value::Typst(page_content(
                        path, key, opts, access, &mut check, &mut notes,
                    )?);
                } else if k == "background" {
                    *v = Value::Text(picture(path, opts).with_context(|| key.clone())?);
                }
            }
        } else if key == "page" {
            let Value::Map(map) = value else { continue };
            for (k, v) in map {
                match v {
                    Value::Text(path) if k.starts_with("background") && is_typst(path) => {
                        *v = Value::Typst(page_content(
                            path, key, opts, access, &mut check, &mut notes,
                        )?);
                    }
                    Value::Text(path) if k.starts_with("background") => {
                        *path = picture(path, opts).context("page")?;
                    }
                    _ => {}
                }
            }
        } else if BANDS.contains(&key.as_str()) {
            if let Value::Text(text) = value {
                if is_typst(text) {
                    *value = Value::Typst(page_content(
                        text, key, opts, access, &mut check, &mut notes,
                    )?);
                    continue;
                }
                *value = Value::Map(vec![("center".to_string(), Value::Text(text.clone()))]);
            }
            let Value::Map(map) = value else { continue };
            for (_, v) in map {
                if let Value::Text(text) = v {
                    check(text, key);
                    let result = convert(text, opts);
                    notes.extend(result.warnings);
                    *v = Value::Typst(format!("[{}]", result.body.trim_end()));
                }
            }
        }
    }
    warnings.extend(notes);
    Ok(())
}

/// Typst path of an image or PDF file. The message about one that cannot be read
/// names it, and a small file cannot fill the memory.
fn picture(path: &str, opts: &ConvertOptions) -> Result<String> {
    let source = disk::virtual_path(Path::new(path));
    // Typst refuses the others.
    if let Ok(file) = opts.access.resolve(Path::new(path)) {
        if let Err(problem) = check_image(&source, &file, &opts.access) {
            bail!("{problem}: {path}");
        }
    }
    Ok(source)
}

fn page_content(
    path: &str,
    place: &str,
    opts: &ConvertOptions,
    access: &Access,
    check: &mut dyn FnMut(&str, &str),
    notes: &mut Vec<String>,
) -> Result<String> {
    let file = PathBuf::from(path);
    match file.extension().and_then(|e| e.to_str()) {
        // The file defines `#let page(meta) = …`.
        Some("typ") => {
            let code =
                std::fs::read_to_string(&file).with_context(|| format!("cannot read {path}"))?;
            // Fields are written `\$name\$` there; a plain `$` is a formula.
            let escaped: Vec<&str> = code.split("\\$").collect();
            for name in escaped.iter().skip(1).step_by(2) {
                check(&format!("${name}$"), place);
            }
            Ok(format!(
                "{{ import \"{}\": page; page }}",
                escape_string(&disk::virtual_path(&file))
            ))
        }
        Some("md") => {
            let text =
                std::fs::read_to_string(&file).with_context(|| format!("cannot read {path}"))?;
            check(&text, place);
            let result = convert(
                &text,
                &ConvertOptions {
                    base_dir: file.parent().map(Path::to_path_buf).unwrap_or_default(),
                    absolute_images: true,
                    access: access.clone(),
                    prefix: format!("{place}-"),
                    ..opts.clone()
                },
            );
            notes.extend(result.warnings);
            Ok(format!("[\n{}\n]", result.body.trim_end()))
        }
        _ => bail!("{place}: content must be a .md or .typ file ({path})"),
    }
}

/// Names of the `$name$` fields of a text.
pub fn fields(text: &str) -> Vec<&str> {
    let parts: Vec<&str> = text.split('$').collect();
    let mut found = Vec::new();
    let mut i = 1;
    while i + 1 < parts.len() {
        let name = parts[i];
        let valid = !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_alphanumeric() || c == '-' || c == '_');
        if valid {
            found.push(name);
            i += 1;
        }
        i += 1;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_are_found() {
        assert_eq!(
            fields("$title$ : $page$/$pages$"),
            ["title", "page", "pages"]
        );
        assert!(fields("from $ 5 to $ 10").is_empty());
    }

    #[test]
    fn unknown_fields_are_reported() {
        let mut meta = Metadata(vec![(
            "footer".to_string(),
            Value::Text("$titel$ $page$".to_string()),
        )]);
        let mut warnings = Vec::new();
        render(
            &mut meta,
            &[],
            &ConvertOptions::default(),
            &Access::default(),
            &mut warnings,
        )
        .unwrap();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("$titel$"));
    }

    #[test]
    fn missing_page_file_is_an_error() {
        let mut meta = Metadata(vec![(
            "cover".to_string(),
            Value::Text("missing.pdf".to_string()),
        )]);
        let place = Place {
            dir: std::env::temp_dir(),
            origin: Origin::Trusted,
        };
        let err = resolve_paths(&mut meta, &place, &mut Access::default()).unwrap_err();
        assert!(format!("{err:#}").contains("missing.pdf"));
    }
}
