//! Citations and list of sources.

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use clap::Parser as _;
use md2pdf::compile::compile_doc;
use md2pdf::{prepare, Args};
use typst::foundations::Repr as _;
use typst::introspection::Tag;
use typst::layout::{Frame, FrameItem};
use typst::math::EquationElem;
use typst::model::Destination;

const SOURCES: &str = r#"
@book{moreau2021,
  author = {Moreau, Claire and Lind, Oskar}, title = {Reading Aloud},
  publisher = {ACME Press}, address = {Lyon}, year = {2021},
}
@article{okafor2019,
  author = {Okafor, Ada}, title = {Line breaks}, journal = {Journal of Typography},
  volume = {12}, pages = {41--58}, year = {2019}, doi = {10.1000/example.12},
}
@online{guide, author = {{ACME}}, title = {Style guide}, url = {https://example.org/guide}, year = {2025}}
"#;

struct Output {
    pages: Vec<String>,
    links: Vec<String>,
    warnings: Vec<String>,
    /// Text of each formula for a screen reader, as a Typst value.
    formulas: Vec<String>,
}

impl Output {
    /// Text without its spaces, which the layout changes.
    fn text(&self) -> String {
        squeeze(&self.pages.join(" "))
    }

    #[track_caller]
    fn shows(&self, text: &str) {
        assert!(
            self.text().contains(&squeeze(text)),
            "{text}: {:?}",
            self.pages
        );
    }

    #[track_caller]
    fn hides(&self, text: &str) {
        assert!(
            !self.text().contains(&squeeze(text)),
            "{text}: {:?}",
            self.pages
        );
    }

    #[track_caller]
    fn warns(&self, text: &str) {
        assert!(
            self.warnings.iter().any(|w| w.contains(text)),
            "{text}: {:?}",
            self.warnings
        );
    }

    #[track_caller]
    fn no_warning(&self) {
        assert!(self.warnings.is_empty(), "{:?}", self.warnings);
    }
}

fn squeeze(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && *c != '\u{2060}')
        .collect()
}

fn read_frame(frame: &Frame, text: &mut String, links: &mut Vec<String>) {
    for (_, item) in frame.items() {
        match item {
            FrameItem::Group(group) => read_frame(&group.frame, text, links),
            FrameItem::Text(part) => {
                text.push_str(&part.text);
                text.push(' ');
            }
            FrameItem::Link(Destination::Url(url), _) => links.push(url.as_str().to_string()),
            _ => {}
        }
    }
}

fn read_formulas(frame: &Frame, formulas: &mut Vec<String>) {
    for (_, item) in frame.items() {
        match item {
            FrameItem::Group(group) => read_formulas(&group.frame, formulas),
            FrameItem::Tag(Tag::Start(content, _)) if content.is::<EquationElem>() => {
                let alt = content.get_by_name("alt").unwrap_or_default();
                formulas.push(alt.repr().to_string());
            }
            _ => {}
        }
    }
}

fn folder(sources: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("s.bib"), sources).unwrap();
    fs::write(dir.path().join("i.png"), include_bytes!("fixtures/1x1.png")).unwrap();
    fs::write(dir.path().join("secret.txt"), "TOPSECRET").unwrap();
    dir
}

fn run(dir: &Path, files: &[&str], options: &[&str]) -> anyhow::Result<Output> {
    let mut args = vec!["md2pdf".to_string()];
    args.extend(options.iter().map(|option| option.to_string()));
    args.extend(files.iter().map(|f| dir.join(f).display().to_string()));
    let document = prepare(&Args::parse_from(args))?;
    let doc = compile_doc(&document.source, &document.access, &document.template)?;
    let mut output = Output {
        pages: Vec::new(),
        links: Vec::new(),
        warnings: document.warnings,
        formulas: Vec::new(),
    };
    for page in doc.pages() {
        let mut text = String::new();
        read_frame(&page.frame, &mut text, &mut output.links);
        output.pages.push(text);
        read_formulas(&page.frame, &mut output.formulas);
    }
    Ok(output)
}

fn try_with(sources: &str, header: &str, body: &str) -> anyhow::Result<Output> {
    let dir = folder(sources);
    let md = format!("---\nlang: en\n{header}\n---\n{body}\n");
    fs::write(dir.path().join("doc.md"), md).unwrap();
    run(dir.path(), &["doc.md"], &[])
}

/// Document with the usual sources and this style.
#[track_caller]
fn render(style: &str, body: &str) -> Output {
    let header = format!("bibliography: s.bib\ncitation-style: {style}");
    try_with(SOURCES, &header, body).unwrap_or_else(|e| panic!("{body}: {e:#}"))
}

