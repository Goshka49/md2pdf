//! Files that a document can read.
//!
//! A Markdown file can come from anyone, and its PDF is meant to be shared: a
//! document only reads its own folder, the template chosen for it and the
//! folders that the user allows.

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

/// Why a file cannot be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    Missing,
    /// Outside the allowed folders. Whether it exists is not told.
    Outside,
}

/// Folders and files that can be read, by their canonical path.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Access {
    /// Folder of the document: the root of the relative paths.
    base: PathBuf,
    folders: Vec<PathBuf>,
    files: BTreeSet<PathBuf>,
}

impl Access {
    /// Access to the folder of a document, and to nothing else.
    pub fn new(base: &Path) -> Self {
        let mut access = Self {
            base: base.to_path_buf(),
            ..Self::default()
        };
        access.allow_folder(base);
        access
    }

    pub fn base(&self) -> &Path {
        &self.base
    }

    /// Adds a folder and what it holds. One that does not exist is ignored.
    pub fn allow_folder(&mut self, folder: &Path) {
        if let Ok(folder) = folder.canonicalize() {
            if folder.is_dir() && !self.folders.contains(&folder) {
                self.folders.push(folder);
            }
        }
    }

    /// Adds a file, from its canonical path.
    pub fn allow_file(&mut self, file: &Path) {
        self.files.insert(file.to_path_buf());
    }

    /// The same access, with one more folder.
    pub fn with(&self, folder: &Path) -> Self {
        let mut access = self.clone();
        access.allow_folder(folder);
        access
    }

    /// Canonical path of a file or folder that can be read. A link is followed:
    /// what counts is where it leads.
    pub fn resolve(&self, path: &Path) -> Result<PathBuf, Refusal> {
        // On Windows, looking at `\\server\share` is enough to connect to it and
        // to send the credentials of the user.
        if is_network(path) && !self.contains(path) {
            return Err(Refusal::Outside);
        }
        match path.canonicalize() {
            Ok(full) if self.contains(&full) => Ok(full),
            Err(_) if self.contains(&real_place(&normalize(path))) => Err(Refusal::Missing),
            _ => Err(Refusal::Outside),
        }
    }

    fn contains(&self, path: &Path) -> bool {
        self.files.contains(path) || self.folders.iter().any(|folder| path.starts_with(folder))
    }
}

/// Canonical place of a file that does not exist: the links of its folders are
/// followed.
fn real_place(path: &Path) -> PathBuf {
    let found = path
        .ancestors()
        .skip(1)
        .find_map(|dir| Some((dir, dir.canonicalize().ok()?)));
    match found {
        Some((dir, real)) => real.join(path.strip_prefix(dir).unwrap_or(path)),
        None => path.to_path_buf(),
    }
}

/// Path without `.` and `..`, whether it exists or not.
pub fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            part => out.push(part),
        }
    }
    out
}

/// Whether a path only goes down: no `..`, root or drive.
pub fn is_below(path: &Path) -> bool {
    path.components()
        .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
}

fn is_network(path: &Path) -> bool {
    cfg!(windows) && is_windows_network(&path.to_string_lossy())
}

/// `\\server\share` or a device, but not the long form of a disk, `\\?\C:\`.
fn is_windows_network(path: &str) -> bool {
    let path = path.replace('/', r"\");
    let Some(rest) = path.strip_prefix(r"\\") else {
        return false;
    };
    let disk = rest.strip_prefix(r"?\").map(str::as_bytes);
    !matches!(disk, Some([letter, b':', ..]) if letter.is_ascii_alphabetic())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn only_allowed_places_are_read() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for name in ["docs/in", "docs-2", "other"] {
            fs::create_dir_all(root.join(name)).unwrap();
            fs::write(root.join(name).join("a.png"), "x").unwrap();
        }
        let docs = root.join("docs");
        let mut access = Access::new(&docs);
        assert_eq!(
            access.resolve(&docs.join("in/a.png")),
            Ok(docs.join("in").join("a.png"))
        );
        assert_eq!(access.resolve(&docs.join("no.png")), Err(Refusal::Missing));
        // The same answer whether the file exists or not.
        for name in ["../other/a.png", "../other/no.png", "../docs-2/a.png"] {
            assert_eq!(
                access.resolve(&docs.join(name)),
                Err(Refusal::Outside),
                "{name}"
            );
        }
        access.allow_file(&root.join("docs-2").join("a.png"));
        assert!(access.resolve(&docs.join("../docs-2/a.png")).is_ok());
        access.allow_folder(&root.join("other"));
        assert!(access.resolve(&docs.join("../other/a.png")).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_does_not_leave_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let docs = dir.path().join("docs");
        fs::create_dir(&docs).unwrap();
        fs::write(dir.path().join("secret"), "x").unwrap();
        std::os::unix::fs::symlink("../secret", docs.join("link")).unwrap();
        let access = Access::new(&docs);
        assert_eq!(access.resolve(&docs.join("link")), Err(Refusal::Outside));
        // The folder itself can be reached through a link, as `/tmp` on macOS.
        std::os::unix::fs::symlink(&docs, dir.path().join("short")).unwrap();
        let short = dir.path().join("short");
        assert_eq!(access.resolve(&short.join("no")), Err(Refusal::Missing));
        assert_eq!(access.resolve(&short.join("link")), Err(Refusal::Outside));
    }

    #[test]
    fn network_paths_of_windows() {
        for path in [
            r"\\server\share\a.png",
            "//server/share/a.png",
            r"\/server\share",
            r"\\?\UNC\server\share",
            r"\\.\pipe\x",
        ] {
            assert!(is_windows_network(path), "{path}");
        }
        for path in [r"\\?\C:\docs\a.png", r"C:\docs", r"\docs", "a/b.png"] {
            assert!(!is_windows_network(path), "{path}");
        }
    }
}
