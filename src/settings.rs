//! Checks the settings before Typst runs: a key that looks like a typing error
//! gives a warning, a value that cannot be used gives an error. Both tell where
//! it is written.

use std::collections::BTreeSet;
use std::str::FromStr;

use anyhow::{bail, Result};
use typst::model::NumberingPattern;
use typst::text::Region;

use crate::access::Access;
use crate::escape::is_newline;
use crate::meta::{Metadata, Value};
use crate::template::Template;
use crate::{
    attachments, bibliography, choices, disk, lists, math, mermaid, pages, refs, standards,
};

/// What a setting accepts. A key without value is always accepted.
#[derive(Clone, Copy)]
pub enum Kind {
    /// Not checked: only the template knows.
    Any,
    Text,
    /// Text on one line: over several ones, it would be Markdown.
    Line,
    /// A text or a list of texts.
    Names,
    /// Group of texts.
    Texts,
    /// `true` or `false`.
    Flag,
    Number,
    Color,
    Align,
    Fonts,
    Paper,
    Lang,
    /// `true`, `false` or a pattern such as `I.1`.
    Numbering,
    /// Length alone, such as `11pt`.
    Size,
    /// Length, `50%`, `1fr` or `auto`.
    Space,
    /// Length, `10%` or `auto`.
    Side,
    /// The same for all sides, or one per side.
    Margins,
    /// `field`, or a group with a `field`.
    Columns,
    /// Entries of the revision history.
    Rows,
    /// Group whose keys are all known.
    Group(Keys),
    /// The same, or `false`.
    OrFalse(&'static Kind),
    /// The same, or `true` or `false`.
    OrFlag(&'static Kind),
    /// The same, or a text.
    OrText(&'static Kind),
}

pub type Keys = &'static [(&'static str, Kind)];

use Kind::*;

const LEVEL: Kind = Group(&[
    ("size", Size),
    ("color", Color),
    ("font", Fonts),
    ("bold", Flag),
    ("italic", Flag),
    ("uppercase", Flag),
    ("underline", Flag),
    ("align", Align),
    ("above", Space),
    ("below", Space),
]);

const HEADINGS: Keys = &[
    ("color", Color),
    ("font", Fonts),
    ("underline", Flag),
    ("level-1", LEVEL),
    ("level-2", LEVEL),
    ("level-3", LEVEL),
    ("level-4", LEVEL),
    ("level-5", LEVEL),
    ("level-6", LEVEL),
];

const PAGE: Keys = &[
    ("format", Paper),
    ("margins", Margins),
    ("background", Text),
    ("background-landscape", Text),
];

const SIDES: Keys = &[
    ("top", Side),
    ("bottom", Side),
    ("left", Side),
    ("right", Side),
    ("inside", Side),
    ("outside", Side),
    ("x", Side),
    ("y", Side),
    ("rest", Side),
];

const BAND: Kind = OrFalse(&OrText(&Group(&[
    ("left", Text),
    ("center", Text),
    ("right", Text),
])));

const SHEET: Kind = OrFlag(&OrText(&Group(&[
    ("background", Text),
    ("content", OrFlag(&Text)),
    ("align", Align),
    ("margins", Margins),
])));

const TABLE: Keys = &[
    ("header-color", Color),
    ("header-text-color", Color),
    ("border", OrFalse(&Color)),
    ("border-width", Size),
];

const DATA_TABLE: Kind = OrFlag(&Group(&[
    ("columns", Columns),
    ("header-color", Color),
    ("header-text-color", Color),
    ("border", Color),
    ("font-size", Size),
]));

const COLUMN: Keys = &[
    ("field", Line),
    ("title", Text),
    ("width", Space),
    ("align", Align),
];

const ALERT: Kind = Group(&[
    ("color", Color),
    ("background", OrFalse(&Color)),
    ("icon", Flag),
    ("title", Text),
]);

const ALERTS: Keys = &[
    ("color", Color),
    ("background", OrFalse(&Color)),
    ("icon", Flag),
    ("note", ALERT),
    ("tip", ALERT),
    ("important", ALERT),
    ("warning", ALERT),
    ("caution", ALERT),
];

const ELEMENT: Kind = Group(&[
    ("color", Color),
    ("background", OrFalse(&Color)),
    ("border", OrFalse(&Color)),
]);

/// Keys read by md2pdf itself, whatever the template.
const COMMON: Keys = &[
    ("template", Text),
    ("lang", Lang),
    ("auto-landscape", Flag),
    ("alerts", Group(ALERTS)),
    ("elements", Group(&[("details", ELEMENT), ("kbd", ELEMENT)])),
    ("math", math::KIND),
    ("mermaid", mermaid::KIND),
    ("figures", refs::KIND),
    ("pdf-standard", standards::KIND),
    (attachments::KEY, attachments::KIND),
    (bibliography::KEY, bibliography::KIND),
    ("citation-style", Text),
    (lists::KEY, lists::KIND),
    ("merge", Group(&[("page-break", Flag)])),
    ("remote-images", Any),
    ("allow", Any),
    (choices::KEY, Any),
];

/// Keys of the built-in templates.
const BUILT_IN: Keys = &[
    ("title", Text),
    ("author", Names),
    ("date", Names),
    ("reference", Any),
    ("organization", Names),
    ("contact", Names),
    ("notice", Names),
    ("confidential", Any),
    ("subtitle", Any),
    ("created", Any),
    ("version", Any),
    ("logo", Text),
    ("color", Color),
    ("sidebar", Flag),
    ("font", Fonts),
    ("font-size", Size),
    ("text-color", Color),
    ("line-spacing", Number),
    ("paragraph-spacing", Size),
    ("justify", Flag),
    ("headings", Group(HEADINGS)),
    ("numbering", Numbering),
    ("title-style", LEVEL),
    ("toc", Flag),
    ("toc-title", OrFalse(&OrText(&Texts))),
    ("toc-style", LEVEL),
    ("table", Group(TABLE)),
    ("page", Group(PAGE)),
    ("header", BAND),
    ("footer", BAND),
    ("cover", SHEET),
    ("last-page", SHEET),
    ("recipients", Any),
    ("recipients-table", DATA_TABLE),
    ("revisions", Rows),
    ("revisions-table", DATA_TABLE),
    ("watermark", Text),
    ("labels", Texts),
];

/// Keys that md2pdf uses itself, whatever the code of the template does with them.
const ALWAYS_USED: &[&str] = &["lang", "math"];

/// Known keys that the `default` template does not use.
const NOT_IN_DEFAULT: &[&str] = &[
    "confidential",
    "contact",
    "cover",
    "last-page",
    "notice",
    "organization",
    "recipients",
    "recipients-table",
    "reference",
    "revisions",
    "revisions-table",
    "sidebar",
    "subtitle",
];

/// Usual words that are close to a key.
const NOT_TYPOS: &[&str] = &["contract", "data", "land", "long", "preference"];

/// Settings as they are written in one place.
pub struct Source {
    /// Such as `the header of the document`.
    pub place: String,
    pub settings: Metadata,
    /// Written for this template: a key without effect deserves a warning.
    pub own: bool,
}

/// Checks the settings of each source. `merged` holds the result, with the
/// choices made and the paths of the files, which `access` can read.
///
/// A wrong value that another setting replaces only gives a warning.
pub fn check(
    sources: &[Source],
    merged: &Metadata,
    template: &Template,
    access: &Access,
    warnings: &mut Vec<String>,
) -> Result<()> {
    let code = template
        .has_code()
        .then(|| code_of(template.entry(), template, access));
    let uses = Uses::new(sources, merged, template, access, code.as_deref());
    let mut errors = Vec::new();
    // Values of the choices whose fields are filled in: key, path and place.
    let mut filled = Vec::new();
    for source in sources {
        let mut parts = vec![(String::new(), &source.settings.0)];
        if let Some(Value::Map(keys)) = source.settings.get(choices::KEY) {
            for (key, options) in keys {
                let Value::Map(options) = options else {
                    continue;
                };
                for (name, option) in options {
                    if let Value::Map(option) = option {
                        parts.push((format!("{}.{key}.{name}.", choices::KEY), option));
                    }
                }
            }
        }
        for (prefix, settings) in parts {
            for path in twice(settings) {
                let message = format!(
                    "{}: {}: this key is written twice",
                    source.place,
                    one_line(&format!("{prefix}{}", path.join(".")))
                );
                // Once the settings are put together, only one may be left.
                if count(&merged.0, &path) > 1 {
                    errors.push(message);
                } else {
                    warnings.push(message);
                }
            }
            for (key, value) in settings {
                let mut found = Vec::new();
                check_key(key, value, &uses, source.own, &mut found);
                for problem in found {
                    let path = one_line(&format!("{prefix}{}", problem.path.join(".")));
                    // The text of a choice can hold fields.
                    if !prefix.is_empty() && problem.is_error() && has_fields(problem.value) {
                        filled.push((key, problem.path, path, &source.place));
                        continue;
                    }
                    let message = problem.message(&path, &source.place);
                    let used = find(merged, &problem.path);
                    if problem.is_error() && used.is_some_and(|used| same(used, problem.value)) {
                        errors.push(message);
                    } else if !warnings.contains(&message) {
                        warnings.push(message);
                    }
                }
            }
        }
    }
    if errors.is_empty() {
        for (key, at, path, place) in filled {
            let Some(value) = merged.get(key) else {
                continue;
            };
            let mut found = Vec::new();
            check_key(key, value, &uses, false, &mut found);
            let wrong = found.iter().find(|p| p.is_error() && p.path == at);
            errors.extend(wrong.map(|problem| problem.message(&path, place)));
        }
    }
    if !errors.is_empty() {
        bail!("{}", errors.join("\n"));
    }
    Ok(())
}

/// Whether two values are the same: the spaces around a text do not count.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Text(a), Value::Text(b)) => a.trim() == b.trim(),
        _ => a == b,
    }
}