#[track_caller]
fn error(sources: &str) -> String {
    let start = Instant::now();
    let result = try_with(sources, "bibliography: s.bib", "a [@a]");
    assert!(start.elapsed() < Duration::from_secs(60), "too slow");
    match result {
        Ok(output) => panic!("no error: {:?} {:?}", output.pages, sources.get(..200)),
        Err(e) => format!("{e:#}"),
    }
}

#[test]
fn citations_with_numbers() {
    let out = render(
        "ieee",
        "A [@moreau2021]. B [@okafor2019, p. 12]. C [@moreau2021; @okafor2019, chap. 3]. \
         D [see @moreau2021, p. 2]. As @okafor2019 says. E @okafor2019 [p. 7]. F [-@moreau2021].",
    );
    out.no_warning();
    for text in [
        "A [1].",
        "B [2, p. 12].",
        "C [1], [2, chap. 3].",
        "D see [1, p. 2].",
        "As A. Okafor [2] says.",
        "E A. Okafor [2, p. 7].",
        "F [1].",
        "Bibliography [1] C. Moreau and O. Lind",
    ] {
        out.shows(text);
    }
    out.hides("Style guide");
}

#[test]
fn citations_with_a_date() {
    let out = render(
        "apa",
        "A [@moreau2021, p. 4]. B @okafor2019 says. Okafor [-@okafor2019, p. 9]. \
         C [see @guide; also @okafor2019].",
    );
    out.no_warning();
    for text in [
        "A (Moreau & Lind, 2021, p. 4).",
        "B Okafor (2019) says.",
        "Okafor (2019, p. 9).",
        "C see (ACME, 2025); also (Okafor, 2019).",
    ] {
        out.shows(text);
    }
}

#[test]
fn citations_in_notes() {
    let out = render(
        "chicago-notes",
        "A [@moreau2021, p. 4]. B @okafor2019 says. C [see @guide].\n\n\
         D[^1].\n\n[^1]: Note, [@okafor2019, p. 9].\n",
    );
    out.no_warning();
    out.shows("Claire Moreau and Oskar Lind, Reading Aloud (ACME Press, 2021), p. 4.");
    out.shows("B Ada Okafor 2 says");
    out.shows("see ACME.");
    out.shows("4 Note, Okafor, Ada.");
    // No note is written for the citation of a note.
    out.hides("5 Okafor");
}

#[test]
fn the_list_is_translated_and_placed() {
    let sources = "bibliography: s.bib";
    let body = "# T\n\n## One\n\n[@guide]\n\n## Two\n\nend\n";
    let out = try_with(SOURCES, sources, body).unwrap();
    out.shows("end Bibliography [1]");
    let french = body.replace("[@guide]", "[@guide]\n\n<!-- bibliography -->\n");
    let out = try_with(SOURCES, &format!("{sources}\nlang: fr"), &french);
    // `lang` is there twice: the test header has one.
    assert!(out.is_err());
    let dir = folder(SOURCES);
    let md = format!("---\nlang: fr\n{sources}\n---\n{french}");
    fs::write(dir.path().join("doc.md"), md).unwrap();
    let out = run(dir.path(), &["doc.md"], &[]).unwrap();
    out.no_warning();
    out.shows("Bibliographie [1] ACME");
    assert!(out.text().find("Bibliographie") < out.text().find("Two"));
}

#[test]
fn the_title_is_in_the_table_of_contents_without_a_number() {
    for template in ["default", "report"] {
        let header =
            format!("template: {template}\ntoc: true\nnumbering: true\nbibliography: s.bib");
        let body = "# T\n\n## One\n\n[@guide]\n\n### Part\n\n## Two\n\nend\n";
        let out = try_with(SOURCES, &header, body).unwrap();
        out.no_warning();
        assert_eq!(
            out.text().matches("Bibliography").count(),
            2,
            "{:?}",
            out.pages
        );
        out.shows("end Bibliography [1]");
    }
}

