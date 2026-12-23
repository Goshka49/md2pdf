//! Templates: folders holding settings (`template.yaml`) or code
//! (`template.typ`), and their assets.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use crate::meta::{self, Metadata};
use crate::storage;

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
    /// Name in the virtual file tree.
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
    /// storage folder, then in the binary.
    pub fn find(spec: &str, base_dir: &Path) -> Result<Self> {
        if is_path(spec) {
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
            return Ok(Self::in_folder(&name, dir));
        }
        if let Some(dir) = stored(spec) {
            return Ok(Self::in_folder(spec, dir));
        }
        if embedded(spec).is_some() {
            return Ok(Self {
                name: spec.to_string(),
                dir: None,
            });
        }
        let names: Vec<String> = available().into_iter().map(|(name, _)| name).collect();
        let place = storage::place(FOLDER)
            .map(|d| format!("; storage folder: {}", d.display()))
            .unwrap_or_default();
        let hint = if !spec.is_empty() && is_template(&base_dir.join(spec)) {
            format!("\nto use the folder of this name, write ./{spec}")
        } else {
            String::new()
        };
        bail!(
            "template not found: {spec} (available templates: {}{place}){hint}",
            names.join(", ")
        );
    }

    /// Template read from a folder. The names of the built-in templates stay
    /// theirs in the virtual tree, so that a template of the same name can be
    /// based on them.
    fn in_folder(name: &str, dir: PathBuf) -> Self {
        let name = match embedded(name) {
            Some(_) => format!("custom-{name}"),
            None => name.to_string(),
        };
        Self {
            name,
            dir: Some(dir),
        }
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
            _ if embedded(name).is_some() => None,
            _ => stored(name),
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

/// Templates of the storage folder.
const FOLDER: &str = "templates";

/// Tells a path from the name of a template.
pub fn is_path(spec: &str) -> bool {
    spec.contains(['/', '\\']) || spec.starts_with('.')
}

/// Where `--new-template` creates a template: the storage folder for a name.
pub fn new_folder(spec: &Path) -> Result<PathBuf> {
    match spec.to_str() {
        Some(name) if !is_path(name) => storage::place(Path::new(FOLDER).join(name))
            .context("no storage folder for this user: give a path, such as ./my-template"),
        _ => Ok(spec.to_path_buf()),
    }
}

/// Names that can be given to `--template`, sorted, and where they come from.
/// A stored template hides the built-in one of the same name.
pub fn available() -> Vec<(String, &'static str)> {
    let mut found: BTreeMap<String, &str> = EMBEDDED
        .iter()
        .map(|(name, _)| (name.to_string(), "built-in template"))
        .collect();
    let entries = storage::places(FOLDER)
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .flatten()
        .flatten();
    for entry in entries {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !is_path(&name) && is_template(&entry.path()) {
            found.insert(name, "your template");
        }
    }
    found.into_iter().collect()
}

/// Folder of a template of the storage folder.
fn stored(name: &str) -> Option<PathBuf> {
    storage::places(Path::new(FOLDER).join(name)).find(|dir| is_template(dir))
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
