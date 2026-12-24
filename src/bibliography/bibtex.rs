//! Sources of a `.bib` file.
//!
//! The reader of Typst trusts these files: a `@string` or a `crossref` that
//! leads to itself, or many braces inside each other, end the program. All that
//! is checked here first.

use std::collections::HashMap;
use std::ops::Range;
use std::panic::{catch_unwind, AssertUnwindSafe};

use biblatex::{Bibliography, Field, Pair, RawBibliography, RawChunk, RawEntry};
use hayagriva::Entry;

use super::{Found, MAX_FIELD};

/// Fields that a list of sources can show. The others are not read: the
/// summaries and the private notes of a reference manager take room, and `ids`
/// can end the program.
const FIELDS: &[&str] = &[
    "addendum",
    "address",
    "afterword",
    "annotator",
    "archiveprefix",
    "author",
    "bookauthor",
    "booktitle",
    "chapter",
    "commentator",
    "crossref",
    "date",
    "day",
    "doi",
    "edition",
    "editor",
    "editora",
    "editoratype",
    "editorb",
    "editorbtype",
    "editorc",
    "editorctype",
    "editortype",
    "eprint",
    "eprinttype",
    "eventdate",
    "eventday",
    "eventmonth",
    "eventtitle",
    "eventyear",
    "foreword",
    "holder",
    "howpublished",
    "institution",
    "introduction",
    "isan",
    "isbn",
    "ismn",
    "issn",
    "issue",
    "issuetitle",
    "iswc",
    "journal",
    "journaltitle",
    "langid",
    "language",
    "location",
    "maintitle",
    "month",
    "note",
    "number",
    "organization",
    "pages",
    "pagetotal",
    "publisher",
    "school",
    "series",
    "shorttitle",
    "title",
    "translator",
    "type",
    "url",
    "urldate",
    "urlday",
    "urlmonth",
    "urlyear",
    "venue",
    "version",
    "volume",
    "volumes",
    "xdata",
    "year",
];

/// Bytes of all the fields, once the `@string` are replaced and the fields of
/// the parents copied.
const MAX_TOTAL: usize = 32 << 20;
/// Braces inside each other, and `@string` or parents that lead to others.
const MAX_BRACES: usize = 30;
const MAX_CHAIN: usize = 10;

/// Reads a file. The error names the entry, and gives the line when it is known.
pub fn read(text: &str) -> Result<Found, String> {
    let mut raw = RawBibliography::parse(text).map_err(|e| {
        let entry = entry_before(text, e.span.start)
            .map_or_else(String::new, |key| format!("entry `{key}`: "));
        format!("line {}: {entry}{}", line(text, e.span.start), e.kind)
    })?;
    let ends: Vec<usize> = text.match_indices('\n').map(|(at, _)| at).collect();
    let mut lines: HashMap<&str, usize> = HashMap::new();
    for entry in &mut raw.entries {
        let key = entry.v.key.v;
        let line = ends.partition_point(|end| *end < entry.span.start) + 1;
        if key.is_empty() {
            return Err(format!("line {line}: entry without a key"));
        }
        if lines.insert(key, line).is_some() {
            return Err(format!("line {line}: entry `{key}` is there twice"));
        }
        let known = |field: &Pair| FIELDS.contains(&&*field.key.v.to_ascii_lowercase());
        entry
            .v
            .fields
            .retain(|field| known(field) && !is_empty(&field.value.v));
    }
    let at = |key: &str| format!("line {}: entry `{key}`: ", lines[key]);
    check_sizes(&raw).map_err(|(key, problem)| at(&key) + &problem)?;

    let read = guarded(|| Bibliography::from_raw(raw))
        .ok_or("this file cannot be read")?
        .map_err(|e| {
            let entry = entry_before(text, e.span.start).unwrap_or_default();
            format!(
                "line {}: entry `{entry}`: {}",
                line(text, e.span.start),
                e.kind
            )
        })?;
    let mut found = Found::default();
    for mut entry in read {
        let key = entry.key.clone();
        if let Ok(url) = entry.get_as::<String>("url") {
            if let Some(problem) = super::address_problem(&url) {
                found.warnings.push(format!("{}{problem}", at(&key)));
                entry.remove("url");
            }
        }
        let read = guarded(|| Entry::try_from(&entry))
            .ok_or_else(|| at(&key) + "it cannot be read")?
            .map_err(|e| at(&key) + &e.kind.to_string())?;
        found.entries.push(read);
    }
    Ok(found)
}