#[test]
fn settings_of_the_list() {
    let group = |more: &str| format!("bibliography: {{ files: [s.bib], {more} }}");
    let out = try_with(
        SOURCES,
        &group("title: 'My *#sources*', all: true"),
        "[@guide]",
    )
    .unwrap();
    out.no_warning();
    out.shows("My *#sources* [1]");
    out.shows("Line breaks");
    let out = try_with(SOURCES, &group("title: false"), "[@guide]").unwrap();
    out.hides("Bibliography");
    out.shows("Style guide");
    // Nothing is cited.
    let out = try_with(SOURCES, "bibliography: s.bib", "text").unwrap();
    out.warns("no source is cited");
    out.hides("Bibliography");
    let out = try_with(SOURCES, "bibliography: s.bib", "a\n\n<!-- bibliography -->").unwrap();
    out.warns("line 7: <!-- bibliography -->: no source is cited");
    assert_eq!(out.warnings.len(), 1, "{:?}", out.warnings);
    let out = try_with(SOURCES, &group("all: true"), "text").unwrap();
    out.no_warning();
    out.shows("Style guide");
    let out = try_with(SOURCES, &group("titel: a"), "[@guide]").unwrap();
    out.warns("unknown key \"bibliography.titel\": did you mean \"title\"?");
    let two = "[@guide]\n\n<!-- bibliography -->\n\n<!-- bibliography -->";
    try_with(SOURCES, "bibliography: s.bib", two)
        .unwrap()
        .warns("line 9: ");
    for (setting, message) in [
        ("bibliography: no.bib", "file not found"),
        ("bibliography: 12.pdf", "file not found"),
        (
            "bibliography: i.png",
            "a .bib, .yml or .yaml file is expected",
        ),
        ("bibliography: { title: a }", "the group needs `files`"),
        (
            "bibliography: { files: s.bib, all: maybe }",
            "true or false",
        ),
        ("bibliography: true", "is expected"),
        ("bibliography: [s.bib, s.bib]", "is both in"),
    ] {
        let e = try_with(SOURCES, setting, "[@guide]")
            .map(|_| ())
            .unwrap_err();
        assert!(format!("{e:#}").contains(message), "{setting}: {e:#}");
    }
}

#[test]
fn nothing_changes_without_the_setting() {
    let body = "Ask @guide, a@guide.org or [@guide] or \\@x &#64;y [see @z, p. 2].";
    for header in ["", "bibliography: false"] {
        let out = try_with(SOURCES, header, body).unwrap();
        out.no_warning();
        out.shows("Ask @guide, a@guide.org or [@guide] or @x @y [see @z, p. 2].");
        let out = try_with(SOURCES, header, "a\n\n<!-- bibliography -->").unwrap();
        out.warns("line 7: <!-- bibliography -->: the `bibliography` setting");
    }
}

#[test]
fn what_is_not_a_citation_stays() {
    let body = "Ask @nobody, me@guide.org, https://x.org/@guide, \\@guide and [\\@guide].\n\n\
                `[@guide]` $@guide$ [text @guide](https://x.org/@guide \"@guide\")\n\n\
                ```\n[@guide]\n```\n\n    @guide\n\n<code>[@guide]</code> [x] [me@guide.org]\n\n\
                [@moreau2021]";
    let out = render("ieee", body);
    out.shows("Ask @nobody, me@guide.org, https://x.org/@guide, @guide and [@guide].");
    out.shows("[@guide]");
    out.shows("text @guide");
    out.hides("Style guide");
    out.shows("[1] C. Moreau");
}

#[test]
fn an_unknown_source_is_reported() {
    let out = render(
        "ieee",
        "# T\n\n[@guide] and\n[@moreau2020]\n\n[@guide; @xyzxyz]\n\n[@guide; p. 3]\n",
    );
    out.warns("line 9: unknown source, shown as text: @moreau2020: did you mean @moreau2021?");
    out.warns("line 11: unknown source, shown as text: @xyzxyz");
    out.warns("line 13: citation that cannot be read, shown as text: [@guide; p. 3]");
    assert_eq!(out.warnings.len(), 3, "{:?}", out.warnings);
    out.shows("[1] and [@moreau2020] [@guide; @xyzxyz]");
}

