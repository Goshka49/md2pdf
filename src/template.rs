//! Templates : dossiers contenant des réglages (`template.yaml`) ou du code
//! (`template.typ`), et leurs ressources.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use crate::meta::{self, Metadata};

/// Préfixe des templates dans l'arborescence virtuelle vue par Typst.
const VIRTUAL_DIR: &str = "@templates";

/// Réglages d'un template écrit sans code, appliqués au template « rapport ».
pub const SETTINGS: &str = "template.yaml";

/// Modèle de template créé par `--nouveau-template`.
const STARTER: &[(&str, &str)] = &[
    (SETTINGS, include_str!("../templates/modele/template.yaml")),
    ("garde.md", include_str!("../templates/modele/garde.md")),
    ("fin.md", include_str!("../templates/modele/fin.md")),
];

type Files = &'static [(&'static str, &'static [u8])];

/// Templates fournis dans le binaire.
const EMBEDDED: &[(&str, Files)] = &[
    (
        "default",
        &[(
            "template.typ",
            include_bytes!("../templates/default/template.typ"),
        )],
    ),
    (
        "rapport",
        &[
            (
                "template.typ",
                include_bytes!("../templates/rapport/template.typ"),
            ),
            (
                "one-dark.tmTheme",
                include_bytes!("../templates/rapport/one-dark.tmTheme"),
            ),
            (
                "fonts/IBMPlexSans-Regular.ttf",
                include_bytes!("../templates/rapport/fonts/IBMPlexSans-Regular.ttf"),
            ),
            (
                "fonts/IBMPlexSans-Italic.ttf",
                include_bytes!("../templates/rapport/fonts/IBMPlexSans-Italic.ttf"),
            ),
            (
                "fonts/IBMPlexSans-Bold.ttf",
                include_bytes!("../templates/rapport/fonts/IBMPlexSans-Bold.ttf"),
            ),
            (
                "fonts/IBMPlexSans-BoldItalic.ttf",
                include_bytes!("../templates/rapport/fonts/IBMPlexSans-BoldItalic.ttf"),
            ),
        ],
    ),
];

/// Template choisi pour un document.
#[derive(Debug, Clone)]
pub struct Template {
    name: String,
    /// Dossier du template ; `None` s'il est fourni dans le binaire.
    dir: Option<PathBuf>,
}

impl Default for Template {
    fn default() -> Self {
        Self {
            name: "default".to_string(),
            dir: None,
        }
    }
}

