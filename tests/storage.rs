//! Storage folder: templates called by name, user-wide settings, completion.
//! The programs run with a home folder of their own, never the real one.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Home(tempfile::TempDir);

impl Home {
    fn new() -> Self {
        let home = Self(tempfile::tempdir().unwrap());
        std::fs::create_dir_all(home.work()).unwrap();
        std::fs::write(home.work().join("doc.md"), "# T\n\ntext\n").unwrap();
        home
    }

    /// Folder the commands run in.
    fn work(&self) -> PathBuf {
        self.0.path().join("work")
    }

    fn storage(&self) -> PathBuf {
        let folder = if cfg!(windows) {
            "roaming"
        } else if cfg!(target_os = "macos") {
            "Library/Application Support"
        } else {
            ".config"
        };
        self.0.path().join(folder).join("md2pdf")
    }

    /// Installs a template that brings only this Typst text.
    fn install(&self, name: &str, text: &str) {
        write_template(&self.storage().join("templates").join(name), text);
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_md2pdf"));
        command
            .current_dir(self.work())
            .env("HOME", self.0.path())
            .env("APPDATA", self.0.path().join("roaming"))
            .env_remove("XDG_CONFIG_HOME");
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command().args(args).output().unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        let out = self.run(args);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args:?}: {stderr}");
        String::from_utf8(out.stdout).unwrap()
    }

    fn error(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        String::from_utf8(out.stderr).unwrap()
    }

    /// Candidates offered for the last of these words.
    fn complete(&self, words: &[&str]) -> Vec<String> {
        let out = self
            .command()
            .env("MD2PDF_COMPLETE", "fish")
            .args(["--", "md2pdf"])
            .args(words)
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .map(|line| line.split('\t').next().unwrap().to_string())
            .collect()
    }
}

/// Template whose pages can be counted: one per page break in `text`.
fn write_template(dir: &Path, text: &str) {
    std::fs::create_dir_all(dir).unwrap();
    let code = format!("#let template(meta, body) = {{ [{text}]; body }}\n");
    std::fs::write(dir.join("template.typ"), code).unwrap();
}

const TWO_PAGES: &str = "a #pagebreak()";
const THREE_PAGES: &str = "a #pagebreak() b #pagebreak()";

#[test]
fn a_name_selects_the_stored_template_and_a_path_the_local_one() {
    let home = Home::new();
    home.install("reports", TWO_PAGES);
    write_template(&home.work().join("reports"), THREE_PAGES);
    let stored = home.ok(&["doc.md", "--dry-run", "-t", "reports"]);
    assert!(stored.contains("(2 page(s))"), "{stored}");
    let local = home.ok(&["doc.md", "--dry-run", "-t", "./reports"]);
    assert!(local.contains("(3 page(s))"), "{local}");
}

#[test]
fn a_stored_template_named_like_a_built_in_one_can_be_based_on_it() {
    let home = Home::new();
    let dir = home.storage().join("templates/report");
    // Settings only: the layout is the one of the built-in template.
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("template.yaml"), "cover: false\ntoc: false\n").unwrap();
    let out = home.ok(&["doc.md", "--dry-run", "-t", "report"]);
    assert!(out.contains("(1 page(s))"), "{out}");
    std::fs::write(
        dir.join("template.typ"),
        "#import \"/@templates/report/template.typ\": report\n\
         #let template(meta, body) = { [a #pagebreak()]; report(meta, body) }\n",
    )
    .unwrap();
    let out = home.ok(&["doc.md", "--dry-run", "-t", "report"]);
    assert!(out.contains("(2 page(s))"), "{out}");
}

#[test]
fn an_unknown_name_lists_the_templates_and_suggests_the_local_folder() {
    let home = Home::new();
    home.install("reports", TWO_PAGES);
    write_template(&home.work().join("brand"), TWO_PAGES);
    let err = home.error(&["doc.md", "-t", "brand"]);
    assert!(err.contains("default, report, reports"), "{err}");
    let folder = home.storage().join("templates");
    assert!(err.contains(folder.to_str().unwrap()), "{err}");
    assert!(err.contains("write ./brand"), "{err}");
    let err = home.error(&["doc.md", "-t", "other"]);
    assert!(!err.contains("./other"), "{err}");
}

#[test]
fn a_new_template_with_a_simple_name_goes_to_the_storage_folder() {
    let home = Home::new();
    let out = home.ok(&["--new-template", "brand"]);
    let dir = home.storage().join("templates").join("brand");
    assert!(dir.join("template.yaml").is_file());
    assert!(out.contains(dir.to_str().unwrap()), "{out}");
    assert!(out.contains("--template brand"), "{out}");
    assert!(!home.work().join("brand").exists());
    home.ok(&["doc.md", "--dry-run", "-t", "brand"]);
    // Never overwritten.
    assert!(home.error(&["--new-template", "brand"]).contains("exists"));

    home.ok(&["--new-template", "./local"]);
    assert!(home.work().join("local/template.yaml").is_file());
}

#[test]
fn user_wide_settings_come_after_those_of_the_folder() {
    let home = Home::new();
    write_template(&home.storage().join("mine"), TWO_PAGES);
    let settings = home.storage().join("md2pdf.yaml");
    // A path is relative to the storage folder.
    std::fs::write(&settings, "template: ./mine\n").unwrap();
    let out = home.ok(&["doc.md", "--dry-run"]);
    assert!(out.contains("(2 page(s))"), "{out}");
    // Settings of the folder without a template: both files count.
    std::fs::write(home.work().join("md2pdf.yaml"), "author: A\n").unwrap();
    let out = home.ok(&["doc.md", "--dry-run"]);
    assert!(out.contains("(2 page(s))"), "{out}");
    std::fs::write(home.work().join("md2pdf.yaml"), "template: default\n").unwrap();
    let out = home.ok(&["doc.md", "--dry-run"]);
    assert!(out.contains("(1 page(s))"), "{out}");
    std::fs::write(&settings, "a: [\n").unwrap();
    let err = home.error(&["doc.md", "--dry-run"]);
    assert!(err.contains(settings.to_str().unwrap()), "{err}");
}

#[test]
fn completion_lists_templates_then_folders_for_a_path() {
    let home = Home::new();
    assert_eq!(home.complete(&["-t", ""]), ["default", "report"]);
    home.install("reports", TWO_PAGES);
    home.install("report", TWO_PAGES);
    // Not a template.
    std::fs::create_dir_all(home.storage().join("templates/empty")).unwrap();
    std::fs::create_dir(home.work().join("resources")).unwrap();
    let all = ["default", "report", "reports"];
    assert_eq!(home.complete(&["-t", ""]), all);
    assert_eq!(home.complete(&["doc.md", "--template", "re"]), all[1..]);
    assert_eq!(
        home.complete(&["--template=re"]),
        ["--template=report", "--template=reports"]
    );
    let paths = home.complete(&["-t", "./"]);
    assert_eq!(paths.len(), 1, "{paths:?}");
    assert!(paths[0].starts_with("./resources"), "{paths:?}");
}

#[test]
fn completion_scripts_are_printed_for_every_shell() {
    let home = Home::new();
    for shell in ["bash", "elvish", "fish", "powershell", "zsh"] {
        let script = home.ok(&["--completions", shell]);
        assert!(script.contains("MD2PDF_COMPLETE"), "{shell}: {script}");
    }
    let out = home.run(&["--completions", "other"]);
    assert_eq!(out.status.code(), Some(2));
}