#[test]
fn citations_work_everywhere() {
    let body = "# Title [@guide]\n\n## Part [@moreau2021]\n\n[go](#part-moreau2021)\n\n\
        - item [@moreau2021,\n  p. 5]\n\n> quote @moreau2021\n\n> [!NOTE]\n> alert [@okafor2019]\n\n\
        Table: Sales [@okafor2019, p. 41]\n\n| a [@guide] | b |\n|---|---|\n| [@guide] | *it [@guide]* |\n\n\
        ![](i.png \"View [@guide, p. 6], me\")\n\n<!-- landscape -->\n\nwide [@guide, p. 77]\n\n\
        <!-- bibliography -->\n\n<!-- /landscape -->\n\nnote[^1]\n\n[^1]: in a note [@guide, p. 8]\n\n\
        <p align=\"center\">html [@guide, p. 9]</p>\n\n**[@guide]**(x) @guide(y)\n";
    for (style, detail) in [
        ("ieee", ", p. 5]"),
        ("apa", "2021, p. 5)"),
        ("chicago-notes", "p. 5."),
    ] {
        for template in ["default", "report"] {
            let header = format!(
                "bibliography: s.bib\ncitation-style: {style}\ntemplate: {template}\ntoc: true\n\
                 figures: {{ list: true, tables-list: true }}"
            );
            let out = try_with(SOURCES, &header, body).unwrap_or_else(|e| panic!("{style}: {e:#}"));
            if template == "default" {
                out.no_warning();
            } else {
                // The title goes to the top of the first page.
                assert_eq!(
                    out.warnings,
                    ["line 9: citation in the title of the document: not shown"]
                );
            }
            for text in [detail, "p. 6", "p. 77", "p. 8", "p. 9", "Reading Aloud"] {
                out.shows(text);
            }
            out.hides("@");
            out.hides("\u{1}");
        }
    }
}

#[test]
fn merged_chapters_share_one_list() {
    let dir = folder(SOURCES);
    let header = "---\nlang: en\nbibliography: s.bib\n---\n";
    fs::write(
        dir.path().join("a.md"),
        format!("{header}# A\n\n[@guide]\n"),
    )
    .unwrap();
    fs::write(
        dir.path().join("b.md"),
        "# B\n\n[@moreau2021] [@guide] [@no]\n",
    )
    .unwrap();
    let out = run(dir.path(), &["a.md", "b.md"], &["--merge"]).unwrap();
    out.shows("B [1], [2] [@no] Bibliography [1] ACME");
    out.warns("b.md:3: unknown source");
    assert_eq!(out.text().matches("Bibliography").count(), 1);
    fs::write(
        dir.path().join("a.md"),
        format!("{header}# A\n\n<!-- bibliography -->\n"),
    )
    .unwrap();
    let out = run(dir.path(), &["a.md", "b.md"], &["--merge"]).unwrap();
    assert!(
        out.text().find("Bibliography") < out.text().find("B["),
        "{:?}",
        out.pages
    );
}

#[test]
fn hayagriva_files() {
    let dir = folder(SOURCES);
    let yaml = "tale:\n  type: article\n  title: \"2001 & {NASA} \\\"x\\\"\"\n  author: [\"Doe, Jane\"]\n  \
                date: 2014-05\n  abstract: long\n  page-range: 10-12\n  url: { value: https://example.org/t, date: 2020-01-02 }\n  \
                parent:\n    - type: periodical\n      title: The Paper\n      volume: 3\n";
    fs::write(dir.path().join("t.yml"), yaml).unwrap();
    let md = "---\nlang: en\nbibliography: [t.yml, s.bib]\n---\n[@tale; @guide]\n";
    fs::write(dir.path().join("doc.md"), md).unwrap();
    let out = run(dir.path(), &["doc.md"], &[]).unwrap();
    out.no_warning();
    out.shows("J. Doe, “2001 & NASA \"x\",” The Paper, vol. 3, pp. 10–12, May 2014");
    assert!(
        out.links.iter().any(|link| link == "https://example.org/t"),
        "{:?}",
        out.links
    );
    for (yaml, message) in [
        ("tale: { title: a }", "entry `tale`: no entry type"),
        ("tale: 3", "entry `tale`: "),
        ("a: { type: book, date: x }", "entry `a`: "),
        ("a: { type: nothing }", "entry `a`: "),
        ("a: &x { type: book }\nb: *x", "aliases"),
        ("a: [", "invalid YAML"),
        ("- a", "dictionary"),
    ] {
        fs::write(dir.path().join("t.yml"), yaml).unwrap();
        let e = run(dir.path(), &["doc.md"], &[]).map(|_| ()).unwrap_err();
        let e = format!("{e:#}");
        assert!(e.contains(message) && e.contains("t.yml"), "{yaml}: {e}");
    }
    let deep = format!(
        "a: {}type: book{}",
        "{parent: ".repeat(5000),
        "}".repeat(5000)
    );
    fs::write(dir.path().join("t.yml"), deep).unwrap();
    assert!(run(dir.path(), &["doc.md"], &[]).is_err());
    let deep = format!(
        "a: {{type: book, parent: {}{{type: book}}{}}}",
        "[".repeat(40),
        "]".repeat(40)
    );
    fs::write(dir.path().join("t.yml"), deep).unwrap();
    let e = run(dir.path(), &["doc.md"], &[]).map(|_| ()).unwrap_err();
    assert!(format!("{e:#}").contains("entry `a`: more than"), "{e:#}");
}

