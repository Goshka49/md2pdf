use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Folder where the program runs, without the settings of the user.
struct Folder(tempfile::TempDir);

struct Output {
    code: Option<i32>,
    out: Vec<u8>,
    err: String,
}

impl Folder {
    fn new(files: &[(&str, &str)]) -> Self {
        let folder = Self(tempfile::tempdir().unwrap());
        for (name, text) in files {
            let path = folder.path(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        folder
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_md2pdf"));
        command
            .current_dir(self.0.path())
            .env("HOME", self.path("home"))
            .env("APPDATA", self.path("home"))
            .env_remove("XDG_CONFIG_HOME")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.pipe(args, b"")
    }

    /// Runs the program with this standard input.
    fn pipe(&self, args: &[&str], stdin: &[u8]) -> Output {
        let mut child = self.command(args).spawn().unwrap();
        // The program may end without reading it.
        let _ = child.stdin.take().unwrap().write_all(stdin);
        let out = child.wait_with_output().unwrap();
        Output {
            code: out.status.code(),
            out: out.stdout,
            err: String::from_utf8(out.stderr).unwrap(),
        }
    }

    fn is_pdf(&self, name: &str) -> bool {
        fs::read(self.path(name)).is_ok_and(|data| data.starts_with(b"%PDF-"))
    }

    /// The command is refused before anything is written.
    fn refuses(&self, args: &[&str], message: &str) {
        let count = || fs::read_dir(self.0.path()).unwrap().count();
        let before = count();
        let out = self.run(args);
        assert_eq!(out.code, Some(1), "{args:?}: {}", out.err);
        assert!(out.err.contains(message), "{args:?}: {}", out.err);
        assert!(out.out.is_empty(), "{args:?}");
        assert_eq!(count(), before, "{args:?}: something was written");
    }
}

#[test]
fn default_output_replaces_extension() {
    assert_eq!(
        md2pdf::default_output(Path::new("a/b.md")),
        Path::new("a/b.pdf")
    );
}

#[test]
fn default_output_appends_pdf_when_no_extension() {
    assert_eq!(
        md2pdf::default_output(Path::new("a/b")),
        Path::new("a/b.pdf")
    );
}

#[test]
fn unknown_option_exits_with_2() {
    let out = Command::new(env!("CARGO_BIN_EXE_md2pdf"))
        .arg("--nope")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("unexpected argument"), "stderr: {stderr}");
}

#[test]
fn missing_input_exits_with_1() {
    let out = Command::new(env!("CARGO_BIN_EXE_md2pdf"))
        .arg("no-such-file.md")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("does not exist"), "stderr: {stderr}");
}

#[test]
fn dry_run_does_not_write_pdf() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.md");
    let out = dir.path().join("out.pdf");
    std::fs::write(&input, "# T\n\ntext\n").unwrap();

    let status = Command::new(env!("CARGO_BIN_EXE_md2pdf"))
        .arg(&input)
        .arg("-o")
        .arg(&out)
        .arg("--dry-run")
        .status()
        .unwrap();
    assert!(status.success(), "dry run failed");
    assert!(!out.exists(), "dry run wrote a PDF");
}

#[test]
fn output_never_overwrites_the_input() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.md");
    let text = "# T\n\ntext\n";
    std::fs::write(&input, text).unwrap();
    // The same file, written in another way.
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    for output in [input.clone(), dir.path().join("sub/../in.md")] {
        let out = Command::new(env!("CARGO_BIN_EXE_md2pdf"))
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("input file"), "stderr: {stderr}");
        assert_eq!(std::fs::read_to_string(&input).unwrap(), text);
    }
}

#[test]
fn several_files_give_a_pdf_next_to_each() {
    let folder = Folder::new(&[("a.md", "# A\n"), ("sub/b.md", "# B\n")]);
    let out = folder.run(&["a.md", "sub/b.md"]);
    assert_eq!(out.code, Some(0), "{}", out.err);
    assert!(out.err.is_empty() && out.out.is_empty(), "{}", out.err);
    assert!(folder.is_pdf("a.pdf") && folder.is_pdf("sub/b.pdf"));
}

