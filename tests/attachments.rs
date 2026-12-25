//! Files attached to the PDF.

use std::path::PathBuf;
use std::process::Command;

struct Home(tempfile::TempDir);

struct Output {
    ok: bool,
    err: String,
    pdf: Vec<u8>,
}

impl Output {
    fn has(&self, text: &str) -> bool {
        self.pdf.windows(text.len()).any(|w| w == text.as_bytes())
    }
}

impl Home {
    fn new() -> Self {
        let home = Self(tempfile::tempdir().unwrap());
        std::fs::create_dir_all(home.path("docs/in")).unwrap();
        for (name, text) in [
            ("secret.txt", "TOPSECRET"),
            ("docs/data.csv", "a,b\n1,2\n"),
            ("docs/in/data.csv", "c,d\n3,4\n"),
        ] {
            std::fs::write(home.path(name), text).unwrap();
        }
        home
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn run(&self, setting: &str, args: &[&str]) -> Output {
        let md = format!("---\n{setting}\n---\n# Title\n\nText.\n");
        std::fs::write(self.path("docs/doc.md"), md).unwrap();
        let _ = std::fs::remove_file(self.path("docs/doc.pdf"));
        let out = Command::new(env!("CARGO_BIN_EXE_md2pdf"))
            .current_dir(self.0.path())
            .env("HOME", self.0.path())
            .env("APPDATA", self.0.path())
            .env_remove("XDG_CONFIG_HOME")
            .arg("docs/doc.md")
            .args(args)
            .output()
            .unwrap();
        Output {
            ok: out.status.success(),
            err: String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
            pdf: std::fs::read(self.path("docs/doc.pdf")).unwrap_or_default(),
        }
    }

    /// Checks that a setting is refused, with this message.
    fn refuses(&self, setting: &str, message: &str) {
        let out = self.run(setting, &[]);
        assert!(!out.ok && out.pdf.is_empty(), "{setting} is accepted");
        assert!(out.err.contains(message), "{setting}: {}", out.err);
        assert!(out.err.contains("attachments"), "{setting}: {}", out.err);
    }
}

#[test]
fn files_are_attached() {
    let home = Home::new();
    for setting in [
        "attachments: data.csv",
        "attachments: [data.csv]",
        "attachments: { file: data.csv }",
        "attachments: [{ file: data.csv, relationship: Data, description: Results }]",
    ] {
        for template in ["default", "report"] {
            let out = home.run(setting, &["--template", template]);
            assert!(out.ok, "{setting}: {}", out.err);
            assert_eq!(out.err, "note: attached files: data.csv\n", "{setting}");
            assert!(out.has("(data.csv)"), "{setting}: no file");
            assert!(out.has("/text#2Fcsv"), "{setting}: no type");
        }
    }
    let out = home.run(
        "attachments: [{ file: data.csv, name: results.json, relationship: Data, \
         description: The results }]",
        // The relationship is only written for the standards that have it.
        &["--pdf-standard", "a-3b"],
    );
    assert!(
        out.has("(results.json)") && !out.has("(data.csv)"),
        "{}",
        out.err
    );
    assert!(out.has("/application#2Fjson") && out.has("(The results)"));
    assert!(out.has("/AFRelationship/Data"));
    let out = home.run("attachments: false", &[]);
    assert!(out.ok && !out.has("/EmbeddedFile"), "{}", out.err);
}

#[test]
fn no_folder_of_the_computer_is_in_the_pdf() {
    let home = Home::new();
    let out = home.run("attachments: [data.csv, in/data.csv]", &[]);
    assert!(out.ok, "{}", out.err);
    // Two files with the same name have distinct ones in the PDF.
    assert!(out.has("(data.csv)") && out.has("(data-2.csv)"));
    let folder = home.0.path().file_name().unwrap().to_str().unwrap();
    assert!(!out.has(folder) && !out.has("in/data") && !out.has("@disk"));
}

#[test]
fn wrong_settings_are_explained() {
    let home = Home::new();
    home.refuses("attachments: no.csv", "file not found");
    home.refuses("attachments: ../secret.txt", "outside");
    home.refuses("attachments: [[data.csv]]", "each file is a path");
    home.refuses("attachments: true", "each file is a path");
    home.refuses("attachments: { name: a.csv }", "a group needs a `file`");
    home.refuses(
        "attachments: { file: data.csv, nam: a }",
        "unknown key \"nam\"",
    );
    home.refuses(
        "attachments: { file: data.csv, relationship: friend }",
        "unknown relationship \"friend\" (expected source, data",
    );
    for name in [
        "../a.csv",
        "a/b",
        "a\\\\b",
        "..",
        "C:a",
        "a\\u202Evsc.exe",
        "a\\u061Cb.csv",
        "a\\0b",
    ] {
        let setting = format!("attachments: {{ file: data.csv, name: \"{name}\" }}");
        home.refuses(&setting, "is not a file name");
    }
    let many = vec!["data.csv"; 101].join(", ");
    home.refuses(&format!("attachments: [{many}]"), "too many files");
}

#[test]
fn a_file_cannot_be_too_large() {
    let home = Home::new();
    let file = std::fs::File::create(home.path("docs/big.bin")).unwrap();
    file.set_len(200 * 1024 * 1024).unwrap();
    home.refuses("attachments: big.bin", "100 MB at most");
}

#[test]
fn a_name_is_never_code() {
    let home = Home::new();
    let setting = "attachments: { file: data.csv, name: 'x#panic()\u{e9}.csv', \
                   description: '\"), panic(\"' }";
    let out = home.run(setting, &[]);
    assert!(out.ok, "{}", out.err);
}

#[test]
fn some_standards_refuse_files() {
    let home = Home::new();
    let setting = "attachments: data.csv";
    for (standard, instead) in [("a-1b", "a-3b"), ("a-2a", "a-3b"), ("a-4", "a-4f")] {
        let out = home.run(setting, &["--pdf-standard", standard]);
        let expected = format!("use {instead} instead");
        assert!(!out.ok && out.err.contains(&expected), "{}", out.err);
        assert!(
            home.run("attachments: false", &["--pdf-standard", standard])
                .ok
        );
    }
    for standard in ["a-3b", "a-3a,ua-1", "a-4f", "a-4e"] {
        let out = home.run(setting, &["--pdf-standard", standard]);
        assert!(out.ok, "{standard}: {}", out.err);
    }
}
