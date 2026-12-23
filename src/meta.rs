//! Métadonnées YAML placées en tête du document.

use anyhow::{anyhow, bail, Context, Result};
use yaml_rust2::parser::{Event, EventReceiver, Parser};
use yaml_rust2::scanner::TScalarStyle;

use crate::escape::escape_string;

/// Valeur de métadonnée.
///
/// Les nombres et les dates gardent leur écriture d'origine : la version
/// `1.10` ne doit pas devenir `1.1`.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Text(String),
    List(Vec<Value>),
    Map(Vec<(String, Value)>),
    /// Code Typst déjà produit par md2pdf.
    Typst(String),
}

/// Métadonnées du document, dans l'ordre du fichier.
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

    /// Complète avec les valeurs de `defaults` pour les clés absentes, y compris
    /// à l'intérieur des groupes (`page`, `pied`…).
    pub fn add_defaults(&mut self, defaults: Metadata) {
        merge(&mut self.0, defaults.0);
    }

    /// Dictionnaire Typst équivalent. Un texte de plusieurs lignes est du
    /// Markdown : `render` le convertit en contenu Typst.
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

/// Sépare les métadonnées du corps Markdown.
///
/// L'en-tête doit commencer à la première ligne. Un `---` suivi d'une ligne
/// vide reste un séparateur Markdown.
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
            // +1 : la ligne `---` d'ouverture ne fait pas partie du YAML analysé.
            return match parse(&document[start..end], 1)
                .context("métadonnées en tête du document")?
            {
                Some(meta) => Ok((meta, &document[end + line.len()..])),
                None => Ok((Metadata::default(), document)),
            };
        }
        end += line.len();
    }
    Ok((Metadata::default(), document))
}

/// Analyse un fichier de réglages communs (`md2pdf.yaml`).
pub fn parse_file(yaml: &str) -> Result<Metadata> {
    parse(yaml, 0)?.context("un dictionnaire YAML (`clé: valeur`) est attendu")
}

/// Analyse le YAML. `None` s'il ne s'agit pas d'un dictionnaire.
/// `line_offset` est ajouté aux numéros de ligne des erreurs.
fn parse(yaml: &str, line_offset: usize) -> Result<Option<Metadata>> {
    // Les espaces et tabulations de fin de ligne n'ont pas de sens ici, mais
    // une tabulation suffit à faire échouer l'analyse.
    let clean: String = yaml
        .lines()
        .map(|l| format!("{}\n", l.trim_end()))
        .collect();
    let mut builder = Builder::default();
    Parser::new_from_str(&clean)
        .load(&mut builder, false)
        .map_err(|e| {
            anyhow!(
                "YAML invalide, ligne {} : {}",
                e.marker().line() + line_offset,
                e.info()
            )
        })?;
    if builder.has_alias {
        bail!("YAML : les alias (`*nom`) ne sont pas pris en charge");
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
}

impl EventReceiver for Builder {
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
        assert!(format!("{err:#}").contains("ligne 3"), "{err:#}");
    }
}