#[test]
fn the_output_can_be_a_folder() {
    let folder = Folder::new(&[("a.md", "# A\n"), ("b.md", "# B\n"), ("old/x", "")]);
    for (args, pdfs) in [
        (
            &["a.md", "b.md", "-o", "old"][..],
            &["old/a.pdf", "old/b.pdf"][..],
        ),
        (
            &["a.md", "b.md", "-o", "new/x/"],
            &["new/x/a.pdf", "new/x/b.pdf"],
        ),
        (&["a.md", "-o", "old"], &["old/a.pdf"]),
        (&["a.md", "-o", "one/"], &["one/a.pdf"]),
    ] {
        let out = folder.run(args);
        assert_eq!(out.code, Some(0), "{args:?}: {}", out.err);
        for pdf in pdfs {
            assert!(folder.is_pdf(pdf), "{args:?}: {pdf}");
            fs::remove_file(folder.path(pdf)).unwrap();
        }
    }
    folder.refuses(&["a.md", "b.md", "-o", "c.pdf"], "must be a folder");
    folder.refuses(&["a.md", "b.md", "-o", "b.md"], "must be a folder");
    let out = folder.run(&["a.md", "-o", "none/", "--dry-run"]);
    assert_eq!(out.code, Some(0), "{}", out.err);
    assert!(!folder.path("none").exists());
}

#[test]
fn no_file_is_lost() {
    let folder = Folder::new(&[
        ("x.md", "# X\n"),
        ("x.markdown", "# X\n"),
        ("y.pdf", "# Y\n"),
        ("y.md", "# Y\n"),
        ("sub/x.md", "# X\n"),
        ("out/z", ""),
    ]);
    folder.refuses(&["x.md", "x.markdown"], "same PDF");
    folder.refuses(&["x.md", "sub/x.md", "-o", "out"], "same PDF");
    folder.refuses(&["x.md", "sub/x.md", "-o", "new/"], "same PDF");
    folder.refuses(&["x.md", "sub/../x.md"], "same PDF");
    // Also when the input is another one.
    folder.refuses(&["y.md", "y.pdf"], "input file");
    assert!(!folder.path("out/x.pdf").exists());
    assert_eq!(fs::read_to_string(folder.path("y.pdf")).unwrap(), "# Y\n");
    // Nothing is written then.
    let out = folder.run(&["x.md", "x.markdown", "--dry-run"]);
    assert_eq!(out.code, Some(0), "{}", out.err);
    let text = String::from_utf8(out.out).unwrap();
    assert!(text.contains("x.md: valid") && text.contains("x.markdown: valid"));
}

#[test]
fn a_file_of_the_document_is_not_replaced() {
    let png = include_bytes!("fixtures/1x1.png");
    let folder = Folder::new(&[
        ("a.md", "---\nattachments: a.pdf\n---\nText\n"),
        ("b.md", "![](sub/b.png)\n"),
        ("c.md", "![](a.pdf)\n"),
        ("a.pdf", "mine"),
        ("sub/x", ""),
    ]);
    fs::write(folder.path("sub/b.png"), png).unwrap();
    folder.refuses(&["a.md"], "would replace a file that the document uses");
    assert_eq!(fs::read_to_string(folder.path("a.pdf")).unwrap(), "mine");
    let args = ["b.md", "-o", "sub/../sub/b.png"];
    folder.refuses(&args, "would replace a file that the document uses");
    assert_eq!(fs::read(folder.path("sub/b.png")).unwrap(), png);
    // The PDF of a document can be an image of the next one.
    fs::write(folder.path("a.md"), "Text\n").unwrap();
    let out = folder.run(&["a.md", "c.md"]);
    assert_eq!(out.code, Some(0), "{}", out.err);
    assert!(out.err.is_empty() && folder.is_pdf("c.pdf"), "{}", out.err);
}

