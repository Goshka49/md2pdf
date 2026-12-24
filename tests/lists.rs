//! Look of the lists: `lists` setting.

use std::path::Path;

use clap::Parser;
use md2pdf::{prepare, Args};
use typst::layout::{Frame, FrameItem, Point};

/// Texts of the document with their position and color.
type Texts = Vec<(String, f64, f64, String)>;

fn texts(dir: &Path, header: &str, body: &str) -> Texts {
    fn walk(frame: &Frame, at: Point, out: &mut Texts) {
        for (pos, item) in frame.items() {
            let at = at + *pos;
            match item {
                FrameItem::Group(group) => walk(&group.frame, at, out),
                FrameItem::Text(text) => out.push((
                    text.text.to_string(),
                    at.x.to_pt(),
                    at.y.to_pt(),
                    format!("{:?}", text.fill),
                )),
                _ => {}
            }
        }
    }
    let input = dir.join("doc.md");
    std::fs::write(&input, format!("---\n{header}\n---\n{body}")).unwrap();
    let doc = prepare(&Args::parse_from(["md2pdf".as_ref(), input.as_os_str()])).unwrap();
    let pdf = md2pdf::compile::compile_doc(&doc.source, &doc.access, &doc.template).unwrap();
    let mut out = Vec::new();
    for page in pdf.pages() {
        walk(&page.frame, Point::zero(), &mut out);
    }
    // Without the number of the page.
    out.retain(|text| text.2 < 800.0);
    out
}

fn render(header: &str, body: &str) -> Texts {
    texts(tempfile::tempdir().unwrap().path(), header, body)
}

fn joined(texts: &Texts) -> String {
    let texts: Vec<&str> = texts.iter().map(|t| t.0.as_str()).collect();
    texts.join("|")
}

/// Position of a text.
fn at(texts: &Texts, wanted: &str) -> (f64, f64) {
    let found = texts.iter().find(|t| t.0 == wanted);
    let found = found.unwrap_or_else(|| panic!("{wanted} missing: {}", joined(texts)));
    (found.1, found.2)
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 0.1, "{a} is not {b}");
}

fn error(header: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("doc.md");
    std::fs::write(&input, format!("---\n{header}\n---\n- a\n")).unwrap();
    let args = Args::parse_from(["md2pdf".as_ref(), input.as_os_str()]);
    match prepare(&args) {
        Ok(doc) => doc.warnings.join("\n"),
        Err(error) => format!("{error:#}"),
    }
}

const NESTED: &str = "- one\n  - two\n    - three\n      - four\n";
const NUMBERS: &str = "1. one\n   1. two\n   2. deux\n      1. three\n         1. four\n";

#[test]
fn nothing_changes_without_the_setting() {
    let body = format!("{NESTED}\n{NUMBERS}");
    let plain = render("lang: en", &body);
    assert_eq!(plain, render("lang: en\nlists:", &body));
    assert_eq!(
        plain,
        render("lists: { bullets: false, numbering: false }", &body)
    );
    assert!(
        joined(&plain).starts_with("•|one|‣|two|–|three"),
        "{plain:?}"
    );
}

#[test]
fn bullets_and_numbers_follow_the_level() {
    let found = render("lists: { bullets: [A, B] }", NESTED);
    assert_eq!(joined(&found), "A|one|B|two|A|three|B|four");
    let found = render("lists: { bullets: \"»\" }", NESTED);
    assert_eq!(joined(&found), "»|one|»|two|»|three|»|four");
    let found = render("lists: { numbering: \"1.a)(i)\" }", NUMBERS);
    assert_eq!(joined(&found), "1.|one|a)|two|b)|deux|(i)|three|1.|four");
    let found = render(
        "lists: { numbering: \"1.1.\", full-numbering: true }",
        NUMBERS,
    );
    assert_eq!(
        joined(&found),
        "1.|one|1.1.|two|1.2.|deux|1.2.1.|three|1.2.1.1.|four"
    );
}

#[test]
fn mixed_lists_keep_their_own_levels() {
    let body = "1. one\n   - point\n     1. two\n\n5. five\n";
    let found = render("lists: { bullets: [\"*\", \"+\"], numbering: 1.a. }", body);
    let found = joined(&found);
    assert!(found.starts_with("1.|one|*|point|a.|two"), "{found}");
    // Another first number, with parents.
    let body = "- x\n\n  7. seven\n  8. eight\n\n     3. c\n";
    let found = joined(&render("lists: { numbering: 1.a. }", body));
    assert!(found.ends_with("7.|seven|8.|eight|c.|c"), "{found}");
}

