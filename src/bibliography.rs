//! Citations and list of sources.
//!
//! The files of the sources are read here, and Typst only receives the sources
//! that the document needs, once they are cleaned. It would run the `$...$` of
//! a title as code, with all that Typst can do, and some files are enough to end
//! its reader (see `bibtex`).

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, LazyLock, Mutex};
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use hayagriva::archive::{self, ArchivedStyle};
use hayagriva::citationberg::taxonomy::Locator;
use hayagriva::citationberg::{
    CitationFormat, IndependentStyle, Locale, Style, StyleCategory, StyleClass,
};
use hayagriva::types::{
    ChunkKind, ChunkedString, FormatString, MaybeTyped, PageRanges, PageRangesPart, Person,
    PersonRole, PersonsWithRoles, Publisher, StringChunk,
};
use hayagriva::{
    BibliographyDriver, BibliographyRequest, CitationItem, CitationRequest, Entry, Library,
    LocatorPayload, SpecificLocator,
};

use crate::access::Access;
use crate::convert::link_problem;
use crate::escape::{escape_string, escape_text, is_newline};
use crate::meta::{self, Metadata, Value};
use crate::settings::{
    self,
    Kind::{self, *},
};
use crate::{math, shown, watch};

mod bibtex;

use bibtex::guarded;

/// Settings key.
pub const KEY: &str = "bibliography";

/// Settings key of the style.
const STYLE: &str = "citation-style";
/// The one of Typst: numbers.
const DEFAULT_STYLE: &str = "ieee";

/// What the setting accepts: a file, a list of files, or a group. It is checked
/// by `Asked::read`, as no kind describes the three.
pub const KIND: Kind = Any;

/// Keys of the group.
const KEYS: [&str; 3] = ["files", "title", "all"];

/// Bytes of all the files.
const MAX_FILES: usize = 8 << 20;
/// Bytes of one field.
const MAX_FIELD: usize = 100_000;
/// Groups inside each other in a YAML file.
const MAX_DEPTH: usize = 12;
/// Sources in one list. The time to number them grows faster than their number.
const MAX_SHOWN: usize = 2000;
/// Time to read the files, or to try the sources.
const TIME: Duration = Duration::from_secs(60);

/// Paths written in the setting, which are made absolute and checked.
pub fn paths(value: &mut Value) -> Vec<&mut String> {
    match value {
        Value::Text(_) if settings::is_false(Some(value)) => Vec::new(),
        Value::Text(path) => vec![path],
        Value::List(items) => items
            .iter_mut()
            .filter_map(|item| match item {
                Value::Text(path) => Some(path),
                _ => None,
            })
            .collect(),
        Value::Map(map) => map
            .iter_mut()
            .filter(|(key, value)| key == "files" && !matches!(value, Value::Map(_)))
            .flat_map(|(_, value)| paths(value))
            .collect(),
        _ => Vec::new(),
    }
}

/// The setting.
#[derive(Default)]
struct Asked {
    files: Vec<PathBuf>,
    title: Option<Value>,
    all: bool,
}

impl Asked {
    fn read(value: &Value, warnings: &mut Vec<String>) -> Result<Self> {
        let files = |value: &Value| -> Result<Vec<PathBuf>> {
            let one = std::slice::from_ref(value);
            let items = match value {
                Value::List(items) => items.as_slice(),
                Value::Null => &[],
                _ => one,
            };
            let paths = items.iter().map(|item| match item {
                Value::Text(path) => Ok(PathBuf::from(path)),
                _ => bail!("a file, a list of files or a group with `files` is expected"),
            });
            paths.collect()
        };
        let Value::Map(map) = value else {
            return Ok(Self {
                files: files(value)?,
                ..Self::default()
            });
        };
        let mut asked = Self::default();
        for (key, value) in map {
            match (key.as_str(), value) {
                ("files", value) => asked.files = files(value).context("files")?,
                ("title" | "all", Value::Null) => {}
                ("title", Value::Text(_) | Value::Bool(false)) => asked.title = Some(value.clone()),
                ("title", _) => bail!("title: a text or false is expected"),
                ("all", value) => {
                    asked.all = match (value, settings::is_false(Some(value))) {
                        (_, true) => false,
                        (Value::Bool(true), _) => true,
                        (Value::Text(text), _)
                            if matches!(text.to_lowercase().as_str(), "true" | "yes" | "on") =>
                        {
                            true
                        }
                        _ => bail!("all: true or false is expected"),
                    }
                }
                _ => {
                    let advice = match closest(key, KEYS.into_iter()) {
                        Some(close) => format!(": did you mean \"{close}\"?"),
                        None => format!(" (known keys: {})", KEYS.join(", ")),
                    };
                    warnings.push(format!("unknown key \"{KEY}.{key}\"{advice}"));
                }
            }
        }
        if asked.files.is_empty() {
            bail!("the group needs `files`");
        }
        Ok(asked)
    }
}

