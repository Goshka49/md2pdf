//! Predefined choices of a template, such as confidentiality levels or
//! departments.
//!
//! ```yaml
//! choices:
//!   level:                        # any setting
//!     A: { level: Public }
//!     B: { level: Internal, warning: "Property of $client$" }
//! ```
//!
//! A document that sets `level: B` receives the settings of `B`. Choices are
//! optional: another value is used as it is written.

use crate::meta::{Metadata, Value};
use crate::pages;

pub const KEY: &str = "choices";

/// Bytes that fields can add to the texts of the choices. The text of a choice
/// can repeat the one of another choice, which repeats a third one...
const MAX_FILLED: usize = 1 << 20;

/// Fills in the settings of the document from those of its template, including
/// the choices made. Returns the names of the settings that only some choices
/// define: they can be missing.
pub fn apply(
    meta: &mut Metadata,
    mut template: Metadata,
    warnings: &mut Vec<String>,
) -> Vec<String> {
    let mut choices = Metadata::default();
    for source in [&mut *meta, &mut template] {
        if let Some(Value::Map(map)) = source.remove(KEY) {
            choices.add_defaults(Metadata(map));
        }
    }
    let mut optional = Vec::new();
    let mut budget = Some(MAX_FILLED);
    for (key, options) in choices.0 {
        let Value::Map(options) = options else {
            warnings.push(format!("{KEY}: {key}: expected a list of `name: settings`"));
            continue;
        };
        for (_, option) in &options {
            if let Value::Map(option) = option {
                optional.extend(option.iter().map(|(name, _)| name.clone()));
            }
        }
        let chosen = match meta.get(&key).or_else(|| template.get(&key)) {
            Some(Value::Text(chosen)) => chosen.trim().to_string(),
            // Not set, or `false`: nothing is chosen.
            _ => continue,
        };
        let names: Vec<&str> = options.iter().map(|(name, _)| name.as_str()).collect();
        let Some(index) = names
            .iter()
            .position(|name| name.to_lowercase() == chosen.to_lowercase())
        else {
            // A text longer than one line is clearly not one of the names.
            if !chosen.contains('\n') {
                warnings.push(format!(
                    "{key}: \"{chosen}\" is not one of the choices of the template ({}), \
                     it is used as a text",
                    names.join(", ")
                ));
            }
            continue;
        };
        if let Value::Map(option) = &options[index].1 {
            let option = Metadata(option.clone());
            // The option can replace its own name with a longer text.
            if option.get(&key).is_some() {
                meta.remove(&key);
            }
            let defaults = std::mem::replace(&mut template, option);
            template.add_defaults(defaults);
        }
        let place = format!("{key}: {}", names[index]);
        let known = |name: &str| meta.get(name).or_else(|| template.get(name));
        let mut filled = Vec::new();
        if let Value::Map(option) = &options[index].1 {
            for (name, value) in option {
                if let (Value::Text(text), false) = (value, meta.get(name).is_some()) {
                    let text = fill(text, &place, &known, &mut budget, warnings);
                    filled.push((name.clone(), text));
                }
            }
        }
        for (name, text) in filled {
            template.set(&name, Value::Text(text));
        }
    }
    meta.add_defaults(template);
    optional
}

/// Replaces the fields of a text. A missing one stays visible, in brackets.
///
/// `budget` is what fields can still add. A text that needs more keeps its
/// fields, and so do all the next ones (`None`).
fn fill<'a>(
    text: &str,
    place: &str,
    known: &dyn Fn(&str) -> Option<&'a Value>,
    budget: &mut Option<usize>,
    warnings: &mut Vec<String>,
) -> String {
    let mut out = text.to_string();
    for name in pages::fields(text) {
        let Some(left) = *budget else {
            return text.to_string();
        };
        let value = match name {
            "recipient-names" => names(known("recipients")),
            // Filled in when the page is drawn.
            "title" | "created" | "version" if known(name).is_none() => continue,
            _ if pages::COMPUTED.contains(&name) => continue,
            _ => plain(known(name)),
        };
        let value = value.unwrap_or_else(|| {
            let source = if name == "recipient-names" {
                "recipients"
            } else {
                name
            };
            warnings.push(format!("{place}: `{source}` is not set in the document"));
            format!("[{source}]")
        });
        let field = format!("${name}$");
        // Checked first: the result could already take all the memory.
        let added = out.matches(&field).count().saturating_mul(value.len());
        *budget = left.checked_sub(added);
        if budget.is_none() {
            warnings.push(format!(
                "{place}: the texts of the choices are too long, their fields are not filled in"
            ));
            return text.to_string();
        }
        out = out.replace(&field, &value);
    }
    out
}