#[cfg(unix)]
#[test]
fn a_link_does_not_choose_the_file_to_replace() {
    use std::os::unix::fs::symlink;
    let folder = Folder::new(&[("docs/a.md", "# A\n"), ("mine", "mine"), ("docs/in/b", "")]);
    let pdf = folder.path("docs/a.pdf");
    for target in ["../mine", "../new"] {
        symlink(target, &pdf).unwrap();
        for args in [
            &["docs/a.md"][..],
            &["docs/a.md", "-o", "docs"],
            &["docs/a.md", "--watch"],
        ] {
            folder.refuses(args, "leads out of its folder");
        }
        assert_eq!(folder.run(&["docs/a.md", "--dry-run"]).code, Some(0));
        fs::remove_file(&pdf).unwrap();
    }
    assert_eq!(fs::read_to_string(folder.path("mine")).unwrap(), "mine");
    // The user names the link, or it stays in the folder.
    symlink("../new", &pdf).unwrap();
    let out = folder.run(&["docs/a.md", "-o", "docs/a.pdf"]);
    assert_eq!(out.code, Some(0), "{}", out.err);
    assert!(folder.is_pdf("new"));
    fs::remove_file(&pdf).unwrap();
    symlink("in/later.pdf", &pdf).unwrap();
    let mut command = folder.command(&["a.md"]);
    let out = command.current_dir(folder.path("docs")).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(folder.is_pdf("docs/in/later.pdf"));
}

#[test]
fn a_failure_does_not_stop_the_other_files() {
    let folder = Folder::new(&[
        ("a.md", "![](none.png)\n"),
        ("b.md", "---\ntemplate: nope\n---\n"),
        ("c.md", "# C\n"),
    ]);
    let out = folder.run(&["a.md", "b.md", "none.md", "c.md"]);
    assert_eq!(out.code, Some(1));
    assert!(out.err.contains("warning: a.md:1: "), "{}", out.err);
    assert!(out.err.contains("error: b.md: "), "{}", out.err);
    assert!(out.err.contains("does not exist: none.md"), "{}", out.err);
    assert!(
        out.err.contains("error: 2 of 4 files failed"),
        "{}",
        out.err
    );
    assert!(folder.is_pdf("a.pdf") && folder.is_pdf("c.pdf"));
    assert!(!folder.path("b.pdf").exists());
}

#[test]
fn shared_settings_are_announced_once() {
    let folder = Folder::new(&[
        ("md2pdf.yaml", "author: A\n"),
        ("sub/a.md", "# A\n"),
        ("sub/b.md", "# B\n"),
    ]);
    let out = folder.run(&["sub/a.md", "sub/b.md", "--strict"]);
    assert_eq!(out.code, Some(0), "{}", out.err);
    assert_eq!(out.err.matches("note: ").count(), 1, "{}", out.err);
}

#[test]
fn standard_input_and_output() {
    let folder = Folder::new(&[("a.md", "# A\n"), ("sub/x", "")]);
    fs::write(folder.path("a.png"), include_bytes!("fixtures/1x1.png")).unwrap();
    // Paths and settings are those of the current folder.
    fs::write(folder.path("md2pdf.yaml"), "template: report\n").unwrap();
    let md = "# Été\n\n![](a.png)\n".as_bytes();
    let out = folder.pipe(&["-"], md);
    assert_eq!(out.code, Some(0), "{}", out.err);
    assert!(out.err.is_empty(), "{}", out.err);
    assert!(out.out.starts_with(b"%PDF-"));
    let default = folder.pipe(&["-", "-t", "default"], md);
    assert_ne!(out.out.len(), default.out.len(), "md2pdf.yaml is not read");

    let out = folder.pipe(&["-", "-o", "b.pdf"], md);
    assert_eq!(out.code, Some(0), "{}", out.err);
    assert!(out.out.is_empty() && folder.is_pdf("b.pdf"));
    let out = folder.run(&["a.md", "-o", "-"]);
    assert!(out.out.starts_with(b"%PDF-") && !folder.path("a.pdf").exists());
    // With other files, only this one goes to the standard output.
    let out = folder.pipe(&["-", "a.md"], md);
    assert!(out.out.starts_with(b"%PDF-") && folder.is_pdf("a.pdf"));

    folder.refuses(&["-", "-"], "only be given once");
    folder.refuses(&["a.md", "-", "-o", "-"], "one PDF");
    folder.refuses(&["-", "-o", "sub"], "no file name");
}