/// Names and pages, which Typst reads a second time.
#[test]
fn names_and_pages_stay_whole() {
    for (fields, shown) in [
        ("author = {{ACME, Inc.}}", "ACME, Inc., T"),
        (
            "author = {{Moreau, Lind, Okafor, and Sons}}",
            "Moreau, Lind, Okafor, and Sons, T",
        ),
        ("author = {{van Dale and Co}}", "van Dale and Co, T"),
        ("author = {King, Jr., Martin Luther}", "M. L. King Jr., T"),
        ("author = {van der Berg, Jan}", "J. van der Berg, T"),
        (
            "author = {Moreau, Claire and Lind, Oskar}",
            "C. Moreau and O. Lind, T",
        ),
        ("editor = {{ACME, Inc.}}", "ACME, Inc., Ed., T"),
        ("pages = {10-12, 14}", "pp. 10–12, 14"),
        ("pages = {3, 5, 9--11}", "pp. 3, 5, 9–11"),
        ("editora = {Doe, Jane}, editoratype = {proofreader}", "T"),
    ] {
        let sources = format!("@book{{a, title = {{T}}, {fields}}}");
        let out = try_with(&sources, "bibliography: s.bib", "[@a]").unwrap();
        out.no_warning();
        out.shows(shown);
    }
}

#[test]
fn the_fields_run_no_code() {
    let secret = "$#read(\"secret.txt\")$";
    let sources = format!(
        "@book{{a, title = {{T {secret} #read(\"secret.txt\") $x^2$ $\\alpha$ *b* <c>}}, author = {{A {secret}}}, \
         publisher = {{P {secret}}}, note = {{N {secret}}}, address = {{L {secret}}}, \
         series = {{S {secret}}}, shorttitle = {{H {secret}}}, year = {{2020}}}}"
    );
    for style in ["ieee", "apa", "chicago-notes", "mla"] {
        let header = format!("bibliography: s.bib\ncitation-style: {style}");
        let out = try_with(&sources, &header, "[@a] @a\n\n[@a]").unwrap();
        out.hides("TOPSECRET");
        out.hides("import");
        out.shows("#read(\"secret.txt\")");
        out.shows("𝛼");
    }
    let dir = folder(SOURCES);
    let yaml = format!(
        "a: {{ type: book, title: '{secret} b', author: '{secret}', publisher: '{secret}' }}"
    );
    fs::write(dir.path().join("t.yaml"), yaml).unwrap();
    fs::write(
        dir.path().join("doc.md"),
        "---\nbibliography: t.yaml\n---\n[@a]\n",
    )
    .unwrap();
    let out = run(dir.path(), &["doc.md"], &[]).unwrap();
    out.hides("TOPSECRET");
    // The converter keeps what is around the citations as a text.
    let body = "[@guide, #read(\"secret.txt\") ] #]x*_$] [see #read(\"secret.txt\") @guide, *b]";
    render("ieee", body).hides("TOPSECRET");
}

/// The place of a citation in a caption cannot be written elsewhere, where the
/// citation would end the string of the description or of the file.
#[test]
fn the_texts_of_an_image_run_no_code() {
    let dir = folder(SOURCES);
    let key = "+str(panic(sys.version))+";
    fs::write(
        dir.path().join("t.yml"),
        format!("\"{key}\":\n  type: book\n  title: T\n"),
    )
    .unwrap();
    let png = include_bytes!("fixtures/1x1.png");
    fs::write(dir.path().join("i.png"), png).unwrap();
    let mut images = vec![
        "![\u{1}0\u{1}](i.png \"First [@{KEY}]\")",
        "![\u{1}0\u{1}](i.png)\n![b \u{1}1\u{1}](i.png \"First [@{KEY}] [@{KEY}, \u{1}0\u{1}]\")",
        "![a](i.png \"First \u{1}0\u{1} [@{KEY}] \u{1}\")",
        "![](i.png \"First [@{KEY}] \u{1}0\u{1}\")",
        "![a](\u{1}0\u{1}.png \"First [@{KEY}]\")\n\nFirst",
    ];
    // A name that Windows refuses.
    if cfg!(unix) {
        fs::write(dir.path().join("\u{1}0\u{1}.png"), png).unwrap();
        images.push("![a](%010%01.png \"First [@{KEY}]\")");
    }
    for image in images {
        let image = image.replace("KEY", key);
        let md = format!("---\nbibliography: t.yml\n---\n\n{image}\n");
        fs::write(dir.path().join("doc.md"), md).unwrap();
        let out = run(dir.path(), &["doc.md"], &[]).unwrap_or_else(|e| panic!("{image}: {e:#}"));
        out.shows("First");
    }
}