fn plain(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::Text(text) if !text.trim().is_empty() => Some(text.trim().to_string()),
        Value::List(items) => {
            let items: Vec<String> = items.iter().filter_map(|v| plain(Some(v))).collect();
            (!items.is_empty()).then(|| items.join(", "))
        }
        _ => None,
    }
}

/// `Name (Company); Name`.
fn names(recipients: Option<&Value>) -> Option<String> {
    let items = match recipients? {
        Value::List(items) => items.as_slice(),
        one => std::slice::from_ref(one),
    };
    let names: Vec<String> = items
        .iter()
        .filter_map(|item| match item {
            Value::Map(map) => {
                let get = |key| plain(map.iter().find(|(k, _)| k == key).map(|(_, v)| v));
                Some(match (get("name")?, get("company")) {
                    (name, Some(company)) => format!("{name} ({company})"),
                    (name, None) => name,
                })
            }
            other => plain(Some(other)),
        })
        .collect();
    (!names.is_empty()).then(|| names.join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meta::parse_file;

    const TEMPLATE: &str = "
level: a
choices:
  level:
    A: { level: Public }
    B: { level: B - Internal, legal: Property of $client$, color: red }
    C: { legal: \"Only for: $recipient-names$\" }
";

    fn run(document: &str) -> (Metadata, Vec<String>) {
        let mut meta = parse_file(document).unwrap();
        let mut warnings = Vec::new();
        let template = parse_file(TEMPLATE).unwrap();
        let optional = apply(&mut meta, template, &mut warnings);
        assert!(optional.contains(&"legal".to_string()));
        assert!(meta.get(KEY).is_none());
        (meta, warnings)
    }

    #[test]
    fn chosen_settings_are_applied() {
        let (meta, warnings) = run("title: T");
        assert_eq!(meta.text("level"), Some("Public"));
        assert_eq!(meta.text("legal"), None);
        assert!(warnings.is_empty());

        let (meta, warnings) = run("{ level: b, client: Acme, color: blue }");
        assert_eq!(meta.text("level"), Some("B - Internal"));
        assert_eq!(meta.text("legal"), Some("Property of Acme"));
        assert_eq!(meta.text("color"), Some("blue"), "the document wins");
        assert!(warnings.is_empty());

        let (meta, _) =
            run("{ level: C, recipients: [{ name: Ana, company: Acme }, { name: Bo }] }");
        assert_eq!(meta.text("level"), Some("C"));
        assert_eq!(meta.text("legal"), Some("Only for: Ana (Acme); Bo"));
    }

    #[test]
    fn missing_information_is_visible_and_reported() {
        let (meta, warnings) = run("level: B");
        assert_eq!(meta.text("legal"), Some("Property of [client]"));
        assert_eq!(warnings, ["level: B: `client` is not set in the document"]);
        let (meta, warnings) = run("{ level: C, recipients: [] }");
        assert_eq!(meta.text("legal"), Some("Only for: [recipients]"));
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn choices_are_never_mandatory() {
        let (meta, warnings) = run("level: false");
        assert_eq!(meta.get("level"), Some(&Value::Bool(false)));
        assert_eq!(meta.text("legal"), None);
        assert!(warnings.is_empty());

        let (meta, warnings) = run("level: Z9");
        assert_eq!(meta.text("level"), Some("Z9"));
        assert!(warnings[0].contains("A, B, C"), "{warnings:?}");
    }

    #[test]
    fn filled_texts_have_a_limit() {
        // Each text is ten times as long as the previous one.
        let mut template = String::from("t0: 0123456789\nchoices:\n");
        let mut document = String::new();
        for i in 1..=12 {
            let field = format!("$t{}$", i - 1).repeat(10);
            template.push_str(&format!("  k{i}: {{ a: {{ t{i}: {field} }} }}\n"));
            document.push_str(&format!("k{i}: a\n"));
        }
        let mut meta = parse_file(&document).unwrap();
        let mut warnings = Vec::new();
        apply(&mut meta, parse_file(&template).unwrap(), &mut warnings);
        assert_eq!(meta.text("t4").map(str::len), Some(100_000));
        assert_eq!(meta.text("t5"), Some("$t4$".repeat(10).as_str()));
        assert_eq!(meta.text("t12"), Some("$t11$".repeat(10).as_str()));
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].starts_with("k5: a: the texts of the choices are too long"));
    }
}
