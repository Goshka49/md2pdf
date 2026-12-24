//! Writing of a PDF that a reader can have open.

use std::fs::{File, Metadata, OpenOptions};
use std::io::{ErrorKind, Result, Write};
use std::path::{Path, PathBuf};

/// Replaces a file in one step: a reader sees the old content or the new one,
/// never a half of it, and a failure leaves the old one. What cannot be replaced
/// without losing something (a device, a file with several names) is written in
/// place, as `std::fs::write` does.
pub fn replace(path: &Path, data: &[u8]) -> Result<()> {
    // A link stays a link: the file it leads to is replaced.
    let target = match path.canonicalize() {
        Ok(target) => target,
        Err(_) if path.is_symlink() => return std::fs::write(path, data),
        Err(_) => path.to_path_buf(),
    };
    let old = target.metadata().ok();
    if old.as_ref().is_some_and(|old| !is_plain(old)) {
        return std::fs::write(path, data);
    }
    // A folder can refuse a new file and accept a change of the old one.
    let Some((temporary, file)) = create_beside(&target) else {
        return std::fs::write(path, data);
    };
    let done = fill(file, old.as_ref(), data).and_then(|same_owner| {
        if same_owner {
            std::fs::rename(&temporary, &target)
        } else {
            std::fs::write(path, data)
        }
    });
    // Nothing is left to remove after a rename.
    let _ = std::fs::remove_file(&temporary);
    done
}

/// Writes the new file, with the permissions of the old one. Tells whether they
/// have the same owner, which a replacement would change.
fn fill(mut file: File, old: Option<&Metadata>, data: &[u8]) -> Result<bool> {
    if let Some(old) = old {
        if !same_owner(old, &file.metadata()?) {
            return Ok(false);
        }
        file.set_permissions(old.permissions())?;
    }
    file.write_all(data)?;
    file.flush()?;
    Ok(true)
}

/// New hidden file in the same folder, so that the rename stays on one disk.
fn create_beside(target: &Path) -> Option<(PathBuf, File)> {
    let name = target.file_name()?.to_string_lossy();
    let id = std::process::id();
    (0..10).find_map(|n| {
        let path = target.with_file_name(format!(".{name}.{id}-{n}.tmp"));
        // An existing file, or a link, is never followed.
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => Some(Some((path, file))),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => None,
            Err(_) => Some(None),
        }
    })?
}

/// An ordinary file with one name, that can be written. Writing in place gives
/// the right error for a file that is protected.
fn is_plain(file: &Metadata) -> bool {
    #[cfg(unix)]
    if std::os::unix::fs::MetadataExt::nlink(file) > 1 {
        return false;
    }
    file.is_file() && !file.permissions().readonly()
}

#[cfg(unix)]
fn same_owner(a: &Metadata, b: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    (a.uid(), a.gid()) == (b.uid(), b.gid())
}

#[cfg(not(unix))]
fn same_owner(_: &Metadata, _: &Metadata) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_file_is_created_then_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.pdf");
        replace(&path, b"one").unwrap();
        replace(&path, b"two").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two");
        assert_eq!(names(dir.path()), ["a.pdf"]);
        assert!(replace(&dir.path().join("no/a.pdf"), b"x").is_err());
    }

    #[test]
    fn a_failure_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("a.pdf")).unwrap();
        assert!(replace(&dir.path().join("a.pdf"), b"x").is_err());
        assert_eq!(names(dir.path()), ["a.pdf"]);
    }

    #[cfg(unix)]
    #[test]
    fn links_permissions_and_names_are_kept() {
        use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        fs::write(at("real.pdf"), "old").unwrap();
        fs::set_permissions(at("real.pdf"), fs::Permissions::from_mode(0o640)).unwrap();
        symlink("real.pdf", at("link.pdf")).unwrap();
        replace(&at("link.pdf"), b"new").unwrap();
        assert!(at("link.pdf").is_symlink());
        assert_eq!(fs::read(at("real.pdf")).unwrap(), b"new");
        assert_eq!(at("real.pdf").metadata().unwrap().mode() & 0o777, 0o640);
        // A link to a file that does not exist yet.
        symlink("later.pdf", at("early.pdf")).unwrap();
        replace(&at("early.pdf"), b"new").unwrap();
        assert!(at("early.pdf").is_symlink() && at("later.pdf").is_file());
        // Two names of one file.
        fs::hard_link(at("real.pdf"), at("twin.pdf")).unwrap();
        replace(&at("twin.pdf"), b"both").unwrap();
        assert_eq!(fs::read(at("real.pdf")).unwrap(), b"both");
        // A device is not replaced by a file.
        replace(Path::new("/dev/null"), b"x").unwrap();
        assert!(!Path::new("/dev/null").is_file());
        assert!(names(dir.path()).iter().all(|name| !name.ends_with("tmp")));
    }
}
