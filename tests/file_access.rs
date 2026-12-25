//! Files that a document can read: its folder, its template and what the user
//! allows. The programs run with a home folder of their own.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const PNG: &[u8] = include_bytes!("fixtures/1x1.png");
const SECRET: &str = "TOPSECRET";

/// `docs/` holds the document, `other/` what it must not read.
struct Home(tempfile::TempDir);

struct Output {
    ok: bool,
    /// Messages, without line breaks to compare them on any system.
    err: String,
}

impl Home {
    fn new() -> Self {
        let home = Self(tempfile::tempdir().unwrap());
        home.write("other/secret.txt", SECRET);
        home.write("other/notes.md", SECRET);
        home.write("other/a.png", PNG);
        home.write("docs/a.png", PNG);
        home
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    /// Absolute path as written in a document.
    fn absolute(&self, name: &str) -> String {
        self.path(name).to_str().unwrap().replace('\\', "/")
    }

    fn write(&self, name: &str, data: impl AsRef<[u8]>) {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }

    fn storage(&self) -> &'static str {
        if cfg!(windows) {
            "roaming/md2pdf"
        } else if cfg!(target_os = "macos") {
            "Library/Application Support/md2pdf"
        } else {
            ".config/md2pdf"
        }
    }

    fn run(&self, md: &str, args: &[&str]) -> Output {
        self.write("docs/doc.md", md);
        let out = Command::new(env!("CARGO_BIN_EXE_md2pdf"))
            .current_dir(self.0.path())
            .env("HOME", self.0.path())
            .env("APPDATA", self.path("roaming"))
            .env_remove("XDG_CONFIG_HOME")
            .args(["docs/doc.md", "--dry-run"])
            .args(args)
            .output()
            .unwrap();
        Output {
            ok: out.status.success(),
            err: String::from_utf8(out.stderr).unwrap(),
        }
    }

    /// The document is accepted without any message.
    fn accepts(&self, md: &str, args: &[&str]) {
        let out = self.run(md, args);
        assert!(out.ok && out.err.is_empty(), "{md}: {}", out.err);
    }

    /// The conversion stops, with a message that names the solution.
    fn refuses(&self, md: &str, args: &[&str]) {
        let out = self.run(md, args);
        assert!(!out.ok, "{md}: accepted");
        assert!(out.err.contains("--allow"), "{md}: {}", out.err);
        assert!(!out.err.contains(SECRET), "{md}: {}", out.err);
    }
}

#[test]
fn an_image_outside_the_folder_is_not_shown() {
    let home = Home::new();
    home.accepts("![](a.png)\n", &[]);
    home.accepts("![](../docs/a.png)\n", &[]);
    home.accepts(&format!("![](<{}>)\n", home.absolute("docs/a.png")), &[]);
    let outside = [
        "../other/a.png".to_string(),
        "%2e%2e/other/a.png".to_string(),
        home.absolute("other/a.png"),
        // Not a way to know whether a file exists.
        "../other/missing.png".to_string(),
    ];
    for path in outside {
        let out = home.run(&format!("![](<{path}>) and ![](<{path}>) text\n"), &[]);
        assert!(out.ok, "{}", out.err);
        let message = format!("image outside the document folder: {path}");
        assert!(out.err.contains(&message), "{}", out.err);
        assert!(out.err.contains("--allow"), "{}", out.err);
    }
    home.accepts("![](../other/a.png)\n", &["--allow", "other"]);
    let out = home.run("text\n", &["--allow", "nowhere"]);
    assert!(!out.ok && out.err.contains("nowhere"), "{}", out.err);
}

#[test]
fn an_svg_does_not_show_an_image_outside_the_folder() {
    let home = Home::new();
    let svg = |href: &str| {
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"9\" height=\"9\">\
             <image href=\"{href}\" width=\"9\" height=\"9\"/></svg>"
        )
    };
    home.write("docs/in.svg", svg("a.png"));
    home.accepts("![](in.svg)\n", &[]);
    // Typst resolves the second one from the root: it was then read on the disk.
    let hidden = home.absolute("other/a.png");
    let hidden = hidden.trim_start_matches('/');
    // On Windows, `C:` would be read as the scheme of an address.
    let hidden = (!cfg!(windows)).then_some(hidden);
    for href in ["../other/a.png"].into_iter().chain(hidden) {
        home.write("docs/out.svg", svg(href));
        let out = home.run("![](out.svg)\n", &[]);
        assert!(out.err.contains("unreadable image: out.svg"), "{}", out.err);
    }
}

