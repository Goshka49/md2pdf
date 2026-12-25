//! YAML metadata at the top of the document.

use anyhow::{anyhow, bail, Context, Result};
use yaml_rust2::parser::{Event, Parser};
use yaml_rust2::scanner::TScalarStyle;

use crate::escape::escape_string;

/// Metadata value.
///
/// Numbers and dates keep their original spelling: version `1.10` must not
/// become `1.1`.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Text(String),
    List(Vec<Value>),
    Map(Vec<(String, Value)>),
    /// Typst code already produced by md2pdf.
    Typst(String),
}

/// Document metadata, in file order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Metadata(pub Vec<(String, Value)>);

impl Metadata {
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn text(&self, key: &str) -> Option<&str> {
        match self.get(key) {
            Some(Value::Text(t)) => Some(t),
            _ => None,
        }
    }

    pub fn set(&mut self, key: &str, value: Value) {
        match self.0.iter_mut().find(|(k, _)| k == key) {
            Some((_, v)) => *v = value,
            None => self.0.push((key.to_string(), value)),
        }
    }

    pub fn remove(&mut self, key: &str) -> Option<Value> {
        let index = self.0.iter().position(|(k, _)| k == key)?;
        Some(self.0.remove(index).1)
    }

    /// Fills in missing keys from `defaults`, including inside groups (`page`,
    /// `footer`…).
    pub fn add_defaults(&mut self, defaults: Metadata) {
        merge(&mut self.0, defaults.0);
    }

    /// Equivalent Typst dictionary. Multi-line text is Markdown: `render`
    /// converts it to Typst content.
    pub fn to_typst(&self, render: &mut dyn FnMut(&str) -> String) -> String {
        map_to_typst(&self.0, render)
    }
}

fn merge(map: &mut Vec<(String, Value)>, defaults: Vec<(String, Value)>) {
    for (key, default) in defaults {
        match (map.iter_mut().find(|(k, _)| *k == key), default) {
            (None, default) => map.push((key, default)),
            (Some((_, Value::Map(inner))), Value::Map(default)) => merge(inner, default),
            _ => {}
        }
    }
}

fn map_to_typst(map: &[(String, Value)], render: &mut dyn FnMut(&str) -> String) -> String {
    if map.is_empty() {
        return "(:)".to_string();
    }
    let mut out = String::from("(");
    for (key, value) in map {
        out.push_str(&format!(
            "\"{}\": {}, ",
            escape_string(key),
            value_to_typst(value, render)
        ));
    }
    out.push(')');
    out
}

fn value_to_typst(value: &Value, render: &mut dyn FnMut(&str) -> String) -> String {
    match value {
        Value::Null => "none".to_string(),
        Value::Typst(code) => code.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Text(t) if t.trim().contains('\n') => format!("[\n{}\n]", render(t)),
        Value::Text(t) => format!("\"{}\"", escape_string(t.trim())),
        Value::List(items) => {
            let mut out = String::from("(");
            for item in items {
                out.push_str(&value_to_typst(item, render));
                out.push_str(", ");
            }
            out.push(')');
            out
        }
        Value::Map(map) => map_to_typst(map, render),
    }
}

/// Separates the metadata from the Markdown body.
///
/// The header must start on the first line. A `---` followed by a blank line
/// remains a Markdown rule.
pub fn split(document: &str) -> Result<(Metadata, &str)> {
    let document = document.strip_prefix('\u{feff}').unwrap_or(document);
    let mut lines = document.split_inclusive('\n');
    let Some(first) = lines.next().filter(|l| l.trim_end() == "---") else {
        return Ok((Metadata::default(), document));
    };
    let start = first.len();
    let mut end = start;
    for (i, line) in lines.enumerate() {
        if i == 0 && line.trim().is_empty() {
            break;
        }
        if matches!(line.trim_end(), "---" | "...") {
            // +1: the opening `---` line is not part of the parsed YAML.
            return match parse(&document[start..end], 1)
                .context("metadata at the top of the document")?
            {
                Some(meta) => Ok((meta, &document[end + line.len()..])),
                None => Ok((Metadata::default(), document)),
            };
        }
        end += line.len();
    }
    Ok((Metadata::default(), document))
}

/// Parses a shared settings file (`md2pdf.yaml`).
pub fn parse_file(yaml: &str) -> Result<Metadata> {
    // Some editors of Windows write this mark at the start of a file.
    let yaml = yaml.strip_prefix('\u{feff}').unwrap_or(yaml);
    parse(yaml, 0)?.context("a YAML dictionary (`key: value`) is expected")
}

/// Groups and lists inside each other. Typst refuses about a hundred.
const MAX_DEPTH: usize = 50;