/// How a style writes a citation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// `[1]`, or a label.
    Mark,
    /// `(Smith, 2020)`.
    Text,
    /// `(Smith)`.
    Author,
    /// In a footnote.
    Note,
}

/// Entries of a file.
#[derive(Default)]
struct Found {
    entries: Vec<Entry>,
    warnings: Vec<String>,
}

/// Sources of the document.
struct Sources {
    entries: Vec<Entry>,
    /// Place of each one.
    keys: HashMap<String, usize>,
    /// Name and look of the style.
    style: String,
    look: Look,
    archived: ArchivedStyle,
    title: Option<Value>,
    all: bool,
    /// Sources that were tried, and whether they can be shown.
    tried: Mutex<HashMap<String, bool>>,
    /// Keys that do not exist, and the closest one.
    unknown: Mutex<HashMap<String, Option<String>>>,
}

/// What the converter needs to know: the sources that can be cited.
#[derive(Clone, Default)]
pub struct Options(Option<Arc<Sources>>);

impl Options {
    /// Reads the files of the setting, whose paths are absolute.
    pub fn read(meta: &Metadata, access: &Access, warnings: &mut Vec<String>) -> Result<Self> {
        let value = match meta.get(KEY) {
            None | Some(Value::Null) => return Ok(Self::default()),
            value if settings::is_false(value) => return Ok(Self::default()),
            Some(value) => value,
        };
        let asked = Asked::read(value, warnings).context(KEY)?;
        let (style, archived, look) = read_style(meta.text(STYLE)).context(STYLE)?;
        let mut left = MAX_FILES;
        let mut texts = Vec::new();
        for path in asked.files {
            let name = shown(&path);
            let text = read_file(&path, access, &mut left);
            texts.push((path, text.with_context(|| name.clone()).context(KEY)?, name));
        }
        let math = math::is_enabled(meta);
        let (entries, keys, found) = apart(move || read_entries(&texts, math))
            .and_then(|read| read.map_err(|problem| anyhow!(problem)))
            .context(KEY)?;
        warnings.extend(found.into_iter().map(|warning| format!("{KEY}: {warning}")));
        Ok(Self(Some(Arc::new(Sources {
            entries,
            keys,
            style,
            look,
            archived,
            title: asked.title,
            all: asked.all,
            tried: Mutex::default(),
            unknown: Mutex::default(),
        }))))
    }

    /// Whether the document has sources.
    pub fn is_set(&self) -> bool {
        self.0.is_some()
    }

    pub fn look(&self) -> Look {
        self.0.as_ref().map_or(Look::Mark, |sources| sources.look)
    }

    pub fn has(&self, key: &str) -> bool {
        self.0.as_ref().is_some_and(|s| s.keys.contains_key(key))
    }

    /// Whether a source has a date, itself or the work that holds it.
    pub fn has_date(&self, key: &str) -> bool {
        let entry = self.entry(key);
        entry.is_some_and(|entry| entry.date_any().is_some())
    }

    fn entry(&self, key: &str) -> Option<&Entry> {
        let sources = self.0.as_ref()?;
        sources.entries.get(*sources.keys.get(key)?)
    }