#[test]
fn settings_do_not_name_a_file_outside_the_folder() {
    let home = Home::new();
    let settings = |path: &str| {
        [
            format!("cover: \"{path}/notes.md\""),
            format!("last-page: {{ background: \"{path}/a.png\" }}"),
            format!("logo: \"{path}/a.png\""),
            format!("choices: {{ level: {{ A: {{ logo: \"{path}/a.png\" }} }} }}"),
        ]
    };
    let other = home.absolute("other");
    for path in ["../other", &other] {
        for line in settings(path) {
            let md = format!("---\ntemplate: report\ntitle: T\n{line}\n---\ntext\n");
            home.refuses(&md, &[]);
            home.accepts(&md, &["--allow", "other"]);
        }
    }
    // The same for a settings file of the folder, and for a template.
    for line in settings("../other") {
        home.write("docs/md2pdf.yaml", format!("template: report\n{line}\n"));
        home.refuses("text\n", &[]);
        home.accepts("text\n", &["--allow", "other"]);
        fs::remove_file(home.path("docs/md2pdf.yaml")).unwrap();
        home.write("brand/template.yaml", format!("{line}\n"));
        home.refuses("text\n", &["-t", "./brand"]);
        home.accepts("text\n", &["-t", "./brand", "--allow", "other"]);
    }
}

#[test]
fn a_page_does_not_show_an_image_outside_its_folder() {
    let home = Home::new();
    home.write("docs/cover.md", "![](../other/a.png)\n");
    let md = "---\ntemplate: report\ntitle: T\ncover: cover.md\n---\ntext\n";
    let out = home.run(md, &[]);
    assert!(
        out.err.contains("outside the document folder"),
        "{}",
        out.err
    );
    // The images of a template are next to its page, not to the document.
    home.write("brand/images/b.png", PNG);
    home.write("brand/pages/cover.md", "![](../images/b.png)\n");
    home.write("brand/template.yaml", "cover: pages/cover.md\n");
    home.accepts("---\ntitle: T\n---\ntext\n", &["-t", "./brand"]);
}

#[test]
fn typst_code_only_reads_the_allowed_folders() {
    let home = Home::new();
    let page = |path: &str| format!("#let page(meta) = [#read(\"{path}\").len()]\n");
    let md = "---\ntemplate: report\ntitle: T\ncover: cover.typ\n---\ntext\n";
    home.write("docs/in.txt", "x");
    home.write("docs/cover.typ", page("in.txt"));
    home.accepts(md, &[]);
    let secret = home.absolute("other/secret.txt");
    let disk = format!("/@disk/{}", secret.trim_start_matches('/'));
    for path in ["../other/secret.txt", &disk] {
        home.write("docs/cover.typ", page(path));
        home.refuses(md, &[]);
        home.accepts(md, &["--allow", "other"]);
    }
    home.write("docs/cover.typ", page(&secret));
    assert!(!home.run(md, &[]).ok);
}

#[test]
fn a_document_does_not_choose_a_template_outside_its_folder() {
    let home = Home::new();
    let code = "#let template(meta, body) = body\n";
    home.write("other/brand/template.typ", code);
    home.write("docs/brand/template.typ", code);
    home.accepts("---\ntemplate: ./brand\n---\ntext\n", &[]);
    let md = "---\ntemplate: ../other/brand\n---\ntext\n";
    home.refuses(md, &[]);
    home.accepts(md, &["--allow", "other"]);
    // The user can choose any of them.
    home.accepts("text\n", &["-t", "./other/brand"]);
}

#[test]
fn only_the_user_allows_folders_for_all_documents() {
    let home = Home::new();
    let allow = format!("allow: [\"{}\"]\n", home.absolute("other"));
    let image = "![](../other/a.png)\n";
    let out = home.run(&format!("---\n{allow}---\n{image}"), &[]);
    assert!(out.err.contains("`allow` is ignored"), "{}", out.err);
    assert!(out.err.contains("image outside"), "{}", out.err);
    home.write("docs/md2pdf.yaml", &allow);
    let out = home.run(image, &[]);
    assert!(out.err.contains("`allow` is ignored"), "{}", out.err);
    assert!(out.err.contains("image outside"), "{}", out.err);
    fs::remove_file(home.path("docs/md2pdf.yaml")).unwrap();
    home.write(&format!("{}/md2pdf.yaml", home.storage()), &allow);
    home.accepts(image, &[]);
    // These settings can also name any file.
    let settings = format!(
        "template: report\nlogo: \"{}\"\n",
        home.absolute("other/a.png")
    );
    home.write(&format!("{}/md2pdf.yaml", home.storage()), settings);
    home.accepts("# T\n\ntext\n", &[]);
}