/// Parses YAML. `None` if it is not a dictionary. `line_offset` is added to the
/// line numbers of errors.
fn parse(yaml: &str, line_offset: usize) -> Result<Option<Metadata>> {
    // A single tab at the end of a line is enough to make the parser fail. Two
    // spaces are a line break in the Markdown of a text.
    let clean: String = yaml
        .lines()
        .map(|line| {
            let text = line.trim_end();
            let end = &line[text.len()..];
            let is_break = !text.is_empty() && end.chars().all(|c| c == ' ');
            format!("{}\n", if is_break { line } else { text })
        })
        .collect();
    let mut builder = Builder::default();
    // The events are read one by one: `load` calls itself for each group, and a
    // small file with thousands of them would end the program.
    let mut parser = Parser::new_from_str(&clean);
    loop {
        let (event, place) = parser.next_token().map_err(|e| {
            anyhow!(
                "invalid YAML, line {}: {}",
                e.marker().line() + line_offset,
                e.info()
            )
        })?;
        if matches!(event, Event::DocumentEnd | Event::StreamEnd) {
            break;
        }
        builder.on_event(event);
        if builder.stack.len() > MAX_DEPTH {
            bail!(
                "invalid YAML, line {}: more than {MAX_DEPTH} groups inside each other",
                place.line() + line_offset
            );
        }
    }
    if builder.has_alias {
        bail!("YAML aliases (`*name`) are not supported");
    }
    Ok(match builder.root {
        Some(Value::Map(map)) => Some(Metadata(map)),
        Some(Value::Null) | None => Some(Metadata::default()),
        Some(_) => None,
    })
}

enum Node {
    List(Vec<Value>),
    Map(Vec<(String, Value)>, Option<String>),
}

#[derive(Default)]
struct Builder {
    stack: Vec<Node>,
    root: Option<Value>,
    has_alias: bool,
}

impl Builder {
    fn add(&mut self, value: Value) {
        match self.stack.last_mut() {
            None => self.root = Some(value),
            Some(Node::List(items)) => items.push(value),
            Some(Node::Map(map, key)) => match key.take() {
                Some(k) => map.push((k, value)),
                None => {
                    *key = Some(match value {
                        Value::Text(t) => t,
                        Value::Bool(b) => b.to_string(),
                        _ => String::new(),
                    })
                }
            },
        }
    }

    fn on_event(&mut self, ev: Event) {
        match ev {
            Event::Scalar(text, style, ..) => {
                let plain = style == TScalarStyle::Plain;
                self.add(match text.as_str() {
                    "" | "~" | "null" if plain => Value::Null,
                    "true" if plain => Value::Bool(true),
                    "false" if plain => Value::Bool(false),
                    _ => Value::Text(text),
                });
            }
            Event::SequenceStart(..) => self.stack.push(Node::List(Vec::new())),
            Event::MappingStart(..) => self.stack.push(Node::Map(Vec::new(), None)),
            Event::SequenceEnd | Event::MappingEnd => match self.stack.pop() {
                Some(Node::List(items)) => self.add(Value::List(items)),
                Some(Node::Map(map, _)) => self.add(Value::Map(map)),
                None => {}
            },
            Event::Alias(_) => {
                self.has_alias = true;
                self.add(Value::Null);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_without_metadata_is_unchanged() {
        for md in ["# Titre\n", "", "---\n\ntexte\n\n---\n", "---\ntexte\n"] {
            let (meta, body) = split(md).unwrap();
            assert_eq!((meta, body), (Metadata::default(), md));
        }
    }

    #[test]
    fn scalars_keep_their_spelling() {
        let (meta, body) =
            split("---\t\t\nversion: 1.10\ndate:  2026-12-23\t\nref: 0012\n---\n# T\n").unwrap();
        assert_eq!(meta.text("version"), Some("1.10"));
        assert_eq!(meta.text("date"), Some("2026-12-23"));
        assert_eq!(meta.text("ref"), Some("0012"));
        assert_eq!(body, "# T\n");
    }

    #[test]
    fn nested_values_become_a_typst_dictionary() {
        let (meta, _) = split(
            "---\ntitle: Un \"titre\"\ntoc: false\nvide:\ngens:\n  - nom: A\nnote: |\n  a\n\n  b\n---\n",
        )
        .unwrap();
        let typst = meta.to_typst(&mut |md| md.to_uppercase().trim().to_string());
        assert_eq!(
            typst,
            "(\"title\": \"Un \\\"titre\\\"\", \"toc\": false, \"vide\": none, \
             \"gens\": ((\"nom\": \"A\", ), ), \"note\": [\nA\n\nB\n], )"
        );
    }

    #[test]
    fn invalid_yaml_reports_the_line_of_the_document() {
        let err = split("---\ntitle: a\nb: c: d\n---\n").unwrap_err();
        assert!(format!("{err:#}").contains("line 3"), "{err:#}");
    }

    #[test]
    fn a_settings_file_can_start_with_a_byte_order_mark() {
        let meta = parse_file("\u{feff}author: Ana\r\n").unwrap();
        assert_eq!(meta.text("author"), Some("Ana"));
    }

    #[test]
    fn a_line_break_of_a_markdown_text_is_kept() {
        let (meta, _) = split("---\nnote: |  \n  a  \n  b \t\n    \n  c\nx: y  \n---\n").unwrap();
        assert_eq!(meta.text("note"), Some("a  \nb\n\nc\n"));
        assert_eq!(meta.text("x"), Some("y"));
    }

    #[test]
    fn groups_inside_each_other_have_a_limit() {
        for yaml in [
            format!("a:\n  {}x", "- ".repeat(100_000)),
            format!("{}x: 1", "? ".repeat(100_000)),
            format!("a: {}1{}", "{a: ".repeat(100), "}".repeat(100)),
        ] {
            let err = format!("{:#}", parse_file(&yaml).unwrap_err());
            assert!(err.contains("more than 50 groups"), "{err}");
        }
        let deep = format!("a: {}{}", "[".repeat(49), "]".repeat(49));
        assert!(parse_file(&deep).is_ok());
    }
}