/// `false`, also written as a text.
pub fn is_false(value: Option<&Value>) -> bool {
    flag(value) == Some(false)
}

/// Settings of the alerts and of the other small elements, which are drawn in
/// the same way by all the templates. Values that cannot be used are left out:
/// a template with its own code can give another meaning to these keys.
pub fn elements(meta: &Metadata) -> Metadata {
    let mut out = Metadata::default();
    for key in ["lang", "color", "alerts", "elements"] {
        let kind = kind_of(COMMON, key).or(kind_of(BUILT_IN, key));
        let (Some(value), Some(kind)) = (meta.get(key), kind) else {
            continue;
        };
        let mut found = Vec::new();
        check_value(value, kind, &mut vec![key.to_string()], &mut found);
        if !found.iter().any(Problem::is_error) {
            out.set(key, value.clone());
        }
    }
    if let Some(Value::Map(labels)) = meta.get("labels") {
        let known = |key: &str| matches!(kind_of(ALERTS, key), Some(Group(_)));
        let labels = labels
            .iter()
            .filter(|(key, value)| known(key) && matches!(value, Value::Text(_)));
        out.set("labels", Value::Map(labels.cloned().collect()));
    }
    without_null(&mut out.0);
    out
}

fn without_null(map: &mut Vec<(String, Value)>) {
    map.retain(|(_, value)| *value != Value::Null);
    for (_, value) in map {
        if let Value::Map(inner) = value {
            without_null(inner);
        }
    }
}