#[test]
fn settings_of_a_parent_folder_are_announced() {
    let home = Home::new();
    home.write("md2pdf.yaml", "author: A\n");
    let out = home.run("text\n", &[]);
    assert!(out.ok, "{}", out.err);
    assert!(out.err.contains("note: settings read from"), "{}", out.err);
    fs::rename(home.path("md2pdf.yaml"), home.path("docs/md2pdf.yaml")).unwrap();
    home.accepts("text\n", &[]);
}

#[cfg(unix)]
#[test]
fn links_are_followed_only_where_the_user_put_them() {
    let link = |to: PathBuf, from: PathBuf| {
        fs::create_dir_all(from.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(to, from).unwrap();
    };
    let home = Home::new();
    link(home.path("other/a.png"), home.path("docs/link.png"));
    let out = home.run("![](link.png)\n", &[]);
    assert!(out.err.contains("image outside"), "{}", out.err);
    // A package manager can fill the storage folder with links.
    let stored = home.path(home.storage()).join("templates/brand");
    home.write("other/template.yaml", "logo: logo.png\ncover: cover.typ\n");
    home.write("other/cover.typ", "#let page(meta) = [a]\n");
    for (to, name) in [
        ("other/template.yaml", "template.yaml"),
        ("other/cover.typ", "cover.typ"),
        ("other/a.png", "logo.png"),
    ] {
        link(home.path(to), stored.join(name));
    }
    home.accepts("---\ntitle: T\n---\ntext\n", &["-t", "brand"]);
    // Not in a template that is only given by its path.
    link(home.path("other/a.png"), home.path("copy/logo.png"));
    home.write("copy/template.yaml", "logo: logo.png\n");
    home.refuses("text\n", &["-t", "./copy"]);
}

#[test]
fn links_that_open_programs_or_shares_are_plain_text() {
    let home = Home::new();
    for url in [
        "javascript:alert(1)",
        "JavaScript:alert(1)",
        "file:///etc/passwd",
        "data:text/html,x",
        "C:/Windows/x.exe",
        "//server/share",
        "&#1;javascript:alert(1)",
    ] {
        let out = home.run(&format!("[text](<{url}>)\n"), &[]);
        assert!(out.ok, "{}", out.err);
        assert!(
            out.err.contains("not accepted, shown as plain text: text"),
            "{url}: {}",
            out.err
        );
    }
    for url in [
        "https://a.example/b:c",
        "HTTP://a.example",
        "mailto:a@example.com",
        "tel:+3312345678",
        "other.md",
        "a/b:c.md",
        "?q=a:b",
    ] {
        home.accepts(&format!("[text](<{url}>)\n"), &[]);
    }
}

#[test]
fn messages_do_not_control_the_terminal() {
    let home = Home::new();
    let out = home.run("<img src=\"a\u{1b}]0;x\u{7}\u{9b}31m.png\">\n", &[]);
    assert!(out.err.contains("missing image"), "{}", out.err);
    assert!(!out
        .err
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r')));
}

#[test]
fn long_addresses_and_cells_do_not_take_minutes() {
    let home = Home::new();
    let start = std::time::Instant::now();
    home.run(&format!("https://a.example/{}\n", ")".repeat(200_000)), &[]);
    let cells = "`a` ".repeat(1500);
    home.run(&format!("| a |\n|---|\n| {cells} |\n"), &[]);
    assert!(start.elapsed().as_secs() < 60, "{:?}", start.elapsed());
}

#[test]
fn paths_are_relative_to_the_document() {
    // Not to the current folder, for the texts of the header and footer too.
    let home = Home::new();
    home.write("docs/only.png", PNG);
    assert!(!Path::new("only.png").exists());
    let md = "---\ntemplate: report\nfooter: \"![](only.png)\"\n---\ntext\n";
    home.accepts(md, &[]);
}

#[test]
fn a_document_does_not_read_the_folder_of_another_one() {
    let home = Home::new();
    let page = |path: &str| format!("#let page(meta) = [#read(\"{path}\").len()]\n");
    let md = "---\ntemplate: report\ntitle: T\ncover: cover.typ\n---\ntext\n";
    // `one` has the file, `two` names it in different ways.
    home.write("one/in.txt", SECRET);
    home.write("one/a.png", PNG);
    home.write("one/doc.md", format!("{md}\n![](a.png)\n"));
    home.write("one/cover.typ", page("in.txt"));
    home.write("two/image.md", "![](../one/a.png)\n");
    home.write("two/doc.md", md);
    let secret = home.absolute("one/in.txt");
    for path in ["in.txt", "../one/in.txt", &secret] {
        home.write("two/cover.typ", page(path));
        for order in [["one/doc.md", "two/doc.md"], ["two/doc.md", "one/doc.md"]] {
            let out = Command::new(env!("CARGO_BIN_EXE_md2pdf"))
                .current_dir(home.path(""))
                .env("HOME", home.path(""))
                .env("APPDATA", home.path("roaming"))
                .env_remove("XDG_CONFIG_HOME")
                .args(order)
                .args(["two/image.md", "--dry-run"])
                .output()
                .unwrap();
            let err = String::from_utf8(out.stderr).unwrap();
            assert!(err.contains("1 of 3 files failed"), "{err}");
            assert!(err.contains("could not validate two/doc.md"), "{err}");
            assert!(
                err.contains("warning: two/image.md:1: image outside"),
                "{err}"
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn a_pipe_in_the_folder_does_not_block_the_program() {
    let home = Home::new();
    let pipe = |name: &str| {
        let path = home.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        assert!(Command::new("mkfifo").arg(path).status().unwrap().success());
    };
    pipe("docs/pipe");
    pipe("docs/pipe.png");
    pipe("docs/pipe.bib");
    pipe("docs/brand/pipe");
    let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'>\
               <image href='pipe.png' width='9' height='9'/></svg>";
    home.write("docs/in.svg", svg);
    let read = "#let page(meta) = [#read(\"pipe\")]\n";
    home.write("docs/cover.typ", read);
    home.write("docs/brand/cover.typ", read);
    home.write(
        "docs/brand/template.typ",
        "#let template(meta, body) = [#read(\"pipe\") #body]\n",
    );
    let page = "---\ntemplate: report\ntitle: T\ncover: cover.typ\n---\ntext\n";
    for (md, message) in [
        ("![](pipe.png)\n", "missing image: pipe.png"),
        ("![](in.svg)\n", "unreadable image: in.svg"),
        (page, "not an ordinary file"),
        (
            "---\ntemplate: ./brand\n---\ntext\n",
            "not an ordinary file",
        ),
        ("---\nbibliography: pipe.bib\n---\ntext\n", "file not found"),
    ] {
        home.write("docs/doc.md", md);
        let mut child = Command::new(env!("CARGO_BIN_EXE_md2pdf"))
            .current_dir(home.path(""))
            .env("HOME", home.path(""))
            .env_remove("XDG_CONFIG_HOME")
            .args(["docs/doc.md", "--dry-run"])
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let start = std::time::Instant::now();
        while child.try_wait().unwrap().is_none() {
            if start.elapsed().as_secs() > 60 {
                child.kill().unwrap();
                panic!("{md}: the program is blocked");
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let err = child.wait_with_output().unwrap().stderr;
        let err = String::from_utf8(err).unwrap();
        assert!(err.contains(message), "{md}: {err}");
    }
}

#[cfg(unix)]
#[test]
fn the_links_of_a_template_do_not_leave_its_folder() {
    let home = Home::new();
    let link = |to: &str, from: &str| {
        let from = home.path(from);
        fs::create_dir_all(from.parent().unwrap()).unwrap();
        let _ = fs::remove_file(&from);
        std::os::unix::fs::symlink(home.path(to), from).unwrap();
    };
    home.write("other/settings.yaml", format!("footer: {SECRET}\n"));
    home.write("other/fonts/a.ttf", "");
    let md = "---\ntemplate: ./brand\n---\ntext\n";
    let refused = |md: &str, args: &[&str]| {
        home.refuses(md, args);
        home.accepts(md, &[args, &["--allow", "other"]].concat());
    };
    link("other/settings.yaml", "docs/brand/template.yaml");
    refused(md, &[]);
    // The message names the folder to allow, not the one of the link.
    let out = home.run(md, &[]);
    let real = home.path("other").canonicalize().unwrap();
    let hint = format!("--allow \"{}\"", real.display());
    assert!(out.err.contains(&hint), "{}", out.err);
    refused("text\n", &["-t", "./docs/brand"]);
    fs::remove_file(home.path("docs/brand/template.yaml")).unwrap();
    home.write("docs/brand/template.yaml", "toc: false\n");
    // Fonts: the folder, a file, and a folder reached through another link.
    link("other/fonts", "docs/brand/fonts");
    refused(md, &[]);
    fs::remove_file(home.path("docs/brand/fonts")).unwrap();
    link("other/fonts/a.ttf", "docs/brand/fonts/a.ttf");
    refused(md, &[]);
    fs::remove_file(home.path("docs/brand/fonts/a.ttf")).unwrap();
    link("docs/brand/more", "docs/brand/fonts/more");
    link("docs/brand/fonts", "docs/brand/more/back");
    home.accepts(md, &[]);
    link("other", "docs/brand/more/out");
    refused(md, &[]);
}
