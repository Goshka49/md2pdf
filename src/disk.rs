//! Files of the disk: names of the command line, and the virtual tree seen by
//! Typst.
//!
//! Typst paths use `/` and refuse `\`, so a Windows path cannot be given as is.
//! `C:\brand\logo.png` becomes `/@disk/C:/brand/logo.png`. Folders are kept, so
//! that a `.typ` file can still name its neighbors by relative path.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

/// Prefix of these files in the virtual tree.
const PREFIX: &str = "/@disk/";
/// Starts what stands for a `\` in a file name, which is allowed outside Windows,
/// and for this character itself.
const MARK: &str = "\u{f05c}";
const BACKSLASH: &str = "\u{f05c}b";
const MARK_ITSELF: &str = "\u{f05c}m";

/// Virtual path of a file, from its canonical path.
pub fn virtual_path(path: &Path) -> String {
    to_virtual(&path.to_string_lossy(), cfg!(windows))
}

/// Path on disk of a virtual path, `None` if it is not one of these files.
pub fn real_path(path: &str) -> Option<PathBuf> {
    to_real(path, cfg!(windows)).map(PathBuf::from)
}

fn to_virtual(path: &str, windows: bool) -> String {
    if !windows {
        let path = path.trim_start_matches('/');
        let path = path.replace(MARK, MARK_ITSELF).replace('\\', BACKSLASH);
        return format!("{PREFIX}{path}");
    }
    // `canonicalize` gives `\\?\C:\…`, or `\\?\UNC\server\…` for a network path.
    let path = match path.strip_prefix(r"\\?\") {
        Some(rest) => rest.to_string(),
        None => match path.strip_prefix(r"\\") {
            Some(share) => format!(r"UNC\{share}"),
            None => path.to_string(),
        },
    };
    format!("{PREFIX}{}", path.replace('\\', "/"))
}

fn to_real(path: &str, windows: bool) -> Option<String> {
    let rest = path.strip_prefix(PREFIX)?;
    Some(if windows {
        format!(r"\\?\{}", rest.replace('/', r"\"))
    } else {
        let rest = rest.replace(BACKSLASH, "\\").replace(MARK_ITSELF, MARK);
        format!("/{rest}")
    })
}

/// Content of a file that a document names. A pipe would block the program for
/// ever, and a device may have no end.
pub fn read(path: &Path) -> std::io::Result<Vec<u8>> {
    let kind = path.metadata()?.file_type();
    // Reading a folder gives the error of the system.
    if kind.is_file() || kind.is_dir() {
        return std::fs::read(path);
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        "not an ordinary file",
    ))
}

/// Path that is the same for all the ways to write the place of a file, which may
/// not exist yet.
pub fn identity(path: &Path) -> PathBuf {
    let new_file = || {
        let folder = match path.parent() {
            Some(dir) if !dir.as_os_str().is_empty() => dir,
            _ => Path::new("."),
        };
        Some(folder.canonicalize().ok()?.join(path.file_name()?))
    };
    let real = path.canonicalize().ok().or_else(new_file);
    let real = real.unwrap_or_else(|| path.to_path_buf());
    // These systems do not tell `a.pdf` from `A.pdf`.
    if cfg!(any(windows, target_os = "macos")) {
        return real.to_string_lossy().to_lowercase().into();
    }
    real
}

/// Whether the name of a file holds `*` or `?`.
pub fn is_pattern(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.to_string_lossy().contains(['*', '?']))
}

/// Files that a pattern such as `docs/*.md` names, in the order of their names.
/// Most shells do this themselves, but not those of Windows.
pub fn expand(pattern: &Path) -> Result<Vec<PathBuf>> {
    let folder = pattern.parent().unwrap_or(Path::new(""));
    let name = pattern.file_name().unwrap_or_default().to_string_lossy();
    let place = if folder.as_os_str().is_empty() {
        Path::new(".")
    } else {
        folder
    };
    let entries =
        std::fs::read_dir(place).with_context(|| format!("cannot read {}", place.display()))?;
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| matches(&name, &entry.file_name().to_string_lossy()))
        .map(|entry| folder.join(entry.file_name()))
        .filter(|path| path.is_file())
        .collect();
    if files.is_empty() {
        bail!("no file matches {}", pattern.display());
    }
    files.sort();
    Ok(files)
}