    /// Key close to one that does not exist.
    pub fn closest(&self, key: &str) -> Option<String> {
        /// Searching among many sources takes time.
        const MAX_SEARCHES: usize = 50;
        let sources = self.0.as_ref()?;
        let mut unknown = sources.unknown.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(close) = unknown.get(key) {
            return close.clone();
        }
        if unknown.len() >= MAX_SEARCHES {
            return None;
        }
        let close = closest(key, sources.entries.iter().map(Entry::key));
        unknown.insert(key.to_string(), close.clone());
        close
    }

    /// Sources of these that the style cannot show: an odd value can end the
    /// program that writes them, which has to be known before Typst runs it.
    pub fn broken(&self, cited: &HashSet<String>) -> HashSet<String> {
        let Some(sources) = &self.0 else {
            return HashSet::new();
        };
        let mut tried = sources.tried.lock().unwrap_or_else(|e| e.into_inner());
        for entry in sources.wanted(cited).skip(MAX_SHOWN) {
            tried.insert(entry.key().to_string(), false);
        }
        let wanted: Vec<Entry> = sources
            .wanted(cited)
            .filter(|entry| !tried.contains_key(entry.key()))
            .cloned()
            .collect();
        if !wanted.is_empty() {
            let keys: Vec<String> = wanted.iter().map(|e| e.key().to_string()).collect();
            let style = sources.archived;
            let shown = apart(move || wanted.iter().map(|entry| try_out(entry, style)).collect());
            let shown: Vec<bool> = shown.unwrap_or_else(|_| vec![false; keys.len()]);
            tried.extend(keys.into_iter().zip(shown));
        }
        let broken = tried.iter().filter(|(_, shown)| !**shown);
        broken.map(|(key, _)| key.clone()).collect()
    }

    /// Whether `broken` found that this source cannot be shown.
    pub fn is_broken(&self, key: &str) -> bool {
        self.0.as_ref().is_some_and(|sources| {
            let tried = sources.tried.lock().unwrap_or_else(|e| e.into_inner());
            tried.get(key) == Some(&false)
        })
    }

    /// Typst code that shows the list, with the cited sources or all of them.
    /// `None` if there is nothing to show. `offset` is the number of heading
    /// levels above it.
    pub fn list(&self, cited: &HashSet<String>, offset: usize) -> Option<String> {
        let sources = self.0.as_ref()?;
        let broken = self.broken(cited);
        let mut library = Library::new();
        let shown = sources.wanted(cited);
        for entry in shown.filter(|entry| !broken.contains(entry.key())) {
            library.push(entry);
        }
        if library.is_empty() {
            return None;
        }
        let yaml = hayagriva::io::to_yaml_str(&library).ok()?;
        let title = match &sources.title {
            None => String::new(),
            Some(Value::Text(title)) => {
                let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
                format!("title: [{}], ", escape_text(&title))
            }
            Some(_) => "title: none, ".to_string(),
        };
        Some(format!(
            "#[#show bibliography: set heading(offset: {offset})\n\
             #bibliography(bytes(\"{}\"), {title}style: \"{}\", full: {})]",
            escape_string(&yaml.replace('\0', "\u{fffd}")),
            sources.style,
            sources.all
        ))
    }

    /// Typst rules that go before the text. The formulas of the titles are
    /// written by Typst inside others, which need their LaTeX too: it is what a
    /// screen reader says, and PDF/UA asks for it.
    pub fn rules(&self, cited: &HashSet<String>) -> String {
        /// Typst reads each rule inside the one before.
        const MAX_RULES: usize = 50;
        let Some(sources) = &self.0 else {
            return String::new();
        };
        let mut formulas = Vec::new();
        for entry in sources.wanted(cited) {
            title_formulas(entry, &mut formulas);
        }
        let mut known = HashSet::new();
        formulas.retain(|formula| known.insert(*formula));
        let rules = formulas.iter().take(MAX_RULES).map(|formula| {
            let code = formula.trim_start_matches('#');
            format!("#show math.equation.where(body: {code}): set math.equation(alt: {code}.alt)\n")
        });
        rules.collect()
    }

    /// Problem of the sources as a whole, to tell once.
    pub fn too_many(&self, cited: &HashSet<String>) -> Option<String> {
        let count = self.0.as_ref()?.wanted(cited).count();
        (count > MAX_SHOWN)
            .then(|| format!("{KEY}: {count} sources to show, only the first {MAX_SHOWN} are"))
    }
}

