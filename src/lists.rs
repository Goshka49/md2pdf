//! Look of the lists.
//!
//! The rules are Typst code: whatever comes from the settings is written there
//! as a string, or as a number that was read first.

use std::str::FromStr;

use typst::model::NumberingPattern;

use crate::escape::escape_string;
use crate::meta::{Metadata, Value};
use crate::settings::Kind::{self, *};

/// Settings key.
pub const KEY: &str = "lists";

/// What the setting accepts.
pub const KIND: Kind = Group(&[
    ("bullets", Names),
    ("numbering", Numbering),
    ("full-numbering", Flag),
    ("color", Color),
    ("font", Fonts),
    ("bold", Flag),
    ("indent", Size),
    ("nested-indent", Size),
    ("text-indent", Size),
    ("spacing", Size),
]);

/// Bullets of Typst, one for each level.
pub const BULLETS: [&str; 3] = ["•", "‣", "–"];

/// Largest length, in any unit: longer than any page.
const MAX_LENGTH: f64 = 10_000.0;

/// Largest number written as asked, where Roman numbers stop. Signs that repeat,
/// such as `*`, would otherwise fill the memory: Markdown accepts `999999999.`.
const MAX_NUMBER: usize = 3999;

/// Typst rules, applied after those of the template and before `--style`.
///
/// A value that cannot be used is left out: the settings are checked before,
/// unless the template gives another meaning to this key.
pub fn rules(meta: &Metadata) -> String {
    let Some(Value::Map(own)) = meta.get(KEY) else {
        return String::new();
    };
    let own = Metadata(own.clone());
    let length = |key: &str| own.text(key).and_then(length);

    // Look of the bullets and numbers.
    let mut look = Vec::new();
    if let Some(font) = own.get("font").and_then(font) {
        look.push(format!("font: {font}"));
    }
    if let Some(color) = own.text("color").map(str::trim) {
        if typst::visualize::Color::from_str(color).is_ok() {
            look.push(format!("fill: rgb({})", string(color)));
        }
    }
    if let Some(bold) = flag(&own, "bold") {
        let weight = if bold { "bold" } else { "regular" };
        look.push(format!("weight: \"{weight}\""));
    }

    let bullets = own.get("bullets").map(bullets).unwrap_or_default();
    let full = flag(&own, "full-numbering") == Some(true);
    // `false` keeps the numbers of Typst, and is not the pattern `a`.
    let pattern = own.text("numbering").map(str::trim);
    let pattern = pattern
        .filter(|p| flag(&own, "numbering").is_none() && NumberingPattern::from_str(p).is_ok());
    let text_indent = length("text-indent");
    // Bullets and numbers have to be drawn again to change their look or place.
    let drawn = !look.is_empty() || text_indent.is_some();

    let mut rules = Vec::new();
    let mut set = |target: &str, option: String| rules.push(format!("set {target}({option})"));
    if drawn || !bullets.is_empty() {
        let bullets = match &bullets[..] {
            [] => BULLETS.map(string).join(", "),
            _ => bullets.join(", "),
        };
        set("list", format!("marker: ({bullets},).map(mark)"));
    }
    if drawn || pattern.is_some() || full {
        let pattern = pattern.unwrap_or("1.");
        // Every parent number is known only with `full`.
        let number = if full {
            format!("number({}, ..all.pos())", patterns(pattern))
        } else {
            let levels: Vec<String> = levels(pattern).iter().map(|p| patterns(p)).collect();
            let levels = levels.join(", ");
            format!(
                "{{\n    let (all, levels) = (all.pos(), ({levels},))\n    \
                 number(levels.at(calc.rem(all.len() - 1, levels.len())), all.last())\n  }}"
            )
        };
        set(
            "enum",
            format!("full: true, numbering: (..all) => mark({number})"),
        );
    }
    if text_indent.is_some() {
        set("list", "body-indent: 0pt, marker-align: start".to_string());
        set("enum", "body-indent: 0pt, number-align: start".to_string());
    }
    if let Some(indent) = length("indent") {
        set("list", format!("indent: {indent}"));
        set("enum", format!("indent: {indent}"));
    }
    if let Some(spacing) = length("spacing") {
        let spacing = format!("spacing: {} + {spacing}", leading(meta));
        set("list", spacing.clone());
        set("enum", spacing);
    }
    if let Some(indent) = length("nested-indent") {
        // A list has its own indent before this rule: only those inside change.
        for target in ["list", "enum"] {
            rules.push(format!(
                "show {target}: it => {{\n    set list(indent: {indent})\n    \
                 set enum(indent: {indent})\n    it\n  }}"
            ));
        }
    }
    if rules.is_empty() {
        return String::new();
    }

    let mark = match (&text_indent, look.is_empty()) {
        (None, true) => "[#it]".to_string(),
        (None, false) => format!("text({}, it)", look.join(", ")),
        // A wide number pushes the text of its list.
        (Some(indent), _) => format!(
            "context {{\n    let it = text({})\n    let least = measure(it).width + 0.25em\n    \
             box(width: calc.max(({indent}).to-absolute(), least.to-absolute()), it)\n  }}",
            look.iter()
                .map(|option| format!("{option}, "))
                .collect::<String>()
                + "it"
        ),
    };
    format!(
        "#show: body => {{\n  let mark(it) = {mark}\n  \
         let number((asked, usual), ..all) = numbering(\
         if all.pos().any(n => n > {MAX_NUMBER}) {{ usual }} else {{ asked }}, ..all)\n  \
         {}\n  body\n}}\n",
        rules.join("\n  ")
    )
}

