//! Templates: folders holding settings (`template.yaml`) or code
//! (`template.typ`), and their assets.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use crate::access::{is_below, Access, Refusal};
use crate::meta::{self, Metadata};
use crate::{disk, storage};

/// Prefix of templates in the virtual file tree seen by Typst.
const VIRTUAL_DIR: &str = "@templates";

/// Settings of a template written without code, applied to the `report`
/// template.
pub const SETTINGS: &str = "template.yaml";

/// Folder of the fonts of a template.
const FONTS: &str = "fonts";

/// Starter template created by `--new-template`.
const STARTER: &[(&str, &str)] = &[
    (SETTINGS, include_str!("../templates/starter/template.yaml")),
    ("cover.md", include_str!("../templates/starter/cover.md")),
    (
        "last-page.md",
        include_str!("../templates/starter/last-page.md"),
    ),
];

/// Typst code of the formulas, in the virtual file tree. No template can take
/// its place.
const MATH: (&str, &[u8]) = (
    "@md2pdf/math.typ",
    include_bytes!("../templates/math/math.typ"),
);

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
                "common.typ",
                include_bytes!("../templates/report/common.typ"),
            ),
            (
                "elements.typ",
                include_bytes!("../templates/report/elements.typ"),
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
    /// What a template given by its path can read. `None` for one of the storage
    /// folder: its files can be links, as some package managers make them.
    access: Option<Access>,
}

impl Default for Template {
    fn default() -> Self {
        Self {
            name: "default".to_string(),
            dir: None,
            access: None,
        }
    }
}

impl Template {
    /// Finds a template by folder path or by name. Names are looked up in the
    /// storage folder, then in the binary. `limit` is where the folder must be,
    /// `None` when the user is the one who gives the path.
    pub fn find(spec: &str, base_dir: &Path, limit: Option<&Access>) -> Result<Self> {
        if is_path(spec) {
            let dir = base_dir.join(spec);
            let dir = match limit.map(|access| access.resolve(&dir)) {
                Some(Err(Refusal::Outside)) => bail!("template: {}", outside(&dir)),
                Some(Ok(found)) => found,
                _ => dir,
            };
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
            let access = Some(Access::new(&dir));
            return Ok(Self {
                access,
                ..Self::in_folder(&name, dir)
            });
        }
        if let Some(dir) = stored(spec) {
            return Ok(Self::in_folder(spec, dir));
        }
        if embedded(spec).is_some() {
            return Ok(Self {
                name: spec.to_string(),
                dir: None,
                access: None,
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
            access: None,
        }
    }

    /// Template folder; `None` if it ships in the binary.
    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    /// Whether it comes from the storage folder.
    pub fn is_stored(&self) -> bool {
        self.dir.is_some() && self.access.is_none()
    }

    /// Adds the folders allowed by the user.
    pub fn allow(&mut self, folders: &[PathBuf]) {
        if let Some(access) = &mut self.access {
            folders.iter().for_each(|f| access.allow_folder(f));
        }
    }

    pub fn is_default(&self) -> bool {
        self.name == "default" && self.dir.is_none()
    }

    /// Whether it brings its own Typst code, unlike the built-in templates and
    /// those made of settings.
    pub fn has_code(&self) -> bool {
        matches!(&self.dir, Some(dir) if dir.join("template.typ").is_file())
    }

    /// Typst path of the main file. A template without code uses the one from
    /// `report`.
    pub fn entry(&self) -> String {
        let name = if self.has_code() || self.dir.is_none() {
            &self.name
        } else {
            "report"
        };
        format!("/{VIRTUAL_DIR}/{name}/template.typ")
    }

    /// Template settings (`template.yaml`) and the folder their paths are
    /// relative to.
    pub fn settings(&self) -> Result<(Metadata, PathBuf)> {
        let Some(dir) = &self.dir else {
            return Ok(Default::default());
        };
        let path = dir.join(SETTINGS);
        if let Some(access) = &self.access {
            check_links(&path, access, &mut BTreeSet::new())?;
            // Typst searches all the folder for fonts, without `read`.
            check_links(&dir.join(FONTS), access, &mut BTreeSet::new())?;
        }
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
    /// The code of the formulas is read here too. Returns `None` if the path is
    /// none of these.
    pub fn read(&self, path: &str) -> Option<std::io::Result<Cow<'static, [u8]>>> {
        let path = path.trim_start_matches('/');
        if path == MATH.0 {
            return Some(Ok(Cow::Borrowed(MATH.1)));
        }
        let rest = path.strip_prefix(VIRTUAL_DIR)?.strip_prefix('/')?;
        let (name, file) = rest.split_once('/')?;
        let (dir, access) = match &self.dir {
            Some(dir) if name == self.name => (Some(dir.clone()), self.access.as_ref()),
            _ if embedded(name).is_some() => (None, None),
            _ => (stored(name), None),
        };
        if let Some(dir) = dir {
            let path = dir.join(file);
            let path = match access {
                _ if !is_below(Path::new(file)) => Err(Refusal::Outside),
                Some(access) => access.resolve(&path),
                None => Ok(path),
            };
            let data = path.map_err(|refusal| match refusal {
                Refusal::Missing => std::io::ErrorKind::NotFound.into(),
                Refusal::Outside => std::io::ErrorKind::PermissionDenied.into(),
            });
            return Some(data.and_then(|path| disk::read(&path)).map(Cow::Owned));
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
            .map(|d| d.join(FONTS))
            .filter(|d| d.is_dir())
    }
}

/// Refuses a file or a folder, or what it holds, if a link leads out of what a
/// template can read. `seen` holds the folders already checked: a link can go
/// round in circles.
fn check_links(path: &Path, access: &Access, seen: &mut BTreeSet<PathBuf>) -> Result<()> {
    let real = match access.resolve(path) {
        Ok(real) => real,
        Err(Refusal::Missing) => return Ok(()),
        Err(Refusal::Outside) => bail!("template: {}", outside(path)),
    };
    if !seen.insert(real.clone()) {
        return Ok(());
    }
    for entry in std::fs::read_dir(real).into_iter().flatten().flatten() {
        check_links(&entry.path(), access, seen)?;
    }
    Ok(())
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

/// Error message for a path that a document or a template cannot use.
pub fn outside(path: &Path) -> String {
    let path = crate::access::normalize(path);
    let folder = path.parent().unwrap_or(&path).display().to_string();
    format!(
        "{} is outside the folder of the file that names it: to accept it, add --allow \"{folder}\"",
        path.display()
    )
}

/// Folder of a template of the storage folder.
fn stored(name: &str) -> Option<PathBuf> {
    if !is_below(Path::new(name)) {
        return None;
    }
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
                ..Template::default()
            };
            assert!(t.read(&t.entry()).unwrap().is_ok(), "{name}");
        }
    }

    #[test]
    fn unknown_template_lists_the_available_ones() {
        let err = Template::find("unknown", Path::new("."), None)
            .unwrap_err()
            .to_string();
        assert!(err.contains("report"), "{err}");
    }

    #[test]
    fn folder_template_serves_its_own_files() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("house");
        std::fs::create_dir(&folder).unwrap();
        assert!(Template::find("./house", dir.path(), None).is_err());
        std::fs::write(folder.join("template.typ"), "x").unwrap();
        let t = Template::find("./house", dir.path(), None).unwrap();
        assert_eq!(&*t.read(&t.entry()).unwrap().unwrap(), b"x");
        assert!(t.read("/@templates/report/template.typ").unwrap().is_ok());
        assert!(t.read("/@md2pdf/math.typ").unwrap().is_ok());
        assert!(t.read("/image.png").is_none());
    }
}
