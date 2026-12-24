//! `--merge`: one PDF from several files.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use clap::Parser as _;
use md2pdf::compile::Compiler;
use md2pdf::{Args, Document, Input};
use typst::layout::{Frame, FrameItem};

const PNG: &[u8] = include_bytes!("fixtures/1x1.png");
const TABLE: &str = "| a |\n|---|\n| 1 |\n";

fn write(dir: &Path, files: &[(&str, &str)]) -> Vec<PathBuf> {
    files
        .iter()
        .map(|(name, text)| {
            let path = dir.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            path
        })
        .collect()
}

fn md2pdf(dir: &Path, args: &[&str], files: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_md2pdf"))
        .current_dir(dir)
        .env("HOME", dir)
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .args(["--merge", "-o", "book.pdf"])
        .args(args)
        .args(files)
        .output()
        .unwrap()
}

struct Book {
    pages: Vec<String>,
    messages: String,
}

impl Book {
    #[track_caller]
    fn shows(&self, text: &str) {
        let all = self.pages.join(" ");
        assert!(all.contains(text), "{text}: {:?}", self.pages);
    }
}

/// Text of each page, read in the PDF source, and messages of the program.
fn merge(files: &[(&str, &str)], args: &[&str]) -> Book {
    let dir = tempfile::tempdir().unwrap();
    merge_in(dir.path(), files, args)
}

fn merge_in(dir: &Path, files: &[(&str, &str)], args: &[&str]) -> Book {
    let paths = write(dir, files);
    let names: Vec<&str> = files.iter().map(|(name, _)| *name).collect();
    let out = md2pdf(dir, args, &names);
    let messages = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{messages}");
    let inputs: Vec<Input> = paths.iter().map(|p| Input::read(p).unwrap()).collect();
    let argv = ["md2pdf", "--merge"].iter().chain(args).copied();
    let argv: Vec<PathBuf> = argv.map(PathBuf::from).chain(paths).collect();
    let document = Document::new(&Args::parse_from(argv), &inputs).unwrap();
    Book {
        pages: pages(&document),
        messages,
    }
}

fn pages(document: &Document) -> Vec<String> {
    fn walk(frame: &Frame, out: &mut String) {
        for (_, item) in frame.items() {
            match item {
                FrameItem::Group(group) => walk(&group.frame, out),
                FrameItem::Text(text) => {
                    out.push_str(&text.text);
                    out.push(' ');
                }
                _ => {}
            }
        }
    }
    let doc = Compiler::new(document, "book").compile().0.unwrap();
    let pages = doc.pages().iter().map(|page| {
        let mut text = String::new();
        walk(&page.frame, &mut text);
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    });
    pages.collect()
}

#[test]
fn chapters_follow_each_other() {
    let a = format!(
        "---\nlang: en\ntitle: Book\nnumbering: true\nfigures: {{ tables-list: true }}\n---\n\
         # Start\n\nnote[^1] [the end](b.md) [](b.md#sales) [](#sales) [](sub/c.md)\n\n\
         [^1]: First note\n\n## Same\n\nTable: One\n\n{TABLE}"
    );
    let b = format!(
        "---\ntitle: Second\nlang: fr\ntoc: true\n---\n\nnote[^1] [](#same) [](a.md#same)\n\n\
         [^1]: Other note\n\n## Same\n\n<a id=\"sales\"></a>\n\nTable: Two\n\n{TABLE}"
    );
    let c = "# Third\n\n[](../a.md) [](../b.md#no)\n";
    let book = merge(&[("a.md", &a), ("b.md", &b), ("sub/c.md", c)], &[]);
    // The title, then a page for the list and for each chapter.
    assert_eq!(book.pages.len(), 4, "{:?}", book.pages);
    book.shows("List of tables Table 1 One");
    book.shows("1 Start note 1 the end Table 2 Table 2 Section 3");
    book.shows("2 Second note 2 Section 2.1 Section 1.1");
    book.shows("2 Other note");
    book.shows("3 Third Section 1 no");
    assert!(
        book.messages.contains(
            "warning: b.md: only the header of the first file counts, ignored here: lang, toc"
        ),
        "{}",
        book.messages
    );
    assert!(
        book.messages
            .contains("warning: sub/c.md:3: internal link without a matching heading: ../b.md#no"),
        "{}",
        book.messages
    );
    assert_eq!(book.messages.lines().count(), 2, "{}", book.messages);
}

#[test]
fn the_title_comes_from_the_header_or_the_first_file() {
    let files = [("a.md", "# One\n\n## Part\n"), ("b.md", "# Two\n")];
    // It is on the cover, and no longer in the text.
    let book = merge(&files, &["--template", "report", "--no-toc"]);
    assert_eq!(book.pages[0], "One");
    assert!(book.pages[1].starts_with("Part"), "{:?}", book.pages);
    let files = [
        ("a.md", "---\ntitle: Book\n---\n# One\n\n## Part\n"),
        files[1],
    ];
    let book = merge(&files, &["--template", "report", "--no-toc"]);
    assert_eq!(book.pages[0], "Book");
    assert!(book.pages[1].starts_with("One Part"), "{:?}", book.pages);
    assert!(book.pages[2].starts_with("Two"), "{:?}", book.pages);
}