impl Sources {
    /// Sources of the list, in the order of the files.
    fn wanted<'s>(&'s self, cited: &'s HashSet<String>) -> impl Iterator<Item = &'s Entry> {
        let entries = self.entries.iter();
        entries.filter(|entry| self.all || cited.contains(entry.key()))
    }
}

/// Typst code that the citations need, before the template. The lists of
/// headings and of figures repeat their texts: a citation there would be the
/// first one of the document.
pub fn head(meta: &Metadata) -> String {
    match meta.get(KEY) {
        None | Some(Value::Null) => String::new(),
        value if settings::is_false(value) => String::new(),
        _ => "#show outline: it => {\n  show cite: none\n  it\n}\n".to_string(),
    }
}

/// Runs some work in a thread with enough stack for a deep nesting, and gives up
/// when it takes too long.
fn apart<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T> {
    const STACK: usize = 64 << 20;
    let (sender, receiver) = mpsc::channel();
    std::thread::Builder::new()
        .name(KEY.to_string())
        .stack_size(STACK)
        .spawn(move || sender.send(work()))
        .context("cannot read the sources")?;
    receiver.recv_timeout(TIME).map_err(|e| match e {
        mpsc::RecvTimeoutError::Timeout => anyhow!("the sources take too long to read"),
        mpsc::RecvTimeoutError::Disconnected => anyhow!("the sources cannot be read"),
    })
}

/// Text of a file. `left` is what can still be read.
fn read_file(path: &Path, access: &Access, left: &mut usize) -> Result<String> {
    kind_of(path)?;
    let path = access
        .resolve(path)
        .map_err(|_| anyhow!("this file cannot be read by the document (see --allow)"))?;
    watch::note(&path);
    let mut data = Vec::new();
    std::fs::File::open(&path)?
        .take(*left as u64 + 1)
        .read_to_end(&mut data)?;
    *left = left.checked_sub(data.len()).ok_or_else(|| {
        anyhow!(
            "the files of the sources are too large (more than {} MB)",
            MAX_FILES >> 20
        )
    })?;
    match String::from_utf8(data) {
        Ok(text) => Ok(text.strip_prefix('\u{feff}').unwrap_or(&text).to_string()),
        Err(_) => bail!("it is not UTF-8 text"),
    }
}

#[derive(Clone, Copy)]
enum FileKind {
    Bib,
    Yaml,
}

fn kind_of(path: &Path) -> Result<FileKind> {
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    match extension.to_lowercase().as_str() {
        "bib" => Ok(FileKind::Bib),
        "yml" | "yaml" => Ok(FileKind::Yaml),
        _ => bail!("a .bib, .yml or .yaml file is expected"),
    }
}

type Entries = (Vec<Entry>, HashMap<String, usize>, Vec<String>);

/// Entries of all the files: path, text and name in the messages.
fn read_entries(texts: &[(PathBuf, String, String)], math: bool) -> Result<Entries, String> {
    let mut entries: Vec<Entry> = Vec::new();
    let mut keys = HashMap::new();
    let mut files: Vec<&str> = Vec::new();
    let mut warnings = Vec::new();
    for (path, text, name) in texts {
        let found = match kind_of(path) {
            Ok(FileKind::Bib) => bibtex::read(text),
            _ => read_yaml(text),
        }
        .map_err(|problem| format!("{name}: {problem}"))?;
        warnings.extend(found.warnings.iter().map(|w| format!("{name}: {w}")));
        for mut entry in found.entries {
            let key = entry.key().to_string();
            // This character marks the lines of the Typst source.
            if key.contains('\0') {
                return Err(format!("{name}: entry `{key}`: wrong character in the key"));
            }
            clean(&mut entry, math, 0)
                .map_err(|problem| format!("{name}: entry `{key}`: {problem}"))?;
            if let Some(first) = keys.insert(key.clone(), entries.len()) {
                let first = files[first];
                return Err(format!("entry `{key}` is both in {first} and in {name}"));
            }
            entries.push(entry);
            files.push(name);
        }
    }
    Ok((entries, keys, warnings))
}