#[test]
fn standard_input_has_the_limits_of_a_file() {
    let folder = Folder::new(&[("docs/x", "")]);
    fs::write(folder.path("a.png"), include_bytes!("fixtures/1x1.png")).unwrap();
    let mut child = folder
        .command(&["-"])
        .current_dir(folder.path("docs"))
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"![](../a.png)\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(err.contains("outside the document folder"), "{err}");
    let out = folder.pipe(&["-"], b"\xff\xfea");
    assert_eq!(out.code, Some(1));
    assert!(out.err.contains("not UTF-8"), "{}", out.err);
}

#[test]
fn only_the_pdf_goes_to_the_standard_output() {
    let folder = Folder::new(&[
        ("md2pdf.yaml", "author: A\n"),
        ("sub/a.md", "![](no.png)\n"),
    ]);
    let out = folder.run(&["sub/a.md", "-o", "-"]);
    assert!(out.out.starts_with(b"%PDF-"));
    assert!(out.err.contains("note: ") && out.err.contains("warning: "));
    for args in [
        &["-", "--dry-run"][..],
        &["sub/a.md", "-o", "-", "--dry-run"],
    ] {
        let out = folder.run(args);
        assert_eq!(out.code, Some(0), "{}", out.err);
        assert!(out.out.is_empty());
        assert!(out.err.contains("dry run: valid document"), "{}", out.err);
    }
}

#[test]
fn a_closed_output_does_not_panic() {
    let folder = Folder::new(&[("a.md", "# A\n")]);
    for args in [&["a.md", "-o", "-"][..], &["a.md", "--dry-run"]] {
        let mut child = folder.command(args).spawn().unwrap();
        drop(child.stdout.take());
        let out = child.wait_with_output().unwrap();
        let err = String::from_utf8(out.stderr).unwrap();
        assert!(!err.contains("panicked"), "{err}");
        assert!(matches!(out.status.code(), Some(0 | 1)), "{:?}", out.status);
    }
    // Nor do messages that nobody reads.
    let mut child = folder.command(&["none.md"]).spawn().unwrap();
    drop(child.stderr.take());
    assert_eq!(child.wait().unwrap().code(), Some(1));
}

#[test]
fn strict_refuses_warnings() {
    let folder = Folder::new(&[
        ("ours.md", "![](none.png)\n\n![](other.png)\n"),
        ("good.md", "# Good\n"),
        ("font.typ", "#set text(font: \"No such font\")\n"),
    ]);
    let out = folder.run(&["ours.md", "good.md", "--strict"]);
    assert_eq!(out.code, Some(1));
    assert!(out.err.contains("none.png") && out.err.contains("other.png"));
    assert!(out.err.contains("ours.md: 2 warning(s)"), "{}", out.err);
    assert!(out.err.contains("1 of 2 files failed"), "{}", out.err);
    assert!(!folder.path("ours.pdf").exists() && folder.is_pdf("good.pdf"));
    // Warnings of Typst count too.
    for args in [
        &["good.md", "-s", "font.typ", "-o", "-"][..],
        &["good.md", "-s", "font.typ", "--dry-run"],
    ] {
        let out = folder.run(args);
        assert_eq!(out.code, Some(0), "{}", out.err);
        assert!(
            out.err.contains("warning: good.md: unknown font family"),
            "{}",
            out.err
        );
        let out = folder.run(&[args, &["--strict"]].concat());
        assert_eq!(out.code, Some(1), "{}", out.err);
        assert!(out.err.contains("unknown font family"), "{}", out.err);
        assert!(out.out.is_empty());
    }
}

#[test]
fn errors_name_the_document() {
    // The table is measured by a first compilation, which must not give the error.
    let table = "| a |\n|---|\n| b |\n";
    let folder = Folder::new(&[("a.md", table), ("bad.typ", "#set text(sise: 1pt)\n")]);
    let out = folder.run(&["a.md", "-s", "bad.typ"]);
    assert_eq!(out.code, Some(1));
    assert!(
        out.err.contains("a.md: unexpected argument: sise"),
        "{}",
        out.err
    );
    assert!(!out.err.contains("input.typ"), "{}", out.err);
    let out = folder.pipe(&["-", "-s", "bad.typ"], table.as_bytes());
    assert!(
        out.err.contains("<stdin>: unexpected argument"),
        "{}",
        out.err
    );
}

