//! Éléments extérieurs au texte : page de garde, dernière page, en-tête et pied.
//!
//! Une page (`garde` ou `fin`) est `false`, un fichier, ou un groupe
//! `{ fond, contenu, alignement, marges }`. Un fichier PDF ou image devient le
//! fond de la page, un fichier `.md` ou `.typ` son contenu.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use crate::convert::{convert, ConvertOptions};
use crate::escape::escape_string;
use crate::meta::{Metadata, Value};

const PAGES: [&str; 2] = ["garde", "fin"];
const BANDS: [&str; 2] = ["entete", "pied"];
/// Champs `$nom$` calculés par le template.
const COMPUTED: [&str; 4] = ["page", "pages", "destinataires", "evolutions"];

/// Rend absolus les chemins, relatifs au dossier du fichier qui les contient,
/// et ramène `garde` et `fin` à leur forme complète.
pub fn resolve_paths(meta: &mut Metadata, dir: &Path) -> Result<()> {
    for (key, value) in &mut meta.0 {
        match (key.as_str(), value) {
            ("logo", Value::Text(path)) => absolute(path, dir).context("logo")?,
            ("page", Value::Map(map)) => {
                for (k, v) in map {
                    if let (true, Value::Text(path)) = (k.starts_with("fond"), v) {
                        absolute(path, dir).context("page")?;
                    }
                }
            }
            (page, value) if PAGES.contains(&page) => {
                if let Value::Text(file) = value {
                    let part = if is_background(file) {
                        // Une image seule est la page entière.
                        vec![
                            ("fond".to_string(), Value::Text(file.clone())),
                            ("contenu".to_string(), Value::Bool(false)),
                        ]
                    } else {
                        vec![("contenu".to_string(), Value::Text(file.clone()))]
                    };
                    *value = Value::Map(part);
                }
                if let Value::Map(map) = value {
                    for (k, v) in map {
                        if let ("fond" | "contenu", Value::Text(path)) = (k.as_str(), v) {
                            absolute(path, dir).with_context(|| page.to_string())?;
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
        bail!("fichier introuvable : {}", full.display());
    }
    *path = full.canonicalize()?.to_string_lossy().into_owned();
    Ok(())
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

/// Convertit en Typst le contenu des pages, de l'en-tête et du pied. À appeler
/// une fois tous les réglages réunis.
pub fn render(meta: &mut Metadata, warnings: &mut Vec<String>) -> Result<()> {
    let known: Vec<String> = meta.0.iter().map(|(k, _)| k.clone()).collect();
    let mut check = |text: &str, place: &str| {
        for field in fields(text) {
            if !known.iter().any(|k| k == field) && !COMPUTED.contains(&field) {
                warnings.push(format!("{place} : le champ ${field}$ n'est pas renseigné"));
            }
        }
    };
    let mut notes = Vec::new();
    for (key, value) in &mut meta.0 {
        if PAGES.contains(&key.as_str()) {
            let Value::Map(map) = value else { continue };
            for (k, v) in map {
                if let ("contenu", Value::Text(path)) = (k.as_str(), &*v) {
                    *v = Value::Typst(page_content(path, key, &mut check, &mut notes)?);
                }
            }
        } else if BANDS.contains(&key.as_str()) {
            if let Value::Text(text) = value {
                *value = Value::Map(vec![("centre".to_string(), Value::Text(text.clone()))]);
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
        // Le fichier définit `#let page(meta) = …`.
        Some("typ") => Ok(format!(
            "{{ import \"{}\": page; page }}",
            escape_string(path)
        )),
        Some("md") => {
            let text = std::fs::read_to_string(&file)
                .with_context(|| format!("impossible de lire {path}"))?;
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
        _ => bail!("{place} : le contenu doit être un fichier .md ou .typ ({path})"),
    }
}

/// Noms des champs `$nom$` d'un texte.
fn fields(text: &str) -> Vec<&str> {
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
        assert!(fields("de 5 $ à 10 $").is_empty());
    }

    #[test]
    fn unknown_fields_are_reported() {
        let mut meta = Metadata(vec![(
            "pied".to_string(),
            Value::Text("$titel$ $page$".to_string()),
        )]);
        let mut warnings = Vec::new();
        render(&mut meta, &mut warnings).unwrap();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("$titel$"));
    }

    #[test]
    fn missing_page_file_is_an_error() {
        let mut meta = Metadata(vec![(
            "garde".to_string(),
            Value::Text("absente.pdf".to_string()),
        )]);
        let err = resolve_paths(&mut meta, Path::new("/tmp")).unwrap_err();
        assert!(format!("{err:#}").contains("absente.pdf"));
    }
}