/// Something wrong in the settings.
struct Problem<'a> {
    path: Vec<String>,
    value: &'a Value,
    what: What,
}

enum What {
    /// Unknown key, and the closest known one or the list of those expected.
    Unknown(Option<String>, Keys),
    /// Known key without effect in this template.
    Unused(String),
    /// Color without value.
    Empty,
    /// Wrong value: what is expected.
    Wrong(String),
}

impl Problem<'_> {
    fn is_error(&self) -> bool {
        matches!(self.what, What::Wrong(_))
    }

    fn message(&self, path: &str, place: &str) -> String {
        match &self.what {
            What::Unknown(Some(close), _) => {
                format!("unknown key \"{path}\" in {place}: did you mean \"{close}\"?")
            }
            What::Unknown(None, keys) => {
                let keys: Vec<&str> = keys.iter().map(|(name, _)| *name).collect();
                format!(
                    "unknown key \"{path}\" in {place} (known keys: {})",
                    keys.join(", ")
                )
            }
            What::Unused(advice) => format!("\"{path}\" in {place} has no effect: {advice}"),
            What::Empty => format!(
                "\"{path}\" has no value in {place}: a color is written with quotes, \
                 such as \"#1f5fa8\""
            ),
            What::Wrong(expected) => {
                format!("{place}: {path}: {} {expected}", shown(self.value))
            }
        }
    }
}

/// Text of a document in a message: a second line could be taken for another
/// message.
fn one_line(text: &str) -> String {
    text.replace(is_newline, "\u{fffd}")
}

/// Value in a message.
fn shown(value: &Value) -> String {
    const LIMIT: usize = 60;
    match value {
        Value::Null => "no value".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Text(text) if text.chars().count() > LIMIT => {
            let start: String = text.chars().take(LIMIT).collect();
            format!("\"{}…\"", one_line(&start))
        }
        Value::Text(text) => format!("\"{}\"", one_line(text)),
        Value::List(_) => "a list".to_string(),
        Value::Map(_) | Value::Typst(_) => "a group of settings".to_string(),
    }
}

