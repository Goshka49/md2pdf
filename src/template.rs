//! Templates: folders holding settings (`template.yaml`) or code
//! (`template.typ`), and their assets.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use crate::meta::{self, Metadata};

/// Prefix of templates in the virtual file tree seen by Typst.
const VIRTUAL_DIR: &str = "@templates";

/// Settings of a template written without code, applied to the `report`
/// template.
pub const SETTINGS: &str = "template.yaml";

/// Starter template created by `--new-template`.
const STARTER: &[(&str, &str)] = &[
    (SETTINGS, include_str!("../templates/starter/template.yaml")),
    ("cover.md", include_str!("../templates/starter/cover.md")),
    (
        "last-page.md",
        include_str!("../templates/starter/last-page.md"),
    ),
];

type Files = &'static [(&'static str, &'static [u8])];

/// Templates shipped in the binary.
const EMBEDDED: &[(&str, Files)] = &[
    (
        "default",
        &[(
            "template.typ",
            include_bytes!("../templates/default/template.typ"),
        )],
    ),
    (
        "report",
        &[
            (
                "template.typ",
                include_bytes!("../templates/report/template.typ"),
            ),
            (
                "office.typ",
                include_bytes!("../templates/report/office.typ"),
            ),
            (
                "labels.yaml",
                include_bytes!("../templates/report/labels.yaml"),
            ),
            (
                "one-dark.tmTheme",
                include_bytes!("../templates/report/one-dark.tmTheme"),
            ),
            (
                "fonts/IBMPlexSans-Regular.ttf",
                include_bytes!("../templates/report/fonts/IBMPlexSans-Regular.ttf"),
            ),
            (
                "fonts/IBMPlexSans-Italic.ttf",
                include_bytes!("../templates/report/fonts/IBMPlexSans-Italic.ttf"),
            ),
            (
                "fonts/IBMPlexSans-Bold.ttf",
                include_bytes!("../templates/report/fonts/IBMPlexSans-Bold.ttf"),
            ),
            (
                "fonts/IBMPlexSans-BoldItalic.ttf",
                include_bytes!("../templates/report/fonts/IBMPlexSans-BoldItalic.ttf"),
            ),
        ],
    ),
];

/// Template chosen for a document.
#[derive(Debug, Clone)]
pub struct Template {
    name: String,
    /// Template folder; `None` if it ships in the binary.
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
    /// Finds a template by folder path or by name. Names are looked up in the
    /// configuration folder, then in the binary.
    pub fn find(spec: &str, base_dir: &Path) -> Result<Self> {
        let looks_like_path = spec.contains(['/', '\\']) || spec.starts_with('.');
        if looks_like_path {
            let dir = base_dir.join(spec);
            if !is_template(&dir) {
                bail!(
                    "invalid template: {} contains neither {SETTINGS} nor template.typ",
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
            .map(|d| format!("; search folder: {}", d.display()))
            .unwrap_or_default();
        bail!(
            "template not found: {spec} (built-in templates: {}{place})",
            names.join(", ")
        );
    }

    pub fn is_default(&self) -> bool {
        self.name == "default" && self.dir.is_none()
    }

    /// Typst path of the main file. A template without code uses the one from
    /// `report`.
    pub fn entry(&self) -> String {
        let has_code = match &self.dir {
            Some(dir) => dir.join("template.typ").is_file(),
            None => true,
        };
        let name = if has_code { &self.name } else { "report" };
        format!("/{VIRTUAL_DIR}/{name}/template.typ")
    }

    /// Template settings (`template.yaml`) and the folder their paths are
    /// relative to.
    pub fn settings(&self) -> Result<(Metadata, PathBuf)> {
        let Some(dir) = &self.dir else {
            return Ok(Default::default());
        };
        let path = dir.join(SETTINGS);
        if !path.is_file() {
            return Ok((Metadata::default(), dir.clone()));
        }
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("cannot read {}", path.display()))?;
        let settings = meta::parse_file(&text).with_context(|| path.display().to_string())?;
        Ok((settings, dir.clone()))
    }

    /// Creates a template folder ready to customize.
    pub fn create(dir: &Path) -> Result<()> {
        if dir.exists() {
            bail!("{} already exists", dir.display());
        }
        std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
        for (name, text) in STARTER {
            std::fs::write(dir.join(name), text).with_context(|| format!("cannot write {name}"))?;
        }
        Ok(())
    }

    /// Reads a file from the virtual template tree, so that a template can
    /// import `/@templates/report/template.typ`.
    ///
    /// Returns `None` if the path is not a template path.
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

    /// `fonts/` folder of the template, if it exists on disk.
    pub fn font_dir(&self) -> Option<PathBuf> {
        self.dir
            .as_ref()
            .map(|d| d.join("fonts"))
            .filter(|d| d.is_dir())
    }
}

/// Fonts of the templates shipped in the binary.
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
        let err = Template::find("unknown", Path::new("."))
            .unwrap_err()
            .to_string();
        assert!(err.contains("report"), "{err}");
    }

    #[test]
    fn folder_template_serves_its_own_files() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("house");
        std::fs::create_dir(&folder).unwrap();
        assert!(Template::find("./house", dir.path()).is_err());
        std::fs::write(folder.join("template.typ"), "x").unwrap();
        let t = Template::find("./house", dir.path()).unwrap();
        assert_eq!(&*t.read(&t.entry()).unwrap().unwrap(), b"x");
        assert!(t.read("/@templates/report/template.typ").unwrap().is_ok());
        assert!(t.read("/image.png").is_none());
    }
}
