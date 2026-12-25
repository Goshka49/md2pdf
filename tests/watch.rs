//! `--watch`: the program runs, and its messages tell when a PDF is written.

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

/// Far more than needed: only a failure takes that long.
const LONG: Duration = Duration::from_secs(120);

struct Folder(tempfile::TempDir);

/// Program that is stopped at the end of the test.
struct Watch {
    child: Child,
    messages: Receiver<String>,
}

impl Folder {
    fn new(files: &[(&str, &str)]) -> Self {
        let folder = Self(tempfile::tempdir().unwrap());
        files
            .iter()
            .for_each(|(name, text)| folder.write(name, text));
        folder
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_md2pdf"));
        command
            .current_dir(self.0.path())
            .env("HOME", self.path("home"))
            .env("APPDATA", self.path("home"))
            .env_remove("XDG_CONFIG_HOME")
            .args(args)
            .arg("--watch")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        command
    }

    /// Starts the program, and waits for the end of the first conversions.
    fn watch(&self, args: &[&str]) -> Watch {
        let mut child = self.command(args).spawn().unwrap();
        let lines = BufReader::new(child.stderr.take().unwrap()).lines();
        let (sender, messages) = channel();
        std::thread::spawn(move || {
            for line in lines.map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let watch = Watch { child, messages };
        watch.wait("(Ctrl+C to stop)");
        watch
    }

    fn pdf(&self, name: &str) -> Vec<u8> {
        let data = fs::read(self.path(name)).unwrap();
        assert!(data.starts_with(b"%PDF-") && data.trim_ascii_end().ends_with(b"%%EOF"));
        data
    }
}

impl Watch {
    /// Waits for a message, and returns those before it.
    fn wait(&self, expected: &str) -> Vec<String> {
        let end = Instant::now() + LONG;
        let mut before = Vec::new();
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match self.messages.recv_timeout(left) {
                Ok(line) if line.contains(expected) => return before,
                Ok(line) => before.push(line),
                Err(_) => panic!("no message {expected:?} after {before:#?}"),
            }
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn a_change_makes_a_new_pdf() {
    let folder = Folder::new(&[("a.md", "# One\n")]);
    let watch = folder.watch(&["a.md"]);
    let first = folder.pdf("a.pdf");
    folder.write("a.md", "# One\n\nAnd two.\n");
    assert_eq!(watch.wait("a.pdf written ("), [""; 0]);
    assert_ne!(folder.pdf("a.pdf"), first);
    // As some editors save: the file is replaced by another one.
    folder.write("new", "# Three, longer\n");
    fs::rename(folder.path("new"), folder.path("a.md")).unwrap();
    watch.wait("a.pdf written (");
    let names = fs::read_dir(folder.0.path()).unwrap();
    let hidden = |name: &std::ffi::OsString| name.to_string_lossy().starts_with('.');
    let left = names.map(|e| e.unwrap().file_name()).find(hidden);
    assert_eq!(left, None);
}

#[test]
fn an_error_keeps_the_last_pdf() {
    let folder = Folder::new(&[("a.md", "Text\n")]);
    let watch = folder.watch(&["a.md"]);
    let good = folder.pdf("a.pdf");
    folder.write("a.md", "---\ntemplate: ./house\n---\nText\n");
    watch.wait("error: ");
    assert_eq!(folder.pdf("a.pdf"), good);
    // The template that was missing.
    folder.write("house/template.yaml", "footer: House\n");
    watch.wait("a.pdf written (");
    assert_ne!(folder.pdf("a.pdf"), good);
}

#[test]
fn all_that_the_pdf_shows_is_watched() {
    let svg = |color: &str, more: &str| {
        format!(
            "<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'>\
             <rect width='9' height='9' fill='{color}'/>{more}</svg>"
        )
    };
    let text = "---\ntemplate: report\ncover: pages/cover.md\n---\n![](late.svg)\n";
    let folder = Folder::new(&[
        ("a.md", text),
        ("pages/cover.md", "Cover\n"),
        ("style.typ", "#set text(size: 11pt)\n"),
    ]);
    let watch = folder.watch(&["a.md", "-s", "style.typ"]);
    let written = "a.pdf written (";
    // Missing until now.
    folder.write("late.svg", &svg("red", ""));
    assert_eq!(watch.wait(written), [""; 0], "the image was not found");
    folder.write(
        "late.svg",
        &svg("blue", "<image href='in.png' width='5' height='5'/>"),
    );
    watch.wait(written);
    // An image that another one shows.
    fs::copy("tests/fixtures/1x1.png", folder.path("in.png")).unwrap();
    assert_eq!(watch.wait(written), [""; 0]);
    folder.write("pages/cover.md", "![](logo.svg)\n");
    watch.wait(written);
    folder.write("pages/logo.svg", &svg("red", ""));
    assert_eq!(watch.wait(written), [""; 0]);
    folder.write("style.typ", "#set text(size: 12pt)\n");
    watch.wait(written);
    // Settings that appear, in the folder then in the storage folder.
    folder.write("md2pdf.yaml", "remote-images: true\n");
    let warnings = watch.wait(written);
    assert!(warnings[0].contains("remote-images"), "{warnings:?}");
    let storage = if cfg!(windows) {
        "home/md2pdf/md2pdf.yaml"
    } else {
        "home/.config/md2pdf/md2pdf.yaml"
    };
    folder.write(storage, "allow: ./no-folder\n");
    let warnings = watch.wait(written);
    assert!(warnings.iter().any(|w| w.contains("no-folder")));
}

#[test]
fn only_the_documents_concerned_are_converted() {
    let folder = Folder::new(&[("a.md", "A\n"), ("b.md", "B ![](b.svg)\n"), ("c.md", "C\n")]);
    let watch = folder.watch(&["a.md", "b.md", "c.md", "-o", "out/"]);
    folder.write(
        "b.svg",
        "<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'/>",
    );
    assert_eq!(watch.wait("b.pdf written ("), [""; 0]);
    folder.write("c.md", "Other\n");
    // Neither `a.pdf` nor `b.pdf` comes before.
    assert_eq!(watch.wait("c.pdf written ("), [""; 0]);
    for name in ["out/a.pdf", "out/b.pdf", "out/c.pdf"] {
        folder.pdf(name);
    }
}

#[cfg(unix)]
#[test]
fn a_pdf_that_cannot_be_written_is_tried_again() {
    let folder = Folder::new(&[("a.md", "A\n"), ("out.pdf/file", "")]);
    fs::create_dir(folder.path("real")).unwrap();
    // The place of the PDF is taken by a folder.
    std::os::unix::fs::symlink("out.pdf", folder.path("real/a.pdf")).unwrap();
    fs::rename(folder.path("out.pdf"), folder.path("real/out.pdf")).unwrap();
    let watch = folder.watch(&["a.md", "-o", "real"]);
    fs::remove_dir_all(folder.path("real/out.pdf")).unwrap();
    folder.write("a.md", "Again\n");
    watch.wait("a.pdf written (");
    folder.pdf("real/out.pdf");
}

#[cfg(unix)]
#[test]
fn a_pipe_in_a_template_does_not_block_the_program() {
    let folder = Folder::new(&[
        ("a.md", "---\ntemplate: ./house\n---\nA\n"),
        ("house/template.typ", "#let template(meta, body) = body\n"),
    ]);
    let pipe = folder.path("house/template.yaml");
    assert!(Command::new("mkfifo").arg(pipe).status().unwrap().success());
    folder.watch(&["a.md"]);
    folder.pdf("a.pdf");
}

#[test]
fn what_cannot_be_watched_is_refused() {
    let folder = Folder::new(&[("a.md", "A\n")]);
    for (args, message) in [
        (&["-"][..], "the standard input"),
        (&["a.md", "-o", "-"], "not the standard output"),
        (&["a.md", "no.md"], "input file does not exist: no.md"),
    ] {
        let out = folder.command(args).output().unwrap();
        let messages = String::from_utf8(out.stderr).unwrap();
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        assert!(messages.contains(message), "{args:?}: {messages}");
        assert!(!folder.path("a.pdf").exists());
    }
}