/// Setting at this path.
fn find<'a>(settings: &'a Metadata, path: &[String]) -> Option<&'a Value> {
    let (first, rest) = path.split_first()?;
    let mut value = settings.get(first)?;
    for key in rest {
        value = match value {
            Value::Map(map) => &map.iter().find(|(k, _)| k == key)?.1,
            Value::List(items) => items.get(key.parse::<usize>().ok()?.checked_sub(1)?)?,
            _ => return None,
        };
    }
    Some(value)
}

/// Paths of the keys that are written twice in a group.
fn twice(map: &[(String, Value)]) -> Vec<Vec<String>> {
    let mut seen = BTreeSet::new();
    let mut found = Vec::new();
    for (key, value) in map {
        if seen.insert(key) {
            found.extend(twice_in(key, value));
        } else {
            found.push(vec![key.clone()]);
        }
    }
    found
}

/// The same in one value, which has this name in the paths.
fn twice_in(name: &str, value: &Value) -> Vec<Vec<String>> {
    let inner = match value {
        Value::Map(map) => twice(map),
        Value::List(items) => (1..)
            .zip(items)
            .flat_map(|(i, item)| twice_in(&i.to_string(), item))
            .collect(),
        _ => return Vec::new(),
    };
    let with_name = |path| [vec![name.to_string()], path].concat();
    inner.into_iter().map(with_name).collect()
}

/// How many times the key at the end of the path is there.
fn count(map: &[(String, Value)], path: &[String]) -> usize {
    let Some((key, rest)) = path.split_first() else {
        return 0;
    };
    let mut values = map.iter().filter(|(k, _)| k == key).map(|(_, value)| value);
    if rest.is_empty() {
        return values.count();
    }
    let (mut value, mut rest) = (values.next(), rest);
    // The place in a list is a number.
    while let (Some(Value::List(items)), Some((at, next))) = (value, rest.split_first()) {
        let at = at.parse::<usize>().ok().and_then(|at| at.checked_sub(1));
        value = at.and_then(|at| items.get(at));
        rest = next;
    }
    match value {
        Some(Value::Map(inner)) => count(inner, rest),
        _ => 0,
    }
}

fn has_fields(value: &Value) -> bool {
    matches!(value, Value::Text(text) if !pages::fields(text).is_empty())
}

fn kind_of(keys: Keys, name: &str) -> Option<Kind> {
    keys.iter().find(|(key, _)| *key == name).map(|(_, k)| *k)
}

/// Checks a key at the top level of the settings.
fn check_key<'a>(
    key: &str,
    value: &'a Value,
    uses: &Uses,
    own: bool,
    found: &mut Vec<Problem<'a>>,
) {
    let mut path = vec![key.to_string()];
    let common = kind_of(COMMON, key);
    let Some(kind) = common.or(kind_of(BUILT_IN, key)) else {
        if let (false, Some(close)) = (uses.knows(key), uses.closest(key)) {
            found.push(Problem {
                path,
                value,
                what: What::Unknown(Some(close), &[]),
            });
        }
        return;
    };
    if let Some(advice) = uses.unused(key) {
        if own && *value != Value::Null && !is_false(Some(value)) {
            found.push(Problem {
                path,
                value,
                what: What::Unused(advice),
            });
        }
        return;
    }
    // The code of the template can give any meaning to the keys that it reads.
    let checked = match &uses.code {
        Some(_) if ALWAYS_USED.contains(&key) => true,
        Some(code) => !mentions(code, key) && (common.is_some() || is_based(code)),
        None => true,
    };
    if checked {
        let first = found.len();
        check_value(value, kind, &mut path, found);
        // The Typst files of the pages can read keys of their own.
        let mut at = first;
        while at < found.len() {
            let name = found[at].path.last().map_or("", String::as_str);
            if matches!(found[at].what, What::Unknown(..)) && uses.in_code(name) {
                found.remove(at);
            } else {
                at += 1;
            }
        }
    }
}