/// Reads a file of Hayagriva. It goes through the reader of the settings, which
/// has no aliases: a few of them could make a huge file.
fn read_yaml(text: &str) -> Result<Found, String> {
    let file = meta::parse_file(text).map_err(|e| format!("{e:#}"))?;
    let mut found = Found::default();
    let mut seen = HashSet::new();
    for (key, mut value) in file.0 {
        let problem = |problem: String| format!("entry `{key}`: {problem}");
        if key.trim().is_empty() {
            return Err("an entry has no key".to_string());
        }
        if !seen.insert(key.clone()) {
            return Err(problem("it is there twice".to_string()));
        }
        prepare(&mut value, 0, &mut |warning| {
            found.warnings.push(problem(warning))
        })
        .map_err(problem)?;
        let mut yaml = String::from("{");
        write_yaml(&Value::Text(key.clone()), &mut yaml);
        yaml.push_str(": ");
        write_yaml(&value, &mut yaml);
        yaml.push('}');
        let library = guarded(|| hayagriva::io::from_yaml_str(&yaml))
            .ok_or_else(|| problem("it cannot be read".to_string()))?
            .map_err(|e| {
                let e = e.to_string();
                // The place is the one in the text written above.
                let message = e.split(" at line ").next().unwrap_or(&e);
                let own = message.split(": ").last().unwrap_or(message);
                problem(own.to_string())
            })?;
        found.entries.extend(library);
    }
    Ok(found)
}

/// Removes what is not shown, and the addresses that cannot be links.
fn prepare(value: &mut Value, depth: usize, warn: &mut dyn FnMut(String)) -> Result<(), String> {
    if depth > MAX_DEPTH {
        return Err(format!("more than {MAX_DEPTH} groups inside each other"));
    }
    match value {
        Value::Text(text) if text.len() > MAX_FIELD => {
            Err(format!("a text has more than {MAX_FIELD} bytes"))
        }
        Value::List(items) => items
            .iter_mut()
            .try_for_each(|item| prepare(item, depth + 1, warn)),
        Value::Map(map) => {
            map.retain(|(key, value)| {
                let url = match value {
                    Value::Map(url) if key == "url" => url
                        .iter()
                        .find_map(|(key, value)| (key == "value").then_some(value)),
                    value => Some(value),
                };
                let problem = match url {
                    Some(Value::Text(url)) if key == "url" => address_problem(url),
                    _ => None,
                };
                if let Some(problem) = &problem {
                    warn(problem.clone());
                }
                problem.is_none() && *value != Value::Null && key != "abstract"
            });
            map.iter_mut()
                .try_for_each(|(_, value)| prepare(value, depth + 1, warn))
        }
        _ => Ok(()),
    }
}

/// Writes a value on one line. All the texts are quoted.
fn write_yaml(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
        Value::Text(text) | Value::Typst(text) => {
            out.push('"');
            for c in text.chars() {
                match c {
                    '"' | '\\' => out.extend(['\\', c]),
                    c if c.is_control() || is_newline(c) || c == '\u{feff}' => {
                        out.push_str(&format!("\\U{:08X}", u32::from(c)));
                    }
                    c => out.push(c),
                }
            }
            out.push('"');
        }
        Value::List(items) => {
            out.push('[');
            for item in items {
                write_yaml(item, out);
                out.push_str(", ");
            }
            out.push(']');
        }
        Value::Map(map) => {
            out.push('{');
            for (key, value) in map {
                write_yaml(&Value::Text(key.clone()), out);
                out.push_str(": ");
                write_yaml(value, out);
                out.push_str(", ");
            }
            out.push('}');
        }
    }
}

/// Why the address of a source is left out, if so.
fn address_problem(url: &str) -> Option<String> {
    let problem = match link_problem(url) {
        Some(problem) => problem,
        None if !url.contains(':') => "without `https://`",
        None => return None,
    };
    let start: String = url.chars().take(60).collect();
    Some(format!("link {problem}, left out: {start}"))
}