/// Whether a field says nothing, as `volume = {}` in many exports: the reader
/// would refuse it.
fn is_empty(field: &Field) -> bool {
    field.iter().all(|chunk| match chunk.v {
        RawChunk::Normal(text) => text.chars().all(|c| c.is_whitespace() || "{}".contains(c)),
        RawChunk::Abbreviation(_) => false,
    })
}

/// Result of a function, `None` if it panics.
pub fn guarded<T>(work: impl FnOnce() -> T) -> Option<T> {
    catch_unwind(AssertUnwindSafe(work)).ok()
}

/// 1-based line of an offset.
fn line(text: &str, offset: usize) -> usize {
    let bytes = text.as_bytes();
    let end = offset.min(bytes.len());
    bytes[..end].iter().filter(|b| **b == b'\n').count() + 1
}

/// Key of the entry that a place of the file belongs to.
fn entry_before(text: &str, offset: usize) -> Option<&str> {
    let before = text.get(..offset.min(text.len()))?;
    let start = before
        .match_indices('@')
        .map(|(at, _)| at)
        .rfind(|at| before[..*at].trim_end_matches([' ', '\t']).ends_with('\n') || *at == 0)?;
    let (_, rest) = text[start..].split_once('{')?;
    let key: Range<usize> = 0..rest.find([',', '}', '\n', '='])?;
    let key = rest[key].trim();
    (!key.is_empty() && key.len() < 100).then_some(key)
}

/// Checks what the entries become. Gives the key of the wrong one.
fn check_sizes(raw: &RawBibliography) -> Result<(), (String, String)> {
    let mut strings = Strings {
        fields: raw
            .abbreviations
            .iter()
            .map(|pair| (pair.key.v, &pair.value.v))
            .collect(),
        sizes: HashMap::new(),
    };
    let mut entries: HashMap<&str, (usize, Vec<String>)> = HashMap::new();
    for entry in &raw.entries {
        let entry = &entry.v;
        let read = own_size(entry, &mut strings);
        let read = read.map_err(|problem| (entry.key.v.to_string(), problem))?;
        entries.insert(entry.key.v, read);
    }
    let mut known = HashMap::new();
    let mut total = 0usize;
    for entry in &raw.entries {
        let key = entry.v.key.v;
        let size = full_size(key, &entries, &mut known, 0)
            .map_err(|problem| (key.to_string(), problem))?;
        total = total.saturating_add(size.bytes);
        if total > MAX_TOTAL {
            let problem = "the entries are too large once their `@string` and `crossref` are \
                           replaced";
            return Err((key.to_string(), problem.to_string()));
        }
    }
    Ok(())
}

/// Size of an entry alone, and its parents.
fn own_size<'s>(
    entry: &RawEntry<'s>,
    strings: &mut Strings<'s>,
) -> Result<(usize, Vec<String>), String> {
    // An entry takes some room even when it is empty.
    let mut total = 200usize;
    let mut parents = Vec::new();
    for field in &entry.fields {
        let name = field.key.v.to_ascii_lowercase();
        let size = strings
            .size(&field.value.v, 0)
            .map_err(|problem| format!("field `{name}`: {problem}"))?
            .bytes;
        if size > MAX_FIELD {
            return Err(format!("field `{name}`: more than {MAX_FIELD} bytes"));
        }
        total = total.saturating_add(size);
        if name == "crossref" || name == "xdata" {
            parents.extend(keys(&field.value.v).ok_or_else(|| {
                format!("field `{name}`: the key of another entry is expected, without commands")
            })?);
        }
    }
    Ok((total, parents))
}