fn check_value<'a>(
    value: &'a Value,
    kind: Kind,
    path: &mut Vec<String>,
    found: &mut Vec<Problem<'a>>,
) {
    if *value == Value::Null {
        if matches!(kind, Color | OrFalse(Color)) {
            found.push(Problem {
                path: path.clone(),
                value,
                what: What::Empty,
            });
        }
        return;
    }
    match (kind, value) {
        (OrFalse(_), Value::Bool(false)) | (OrFlag(_), Value::Bool(_)) => return,
        (OrText(_), Value::Text(_)) => return,
        (OrFalse(inner) | OrFlag(inner) | OrText(inner), _) => {
            let first = found.len();
            check_value(value, *inner, path, found);
            // The message of the innermost kind tells about it alone.
            if let Some(problem) = found.get_mut(first).filter(|p| p.path == *path) {
                if let What::Wrong(expected) = &mut problem.what {
                    *expected = expected_of(kind);
                }
            }
            return;
        }
        (Group(keys), Value::Map(map)) => return check_group(map, keys, path, found),
        (Margins, Value::Map(map)) => return check_group(map, SIDES, path, found),
        (Columns, Value::List(items)) => {
            for (i, item) in items.iter().enumerate() {
                path.push((i + 1).to_string());
                if let Value::List(_) = item {
                    found.push(Problem {
                        path: path.clone(),
                        value: item,
                        what: What::Wrong(expected_of(Columns)),
                    });
                } else {
                    check_value(item, Columns, path, found);
                }
                path.pop();
            }
            return;
        }
        (Columns, Value::Map(map)) if map.iter().any(|(key, _)| key == "field") => {
            return check_group(map, COLUMN, path, found);
        }
        _ => {}
    }
    if !accepts(kind, value) {
        found.push(Problem {
            path: path.clone(),
            value,
            what: What::Wrong(expected_of(kind)),
        });
    }
}

fn check_group<'a>(
    map: &'a [(String, Value)],
    keys: Keys,
    path: &mut Vec<String>,
    found: &mut Vec<Problem<'a>>,
) {
    for (key, value) in map {
        path.push(key.clone());
        match kind_of(keys, key) {
            Some(kind) => check_value(value, kind, path, found),
            None => {
                let close = closest(key, keys.iter().map(|(name, _)| *name));
                found.push(Problem {
                    path: path.clone(),
                    value,
                    what: What::Unknown(close, keys),
                });
            }
        }
        path.pop();
    }
}

/// Whether a template can use this value, which is not a group.
fn accepts(kind: Kind, value: &Value) -> bool {
    if let Value::Text(text) = value {
        let text = text.trim();
        let letters = |text: &str| text.chars().all(|c| c.is_ascii_alphabetic());
        return match kind {
            Any | Text | Names => true,
            Line | Fonts | Columns => is_line(value),
            Flag => flag(Some(value)).is_some(),
            Number => f64::from_str(text).is_ok_and(f64::is_finite),
            Color => typst::visualize::Color::from_str(text).is_ok(),
            Align => {
                let known = [
                    "left", "right", "center", "top", "bottom", "horizon", "middle",
                ];
                let mut words = text.split_whitespace().peekable();
                words.peek().is_some()
                    && words.all(|word| known.contains(&word.to_lowercase().as_str()))
            }
            Paper => {
                let name = text.to_lowercase();
                matches!(name.as_str(), "letter" | "legal")
                    || typst::layout::Paper::from_str(&name).is_ok()
            }
            Lang => match text.split_once('-') {
                Some((lang, region)) => {
                    letters(lang)
                        && letters(region)
                        && typst::text::Lang::from_str(lang).is_ok()
                        && Region::from_str(region).is_ok()
                }
                None => letters(text) && typst::text::Lang::from_str(text).is_ok(),
            },
            Numbering => {
                flag(Some(value)).is_some()
                    || (is_line(value) && NumberingPattern::from_str(text).is_ok())
            }
            Size => matches!(unit(text), Some("" | "pt" | "mm" | "cm" | "in" | "em")),
            Space => unit(text).is_some(),
            Side | Margins => unit(text).is_some_and(|unit| unit != "fr"),
            Texts | Rows | Group(_) | OrFalse(_) | OrFlag(_) | OrText(_) => false,
        };
    }
    let is_text = |value: &Value| matches!(value, Value::Text(_) | Value::Null);
    match (kind, value) {
        (Any, _) => true,
        // `false` removes a text of the template.
        (Text | Line | Names | Flag | Numbering, Value::Bool(false)) => true,
        (Flag | Numbering, Value::Bool(true)) => true,
        (Fonts, Value::List(fonts)) => !fonts.is_empty() && fonts.iter().all(is_line),
        (Names, Value::List(items)) => items.iter().all(is_text),
        (Texts, Value::Map(texts)) => texts.iter().all(|(_, text)| is_text(text)),
        (Rows, Value::Map(_) | Value::Bool(false)) => true,
        (Rows, Value::List(rows)) => rows.iter().all(|row| matches!(row, Value::Map(_))),
        _ => false,
    }
}

