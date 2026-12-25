//! Files attached to the PDF.

use std::collections::HashSet;
use std::path::Path;

use anyhow::{bail, Context, Result};

use crate::disk;
use crate::escape::escape_string;
use crate::meta::{Metadata, Value};
use crate::settings::Kind::{self, *};

/// Settings key.
pub const KEY: &str = "attachments";

/// What the setting accepts: a path, a group, or a list of them. No kind tells
/// this: `check` does.
pub const KIND: Kind = Any;

const KEYS: [&str; 4] = ["file", "name", "description", "relationship"];
const RELATIONSHIPS: [&str; 4] = ["source", "data", "alternative", "supplement"];

const MAX_FILES: usize = 100;
/// Size of all the files, in bytes: they are all held in memory.
const MAX_SIZE: u64 = 100 * 1024 * 1024;
/// Length of a name in bytes, as in most file systems.
const MAX_NAME: usize = 255;

/// Paths written in the setting, which are made absolute and checked.
pub fn paths(value: &mut Value) -> Vec<&mut String> {
    let values = match value {
        Value::List(values) => values.iter_mut().collect(),
        value => vec![value],
    };
    values
        .into_iter()
        .filter_map(|value| match value {
            Value::Text(path) => Some(path),
            Value::Map(map) => map.iter_mut().find_map(|(key, value)| match value {
                Value::Text(path) if key == "file" => Some(path),
                _ => None,
            }),
            _ => None,
        })
        .collect()
}

/// File to attach.
struct Attachment<'a> {
    path: &'a str,
    name: Option<&'a str>,
    description: Option<&'a str>,
    relationship: Option<String>,
}

fn is_none(value: &Value) -> bool {
    matches!(value, Value::Null | Value::Bool(false))
}

/// Entries of the setting. `false` is no file.
fn entries(meta: &Metadata) -> &[Value] {
    match meta.get(KEY) {
        Some(Value::List(values)) => values,
        Some(value) if !is_none(value) => std::slice::from_ref(value),
        _ => &[],
    }
}

/// Whether the PDF holds a file.
pub fn is_used(meta: &Metadata) -> bool {
    entries(meta).iter().any(|value| !is_none(value))
}

fn read(meta: &Metadata) -> Result<Vec<Attachment<'_>>> {
    let entries = entries(meta).iter().filter(|value| !is_none(value));
    entries.map(read_entry).collect()
}

fn read_entry(value: &Value) -> Result<Attachment<'_>> {
    let map = match value {
        Value::Text(path) => {
            return Ok(Attachment {
                path,
                name: None,
                description: None,
                relationship: None,
            })
        }
        Value::Map(map) => map,
        _ => bail!(
            "each file is a path, or a group such as {{ file: data.csv, description: Results }}"
        ),
    };
    if let Some((key, _)) = map.iter().find(|(key, _)| !KEYS.contains(&key.as_str())) {
        bail!("unknown key \"{key}\" (known keys: {})", KEYS.join(", "));
    }
    let text = |name: &str| match map.iter().find(|(key, _)| key == name) {
        Some((_, Value::Text(text))) => Ok(Some(text.as_str())),
        Some((_, value)) if !is_none(value) => bail!("{name} is not a text"),
        _ => Ok(None),
    };
    let relationship = text("relationship")?.map(|r| r.trim().to_lowercase());
    if let Some(unknown) = relationship.as_deref() {
        if !RELATIONSHIPS.contains(&unknown) {
            bail!(
                "unknown relationship \"{unknown}\" (expected {})",
                RELATIONSHIPS.join(", ")
            );
        }
    }
    Ok(Attachment {
        path: text("file")?.context("a group needs a `file`")?,
        name: text("name")?.map(str::trim).filter(|name| !name.is_empty()),
        description: text("description")?,
        relationship,
    })
}

/// Checks the setting, once its paths are the ones of real files.
pub fn check(meta: &Metadata) -> Result<()> {
    let files = read(meta)?;
    if files.len() > MAX_FILES {
        bail!("too many files: {} ({MAX_FILES} at most)", files.len());
    }
    let mut total = 0;
    for file in &files {
        if let Some(name) = file.name {
            check_name(name)?;
        }
        let size = std::fs::metadata(file.path).map(|info| info.len());
        let size = size.with_context(|| format!("cannot read {}", file.path))?;
        total += size;
        if total > MAX_SIZE {
            bail!(
                "files too large: {} MB at most in one PDF, reached at {}",
                MAX_SIZE / 1024 / 1024,
                file.path
            );
        }
    }
    Ok(())
}

