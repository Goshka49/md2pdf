//! References to figures, tables, sections and equations, and their lists.
//!
//! The numbers are only known once the document is laid out: Typst code writes
//! them (`references` in templates/report/elements.typ). The converter gives it
//! the names of the targets, as strings.

use std::str::FromStr;

use typst::model::NumberingPattern;

use crate::directives::List;
use crate::escape::{escape_string, escape_text};
use crate::meta::{Metadata, Value};
use crate::settings::{
    self,
    Kind::{self, *},
};

/// What the `figures` setting accepts. `false` removes the numbers.
pub const KIND: Kind = OrFlag(&Group(&[
    ("numbering", Numbering),
    ("list", Flag),
    ("tables-list", Flag),
    ("position", Align),
    ("table-position", Align),
    (
        "caption",
        Group(&[
            ("size", Size),
            ("color", Color),
            ("font", Fonts),
            ("bold", Flag),
            ("italic", Flag),
            ("uppercase", Flag),
            ("underline", Flag),
            ("align", Align),
        ]),
    ),
]));

/// Names in `labels` of the elements that can be referred to, and the Typst rule
/// that gives them another name.
const SUPPLEMENTS: [(&str, &str); 3] = [
    ("figure", "show figure.where(kind: image): set figure"),
    ("table", "show figure.where(kind: table): set figure"),
    ("equation", "set math.equation"),
];

/// Typst code that the references need, before the template.
pub fn head(meta: &Metadata) -> String {
    let known = |name: &str| {
        name == "section"
            || SUPPLEMENTS.iter().any(|(known, _)| *known == name)
            || List::ALL.iter().any(|list| list.marker() == name)
    };
    let labels: Vec<(String, Value)> = match meta.get("labels") {
        Some(Value::Map(labels)) => labels
            .iter()
            .filter(|(name, text)| known(name) && matches!(text, Value::Text(_)))
            .cloned()
            .collect(),
        _ => Vec::new(),
    };
    let mut out = String::new();
    for (name, rule) in SUPPLEMENTS {
        let text = labels.iter().find(|(label, _)| label == name);
        if let Some((_, Value::Text(text))) = text {
            let text = escape_string(text.trim());
            out.push_str(&format!("#{rule}(supplement: \"{text}\")\n"));
        }
    }
    if let Some(numbering) = numbering(meta) {
        out.push_str(&format!("#set figure(numbering: {numbering})\n"));
    }
    let mut own = Metadata(vec![("labels".to_string(), Value::Map(labels))]);
    if let Some(lang) = meta.text("lang") {
        own.set("lang", Value::Text(lang.to_string()));
    }
    let own = own.to_typst(&mut |text| escape_text(text));
    format!(
        "#import \"/@templates/report/elements.typ\": references\n\
         #let (reference: md2pdf-ref, number: md2pdf-number, list: md2pdf-list, \
         is-missing: md2pdf-is-missing, is-empty: md2pdf-is-empty) = references({own})\n{out}"
    )
}

/// Numbering of the figures and tables as a Typst value, if it is set.
fn numbering(meta: &Metadata) -> Option<String> {
    let value = match meta.get("figures")? {
        Value::Map(figures) => &figures.iter().find(|(key, _)| key == "numbering")?.1,
        value => value,
    };
    if settings::is_false(Some(value)) {
        return Some("none".to_string());
    }
    match value {
        // `true` and `yes` are the usual numbers.
        Value::Text(pattern) if !is_true(Some(value)) => {
            let valid = NumberingPattern::from_str(pattern.trim()).is_ok();
            valid.then(|| format!("\"{}\"", escape_string(pattern.trim())))
        }
        _ => None,
    }
}

/// `true`, also written as a text.
fn is_true(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(value)) => *value,
        Some(Value::Text(text)) => {
            matches!(text.trim().to_lowercase().as_str(), "true" | "yes" | "on")
        }
        _ => false,
    }
}

/// Lists that the settings ask for, with their key.
pub fn lists(meta: &Metadata) -> Vec<(&'static str, List)> {
    let Some(Value::Map(figures)) = meta.get("figures") else {
        return Vec::new();
    };
    [("list", List::Figures), ("tables-list", List::Tables)]
        .into_iter()
        .filter(|(name, _)| {
            let value = figures.iter().find(|(key, _)| key == name);
            value.is_some_and(|(_, value)| is_true(Some(value)))
        })
        .collect()
}