/// Whether it is a text on one line, which Typst receives as a string.
fn is_line(value: &Value) -> bool {
    matches!(value, Value::Text(text) if !text.trim().contains('\n'))
}

/// End of the message about a wrong value.
fn expected_of(kind: Kind) -> String {
    let such = |what: &str, example: &str| format!("{what} (expected a value such as {example})");
    match kind {
        Any | Text => "is not a text".to_string(),
        Line => "is not a text on one line".to_string(),
        Names => "is not a text or a list of texts".to_string(),
        Texts => "is not a group of texts".to_string(),
        Flag => "is not true or false".to_string(),
        Number => such("is not a number", "1.15"),
        Color => such("is not a color", "\"#1f5fa8\""),
        Align => "is not an alignment (expected left, center, right, top or bottom, \
                  or two of them such as \"bottom left\")"
            .to_string(),
        Fonts => "is not a font name or a list of font names".to_string(),
        Paper => such("is not a page format", "a4, a5, letter or legal"),
        Lang => such("is not a language code", "fr or pt-BR"),
        Numbering => "is not true, false or a numbering pattern such as \"1.1\"".to_string(),
        Size => such("is not a length", "11pt, 2.5cm or 1.2em"),
        Space => such("is not a length", "11pt, 2.5cm, 50%, 1fr or auto"),
        Side => such("is not a length", "2.5cm, 10% or auto"),
        Margins => such("is not a length", "2.5cm or 10%, or one per side"),
        Columns => {
            "is not a column (expected the name of a field, or a group with a `field`)".to_string()
        }
        Rows => "is not a list of revisions such as { version: 1.0, date: 2026-01-31 }".to_string(),
        Group(keys) => {
            let keys: Vec<&str> = keys.iter().map(|(name, _)| *name).collect();
            format!(
                "is not a group of settings (expected keys such as {}: ...)",
                keys[..keys.len().min(3)].join(", ")
            )
        }
        OrFalse(inner) => either(*inner, "false"),
        OrFlag(inner) => either(*inner, "true, false"),
        OrText(inner) => either(*inner, "a text"),
    }
}

/// `is not a color` becomes `is not false or a color`.
fn either(inner: Kind, first: &str) -> String {
    let expected = expected_of(inner);
    let end = expected.strip_prefix("is not ").unwrap_or(&expected);
    format!("is not {first} or {end}")
}