#[test]
fn a_key_does_not_break_the_source() {
    let dir = folder(SOURCES);
    let yaml = "\"a\\0b\":\n  type: book\n  title: T\n";
    fs::write(dir.path().join("t.yml"), yaml).unwrap();
    let md = "---\nbibliography: t.yml\n---\n\nx [@{a\\@b}] y\n";
    fs::write(dir.path().join("doc.md"), md).unwrap();
    let e = run(dir.path(), &["doc.md"], &[]).map(|_| ()).unwrap_err();
    assert!(
        format!("{e:#}").contains("wrong character in the key"),
        "{e:#}"
    );
}

#[test]
fn addresses_follow_the_rule_of_the_links() {
    for url in [
        "file:///etc/passwd",
        "javascript:alert(1)",
        "//server/share",
        "www.example.org",
    ] {
        let sources = format!("@online{{a, title = {{T}}, url = {{{url}}}}}");
        let out = try_with(&sources, "bibliography: s.bib", "[@a]").unwrap();
        out.warns("line 1: entry `a`: link with");
        assert_eq!(out.links, [""; 0]);
        let dir = folder(SOURCES);
        let yaml = format!(
            "a:\n  type: book\n  parent: {{ type: book, title: T, url: {{ value: '{url}' }} }}\n"
        );
        fs::write(dir.path().join("t.yaml"), yaml).unwrap();
        fs::write(
            dir.path().join("doc.md"),
            "---\nbibliography: t.yaml\n---\n[@a]\n",
        )
        .unwrap();
        let out = run(dir.path(), &["doc.md"], &[]).unwrap();
        out.warns("entry `a`: link with");
        assert_eq!(out.links, [""; 0]);
    }
    let out = render("ieee", "[@okafor2019]");
    assert_eq!(out.links, ["https://doi.org/10.1000/example.12"]);
}

#[test]
fn hostile_bib_files() {
    let chain = |count: usize| -> String {
        (1..=count)
            .map(|i| format!("@string{{s{i} = s{}}}\n", i - 1))
            .collect()
    };
    let parents = |count: usize| -> String {
        (0..count)
            .rev()
            .map(|i| format!("@book{{k{i}, title = {{x}}, crossref = {{k{}}}}}\n", i + 1))
            .collect()
    };
    let bomb: String = (1..=9)
        .map(|i| {
            format!(
                "@string{{s{i} = {}}}\n",
                vec![format!("s{}", i - 1); 20].join(" # ")
            )
        })
        .collect();
    for (sources, message) in [
        ("@book{a, title = {x}".to_string(), "entry `a`: "),
        (
            "@book{b, title = {x}}\n@book{a, title {x}}".to_string(),
            "line 2: entry `a`: expected equals",
        ),
        (
            "@book{a, title = nothing}".to_string(),
            "entry `a`: unknown abbreviation",
        ),
        (
            "@book{a, title = {x}}\n@book{a, title = {y}}".to_string(),
            "line 2: entry `a` is there twice",
        ),
        (
            "@string{x = x}\n@book{a, title = x}".to_string(),
            "entry `a`: field `title`: `@string` x",
        ),
        (
            "@string{x = y}@string{y = x}\n@book{a, title = x}".to_string(),
            "leads to itself",
        ),
        (
            format!(
                "@string{{s0 = {{x}}}}\n{}@book{{a, title = s30000}}",
                chain(30_000)
            ),
            "too many",
        ),
        (
            format!("@string{{s0 = {{xxxxxxxxxx}}}}\n{bomb}@book{{a, title = s9}}"),
            "entry `a`: field `title`: more than",
        ),
        (
            "@book{a, crossref = {a}}".to_string(),
            "entry `a`: its `crossref`",
        ),
        (
            "@book{a, crossref = {b}}\n@book{b, xdata = {a, c}}".to_string(),
            "entry `a`: its `crossref`",
        ),
        (
            "@book{a, crossref = {\\textbf{a}}}".to_string(),
            "field `crossref`",
        ),
        (parents(20_000), "too many entries"),
        (
            format!(
                "@book{{a, title = {{{}x{}}}}}",
                "{".repeat(50_000),
                "}".repeat(50_000)
            ),
            "braces",
        ),
        (
            format!(
                "@book{{a, title = {{{}x{}}}}}",
                "\\a{".repeat(50_000),
                "}".repeat(50_000)
            ),
            "braces",
        ),
        (
            format!("@book{{a, title = {{{}}}}}", "x".repeat(200_000)),
            "entry `a`: field `title`: more than",
        ),
        (
            format!("@book{{a, title = {{x}}}}{}", " ".repeat(9 << 20)),
            "too large",
        ),
    ] {
        let start: String = sources.chars().take(80).collect();
        let e = error(&sources);
        assert!(e.contains(message) && e.contains("s.bib"), "{start}: {e}");
    }
    // What is odd, but can be read.
    for sources in [
        "@book{a,}",
        "@book{a, year = {99999999999999999999}, title = {x}, date = {²²²²}}",
        "@book{a, title = {}, author = {}, year = {}, pages = {}, volume = {}}",
        "@book{a, title = {x}, ids = {a{b}, ,, #}, author = {, , and and ,}, pages = {-, --, 1-}}",
        "@unknown{a, title = \"x\", volume = {99999999999999}, edition = {-1}, number = {0/0}}",
        "%c\n@comment{x}\n@preamble{\"x\"}\n@book{a, title = {x}, month = jan, year = 2020, day = 31}",
        "@article{a, title = {\0 \u{202e} \u{feff}}, journal = {\u{1}}, doi = {$ \" ) # ]}, langid = {xx}}",
        "@book{a, title = {{{{{A}}}}}, xdata = {no, a b}, author = {A and others}, date = {2020/..}}",
    ] {
        for style in ["ieee", "apa", "chicago-notes"] {
            let header = format!("bibliography: s.bib\ncitation-style: {style}");
            try_with(sources, &header, "[@a] @a [-@a, p. 1] [see @a]\n\n[^1]\n\n[^1]: @a [@a, x]")
                .unwrap_or_else(|e| panic!("{sources}: {e:#}"));
        }
    }
    let dir = folder(SOURCES);
    fs::write(dir.path().join("s.bib"), b"@book{a, title = {\xe9}}").unwrap();
    fs::write(
        dir.path().join("doc.md"),
        "---\nbibliography: s.bib\n---\n[@a]\n",
    )
    .unwrap();
    let e = run(dir.path(), &["doc.md"], &[]).map(|_| ()).unwrap_err();
    assert!(format!("{e:#}").contains("not UTF-8"), "{e:#}");
}