/// Makes an entry safe: Typst runs the formulas as code.
fn clean(entry: &mut Entry, math: bool, depth: usize) -> Result<(), String> {
    /// Works that hold an entry.
    const MAX_PARENTS: usize = 20;
    const MAX_NUMBER: usize = 1000;
    if depth > MAX_DEPTH || entry.parents().len() > MAX_PARENTS {
        return Err("it has too many parents".to_string());
    }
    let url = entry.url().map(|url| url.value.as_str());
    if let Some(problem) = url.and_then(address_problem) {
        return Err(problem);
    }
    let numbers = ["doi", "pmid", "pmcid"];
    let mut numbers = numbers.iter().filter_map(|n| entry.keyed_serial_number(n));
    if numbers.any(|number| number.len() > MAX_NUMBER) {
        return Err(format!("a number has more than {MAX_NUMBER} characters"));
    }
    if let Some(title) = entry.title() {
        entry.set_title(clean_text(title, math));
    }
    macro_rules! clean_texts {
        ($($get:ident $set:ident),*) => {
            $(if let Some(text) = entry.$get() {
                // Many styles show them in a text, without any formula.
                entry.$set(clean_text(text, false));
            })*
        };
    }
    clean_texts!(
        location set_location,
        organization set_organization,
        archive set_archive,
        archive_location set_archive_location,
        call_number set_call_number,
        note set_note,
        abstract_ set_abstract_,
        genre set_genre
    );
    if let Some(publisher) = entry.publisher() {
        let clean = |text: Option<&FormatString>| text.map(|text| clean_text(text, false));
        entry.set_publisher(Publisher::new(
            clean(publisher.name()),
            clean(publisher.location()),
        ));
    }
    if let Some(names) = entry.authors() {
        entry.set_authors(whole_names(names));
    }
    if let Some(names) = entry.editors() {
        entry.set_editors(whole_names(names));
    }
    if let Some(groups) = entry.affiliated() {
        // No style shows an unknown role, and Typst cannot read it.
        let known = groups
            .iter()
            .filter(|group| !matches!(group.role, PersonRole::Unknown(_)));
        let clean =
            known.map(|group| PersonsWithRoles::new(whole_names(&group.names), group.role.clone()));
        entry.set_affiliated(clean.collect());
    }
    if let Some(MaybeTyped::Typed(pages)) = entry.page_range() {
        entry.set_page_range(MaybeTyped::Typed(with_commas(pages)));
    }
    let mut parents = entry.parents().to_vec();
    parents
        .iter_mut()
        .try_for_each(|parent| clean(parent, math, depth + 1))?;
    entry.set_parents(parents);
    Ok(())
}

/// Names that Typst reads as they are. Without an alias, each one would be written
/// as a single text, then cut again at its commas: `ACME, Inc.` has no first name.
fn whole_names(names: &[Person]) -> Vec<Person> {
    let whole = |name: &Person| Person {
        alias: Some(name.alias.clone().unwrap_or_default()),
        ..name.clone()
    };
    names.iter().map(whole).collect()
}

/// Pages with a comma between two ranges, which the reader of `.bib` files leaves
/// out: `10-12, 14` would become `10-1214`.
fn with_commas(pages: &PageRanges) -> PageRanges {
    let is_sign =
        |part: &PageRangesPart| matches!(part, PageRangesPart::Comma | PageRangesPart::Ampersand);
    let mut parts: Vec<PageRangesPart> = Vec::new();
    for part in &pages.ranges {
        if !is_sign(part) && parts.last().is_some_and(|last| !is_sign(last)) {
            parts.push(PageRangesPart::Comma);
        }
        parts.push(part.clone());
    }
    PageRanges::new(parts)
}

/// Code of the formulas in the titles of a clean entry, and of the works that
/// hold it.
fn title_formulas<'e>(entry: &'e Entry, formulas: &mut Vec<&'e str>) {
    let title = entry.title().into_iter();
    let texts = title.flat_map(|title| [Some(&title.value), title.short.as_deref()]);
    let chunks = texts.flatten().flat_map(|text| &text.0);
    let math = chunks.filter(|chunk| chunk.kind == ChunkKind::Math);
    formulas.extend(math.map(|chunk| chunk.value.as_str()));
    for parent in entry.parents() {
        title_formulas(parent, formulas);
    }
}