fn flag(value: Option<&Value>) -> Option<bool> {
    match value? {
        Value::Bool(b) => Some(*b),
        Value::Text(text) => match text.trim().to_lowercase().as_str() {
            "true" | "yes" | "on" => Some(true),
            "false" | "no" | "off" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// Unit of a length, as `to-length` of the templates reads it: `auto`, or empty
/// for 0. `None` if it is not a length.
fn unit(text: &str) -> Option<&str> {
    if text == "auto" {
        return Some(text);
    }
    let text = text.strip_prefix(['+', '-']).unwrap_or(text);
    let end = text
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(end);
    let valid = number.matches('.').count() <= 1 && number.contains(|c: char| c.is_ascii_digit());
    let unit = unit.trim_start();
    let known = match unit {
        "pt" | "mm" | "cm" | "in" | "em" | "%" | "fr" => true,
        "" => !number.contains(|c| ('1'..='9').contains(&c)),
        _ => false,
    };
    (valid && known).then_some(unit)
}

/// What the document and its template do with the keys.
struct Uses {
    /// Fields `$name$` of the texts, and texts in one word.
    names: Vec<String>,
    /// Names of the choices: a document can misspell them too.
    choices: Vec<String>,
    /// Code of the template, if it has its own.
    code: Option<String>,
    /// Typst files of the pages, header and footer.
    files: String,
    /// Keys without effect in the template, and what to do instead.
    unused: &'static [&'static str],
    advice: &'static str,
}

impl Uses {
    fn new(
        sources: &[Source],
        merged: &Metadata,
        template: &Template,
        access: &Access,
        code: Option<&str>,
    ) -> Self {
        let (unused, advice): (&[&str], _) = if template.is_default() {
            (
                NOT_IN_DEFAULT,
                "the default template does not use it (see `template: report`)",
            )
        } else {
            (
                &["subtitle"],
                "the template only shows it where the field $subtitle$ is",
            )
        };
        let mut uses = Self {
            names: Vec::new(),
            choices: Vec::new(),
            code: code.map(str::to_string),
            files: String::new(),
            unused: if code.is_some() { &[] } else { unused },
            advice,
        };
        for source in sources {
            uses.read(&source.settings.0);
            if let Some(Value::Map(keys)) = source.settings.get(choices::KEY) {
                uses.choices.extend(keys.iter().map(|(key, _)| key.clone()));
            }
        }
        for key in ["cover", "last-page", "page", "header", "footer"] {
            let texts: Vec<&Value> = match merged.get(key) {
                Some(Value::Map(map)) => map.iter().map(|(_, value)| value).collect(),
                Some(value) => vec![value],
                None => continue,
            };
            for text in texts {
                let Value::Text(file) = text else { continue };
                if file.contains('\n') {
                    continue;
                }
                if file.ends_with(".typ") {
                    let file = disk::virtual_path(file.as_ref());
                    uses.files.push_str(&code_of(file, template, access));
                } else if file.ends_with(".md") {
                    let text = access.resolve(file.as_ref()).ok();
                    let text = text.and_then(|path| std::fs::read_to_string(path).ok());
                    uses.add_fields(&text.unwrap_or_default());
                }
            }
        }
        uses
    }

    fn read(&mut self, map: &[(String, Value)]) {
        for (_, value) in map {
            self.read_value(value);
        }
    }

    fn read_value(&mut self, value: &Value) {
        match value {
            Value::Text(text) => {
                if !text.contains(char::is_whitespace) {
                    self.names.push(text.clone());
                }
                self.add_fields(text);
            }
            Value::List(items) => items.iter().for_each(|item| self.read_value(item)),
            Value::Map(map) => self.read(map),
            _ => {}
        }
    }

    fn add_fields(&mut self, text: &str) {
        let fields = pages::fields(text).into_iter().map(str::to_string);
        self.names.extend(fields);
    }

    fn in_code(&self, key: &str) -> bool {
        mentions(&self.files, key) || self.code.as_ref().is_some_and(|code| mentions(code, key))
    }

    /// Whether the key is used somewhere.
    fn knows(&self, key: &str) -> bool {
        let is = |name: &String| name == key;
        pages::COMPUTED.contains(&key)
            || self.names.iter().any(is)
            || self.choices.iter().any(is)
            || self.in_code(key)
    }

    /// Known key that this one may stand for.
    fn closest(&self, key: &str) -> Option<String> {
        // Code that is not based on a built-in template only reads some keys.
        let is_read = |name: &str| match &self.code {
            Some(code) => is_based(code) || mentions(code, name),
            None => true,
        };
        let common = COMMON.iter().map(|(name, _)| *name);
        let others = BUILT_IN.iter().map(|(name, _)| *name);
        let known = common
            .chain(others.filter(|name| is_read(name)))
            .chain(self.choices.iter().map(String::as_str));
        closest(key, known)
    }

    /// What to do instead of using this key, when it has no effect.
    fn unused(&self, key: &str) -> Option<String> {
        let used = self.names.iter().any(|name| name == key) || self.in_code(key);
        (self.unused.contains(&key) && !used).then(|| self.advice.to_string())
    }
}

/// Whether the code builds on a template of the binary.
fn is_based(code: &str) -> bool {
    code.contains("/@templates/report/template.typ")
        || code.contains("/@templates/default/template.typ")
}

/// Whether some code reads this key: it is there as a word, and not as the name
/// of an argument (`color: red`).
fn mentions(code: &str, key: &str) -> bool {
    let part = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
    !key.is_empty()
        && code.match_indices(key).any(|(at, _)| {
            let after = &code[at + key.len()..];
            !code[..at].ends_with(part) && !after.starts_with(part) && !after.starts_with(':')
        })
}

/// Code of a Typst file and of those it imports, but not of the binary.
fn code_of(entry: String, template: &Template, access: &Access) -> String {
    const MAX_FILES: usize = 50;
    let mut out = String::new();
    let mut files = vec![entry];
    let mut next = 0;
    while next < files.len().min(MAX_FILES) {
        let file = files[next].clone();
        next += 1;
        let data = match template.read(&file) {
            Some(data) => data.ok().map(|data| data.into_owned()),
            None => disk::real_path(&file)
                .and_then(|path| access.resolve(&path).ok())
                .and_then(|path| std::fs::read(path).ok()),
        };
        let code = String::from_utf8(data.unwrap_or_default()).unwrap_or_default();
        for name in code.split('"').filter(|name| name.ends_with(".typ")) {
            let path = join(&file, name);
            let built_in = ["/@templates/report/", "/@templates/default/"];
            if !built_in.iter().any(|dir| path.starts_with(dir)) && !files.contains(&path) {
                files.push(path);
            }
        }
        out.push_str(&code);
        out.push('\n');
    }
    out
}

/// Path written in a file of the virtual tree.
fn join(file: &str, path: &str) -> String {
    if path.starts_with('/') {
        return path.to_string();
    }
    let mut parts: Vec<&str> = file.split('/').collect();
    parts.pop();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts.join("/")
}

/// Known key that differs from this one by a typing error: one letter, or two
/// in a long key.
fn closest<'a>(key: &str, known: impl Iterator<Item = &'a str>) -> Option<String> {
    if NOT_TYPOS.contains(&key) || key.chars().count() > 40 {
        return None;
    }
    let simple = key.to_lowercase().replace(['_', ' '], "-");
    known
        .map(|name| (distance(&simple, name), name))
        .filter(|(distance, name)| {
            let limit = match name.len() {
                0..=2 => 0,
                3..=9 => 1,
                _ => 2,
            };
            // Another first letter makes another word of a short one.
            let same_start = name.len() > 4 || name.chars().next() == simple.chars().next();
            *distance <= limit && same_start
        })
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, name)| name.to_string())
}

