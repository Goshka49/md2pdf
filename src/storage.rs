//! Storage folder of the application: templates called by name and user-wide
//! settings, at the standard place of each system.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

const APP: &str = "md2pdf";

/// Storage folders, the main one first: the only one that is written to.
fn folders() -> Vec<PathBuf> {
    folders_for(std::env::consts::OS, |name| std::env::var_os(name))
}

fn folders_for(os: &str, env: impl Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    // A relative path would depend on the current folder: it is ignored, as the
    // XDG specification asks.
    let var = |name| env(name).map(PathBuf::from).filter(|p| p.has_root());
    let home = |folder| var("HOME").map(|home| home.join(folder));
    let xdg = || var("XDG_CONFIG_HOME").or_else(|| home(".config"));
    let bases = match os {
        "windows" => vec![var("APPDATA")],
        "macos" => vec![home("Library/Application Support"), xdg()],
        _ => vec![xdg()],
    };
    bases.into_iter().flatten().map(|b| b.join(APP)).collect()
}

/// Path of a new file or folder, in the main storage folder.
pub fn place(name: impl AsRef<Path>) -> Option<PathBuf> {
    folders().first().map(|dir| dir.join(name))
}

/// The same path in each storage folder, whether it exists or not.
pub fn places(name: impl AsRef<Path>) -> impl Iterator<Item = PathBuf> {
    folders().into_iter().map(move |dir| dir.join(&name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folders(os: &str, vars: &[(&str, &str)]) -> Vec<PathBuf> {
        folders_for(os, |name| {
            let var = vars.iter().find(|(n, _)| *n == name);
            var.map(|(_, value)| value.into())
        })
    }

    fn paths(list: &[&str]) -> Vec<PathBuf> {
        list.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn each_system_has_its_standard_folder() {
        let home = ("HOME", "/home/a");
        assert_eq!(
            folders("linux", &[home]),
            paths(&["/home/a/.config/md2pdf"])
        );
        assert_eq!(
            folders("macos", &[home]),
            paths(&[
                "/home/a/Library/Application Support/md2pdf",
                "/home/a/.config/md2pdf"
            ])
        );
        assert_eq!(
            folders("windows", &[home, ("APPDATA", "/Roaming")]),
            paths(&["/Roaming/md2pdf"])
        );
        assert!(folders("linux", &[]).is_empty());
    }

    #[test]
    fn xdg_folder_is_used_when_absolute() {
        let home = ("HOME", "/home/a");
        assert_eq!(
            folders("linux", &[home, ("XDG_CONFIG_HOME", "/conf")]),
            paths(&["/conf/md2pdf"])
        );
        for ignored in ["", "conf"] {
            assert_eq!(
                folders("linux", &[home, ("XDG_CONFIG_HOME", ignored)]),
                paths(&["/home/a/.config/md2pdf"])
            );
        }
    }
}