fn clean_text(text: &FormatString, math: bool) -> FormatString {
    let clean = |text: &ChunkedString| {
        // Typst reads two formulas side by side as a single one.
        let mut chunks: Vec<StringChunk> = Vec::new();
        for chunk in text.0.iter().filter(|chunk| !chunk.is_empty()) {
            match chunks.last_mut() {
                Some(last) if (last.kind, chunk.kind) == (ChunkKind::Math, ChunkKind::Math) => {
                    last.value = format!("{} {}", last.value, chunk.value);
                }
                _ => chunks.push(chunk.clone()),
            }
        }
        let chunks = chunks.into_iter().map(|chunk| match chunk.kind {
            ChunkKind::Math => formula(&chunk.value, math),
            kind => StringChunk {
                value: without_commands(&chunk.value),
                kind,
            },
        });
        ChunkedString(chunks.collect())
    };
    FormatString {
        value: clean(&text.value),
        short: text.short.as_ref().map(|short| Box::new(clean(short))),
    }
}

/// Text without the LaTeX commands that only change its look, which the reader
/// of `.bib` files leaves there.
fn without_commands(text: &str) -> String {
    const LOOKS: &[&str] = &[
        "emph",
        "enquote",
        "mkbibbold",
        "mkbibemph",
        "mkbibitalic",
        "mkbibquote",
        "textbf",
        "textit",
        "textmd",
        "textnormal",
        "textrm",
        "textsc",
        "textsf",
        "textsl",
        "texttt",
        "textup",
        "underline",
    ];
    let mut out = String::with_capacity(text.len());
    // Open braces, and whether each one is the one of a command.
    let mut open = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(['\\', '{', '}']) {
        out.push_str(&rest[..at]);
        let (sign, after) = rest[at..].split_at(1);
        rest = after;
        match sign {
            "\\" => {
                let end = after.find(|c: char| !c.is_ascii_alphabetic());
                let (name, argument) = after.split_at(end.unwrap_or(after.len()));
                if let (true, Some(inside)) = (LOOKS.contains(&name), argument.strip_prefix('{')) {
                    open.push(true);
                    rest = inside;
                    continue;
                }
            }
            "{" => open.push(false),
            _ => {
                if open.pop() == Some(true) {
                    continue;
                }
            }
        }
        out.push_str(sign);
    }
    out + rest
}

/// Formula of a title, read as those of the document: only the Typst code that
/// md2pdf writes is kept. Otherwise, it is a text.
fn formula(latex: &str, math: bool) -> StringChunk {
    let read = math.then(|| math::convert(latex).ok()).flatten();
    match read {
        Some(formula) if !latex.trim().is_empty() => StringChunk::math(format!(
            "#{{import \"/@md2pdf/math.typ\": formulas; formulas((:)).first()(\"{}\", \"{}\")}}",
            escape_string(&formula.code),
            escape_string(&latex.split_whitespace().collect::<Vec<_>>().join(" "))
        )),
        _ => StringChunk::verbatim(latex),
    }
}

static LOCALES: LazyLock<Vec<Locale>> = LazyLock::new(archive::locales);

/// Whether a source can be read again by Typst, and shown, alone, with this style.
fn try_out(entry: &Entry, style: ArchivedStyle) -> bool {
    static STYLES: Mutex<Vec<(ArchivedStyle, Arc<IndependentStyle>)>> = Mutex::new(Vec::new());
    let style = {
        let mut styles = STYLES.lock().unwrap_or_else(|e| e.into_inner());
        let known = styles.iter().find(|(name, _)| *name == style);
        match known.map(|(_, style)| style.clone()) {
            Some(style) => style,
            None => {
                let Style::Independent(read) = style.get() else {
                    return false;
                };
                let read = Arc::new(read);
                styles.push((style, read.clone()));
                read
            }
        }
    };
    guarded(|| {
        let library: Library = std::iter::once(entry.clone()).collect();
        let yaml = hayagriva::io::to_yaml_str(&library).ok()?;
        hayagriva::io::from_yaml_str(&yaml).ok()?;
        let mut driver = BibliographyDriver::new();
        let locator = SpecificLocator(Locator::Page, LocatorPayload::Str("1"));
        // The first citation, and the next ones.
        for locator in [None, None, Some(locator)] {
            let item = CitationItem::with_locator(entry, locator);
            driver.citation(CitationRequest::from_items(vec![item], &style, &LOCALES));
        }
        driver.finish(BibliographyRequest {
            style: &style,
            locale: None,
            locale_files: &LOCALES,
        });
        Some(())
    })
    .flatten()
    .is_some()
}