/// Letters to add, remove, replace or swap to go from one word to the other.
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut rows = vec![(0..=b.len()).collect::<Vec<usize>>()];
    for i in 1..=a.len() {
        let mut row = vec![i];
        for j in 1..=b.len() {
            let change = rows[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]);
            let mut best = change.min(rows[i - 1][j] + 1).min(row[j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(rows[i - 2][j - 2] + 1);
            }
            row.push(best);
        }
        rows.push(row);
    }
    rows[a.len()][b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_errors_are_told_from_other_words() {
        let close = |key: &str| {
            let known = COMMON.iter().chain(BUILT_IN).map(|(name, _)| *name);
            closest(key, known)
        };
        for (key, name) in [
            ("titel", "title"),
            ("Title", "title"),
            ("font_size", "font-size"),
            ("colour", "color"),
            ("authors", "author"),
            ("orgnaisation", "organization"),
            ("recipeints", "recipients"),
            ("lnag", "lang"),
        ] {
            assert_eq!(close(key).as_deref(), Some(name), "{key}");
        }
        for key in [
            "client", "tags", "data", "type", "contract", "status", "keywords", "doc", "level",
            "customer", "context", "content", "updated", "layout", "language", "id", "slug",
        ] {
            assert_eq!(close(key), None, "{key}");
        }
    }

    #[test]
    fn lengths_are_read_as_in_the_templates() {
        for (text, expected) in [
            ("11pt", Some("pt")),
            ("+2.5cm", Some("cm")),
            (".8in", Some("in")),
            ("20 mm", Some("mm")),
            ("3.%", Some("%")),
            ("0", Some("")),
            ("0.0", Some("")),
            ("auto", Some("auto")),
            ("11", None),
            ("pt", None),
            (".pt", None),
            ("1.2.3pt", None),
            ("--1pt", None),
            ("12px", None),
            ("1e3pt", None),
            ("1pt + 1cm", None),
            ("", None),
        ] {
            assert_eq!(unit(text), expected, "{text}");
        }
    }

    #[test]
    fn code_reads_a_key_but_not_an_argument() {
        let code = "report(meta, color: red, meta.client, \"my-key\")";
        assert!(mentions(code, "client") && mentions(code, "my-key"));
        assert!(!mentions(code, "color") && !mentions(code, "key") && !mentions(code, "clien"));
    }

    #[test]
    fn paths_are_joined_in_the_virtual_tree() {
        assert_eq!(
            join("/@templates/a/t.typ", "b/c.typ"),
            "/@templates/a/b/c.typ"
        );
        assert_eq!(
            join("/@templates/a/b/t.typ", "../c.typ"),
            "/@templates/a/c.typ"
        );
        assert_eq!(join("/a/t.typ", "/b.typ"), "/b.typ");
    }
}