#[test]
fn chapters_can_share_a_page() {
    let a = "---\nmerge: { page-break: false }\n---\n# One\n";
    let book = merge(&[("a.md", a), ("b.md", "# Two\n")], &[]);
    assert_eq!(book.pages.len(), 1);
    assert!(book.messages.is_empty(), "{}", book.messages);
}

#[test]
fn a_chapter_does_not_leak_into_the_next_one() {
    let wide = "word ".repeat(60);
    let a = format!("<!-- landscape -->\n\n# One\n\n```\n{wide}\n```\n");
    let b = format!("text\n\n```\n{wide}\n```\n");
    let c = format!("text\n\n{TABLE}\n\n<!-- /landscape -->\n");
    let dir = tempfile::tempdir().unwrap();
    let paths = write(dir.path(), &[("a.md", &a), ("b.md", &b), ("c.md", &c)]);
    let inputs: Vec<Input> = paths.iter().map(|p| Input::read(p).unwrap()).collect();
    let args = Args::parse_from(["md2pdf", "--merge", "a.md"]);
    let document = Document::new(&args, &inputs).unwrap();
    let doc = Compiler::new(&document, "book").compile().0.unwrap();
    let sizes = doc.pages().iter().map(|page| page.frame.size());
    let landscape: Vec<bool> = sizes.map(|size| size.x > size.y).collect();
    assert_eq!(landscape, [true, false, true, false]);
    let warnings = document.warnings.join("\n");
    assert!(
        warnings.contains("a.md:1: <!-- landscape --> is not closed"),
        "{warnings}"
    );
    assert!(
        warnings.contains("c.md:8: <!-- /landscape --> without"),
        "{warnings}"
    );
}

#[test]
fn each_chapter_reads_its_own_folder() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["one/a.png", "two/b.png", "two/in/same.png", "c.png"] {
        fs::create_dir_all(dir.path().join(name).parent().unwrap()).unwrap();
        fs::write(dir.path().join(name), PNG).unwrap();
    }
    let a = "---\nlang: en\n---\n![](a.png \"A\") \n\n![](../two/b.png)\n\n![](b.png)\n";
    let b = "---\ntitle: T\nallow: ..\ntemplate: ../evil\n---\n![](b.png \"B\")\n\n![](in/same.png \"S\")\n\n\
             ![](../one/a.png)\n\n![](../c.png)\n\n[](#no) x\n";
    let book = merge_in(dir.path(), &[("one/a.md", a), ("two/b.md", b)], &[]);
    book.shows("Figure 1: A");
    book.shows("Figure 2: B");
    book.shows("Figure 3: S");
    for message in [
        "one/a.md:6: image outside the document folder: ../two/b.png",
        "one/a.md:8: missing image: b.png",
        "two/b.md:10: image outside the document folder: ../one/a.png",
        "two/b.md:12: image outside the document folder: ../c.png",
        "two/b.md: only the header of the first file counts, ignored here: allow, template",
    ] {
        assert!(
            book.messages.contains(message),
            "{message}: {}",
            book.messages
        );
    }
}

#[test]
fn errors_name_the_file() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        &[("a.md", "a\n"), ("b.md", "---\na: b: c\n---\n")],
    );
    let out = md2pdf(dir.path(), &[], &["a.md", "b.md"]);
    let message = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(!out.status.success());
    assert!(message.contains("b.md: metadata"), "{message}");
    // An error of Typst, made with a style that refuses an element.
    write(
        dir.path(),
        &[
            ("b.md", "---\ntitle: B\n---\n\ntext\n\n- item\n"),
            ("style.typ", "#show list: it => panic(\"no list\")\n"),
        ],
    );
    let out = md2pdf(dir.path(), &["-s", "style.typ"], &["a.md", "b.md"]);
    let message = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(message.contains("b.md:7: "), "{message}");
}

#[test]
fn the_standard_input_can_be_a_chapter() {
    use std::io::Write;
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), &[("a.md", "# A\n")]);
    let mut child = Command::new(env!("CARGO_BIN_EXE_md2pdf"))
        .current_dir(dir.path())
        .args(["--merge", "a.md", "-", "-o", "book.pdf"])
        .stdin(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(b"[x](a.md)\n\n![](no.png)\n").unwrap();
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    let message = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{message}");
    assert!(
        message.contains("<stdin>:3: missing image: no.png"),
        "{message}"
    );
}

#[test]
fn hostile_chapters() {
    let evil = "---\ntitle: '\"]#panic() [$'\n---\n[x](a.md#\"]#panic()) [](a.md#%00) [y](//server/share/a.md) \
                [](a.md) [z](%FF.md#x)\n\n[^1]\n\n[^1]: [](#anchor-1)\n\n<a id=\"c2-anchor-1\"></a>[](#c2-anchor-1)\n";
    let book = merge(&[("a.md", evil), ("b.md", evil), ("c.md", evil)], &[]);
    book.shows("\"]#panic() [$");
    // The same file twice.
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        &[("a.md", "# T\n\n[](#t) a[^1] b[^1]\n\n[^1]: n\n")],
    );
    let out = md2pdf(dir.path(), &[], &["a.md", "a.md"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