impl Template {
    /// Trouve un template par chemin de dossier ou par nom. Les noms sont
    /// cherchés dans le dossier de configuration, puis dans le binaire.
    pub fn find(spec: &str, base_dir: &Path) -> Result<Self> {
        let looks_like_path = spec.contains(['/', '\\']) || spec.starts_with('.');
        if looks_like_path {
            let dir = base_dir.join(spec);
            if !is_template(&dir) {
                bail!(
                    "template invalide : {} ne contient ni {SETTINGS} ni template.typ",
                    dir.display()
                );
            }
            let dir = dir.canonicalize()?;
            let name = dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "template".to_string());
            return Ok(Self {
                name,
                dir: Some(dir),
            });
        }
        if let Some(dir) = user_dir(spec) {
            return Ok(Self {
                name: spec.to_string(),
                dir: Some(dir),
            });
        }
        if embedded(spec).is_some() {
            return Ok(Self {
                name: spec.to_string(),
                dir: None,
            });
        }
        let names: Vec<&str> = EMBEDDED.iter().map(|(n, _)| *n).collect();
        let place = config_dir()
            .map(|d| format!(" ; dossier de recherche : {}", d.display()))
            .unwrap_or_default();
        bail!(
            "template introuvable : {spec} (templates fournis : {}{place})",
            names.join(", ")
        );
    }

    pub fn is_default(&self) -> bool {
        self.name == "default" && self.dir.is_none()
    }

    /// Chemin Typst du fichier principal. Un template sans code utilise celui
    /// de « rapport ».
    pub fn entry(&self) -> String {
        let has_code = match &self.dir {
            Some(dir) => dir.join("template.typ").is_file(),
            None => true,
        };
        let name = if has_code { &self.name } else { "rapport" };
        format!("/{VIRTUAL_DIR}/{name}/template.typ")
    }

    /// Réglages du template (`template.yaml`) et dossier auquel leurs chemins
    /// sont relatifs.
    pub fn settings(&self) -> Result<(Metadata, PathBuf)> {
        let Some(dir) = &self.dir else {
            return Ok(Default::default());
        };
        let path = dir.join(SETTINGS);
        if !path.is_file() {
            return Ok((Metadata::default(), dir.clone()));
        }
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("impossible de lire {}", path.display()))?;
        let settings = meta::parse_file(&text).with_context(|| path.display().to_string())?;
        Ok((settings, dir.clone()))
    }

    /// Crée un dossier de template prêt à personnaliser.
    pub fn create(dir: &Path) -> Result<()> {
        if dir.exists() {
            bail!("{} existe déjà", dir.display());
        }
        std::fs::create_dir_all(dir)
            .with_context(|| format!("impossible de créer {}", dir.display()))?;
        for (name, text) in STARTER {
            std::fs::write(dir.join(name), text)
                .with_context(|| format!("impossible d'écrire {name}"))?;
        }
        Ok(())
    }

    /// Lit un fichier de l'arborescence virtuelle des templates. Un template
    /// peut ainsi importer `/@templates/rapport/template.typ`.
    ///
    /// Retourne `None` si le chemin ne désigne pas un template.
    pub fn read(&self, path: &str) -> Option<std::io::Result<Cow<'static, [u8]>>> {
        let rest = path
            .trim_start_matches('/')
            .strip_prefix(VIRTUAL_DIR)?
            .strip_prefix('/')?;
        let (name, file) = rest.split_once('/')?;
        let dir = match &self.dir {
            Some(dir) if name == self.name => Some(dir.clone()),
            _ => user_dir(name),
        };
        if let Some(dir) = dir {
            return Some(std::fs::read(dir.join(file)).map(Cow::Owned));
        }
        let data = embedded(name).and_then(|files| files.iter().find(|(f, _)| *f == file));
        Some(match data {
            Some((_, bytes)) => Ok(Cow::Borrowed(*bytes)),
            None => Err(std::io::ErrorKind::NotFound.into()),
        })
    }

    /// Dossier `fonts/` du template, s'il existe sur le disque.
    pub fn font_dir(&self) -> Option<PathBuf> {
        self.dir
            .as_ref()
            .map(|d| d.join("fonts"))
            .filter(|d| d.is_dir())
    }
}

/// Polices des templates fournis dans le binaire.
pub fn embedded_fonts() -> impl Iterator<Item = &'static [u8]> {
    EMBEDDED
        .iter()
        .flat_map(|(_, files)| files.iter())
        .filter(|(name, _)| name.starts_with("fonts/"))
        .map(|(_, data)| *data)
}

fn embedded(name: &str) -> Option<Files> {
    EMBEDDED
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, files)| *files)
}

fn config_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("md2pdf").join("templates"))
}

fn user_dir(name: &str) -> Option<PathBuf> {
    let dir = config_dir()?.join(name);
    is_template(&dir).then_some(dir)
}

fn is_template(dir: &Path) -> bool {
    dir.join(SETTINGS).is_file() || dir.join("template.typ").is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_templates_are_complete() {
        for (name, _) in EMBEDDED {
            let t = Template {
                name: name.to_string(),
                dir: None,
            };
            assert!(t.read(&t.entry()).unwrap().is_ok(), "{name}");
        }
    }

    #[test]
    fn unknown_template_lists_the_available_ones() {
        let err = Template::find("inconnu", Path::new("."))
            .unwrap_err()
            .to_string();
        assert!(err.contains("rapport"), "{err}");
    }

    #[test]
    fn folder_template_serves_its_own_files() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("maison");
        std::fs::create_dir(&folder).unwrap();
        assert!(Template::find("./maison", dir.path()).is_err());
        std::fs::write(folder.join("template.typ"), "x").unwrap();
        let t = Template::find("./maison", dir.path()).unwrap();
        assert_eq!(&*t.read(&t.entry()).unwrap().unwrap(), b"x");
        assert!(t.read("/@templates/rapport/template.typ").unwrap().is_ok());
        assert!(t.read("/image.png").is_none());
    }
}