/// Keys of the parents. `None` if the reader could understand something else.
fn keys(field: &Field) -> Option<Vec<String>> {
    let mut text = String::new();
    for chunk in field {
        match chunk.v {
            RawChunk::Normal(part) => text.push_str(part),
            RawChunk::Abbreviation(_) => return None,
        }
    }
    if text.contains(['\\', '{', '}', '$', '~', '"']) || text.contains("--") {
        return None;
    }
    let clean = |key: &str| key.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut keys: Vec<String> = text.split(',').map(clean).collect();
    // `crossref` is read as a single key.
    if keys.len() > 1 {
        keys.push(clean(&text));
    }
    Some(keys)
}

/// Size of an entry with the fields of its parents, which are read again for
/// each of their children.
fn full_size<'e>(
    key: &'e str,
    entries: &'e HashMap<&str, (usize, Vec<String>)>,
    known: &mut HashMap<&'e str, Size>,
    depth: usize,
) -> Result<Size, String> {
    if let Some(size) = known.get(key) {
        return Ok(*size);
    }
    let Some((own, parents)) = entries.get(key) else {
        return Ok(Size::default());
    };
    let problem = "its `crossref` or `xdata` leads to itself, or to too many entries";
    if depth > MAX_CHAIN {
        return Err(problem.to_string());
    }
    let mut size = Size {
        bytes: *own,
        chain: 0,
    };
    for parent in parents {
        size.add(full_size(parent, entries, known, depth + 1)?);
    }
    if size.chain > MAX_CHAIN {
        return Err(problem.to_string());
    }
    known.insert(key, size);
    Ok(size)
}

/// What a value becomes once what it names is replaced.
#[derive(Clone, Copy, Default)]
struct Size {
    bytes: usize,
    /// How many times it has to be replaced.
    chain: usize,
}

impl Size {
    /// Adds what is named there.
    fn add(&mut self, named: Size) {
        self.bytes = self.bytes.saturating_add(named.bytes);
        self.chain = self.chain.max(named.chain + 1);
    }
}

/// The `@string` of the file, and their size once replaced.
struct Strings<'s> {
    fields: HashMap<&'s str, &'s Field<'s>>,
    sizes: HashMap<&'s str, Size>,
}

impl<'s> Strings<'s> {
    fn size(&mut self, field: &Field<'s>, depth: usize) -> Result<Size, String> {
        let mut size = Size::default();
        for chunk in field {
            match chunk.v {
                RawChunk::Normal(text) => {
                    if braces(text) > MAX_BRACES {
                        return Err(format!("more than {MAX_BRACES} braces inside each other"));
                    }
                    size.bytes = size.bytes.saturating_add(text.len());
                }
                RawChunk::Abbreviation(name) => size.add(self.string(name, depth + 1)?),
            }
        }
        Ok(size)
    }

    fn string(&mut self, name: &'s str, depth: usize) -> Result<Size, String> {
        if let Some(size) = self.sizes.get(name) {
            return Ok(*size);
        }
        // A month, or an error that the reader tells.
        let Some(field) = self.fields.get(name).copied() else {
            return Ok(Size {
                bytes: name.len(),
                chain: 0,
            });
        };
        let problem = || format!("`@string` {name} leads to itself, or to too many others");
        if depth > MAX_CHAIN {
            return Err(problem());
        }
        let size = self.size(field, depth)?;
        if size.chain > MAX_CHAIN {
            return Err(problem());
        }
        self.sizes.insert(name, size);
        Ok(size)
    }
}

/// Most braces open at the same time. An escaped one is only counted when it
/// opens: the reader does not always know that it is escaped.
fn braces(text: &str) -> usize {
    let (mut depth, mut most) = (0usize, 0);
    let mut escaped = false;
    for byte in text.bytes() {
        match byte {
            b'{' => {
                depth += 1;
                most = most.max(depth);
            }
            b'}' if !escaped => depth = depth.saturating_sub(1),
            _ => {}
        }
        escaped = byte == b'\\';
    }
    most
}
