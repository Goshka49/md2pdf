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

use crate::choices;
use crate::convert::{convert, ConvertOptions};
use crate::disk;
use crate::escape::escape_string;
use crate::meta::{Metadata, Value};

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

/// Makes paths absolute, from the folder of the file that holds them, and
/// expands `cover` and `last-page` to their full form.
pub fn resolve_paths(meta: &mut Metadata, dir: &Path) -> Result<()> {
    for (key, value) in &mut meta.0 {
        match (key.as_str(), value) {
            ("logo", Value::Text(path)) => absolute(path, dir).context("logo")?,
            ("page", Value::Map(map)) => {
                for (k, v) in map {
                    if let (true, Value::Text(path)) = (k.starts_with("background"), v) {
                        absolute(path, dir).context("page")?;
                    }
                }
            }
            (band, Value::Text(path)) if BANDS.contains(&band) && is_typst(path) => {
                absolute(path, dir).with_context(|| band.to_string())?;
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
                            absolute(path, dir).with_context(|| page.to_string())?;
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
                            resolve_paths(&mut option, dir).context(choices::KEY)?;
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

fn absolute(path: &mut String, dir: &Path) -> Result<()> {
    let full = dir.join(&*path);
    if !full.is_file() {
        bail!("file not found: {}", full.display());
    }
    *path = full.canonicalize()?.to_string_lossy().into_owned();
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
/// ones, that can be missing.
pub fn render(meta: &mut Metadata, optional: &[String], warnings: &mut Vec<String>) -> Result<()> {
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
            *path = disk::virtual_path(Path::new(path));
        } else if PAGES.contains(&key.as_str()) {
            let Value::Map(map) = value else { continue };
            for (k, v) in map {
                let Value::Text(path) = &*v else { continue };
                if k == "content" || (k == "background" && is_typst(path)) {
                    *v = Value::Typst(page_content(path, key, &mut check, &mut notes)?);
                } else if k == "background" {
                    *v = Value::Text(disk::virtual_path(Path::new(path)));
                }
            }
        } else if key == "page" {
            let Value::Map(map) = value else { continue };
            for (k, v) in map {
                match v {
                    Value::Text(path) if k.starts_with("background") && is_typst(path) => {
                        *v = Value::Typst(page_content(path, key, &mut check, &mut notes)?);
                    }
                    Value::Text(path) if k.starts_with("background") => {
                        *path = disk::virtual_path(Path::new(path));
                    }
                    _ => {}
                }
            }
        } else if BANDS.contains(&key.as_str()) {
            if let Value::Text(text) = value {
                if is_typst(text) {
                    *value = Value::Typst(page_content(text, key, &mut check, &mut notes)?);
                    continue;
                }
                *value = Value::Map(vec![("center".to_string(), Value::Text(text.clone()))]);
            }
            let Value::Map(map) = value else { continue };
            for (_, v) in map {
                if let Value::Text(text) = v {
                    check(text, key);
                    let result = convert(text, &ConvertOptions::default());
                    notes.extend(result.warnings);
                    *v = Value::Typst(format!("[{}]", result.body.trim_end()));
                }
            }
        }
    }
    warnings.extend(notes);
    Ok(())
}

fn page_content(
    path: &str,
    place: &str,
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
                    ..Default::default()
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
        render(&mut meta, &[], &mut warnings).unwrap();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("$titel$"));
    }

    #[test]
    fn missing_page_file_is_an_error() {
        let mut meta = Metadata(vec![(
            "cover".to_string(),
            Value::Text("missing.pdf".to_string()),
        )]);
        let err = resolve_paths(&mut meta, Path::new("/tmp")).unwrap_err();
        assert!(format!("{err:#}").contains("missing.pdf"));
    }
}