#[cfg(unix)]
#[test]
fn a_file_name_does_not_control_the_terminal() {
    let folder = Folder::new(&[("a\u{1b}[2J\nerror: b.md", "![](none.png)\n")]);
    let out = folder.run(&["a\u{1b}[2J\nerror: b.md", "none.md"]);
    assert!(!out.err.contains('\u{1b}'), "{}", out.err);
    assert!(
        out.err
            .contains("warning: a\u{fffd}[2J\u{fffd}error: b.md:1: "),
        "{}",
        out.err
    );
}

#[test]
fn a_document_does_not_write_messages_of_its_own() {
    let md = "---\nattachments: [data.csv]\n\"key\\nerror: one\": 1\n---\n\
              <img src=\"no&#10;error: two\"> ![](a\u{202e}gnp.exe)\n";
    let folder = Folder::new(&[("a.md", md), ("data.csv", "")]);
    let out = folder.run(&["a.md"]);
    assert_eq!(out.code, Some(0), "{}", out.err);
    let ours = |line: &str| line.starts_with("warning: ") || line.starts_with("note: ");
    assert!(out.err.lines().all(ours), "{}", out.err);
    assert!(out.err.contains("missing image: a\u{fffd}gnp.exe"));
}

#[cfg(unix)]
#[test]
fn the_name_of_an_attached_file_stays_on_its_line() {
    let folder = Folder::new(&[
        (
            "a.md",
            "---\nattachments: \"b\\nerror: \\u202Ec\"\n---\nText\n",
        ),
        ("b\nerror: \u{202e}c", ""),
    ]);
    let out = folder.run(&["a.md"]);
    assert_eq!(out.code, Some(0), "{}", out.err);
    assert_eq!(out.err, "note: attached files: b\u{fffd}error: \u{fffd}c\n");
}

#[test]
fn warnings_and_errors_give_the_line_of_the_markdown() {
    let md = "---\nauthor: A\n---\n# T\n\ntext\n\n![](no.png)\n";
    let folder = Folder::new(&[
        ("a.md", md),
        ("b.md", "b\n"),
        (
            "bad/template.typ",
            "#let template(meta, body) = {\n  show heading: it => panic(\"no\")\n  body\n}\n",
        ),
        (
            "c.md",
            "---\ntoc: false\n---\n# T\n\n| a |\n|---|\n| b |\n\n## Here\n",
        ),
    ]);
    let out = folder.run(&["a.md", "b.md"]);
    assert_eq!(out.code, Some(0), "{}", out.err);
    assert_eq!(out.err, "warning: a.md:8: missing image: no.png\n");
    let out = folder.run(&["c.md", "-t", "./bad"]);
    assert_eq!(out.code, Some(1));
    assert!(out.err.contains("c.md:10: "), "{}", out.err);
}

#[test]
fn an_image_is_checked_for_each_document() {
    let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'>\
               <image href='../x.png' width='9' height='9'/></svg>";
    let folder = Folder::new(&[
        ("sub/in.svg", svg),
        ("sub/a.md", "![](in.svg)\n"),
        ("b.md", "![](sub/in.svg)\n"),
    ]);
    fs::copy("tests/fixtures/1x1.png", folder.path("x.png")).unwrap();
    // Only `b.md` can read the image that the SVG shows.
    for args in [["sub/a.md", "b.md"], ["b.md", "sub/a.md"]] {
        let out = folder.run(&args);
        assert_eq!(out.code, Some(0), "{}", out.err);
        assert_eq!(out.err.matches("warning").count(), 1, "{}", out.err);
        assert!(out.err.contains("a.md:1: "), "{}", out.err);
    }
}

#[test]
fn a_document_can_use_all_the_markdown() {
    let kinds = ["NOTE", "TIP", "IMPORTANT", "WARNING", "CAUTION"];
    let alerts: String = kinds
        .iter()
        .map(|kind| format!("> [!{kind}]\n> Text with `code`.\n\n"))
        .collect();
    let md = format!(
        "# T\n\n{alerts}<details>\n\nInside <kbd>Ctrl</kbd>\n\n</details>\n\nTerm\n: Meaning\n"
    );
    let folder = Folder::new(&[("a.md", &md)]);
    for template in ["default", "report"] {
        let out = folder.run(&["a.md", "-t", template, "--strict"]);
        assert_eq!(out.code, Some(0), "{}", out.err);
    }
}