#[test]
fn a_document_only_reads_its_folder() {
    let dir = tempfile::tempdir().unwrap();
    let docs = dir.path().join("docs");
    fs::create_dir(&docs).unwrap();
    fs::write(dir.path().join("s.bib"), SOURCES).unwrap();
    for path in ["../s.bib", "{ files: [../s.bib] }"] {
        fs::write(
            docs.join("doc.md"),
            format!("---\nbibliography: {path}\n---\n[@guide]\n"),
        )
        .unwrap();
        let e = run(&docs, &["doc.md"], &[]).map(|_| ()).unwrap_err();
        assert!(format!("{e:#}").contains("--allow"), "{e:#}");
    }
    let allowed = dir.path().display().to_string();
    run(&docs, &["doc.md"], &["--allow", &allowed])
        .unwrap()
        .no_warning();
}

#[test]
fn styles_are_those_of_the_program() {
    for (style, message) in [
        ("appa", "did you mean \"apa\"?"),
        ("chicago-note", "did you mean \"chicago-notes\"?"),
        ("mine.csl", "a CSL file is not accepted"),
        ("alphanumeric", "is not a known style"),
        ("zzzzzzzz", "expected a name such as ieee"),
    ] {
        let header = format!("bibliography: s.bib\ncitation-style: {style}");
        let e = try_with(SOURCES, &header, "[@guide]")
            .map(|_| ())
            .unwrap_err();
        let e = format!("{e:#}");
        assert!(
            e.contains(message) && e.contains("citation-style"),
            "{style}: {e}"
        );
    }
}

/// All the styles write all the forms of a citation.
#[test]
fn all_the_styles_can_be_used() {
    let body = "A [@moreau2021] B @okafor2019 C [-@guide, p. 5] D [see @guide; @moreau2021]\n\n\
                x[^1]\n\n[^1]: In a note [@guide, p. 5], @okafor2019.\n";
    for style in hayagriva::archive::ArchivedStyle::all() {
        let name = style.names().last().unwrap();
        if *name != "alphanumeric" {
            let out = render(name, body);
            out.no_warning();
            out.shows("Reading Aloud");
            out.hides("()");
        }
    }
}