/// Style that the setting names: its name for Typst, and how it writes a
/// citation. Only those of the program: a CSL file would be read by a crate that
/// does not resist to a hostile one (see deny.toml).
fn read_style(name: Option<&str>) -> Result<(String, ArchivedStyle, Look)> {
    let name = name.unwrap_or(DEFAULT_STYLE).trim().to_lowercase();
    let read = ArchivedStyle::by_name(&name).and_then(|archived| match archived.get() {
        // Typst needs one that can write a list.
        Style::Independent(style) if style.bibliography.is_some() => Some((archived, style)),
        _ => None,
    });
    let Some((archived, style)) = read else {
        let names = || {
            let all = ArchivedStyle::all().iter();
            all.flat_map(|style| style.names().iter().copied())
                .filter(|name| *name != "alphanumeric")
        };
        let file = name.contains(['/', '\\']) || name.ends_with(".csl");
        let advice = match closest(&name, names()) {
            _ if file => ": a CSL file is not accepted, only the name of a style, such as \
                          ieee, apa or chicago-notes"
                .to_string(),
            Some(close) => format!(": did you mean \"{close}\"?"),
            None => " (expected a name such as ieee, apa, chicago-author-date, chicago-notes, \
                     mla or iso-690-author-date)"
                .to_string(),
        };
        bail!("\"{name}\" is not a known style{advice}");
    };
    let format = style
        .info
        .category
        .iter()
        .find_map(|category| match category {
            StyleCategory::CitationFormat { format } => Some(format),
            _ => None,
        });
    let look = match (style.settings.class, format) {
        (StyleClass::Note, _) => Look::Note,
        (_, Some(CitationFormat::Numeric | CitationFormat::Label)) => Look::Mark,
        (_, Some(CitationFormat::Author)) => Look::Author,
        _ => Look::Text,
    };
    Ok((name, archived, look))
}

/// Name that someone could have meant: a few letters differ, or it goes on.
fn closest<'a>(wrong: &str, known: impl Iterator<Item = &'a str>) -> Option<String> {
    const MAX: usize = 60;
    let wrong: Vec<char> = wrong.to_lowercase().chars().take(MAX + 1).collect();
    if wrong.is_empty() || wrong.len() > MAX {
        return None;
    }
    let limit = (wrong.len() / 4).clamp(1, 3);
    let mut best: Option<(usize, &str)> = None;
    for name in known {
        let letters: Vec<char> = name.to_lowercase().chars().take(MAX + 1).collect();
        let goes_on = wrong.len() >= 3 && letters.starts_with(&wrong);
        let distance = if goes_on {
            limit
        } else if letters.len().abs_diff(wrong.len()) > limit {
            continue;
        } else {
            distance(&wrong, &letters)
        };
        if distance <= limit && best.is_none_or(|(least, _)| distance < least) {
            best = Some((distance, name));
        }
    }
    best.map(|(_, name)| name.to_string())
}

/// Letters to add, remove, replace or swap to go from one word to the other.
fn distance(a: &[char], b: &[char]) -> usize {
    // The two last rows.
    let mut before: Vec<usize> = Vec::new();
    let mut last: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut row = vec![i];
        for j in 1..=b.len() {
            let change = last[j - 1] + usize::from(a[i - 1] != b[j - 1]);
            let mut best = change.min(last[j] + 1).min(row[j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(before[j - 2] + 1);
            }
            row.push(best);
        }
        before = std::mem::replace(&mut last, row);
    }
    last[b.len()]
}
