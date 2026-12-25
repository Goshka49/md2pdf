//! PDF standards: names, options of the PDF, and messages for the author.

use std::path::{Path, PathBuf};
use std::process::Command;

struct Folder(tempfile::TempDir);

struct Output {
    ok: bool,
    err: String,
    pdf: Vec<u8>,
}

impl Output {
    fn has(&self, text: &str) -> bool {
        self.pdf.windows(text.len()).any(|w| w == text.as_bytes())
    }

    fn lines(&self) -> Vec<&str> {
        self.err.lines().map(str::trim).collect()
    }
}

impl Folder {
    fn new() -> Self {
        let folder = Self(tempfile::tempdir().unwrap());
        // Opaque: PDF/A-1 refuses transparency.
        image::RgbImage::new(4, 4)
            .save(folder.path("a.png"))
            .unwrap();
        folder
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn command(&self, md: &str, args: &[&str]) -> Command {
        std::fs::write(self.path("doc.md"), md).unwrap();
        let _ = std::fs::remove_file(self.path("doc.pdf"));
        let mut command = Command::new(env!("CARGO_BIN_EXE_md2pdf"));
        command
            .current_dir(self.0.path())
            .env("HOME", self.0.path())
            .env("APPDATA", self.0.path())
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("SOURCE_DATE_EPOCH")
            .arg("doc.md")
            .args(args);
        command
    }

    fn output(&self, mut command: Command) -> Output {
        let out = command.output().unwrap();
        Output {
            ok: out.status.success(),
            err: String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
            pdf: std::fs::read(self.path("doc.pdf")).unwrap_or_default(),
        }
    }

    fn run(&self, md: &str, args: &[&str]) -> Output {
        self.output(self.command(md, args))
    }
}

/// Converts a document that has to pass, for some standards.
fn passes(folder: &Folder, md: &str, args: &[&str]) {
    for standard in ["a-1b", "a-2a", "a-3b", "a-4", "a-2a,ua-1"] {
        // The font of some systems draws these boxes with transparent images.
        let boxes = md.replace("- [x]", "-").replace("- [ ]", "-");
        let md = if standard == "a-1b" { &boxes } else { md };
        let args = [args, &["--pdf-standard", standard]].concat();
        let out = folder.run(md, &args);
        assert!(out.ok, "{standard}: {}\n{md}", out.err);
        assert!(!out.err.contains("warning"), "{standard}: {}", out.err);
    }
}

#[test]
fn a_standard_is_written_in_the_pdf() {
    let folder = Folder::new();
    for name in ["a-2b", "PDF/A-2b", "pdfa2b", "A_2B"] {
        let out = folder.run("# T\n", &["--pdf-standard", name]);
        assert!(out.ok, "{name}: {}", out.err);
        assert!(out.has("<pdfaid:part>2</pdfaid:part>"), "{name}");
        assert!(out.has("<pdfaid:conformance>B</pdfaid:conformance>"));
        assert!(out.has("/CreationDate"));
    }
    let list = "---\npdf-standard: [a-2a, PDF/UA-1]\n---\n# T\n";
    let out = folder.run(list, &[]);
    assert!(out.ok, "{}", out.err);
    assert!(out.has("<pdfuaid:part>1</pdfuaid:part>") && out.has("<pdfaid:part>2</pdfaid:part>"));
}

#[test]
fn nothing_changes_without_a_standard() {
    let folder = Folder::new();
    for md in ["# T\n", "---\npdf-standard: false\n---\n# T\n"] {
        let out = folder.run(md, &[]);
        assert!(out.ok, "{}", out.err);
        assert!(!out.has("pdfaid") && !out.has("/CreationDate"));
    }
}

#[test]
fn the_command_line_replaces_the_setting() {
    let folder = Folder::new();
    let md = "---\npdf-standard: a-2b\n---\n# T\n";
    let out = folder.run(md, &["--pdf-standard", "a-3b"]);
    assert!(out.has("<pdfaid:part>3</pdfaid:part>"), "{}", out.err);
    let out = folder.run(md, &["--pdf-standard", "none"]);
    assert!(out.ok && !out.has("pdfaid"), "{}", out.err);
}

#[test]
fn the_date_can_be_chosen() {
    let folder = Folder::new();
    let run = |epoch: &str| {
        let mut command = folder.command("# T\n", &["--pdf-standard", "a-2b"]);
        command.env("SOURCE_DATE_EPOCH", epoch);
        folder.output(command)
    };
    // 29 February 2024, 23:59:59.
    let out = run("1709251199");
    assert!(out.has("D:20240229235959"), "{}", out.err);
    assert_eq!(out.pdf, run("1709251199").pdf);
    let out = run("tomorrow");
    assert!(
        !out.ok && out.err.contains("SOURCE_DATE_EPOCH"),
        "{}",
        out.err
    );
    let out = run("99999999999999");
    assert!(!out.ok && out.err.contains("too large"), "{}", out.err);
}

#[test]
fn wrong_names_and_combinations_are_explained() {
    let folder = Folder::new();
    for (names, expected) in [
        ("a-9z", "unknown PDF standard \"a-9z\""),
        ("PDF/A", "Did you mean a-2b?"),
        (
            "a-2b,a-3b",
            "only one PDF/A standard, not PDF/A-2b and PDF/A-3b",
        ),
        ("a-4,ua-1", "PDF/A-4 and PDF/UA-1 need different versions"),
        ("a-1a,ua-1", "PDF/A-1a and PDF/UA-1 need different versions"),
    ] {
        let out = folder.run("# T\n", &["--pdf-standard", names]);
        assert!(
            !out.ok && out.err.contains(expected),
            "{names}: {}",
            out.err
        );
        assert!(out.err.contains("--pdf-standard"), "{}", out.err);
        assert!(out.pdf.is_empty());
        let out = folder.run(&format!("---\npdf-standard: [{names}]\n---\n# T\n"), &[]);
        assert!(
            !out.ok && out.err.contains(expected),
            "{names}: {}",
            out.err
        );
    }
}

#[test]
fn ordinary_documents_pass() {
    let folder = Folder::new();
    let md = r#"---
author: Camille Example
math: { numbering: "(1)" }
figures: { list: true, tables-list: true }
---

# Product

![Build](a.png) [![Docs](a.png)](https://example.com) [![](a.png)](https://example.com)

An *introduction*, **bold**, `code`, ~~old~~, a note[^1], again[^1], and <kbd>Ctrl</kbd>.

[^1]: The note, with a [link](https://example.com).

## List and `code`

- one
  1. two

     ```rust
     fn main() {}
     ```
- [x] done
- [ ] to do

Term
: Its meaning

> A quote
>
> - with a list

> [!WARNING]
> Take care.

<details><summary>More</summary>

Hidden text.

</details>

---

Table: Results

| Name | Value |
|------|------:|
| $x$  | [1](#math) |
| `b`  | ![](a.png) |

<table><tr><td rowspan="2">a</td><td>b</td></tr><tr><td>c</td></tr></table>

### Math

In the text $E = mc^2$, or apart:

$$\begin{pmatrix} a & b \\ c & d \end{pmatrix} \tag{A}$$

$$\sqrt{x}$$

## Images

![A square](a.png "The square")

![](a.png "Only a caption")

![](a.png)

Figure: The order

```mermaid
flowchart LR
  A[Order] -->|yes| B[Delivery]
```

<!-- landscape -->

## Wide

Text in landscape.

<!-- /landscape -->

End.
"#;
    passes(&folder, md, &[]);
    passes(&folder, md, &["--template", "report"]);
    passes(&folder, md, &["--toc"]);
}

#[test]
fn covers_and_bands_pass() {
    let folder = Folder::new();
    std::fs::write(
        folder.path("cover.md"),
        "$logo$\n\n# $title$\n\n### Under the title\n\n$recipients$\n",
    )
    .unwrap();
    std::fs::write(folder.path("last.md"), "### $organization$\n\n![](a.png)\n").unwrap();
    let common = "logo: a.png\norganization: ACME\nheader: { left: $logo$, right: $title$ }\n\
                  footer: { center: $page$ / $pages$ }\nrecipients: [{ name: Alex }]\n\
                  revisions: [{ version: 1.0, description: First }]\npage: { background: a.png }\n";
    let body = "# The title\n\n## Part\n\nText.\n\n### Under\n\nEnd.\n";
    for own in [
        "template: report\ncover: cover.md\nlast-page: last.md\n",
        "template: report\nlast-page: true\nconfidential: No\n",
        "template: report\ncover: a.png\ntoc: false\n",
        "template: report\ncover: false\nsidebar: false\n",
    ] {
        passes(&folder, &format!("---\n{common}{own}---\n{body}"), &[]);
    }
}

#[test]
fn merged_files_pass() {
    let folder = Folder::new();
    std::fs::write(
        folder.path("two.md"),
        "# Two\n\n## Part\n\nText[^1].\n\n[^1]: Note\n",
    )
    .unwrap();
    for template in ["default", "report"] {
        passes(
            &folder,
            "# One\n\nText[^1], see [the other](two.md).\n\n[^1]: Note\n",
            &[
                "two.md",
                "--merge",
                "--output",
                "doc.pdf",
                "--template",
                template,
            ],
        );
    }
}

#[test]
fn problems_give_their_line() {
    let folder = Folder::new();
    let md = "# T\n\nText\n\n### Too low\n\n## Good\n\n#### Too low again\n\n![x](a.png)\n";
    let out = folder.run(md, &["--pdf-standard", "ua-1", "--dry-run"]);
    assert!(!out.ok, "a skipped level is refused");
    let lines = out.lines();
    let expected = "PDF/UA-1: this heading skips a level";
    for line in [5, 9] {
        let start = format!("doc.md:{line}: {expected}");
        assert!(lines.iter().any(|l| l.starts_with(&start)), "{}", out.err);
    }
    assert!(out.err.contains("`###` after `##`"), "{}", out.err);
    // Without the standard, nothing is said.
    assert!(folder.run(md, &["--pdf-standard", "a-2a"]).ok);
}

#[test]
fn a_document_without_title_is_refused_for_accessibility() {
    let folder = Folder::new();
    let out = folder.run("Text\n", &["--pdf-standard", "ua-1"]);
    assert!(
        !out.ok && out.err.contains("the document has no title"),
        "{}",
        out.err
    );
    assert!(out.err.contains("# My title"), "{}", out.err);
    let out = folder.run("---\ntitle: T\n---\nText\n", &["--pdf-standard", "ua-1"]);
    assert!(out.ok, "{}", out.err);
}

#[test]
fn transparency_is_refused_by_the_first_standard_only() {
    let folder = Folder::new();
    let md = "---\nwatermark: DRAFT\n---\n# T\n";
    let out = folder.run(md, &["--pdf-standard", "a-1b"]);
    assert!(
        !out.ok && out.err.contains("partly transparent"),
        "{}",
        out.err
    );
    assert!(out.err.contains("use a-2b"), "{}", out.err);
    assert!(folder.run(md, &["--pdf-standard", "a-2b"]).ok);
}

#[test]
fn a_problem_of_an_image_gives_its_line() {
    let folder = Folder::new();
    image::RgbaImage::new(4, 4)
        .save(folder.path("b.png"))
        .unwrap();
    let out = folder.run("# T\n\n![x](b.png)\n", &["--pdf-standard", "a-1b"]);
    let expected = "doc.md:3: PDF/A-1b: the image is partly transparent";
    assert!(!out.ok && out.err.contains(expected), "{}", out.err);
    // The shapes of a pie chart are transparent.
    let md = "# T\n\n```mermaid\n%%{init: {'themeVariables': {'pieOpacity': '0.5'}}}%%\npie\n  \"A\": 1\n  \"B\": 2\n```\n";
    let out = folder.run(md, &["--pdf-standard", "a-1b"]);
    assert!(!out.ok && out.err.contains(expected), "{}", out.err);
}

#[test]
fn an_empty_text_makes_an_image_decorative() {
    let folder = Folder::new();
    let source = |md: &str| {
        std::fs::write(folder.path("doc.md"), md).unwrap();
        let input = folder.path("doc.md");
        let args = <md2pdf::Args as clap::Parser>::parse_from([Path::new("md2pdf"), &input]);
        md2pdf::prepare(&args).unwrap().source
    };
    let artifact = "pdf.artifact(image(\"a.png\"))";
    assert!(source("![](a.png)\n").contains(artifact));
    assert!(source("a ![](a.png)\n").contains(&format!("#box({artifact});")));
    // A caption tells that the image is not a decoration.
    assert!(source("![](a.png \"Plan\")\n").contains("image(\"a.png\", alt: \"Plan\")"));
    let md = "```mermaid\nflowchart LR\n  A[Order] -->|yes| B[Delivery]\n```\n";
    let alt = "\"Mermaid diagram: flowchart. Labels: ";
    let source = source(md);
    let (_, alt) = source.split_once(alt).unwrap();
    let (alt, _) = alt.split_once('"').unwrap();
    for label in ["Order", "yes", "Delivery"] {
        assert!(alt.contains(label), "{alt}");
    }
}