/// The time grows faster than the number of sources: there is a limit.
#[test]
fn there_is_a_limit_to_the_list() {
    let count = 2100;
    let sources: String = (0..count)
        .map(|i| {
            format!("@book{{k{i}, title = {{T{i}}}, author = {{D{i}, J.}}, year = {{2020}}}}\n")
        })
        .collect();
    let body: String = (0..count).map(|i| format!("a [@k{i}]\n")).collect();
    let start = Instant::now();
    let out = try_with(&sources, "bibliography: s.bib", &body).unwrap();
    out.warns("2100 sources to show, only the first 2000 are");
    out.warns("source that cannot be shown, left as a text: @k2000");
    out.shows("a [2000] a [@k2000]");
    // The citations count too, in the captions as well.
    let caption = "[@k1] ".repeat(4000);
    let same = format!(
        "{}\n\n![A](a.png \"{caption}\")\n\nz @k1 [@k2]\n",
        "[@k1; @k2] ".repeat(2000)
    );
    let out = try_with(&sources, "bibliography: s.bib", &same).unwrap();
    out.warns("more than 5000 citations, the next ones are left as texts");
    out.shows("z @k1 [@k2]");
    assert!(
        start.elapsed() < Duration::from_secs(240),
        "{:?}",
        start.elapsed()
    );
}

#[test]
fn commands_that_change_the_look_are_left_out() {
    let sources = r"@book{a, title = {A \emph{B \textbf{{C}} d} \unknown{e} \'{E}}, volume = {}}";
    let out = try_with(sources, "bibliography: s.bib", "[@a]").unwrap();
    out.shows("A B C d \\unknown{e} É");
}

/// The file of sources is watched with the document.
#[test]
fn a_change_of_the_sources_makes_a_new_pdf() {
    let dir = folder("@book{a, title = {First}}");
    let doc = "---\nbibliography:\n  files: [s.bib]\n---\n[@a]\n";
    fs::write(dir.path().join("doc.md"), doc).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_md2pdf"))
        .current_dir(dir.path())
        .env("HOME", dir.path())
        .env("APPDATA", dir.path())
        .env_remove("XDG_CONFIG_HOME")
        .args(["doc.md", "--watch"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let lines = BufReader::new(child.stderr.take().unwrap()).lines();
    let (sender, messages) = channel();
    std::thread::spawn(move || {
        for line in lines.map_while(Result::ok) {
            let _ = sender.send(line);
        }
    });
    let wait = |expected: &str| loop {
        match messages.recv_timeout(Duration::from_secs(120)) {
            Ok(line) if line.contains(expected) => return true,
            Ok(_) => {}
            Err(_) => return false,
        }
    };
    let started = wait("(Ctrl+C to stop)");
    fs::write(dir.path().join("s.bib"), "@book{a, title = {Second one}}").unwrap();
    let changed = started && wait("doc.pdf written (");
    let _ = child.kill();
    let _ = child.wait();
    assert!(started && changed, "started: {started}, changed: {changed}");
}

/// Typst writes the formula of a title inside another one: a screen reader needs
/// the text of both.
#[test]
fn formulas_of_the_titles_have_a_text() {
    let dir = folder("@book{a, title = {On $x^2$ and $O(n \\log n)$, or $x^2$}}");
    fs::write(dir.path().join("two.md"), "# Two\n\nText [@a].\n").unwrap();
    for style in ["ieee", "chicago-notes"] {
        let one = format!("---\nbibliography: s.bib\ncitation-style: {style}\n---\n# One\n\n$y$\n");
        fs::write(dir.path().join("one.md"), one).unwrap();
        let out = run(dir.path(), &["one.md", "two.md"], &["--merge"]).unwrap();
        assert!(out.formulas.len() >= 4, "{:?}", out.formulas);
        for alt in &out.formulas {
            let known = ["y", "x^2", "O(n \\log n)"].map(|alt| format!("{alt:?}"));
            assert!(known.contains(alt), "{:?}", out.formulas);
        }
    }
}

/// The PDF/UA standard asks for a text on each one.
#[test]
fn formulas_side_by_side_have_a_text() {
    for title in ["$\\alpha$$\\beta$", "$\\alpha${}$\\beta$"] {
        let sources = format!("@book{{a, title = {{On {title}}}}}");
        let out = try_with(&sources, "bibliography: s.bib", "[@a]").unwrap();
        assert_eq!(out.formulas, ["\"\\\\alpha \\\\beta\""], "{title}");
        out.shows("𝛼𝛽");
    }
}