/// Whether a character can hide the real name of a file, or is refused by a
/// file system. A reader saves the file under this name.
fn is_unsafe(c: char) -> bool {
    c.is_control()
        || "/\\:*?\"<>|".contains(c)
        // Marks that change the direction of the text, or that are not seen.
        || matches!(c, '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

fn check_name(name: &str) -> Result<()> {
    if name.chars().any(is_unsafe) || name.chars().all(|c| c == '.') {
        bail!(
            "\"{name}\" is not a file name: it is written without a folder, nor any of \
             / \\ : * ? \" < > |"
        );
    }
    if name.len() > MAX_NAME {
        bail!("name too long: {MAX_NAME} bytes at most");
    }
    Ok(())
}

/// Name of a file in the PDF: the one it is given, or else its own, never with
/// its folder.
fn name_of(file: &Attachment) -> String {
    let own = || {
        let name = Path::new(file.path).file_name().unwrap_or_default();
        let name = name.to_string_lossy();
        name.replace(is_unsafe, "_")
    };
    file.name.map_or_else(own, str::to_string)
}

/// Name that no other file has: `data.csv` becomes `data-2.csv`. Some readers
/// take `Data.csv` for the same one.
fn distinct(name: String, taken: &mut HashSet<String>) -> String {
    let (stem, extension) = match name.rfind('.') {
        Some(at) if at > 0 => name.split_at(at),
        _ => (name.as_str(), ""),
    };
    let numbered = (2..).map(|n| format!("{stem}-{n}{extension}"));
    let mut names = std::iter::once(name.clone()).chain(numbered);
    let free = names.find(|name| taken.insert(name.to_lowercase()));
    free.unwrap_or(name)
}

/// Files that the PDF will hold, as they are named on the computer. The person who
/// converts the document of someone else has to know them.
pub fn list(meta: &Metadata) -> Vec<String> {
    let files = read(meta).unwrap_or_default();
    let name = |file: &Attachment| {
        let name = Path::new(file.path).file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    };
    files.iter().map(name).collect()
}

/// Typst code that attaches the files. It comes before the template.
pub fn head(meta: &Metadata) -> String {
    let mut out = String::new();
    let mut taken = HashSet::new();
    // Already checked with the standards.
    for file in read(meta).unwrap_or_default() {
        let name = distinct(name_of(&file), &mut taken);
        // The content is read apart: only the name goes to the PDF.
        let mut args = format!(
            "\"{}\", read(\"{}\", encoding: none), mime-type: \"{}\"",
            escape_string(&name),
            escape_string(&disk::virtual_path(Path::new(file.path))),
            mime_type(&name).unwrap_or_else(|| mime_type(file.path).unwrap_or(UNKNOWN)),
        );
        // PDF/A-3 and PDF/UA ask for a description.
        let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
        let description = file.description.map(words).filter(|text| !text.is_empty());
        args.push_str(&format!(
            ", description: \"{}\"",
            escape_string(&description.unwrap_or(name))
        ));
        if let Some(relationship) = &file.relationship {
            args.push_str(&format!(", relationship: \"{relationship}\""));
        }
        out.push_str(&format!("#pdf.attach({args})\n"));
    }
    out
}

const UNKNOWN: &str = "application/octet-stream";

/// Type of a file, from its extension.
fn mime_type(name: &str) -> Option<&'static str> {
    let extension = Path::new(name)
        .extension()?
        .to_string_lossy()
        .to_lowercase();
    Some(match extension.as_str() {
        "bmp" => "image/bmp",
        "bz2" => "application/x-bzip2",
        "css" => "text/css",
        "csv" => "text/csv",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "eml" => "message/rfc822",
        "epub" => "application/epub+zip",
        "gif" => "image/gif",
        "gz" | "tgz" => "application/gzip",
        "htm" | "html" => "text/html",
        "ics" => "text/calendar",
        "ipynb" => "application/x-ipynb+json",
        "jpeg" | "jpg" => "image/jpeg",
        "js" | "mjs" => "text/javascript",
        "json" => "application/json",
        "log" | "txt" => "text/plain",
        "markdown" | "md" => "text/markdown",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        "odp" => "application/vnd.oasis.opendocument.presentation",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "odt" => "application/vnd.oasis.opendocument.text",
        "pdf" => "application/pdf",
        "png" => "image/png",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "rtf" => "application/rtf",
        "sql" => "application/sql",
        "svg" => "image/svg+xml",
        "tar" => "application/x-tar",
        "tif" | "tiff" => "image/tiff",
        "toml" => "application/toml",
        "tsv" => "text/tab-separated-values",
        "vcf" => "text/vcard",
        "wav" => "audio/wav",
        "webm" => "video/webm",
        "webp" => "image/webp",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "xml" | "xsd" => "application/xml",
        "yaml" | "yml" => "application/yaml",
        "zip" => "application/zip",
        "7z" => "application/x-7z-compressed",
        _ => return None,
    })
}
