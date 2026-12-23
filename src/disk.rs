//! Files of the disk in the virtual tree seen by Typst.
//!
//! Typst paths use `/` and refuse `\`, so a Windows path cannot be given as is.
//! `C:\brand\logo.png` becomes `/@disk/C:/brand/logo.png`. Folders are kept, so
//! that a `.typ` file can still name its neighbors by relative path.

use std::path::{Path, PathBuf};

/// Prefix of these files in the virtual tree.
const PREFIX: &str = "/@disk/";
/// Stands for a `\` in a file name, which is allowed outside Windows.
const BACKSLASH: &str = "\u{f05c}";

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
        let path = path.trim_start_matches('/').replace('\\', BACKSLASH);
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
        format!("/{}", rest.replace(BACKSLASH, "\\"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
        for path in ["/home/me/logo.png", r"/tmp/a\b 100%.png"] {
            assert_eq!(there_and_back(path, false).1, path);
        }
        assert_eq!(to_real("/images/logo.png", false), None);
    }
}