/// Pattern as it is asked, and the same one with the usual digits.
fn patterns(pattern: &str) -> String {
    let usual = pattern.chars().map(|c| if is_number(c) { '1' } else { c });
    let usual: String = usual.collect();
    format!("({}, {})", string(pattern), string(&usual))
}

/// Typst string.
fn string(text: &str) -> String {
    format!("\"{}\"", escape_string(text))
}

fn flag(own: &Metadata, key: &str) -> Option<bool> {
    match own.get(key)? {
        Value::Bool(b) => Some(*b),
        Value::Text(text) => match text.trim().to_lowercase().as_str() {
            "true" | "yes" | "on" => Some(true),
            "false" | "no" | "off" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

fn font(value: &Value) -> Option<String> {
    let names: Vec<String> = match value {
        Value::Text(name) => vec![string(name)],
        Value::List(names) => (names.iter())
            .filter_map(|name| match name {
                Value::Text(name) => Some(string(name)),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    (!names.is_empty()).then(|| format!("({},)", names.join(", ")))
}

/// Typst strings, one for each level. Without any, those of Typst are kept.
fn bullets(value: &Value) -> Vec<String> {
    match value {
        Value::Text(text) => vec![string(text)],
        Value::List(items) => (items.iter())
            .map(|item| match item {
                Value::Text(text) => string(text),
                // A level without bullet.
                _ => string(""),
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// `11pt`, `-1.5cm` or `0` as a Typst length.
fn length(text: &str) -> Option<String> {
    let text = text.trim();
    let end = text
        .find(|c: char| !matches!(c, '0'..='9' | '.' | '+' | '-'))
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(end);
    let number: f64 = number.parse().ok()?;
    let unit = match unit.trim() {
        unit @ ("pt" | "mm" | "cm" | "in" | "em") => unit,
        "" if number == 0.0 => "pt",
        _ => return None,
    };
    let number = number.clamp(-MAX_LENGTH, MAX_LENGTH);
    Some(format!("{number}{unit}"))
}

/// Space between two lines of a paragraph, as `text-look` of the templates
/// computes it.
fn leading(meta: &Metadata) -> String {
    let lines = meta
        .text("line-spacing")
        .and_then(|v| v.trim().parse().ok());
    match lines.filter(|n: &f64| n.is_finite()) {
        Some(lines) => {
            let leading = (lines * 1.2 - 0.67).clamp(-MAX_LENGTH, MAX_LENGTH);
            format!("{leading:.4}em")
        }
        None => "0.65em".to_string(),
    }
}

/// Whether a sign of a pattern stands for a number.
fn is_number(c: char) -> bool {
    NumberingPattern::from_str(c.encode_utf8(&mut [0; 4])).is_ok()
}

/// Pattern of each level: `1.a)(i)` gives `1.`, `a)` and `(i)`. What follows a
/// number goes with it, up to an opening bracket.
pub fn levels(pattern: &str) -> Vec<String> {
    let mut levels = vec![String::new()];
    let mut numbered = false;
    for c in pattern.chars() {
        let counts = is_number(c);
        if numbered && (counts || matches!(c, '(' | '[' | '{' | '<')) {
            levels.push(String::new());
            numbered = false;
        }
        numbered |= counts;
        levels.last_mut().unwrap().push(c);
    }
    // An opening bracket at the end belongs to no number.
    if !numbered && levels.len() > 1 {
        levels.pop();
    }
    levels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_are_cut_into_levels() {
        for (pattern, expected) in [
            ("1.", vec!["1."]),
            ("1.a.i.", vec!["1.", "a.", "i."]),
            ("1.a)(i)", vec!["1.", "a)", "(i)"]),
            ("(1)", vec!["(1)"]),
            ("- 1 -", vec!["- 1 -"]),
            ("1.(", vec!["1."]),
        ] {
            assert_eq!(levels(pattern), expected, "{pattern}");
        }
    }

    #[test]
    fn lengths_are_read_as_numbers() {
        assert_eq!(length(" +1.50 cm").as_deref(), Some("1.5cm"));
        assert_eq!(length("0").as_deref(), Some("0pt"));
        assert_eq!(length("1e9pt"), None);
        assert_eq!(
            length(&format!("{}pt", "9".repeat(400))).as_deref(),
            Some("10000pt")
        );
        for wrong in ["", "3", "auto", "1fr", "2pt + 3pt", "1pt)", "--1pt", "NaN"] {
            assert_eq!(length(wrong), None, "{wrong}");
        }
    }
}