#[test]
fn places_are_measured_from_the_margin() {
    let plain = render("lang: en", "text\n\n- one\n");
    let margin = at(&plain, "text").0;
    let header = "lists: { bullets: \"•\", indent: 10pt, text-indent: 1cm, nested-indent: 4pt }";
    let found = render(header, "- one\n  - two\n    1. three\n");
    near(found[0].1, margin + 10.0);
    let step = 72.0 / 2.54;
    near(at(&found, "one").0, margin + 10.0 + step);
    near(found[2].1, margin + 14.0 + step);
    near(at(&found, "two").0, margin + 14.0 + 2.0 * step);
    near(at(&found, "three").0, margin + 18.0 + 3.0 * step);
    // Numbers start at the same place, and wide ones do not touch the text.
    let found = render("lists: { text-indent: 12pt }", "99. a\n100. b\n");
    near(at(&found, "99.").0, at(&found, "100.").0);
    near(at(&found, "a").0, at(&found, "b").0);
    assert!(at(&found, "b").0 > at(&found, "100.").0 + 15.0);
}

#[test]
fn spacing_adds_to_the_one_of_the_lines() {
    let gap = |header: &str| {
        let found = render(header, "- one\n- two\n");
        at(&found, "two").1 - at(&found, "one").1
    };
    let lines = "line-spacing: 1.5\nlists: { spacing: 0 }";
    near(
        gap("line-spacing: 1.5\nlists: { spacing: 7pt }"),
        gap(lines) + 7.0,
    );
    let found = render(lines, "- one\\\n  next\n- two\n");
    let one = at(&found, "one").1;
    let (next, two) = (at(&found, "next").1, at(&found, "two").1);
    // Capitals and small letters: the same line height, up to a point.
    assert!((two - next - (next - one)).abs() < 1.0, "{found:?}");
}

#[test]
fn color_applies_to_the_marks_only() {
    let found = render(
        "lists: { color: \"#ff0000\", bold: true }",
        "- one\n\n1. two\n",
    );
    let red = |text: &str| {
        let found = found.iter().find(|t| t.0 == text).unwrap();
        found.3.starts_with("Rgb(1, 0, 0")
    };
    assert!(red("•") && red("1."), "{found:?}");
    assert!(!red("one") && !red("two"), "{found:?}");
}

#[test]
fn lists_work_everywhere() {
    let body = "- [ ] to do\n- [x] done\n\n> 1. quoted\n\n\
         <table><tr><td><ul><li>cell</li></ul></td></tr></table>\n\n\
         Note[^1].\n\n[^1]: Text\n\n    - in a note\n";
    for template in ["default", "report"] {
        let header = format!(
            "template: {template}\nlists: {{ bullets: \"»\", numbering: a), color: \"#123456\", \
             text-indent: 15pt, nested-indent: 3pt, spacing: 2pt, font: Libertinus Serif }}"
        );
        let found = joined(&render(&header, body));
        for expected in ["to do", "done", "a)|quoted", "»|cell", "»|in a note"] {
            assert!(found.contains(expected), "{expected} missing: {found}");
        }
    }
}

#[test]
fn wrong_values_are_reported() {
    for (header, expected) in [
        (
            "lists: { color: reddish }",
            "lists.color: \"reddish\" is not a color",
        ),
        (
            "lists: { indent: 3 }",
            "lists.indent: \"3\" is not a length",
        ),
        (
            "lists: { numbering: \"-\" }",
            "lists.numbering: \"-\" is not",
        ),
        ("lists: { bullets: { a: b } }", "lists.bullets:"),
        ("lists: { bullet: x }", "did you mean \"bullets\"?"),
        ("lists: yes", "lists:"),
    ] {
        let message = error(header);
        assert!(message.contains(expected), "{expected} missing: {message}");
    }
}

/// Values are strings and numbers in the Typst source, never code.
#[test]
fn values_are_never_run() {
    let evil = "\\\"); #panic(1) //";
    let header = format!(
        "lists: {{ bullets: [\"{evil}\", \"#read(1)\\n= x\"], numbering: \"1\\\"){evil}\", font: \"{evil}\" }}"
    );
    let body = "- one\n  - two\n\n1. three\n";
    let found = joined(&render(&header, body));
    assert!(found.contains("#panic(1) //"), "{found}");
    assert!(found.contains("#read(1)"), "{found}");
}

#[test]
fn extreme_values_still_give_a_document() {
    let zeros = "9".repeat(500);
    for lists in [
        format!("indent: {zeros}cm, text-indent: -{zeros}cm, spacing: -{zeros}in"),
        format!("nested-indent: {zeros}em, text-indent: {zeros}em"),
        format!("numbering: \"{}\"", "1.a.".repeat(5000)),
        format!("bullets: [{}]", "\"x\", ".repeat(5000)),
        format!("bullets: \"{}\"", "wide ".repeat(2000)),
    ] {
        render(
            &format!("lists: {{ {lists} }}"),
            &format!("{NESTED}\n{NUMBERS}"),
        );
    }
}