/// Whether a name follows a pattern: `*` is any text, `?` any character. Case
/// does not count, as on Windows.
fn matches(pattern: &str, name: &str) -> bool {
    let pattern: Vec<char> = pattern.to_lowercase().chars().collect();
    let name: Vec<char> = name.to_lowercase().chars().collect();
    let (mut p, mut n) = (0, 0);
    // Place after the last `*`, and start of the text that follows it.
    let mut retry = None;
    while n < name.len() {
        if pattern.get(p) == Some(&'*') {
            p += 1;
            retry = Some((p, n));
        } else if pattern.get(p).is_some_and(|c| *c == '?' || *c == name[n]) {
            p += 1;
            n += 1;
        } else if let Some((after, start)) = retry {
            // The `*` takes one more character.
            p = after;
            n = start + 1;
            retry = Some((after, n));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_name_files() {
        for (pattern, name) in [
            ("*.md", "a.md"),
            ("*.md", "A.MD"),
            ("*.md", "a.md.md"),
            ("*", "a"),
            ("?.md", "é.md"),
            ("a*b*c", "aXbXbc"),
            ("a*", "a"),
        ] {
            assert!(matches(pattern, name), "{pattern} {name}");
        }
        for (pattern, name) in [
            ("*.md", "a.mdx"),
            ("*.md", "md"),
            ("?.md", ".md"),
            ("a?", "a"),
            ("a*b", "abc"),
        ] {
            assert!(!matches(pattern, name), "{pattern} {name}");
        }
        // Without trying all the ways to share the text.
        assert!(!matches(&"*a".repeat(50), &"a".repeat(49)));
    }

    #[test]
    fn a_pattern_gives_the_files_of_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["b.md", "a.md", "c.txt"] {
            std::fs::write(dir.path().join(name), "").unwrap();
        }
        std::fs::create_dir(dir.path().join("folder.md")).unwrap();
        let pattern = dir.path().join("*.md");
        assert!(is_pattern(&pattern) && !is_pattern(dir.path()));
        let expected = ["a.md", "b.md"].map(|name| dir.path().join(name));
        assert_eq!(expand(&pattern).unwrap(), expected);
        let err = expand(&dir.path().join("*.odt")).unwrap_err().to_string();
        assert!(err.contains("no file matches"), "{err}");
        // The names stay as short as the pattern.
        assert!(expand(Path::new("Cargo.*"))
            .unwrap()
            .contains(&"Cargo.toml".into()));
    }

    #[test]
    fn a_new_file_has_one_identity() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        let new = |name: &str| identity(&dir.path().join(name));
        assert_eq!(new("a.pdf"), new("sub/../a.pdf"));
        assert_ne!(new("a.pdf"), new("sub/a.pdf"));
        let before = new("a.pdf");
        std::fs::write(dir.path().join("a.pdf"), "").unwrap();
        assert_eq!(new("a.pdf"), before);
    }

    fn there_and_back(path: &str, windows: bool) -> (String, String) {
        let virt = to_virtual(path, windows);
        assert!(!virt.contains('\\'), "{virt}");
        let real = to_real(&virt, windows).unwrap();
        (virt, real)
    }

    #[test]
    fn windows_paths() {
        let (virt, real) = there_and_back(r"\\?\C:\my brand\logo.png", true);
        assert_eq!(virt, "/@disk/C:/my brand/logo.png");
        assert_eq!(real, r"\\?\C:\my brand\logo.png");
        let (_, real) = there_and_back(r"C:\brand\logo.png", true);
        assert_eq!(real, r"\\?\C:\brand\logo.png");
        let (virt, real) = there_and_back(r"\\?\UNC\server\share\logo.png", true);
        assert_eq!(virt, "/@disk/UNC/server/share/logo.png");
        assert_eq!(real, r"\\?\UNC\server\share\logo.png");
        let (_, real) = there_and_back(r"\\server\share\logo.png", true);
        assert_eq!(real, r"\\?\UNC\server\share\logo.png");
    }

    #[test]
    fn unix_paths() {
        for path in [
            "/home/me/logo.png",
            r"/tmp/a\b 100%.png",
            // The character that stands for `\`, which a name can hold too.
            "/tmp/\u{f05c}/a\u{f05c}b\\b\\\\m\u{f05c}m.png",
        ] {
            assert_eq!(there_and_back(path, false).1, path);
        }
        assert_eq!(to_real("/images/logo.png", false), None);
    }
}
