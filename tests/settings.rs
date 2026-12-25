//! Settings: typing errors, wrong values, PDF properties, and the look of the
//! default template and of the alerts.

use std::path::Path;

use clap::Parser;
use md2pdf::compile::compile_doc;
use md2pdf::{prepare, Args, Document};
use typst::layout::{Frame, FrameItem};
use typst::model::Document as _;
use typst::visualize::Paint;

const BODY: &str = "# Plan\n\ntext\n\n## Part\n\n| Head |\n|---|\n| cell |\n";

fn document(dir: &Path, header: &str, extra: &[&str]) -> anyhow::Result<Document> {
    let input = dir.join("doc.md");
    std::fs::write(&input, format!("---\n{header}\n---\n{BODY}")).unwrap();
    let mut argv = vec!["md2pdf", input.to_str().unwrap()];
    argv.extend(extra);
    prepare(&Args::parse_from(argv))
}

/// Warnings of a document that can be compiled.
fn warnings(dir: &Path, header: &str, extra: &[&str]) -> Vec<String> {
    let doc = document(dir, header, extra).unwrap_or_else(|e| panic!("{header}: {e:#}"));
    compile_doc(&doc.source, &doc.access, &doc.template)
        .unwrap_or_else(|e| panic!("{header}: {e:#}"));
    doc.warnings
}

fn error(dir: &Path, header: &str, extra: &[&str]) -> String {
    match document(dir, header, extra) {
        Ok(_) => panic!("accepted: {header}"),
        Err(err) => format!("{err:#}"),
    }
}

const REPORT: &[&str] = &["-t", "report"];

/// Texts of the pages: content, size, color and font.
fn texts(doc: &Document) -> Vec<(String, f64, String, String)> {
    fn walk(frame: &Frame, out: &mut Vec<(String, f64, String, String)>) {
        for (_, item) in frame.items() {
            match item {
                FrameItem::Group(group) => walk(&group.frame, out),
                FrameItem::Text(text) => {
                    let fill = match &text.fill {
                        Paint::Solid(color) => color.to_hex().to_string(),
                        other => format!("{other:?}"),
                    };
                    let font = text.font.info().family.to_string();
                    out.push((text.text.to_string(), text.size.to_pt(), fill, font));
                }
                _ => {}
            }
        }
    }
    let compiled = compile_doc(&doc.source, &doc.access, &doc.template).unwrap();
    let mut out = Vec::new();
    for page in compiled.pages() {
        walk(&page.frame, &mut out);
    }
    out
}

fn joined(doc: &Document) -> String {
    let words: Vec<String> = texts(doc).into_iter().map(|t| t.0).collect();
    words.join(" ")
}

#[test]
fn typing_errors_in_keys_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    for (header, message) in [
        (
            "titel: A",
            "unknown key \"titel\" in the header of the document: did you mean \"title\"?",
        ),
        ("Color: '#123456'", "did you mean \"color\"?"),
        ("font_size: 12pt", "did you mean \"font-size\"?"),
        (
            "page: { formt: a5 }",
            "unknown key \"page.formt\" in the header of the document: did you mean \"format\"?",
        ),
        (
            "page: { size: a5 }",
            "unknown key \"page.size\" in the header of the document (known keys: format, margins",
        ),
        ("headings: { level1: { size: 2em } }", "did you mean \"level-1\"?"),
        ("headings: { level-2: { colour: '#fff' } }", "\"headings.level-2.colour\""),
        ("headings: { level-7: { size: 1em } }", "\"headings.level-7\""),
        ("footer: { centre: $page$ }", "did you mean \"center\"?"),
        ("page: { margins: { botom: 1cm } }", "did you mean \"bottom\"?"),
        ("cover: { margin: 1cm }", "did you mean \"margins\"?"),
        ("alerts: { warnig: { icon: false } }", "did you mean \"warning\"?"),
        (
            "revisions: [{ version: 1 }]\nrevisions-table: { columns: [{ field: version, widht: 1cm }] }",
            "\"revisions-table.columns.1.widht\"",
        ),
        ("color:", "a color is written with quotes"),
    ] {
        let found = warnings(dir.path(), header, REPORT);
        assert!(
            found.len() == 1 && found[0].contains(message),
            "{header}: {found:?}"
        );
    }
}

#[test]
fn custom_keys_give_no_warning() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("c.md"), "$dates$\n").unwrap();
    std::fs::write(
        dir.path().join("c.typ"),
        "#let page(meta) = [#meta.at(\"dates\", default: 1)]\n",
    )
    .unwrap();
    for header in [
        "client: A\ntags: [a, b]\nstatus: draft\ncontract: 12\nkeywords: x",
        "dates: A\nfooter: $dates$",
        "dates: A\ncover: c.md",
        "dates: A\ncover: c.typ",
        "tilte: A\nchoices: { tilte: { A: { client: B } } }",
        "labels: { team: Team }\nversion: 1.2\ncreated: today",
    ] {
        let found = warnings(dir.path(), header, REPORT);
        assert!(found.is_empty(), "{header}: {found:?}");
    }
}

#[test]
fn wrong_values_name_the_key_and_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let place = "the header of the document: ";
    for (header, message) in [
        (
            "color: rouge",
            "color: \"rouge\" is not a color (expected a value such as \"#1f5fa8\")",
        ),
        ("text-color: '12'", "text-color: \"12\" is not a color"),
        ("font-size: 50%", "font-size: \"50%\" is not a length"),
        ("line-spacing: 1,5", "line-spacing: \"1,5\" is not a number"),
        ("justify: maybe", "justify: \"maybe\" is not true or false"),
        ("sidebar: [a]", "sidebar: a list is not true or false"),
        ("page: a5", "page: \"a5\" is not a group of settings"),
        (
            "page: { format: a44 }",
            "page.format: \"a44\" is not a page format",
        ),
        (
            "page: { margins: { top: 2 } }",
            "page.margins.top: \"2\" is not a length",
        ),
        (
            "cover: { align: botom }",
            "cover.align: \"botom\" is not an alignment",
        ),
        (
            "header: true",
            "header: true is not false or a text or a group of settings",
        ),
        ("title: [a, b]", "title: a list is not a text"),
        (
            "numbering: '...'",
            "numbering: \"...\" is not true, false or a numbering pattern",
        ),
        (
            "table: { border: none }",
            "table.border: \"none\" is not false or a color",
        ),
        (
            "revisions: [a]",
            "revisions: a list is not a list of revisions",
        ),
        (
            "headings: { level-1: { color: red } }",
            "headings.level-1.color: \"red\" is not a color",
        ),
        (
            "recipients-table: { columns: [name, { title: A }] }",
            "recipients-table.columns.2: a group of settings is not a column",
        ),
        (
            "alerts: { tip: { background: x } }",
            "alerts.tip.background: \"x\" is not false or a color",
        ),
        ("lang: french", "lang: \"french\" is not a language code"),
    ] {
        let err = error(dir.path(), header, REPORT);
        assert!(
            err.contains(&format!("{place}{message}")),
            "{header}: {err}"
        );
    }
    let err = error(
        dir.path(),
        "color: '#123'\npage: { format: a4, format: a5 }",
        REPORT,
    );
    let twice = "page.format: this key is written twice";
    assert!(err.contains(&format!("{place}{twice}")), "{err}");
    // All of them at once.
    let err = error(dir.path(), "color: a\nfont-size: b", &[]);
    assert_eq!(err.lines().count(), 2, "{err}");
}

#[test]
fn the_text_of_a_choice_has_its_fields_on_the_standard_cover() {
    let dir = tempfile::tempdir().unwrap();
    let header = "level: A\nchoices: { level: { A: { confidential: Property $title$ } } }";
    let text = joined(&document(dir.path(), header, REPORT).unwrap());
    let words: Vec<&str> = text.split_whitespace().collect();
    assert!(words.join(" ").contains("Property Plan"), "{text}");
}

/// What Typst would refuse, or not understand.
#[test]
fn values_that_typst_refuses_are_explained() {
    let dir = tempfile::tempdir().unwrap();
    for (header, message) in [
        ("font: \"a\\nb\"", "font: \"a\u{fffd}b\" is not a font name"),
        ("font: [\"a\\nb\"]", "font: a list is not a font name"),
        ("math: { font: \"a\\nb\" }", "math.font: "),
        ("headings: { font: \"a\\nb\" }", "headings.font: "),
        ("numbering: \"1\\n1\"", "numbering: "),
        ("lang: \"a\\nb\"", "lang: \"a\u{fffd}b\" is not a language"),
        ("lang: ' french '", "lang: \" french \" is not a language"),
        ("lang: ''", "lang: \"\" is not a language"),
        ("date: { a: b }", "date: a group of settings is not a text"),
        ("organization: true", "organization: true is not a text"),
        ("contact: [[a]]", "contact: a list is not a text"),
        ("notice: { a: b }", "notice: a group of settings is not"),
        (
            "tags: [{ a: 1 }, { a: 1, a: 2 }]",
            "tags.2.a: this key is written twice",
        ),
        (
            "revisions: [{ version: 1, version: 2 }]",
            "revisions.1.version: this key is written twice",
        ),
        (
            "revisions-table: { columns: [[a]] }",
            "revisions-table.columns.1: a list is not a column",
        ),
        (
            "revisions-table: { columns: [{ field: \"a\\nb\" }] }",
            "revisions-table.columns.1.field: \"a\u{fffd}b\" is not a text on one line",
        ),
    ] {
        let err = error(dir.path(), header, REPORT);
        let expected = format!("the header of the document: {message}");
        assert!(err.contains(&expected), "{header}: {err}");
    }
    let err = error(dir.path(), "", &["-l", "french"]);
    assert_eq!(
        err,
        "the command line: lang: \"french\" is not a language code \
         (expected a value such as fr or pt-BR)"
    );
    let found = warnings(dir.path(), "lang: french", &["-l", "fr"]);
    assert_eq!(found.len(), 1, "{found:?}");
}

#[test]
fn unusual_values_give_a_document() {
    let dir = tempfile::tempdir().unwrap();
    for header in [
        "title: A\ndate: [Monday, Tuesday]\norganization: [A, B]\ncontact: [C, D]\nnotice: [E]",
        "title: A\nreference: [R, S]\nconfidential: [T, U]\norganization: []",
        "revisions: false\nrecipients: false",
        "recipients: [{ name: Ana, role: { a: b } }, { name: Bo, role: [true, author] }]",
        "revisions: [{ version: 1, pages: }]\n\
         revisions-table: { columns: [version, null, { field: pages, width: , align: }] }",
    ] {
        for template in ["default", "report"] {
            let found = warnings(dir.path(), header, &["-t", template]);
            let found = found.iter().filter(|w| !w.contains("has no effect"));
            assert_eq!(found.count(), 0, "{template}: {header}");
        }
    }
    // An unknown key only gives a warning.
    let found = warnings(dir.path(), "page: { margins: { a: b, top: 1cm } }", REPORT);
    assert_eq!(found.len(), 1, "{found:?}");

    let header = "date: [Monday, Tuesday]\nreference: [R, S]\norganization: [A, B]\n\
                  revisions: [{ version: 1, pages: , author: [Ana, Bo] }]";
    let text = joined(&document(dir.path(), header, REPORT).unwrap());
    for expected in ["Monday, Tuesday", "R, S", "A, B", "Ana, Bo"] {
        let found = text.replace(' ', "").contains(&expected.replace(' ', ""));
        assert!(found, "{expected}: {text}");
    }
    assert!(!text.contains('('), "{text}");
}

#[test]
fn the_title_of_the_text_is_never_lost() {
    let dir = tempfile::tempdir().unwrap();
    let style = |header: &str| {
        let doc = document(dir.path(), header, &[]).unwrap();
        let found = texts(&doc).into_iter().find(|t| t.0 == "Plan");
        found.unwrap_or_else(|| panic!("{header}"))
    };
    for header in ["title:", "title: false"] {
        for extra in [REPORT, &[]] {
            for header in [header.to_string(), format!("{header}\nnumbering: true")] {
                let text = joined(&document(dir.path(), &header, extra).unwrap());
                assert!(text.contains("Plan"), "{header}: {text}");
            }
        }
        assert_eq!(style(header), style(""));
    }
    // A key without value counts as not set.
    for header in ["numbering:", "title-style:"] {
        assert_eq!(style(header), style(""), "{header}");
    }
}

#[test]
fn usual_values_are_accepted_by_both_templates() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("logo.png"),
        include_bytes!("fixtures/1x1.png"),
    )
    .unwrap();
    for header in [
        "color: 1f5fa8",
        "color: '#abc'\ntext-color: '#11223344'",
        "justify: true\nnumbering: I.1\nline-spacing: 1.5\nparagraph-spacing: 0",
        "numbering: false\njustify: 'no'\ntoc: 'yes'",
        "font: [IBM Plex Sans, DejaVu Sans Mono]\nfont-size: 1.1em",
        "page: { format: us-letter, margins: 2cm, background: logo.png }",
        "page: { format: Legal, margins: { x: 1cm, rest: 10% } }",
        "page: { margins: { inside: 3cm, outside: 1cm }, background: false }",
        "logo: logo.png\nwatermark: DRAFT\nheader: { left: false, right: $logo$ }",
        "logo: false\nwatermark: false\nauthor: false\ndate:",
        "headings: { underline: true, font: DejaVu Sans Mono, level-1: { above: 0, below: 1fr, \
         align: center, uppercase: true } }",
        "title: A\ntitle-style: { size: 30pt, align: right }",
        "toc: true\ntoc-title: { en: All of it }\ntoc-style: { size: 20pt, color: '#123456' }",
        "toc: true\ntoc-title: false",
        "table: { border: false, header-color: '#eeeeee', header-text-color: '#000' }",
        "table: { border: '#999999', border-width: 0.5pt }",
        "elements: { kbd: { border: false }, details: { color: '#123' } }",
        "auto-landscape: false\nlabels: { note: N }",
    ] {
        for template in ["default", "report"] {
            let found = warnings(dir.path(), header, &["-t", template]);
            assert!(found.is_empty(), "{template}: {header}: {found:?}");
        }
    }
}

#[test]
fn problems_are_located_in_shared_settings_and_choices() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("md2pdf.yaml");
    std::fs::write(&config, "color: rouge\ntitel: A\n").unwrap();
    let place = dir.path().canonicalize().unwrap().join("md2pdf.yaml");
    let err = error(dir.path(), "", &[]);
    assert!(
        err.starts_with(&format!("{}: color:", place.display())),
        "{err}"
    );
    // A wrong value that the document replaces does not stop it.
    let found = warnings(dir.path(), "color: '#123456'", &[]);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found.iter().any(|w| w.contains("\"rouge\" is not a color")));
    assert!(found
        .iter()
        .any(|w| w.contains(&format!("\"titel\" in {}", place.display()))));
    std::fs::remove_file(&config).unwrap();

    let brand = dir.path().join("brand");
    std::fs::create_dir(&brand).unwrap();
    std::fs::write(
        brand.join("template.yaml"),
        "main: '#123456'\nchoices:\n  level:\n    A: { color: red }\n    B: { color: $main$ }\n",
    )
    .unwrap();
    let template = &["-t", brand.to_str().unwrap()][..];
    let err = error(dir.path(), "level: A", template);
    assert!(
        err.contains("template.yaml: choices.level.A.color: \"red\" is not a color"),
        "{err}"
    );
    // The field gives a wrong value to the choice.
    let err = error(dir.path(), "level: B\nmain: rouge", template);
    assert!(
        err.contains("template.yaml: choices.level.B.color: \"rouge\" is not a color"),
        "{err}"
    );
    let found = warnings(dir.path(), "level: B", template);
    assert!(
        found.len() == 1 && found[0].contains("choices.level.A.color"),
        "{found:?}"
    );
    let found = warnings(dir.path(), "levle: B", template);
    assert!(
        found.iter().any(|w| w.contains("did you mean \"level\"?")),
        "{found:?}"
    );
}

#[test]
fn templates_with_code_decide_on_their_keys() {
    let dir = tempfile::tempdir().unwrap();
    let brand = dir.path().join("brand");
    std::fs::create_dir(&brand).unwrap();
    let template = &["-t", brand.to_str().unwrap()][..];
    let write = |code: &str| std::fs::write(brand.join("template.typ"), code).unwrap();

    // Code of its own: these keys mean what it wants.
    write("#let template(meta, body) = { [#meta.color #meta.page #meta.titel #repr(meta.alerts)]; body }");
    let header = "color: blue\npage: A\ntitel: B\nalerts: [c]\nfont-size: big\ntable: { a: 1 }";
    let found = warnings(dir.path(), header, template);
    assert!(found.is_empty(), "{found:?}");

    // md2pdf uses these ones itself.
    write("#let template(meta, body) = { [#meta.lang $math.pi$]; show math.equation: it => it; body }");
    for (header, message) in [
        ("lang: french", "lang: \"french\" is not"),
        ("math: { color: rouge }", "math.color: \"rouge\" is not"),
    ] {
        let err = error(dir.path(), header, template);
        assert!(err.contains(message), "{header}: {err}");
    }

    // Based on "report": the keys it does not read itself are checked, also
    // through a file that it imports.
    write(
        "#import \"/@templates/report/template.typ\": report\n#import \"look.typ\": palette\n\
         #let template(meta, body) = report(meta + (color: palette(meta)), body, font: \"IBM Plex Sans\")",
    );
    std::fs::write(
        brand.join("look.typ"),
        "#let palette(meta) = if meta.color == \"blue\" { \"#0000ff\" } else { \"#ff0000\" }\n",
    )
    .unwrap();
    assert!(warnings(dir.path(), "color: blue", template).is_empty());
    let err = error(dir.path(), "color: blue\nfont-size: big", template);
    assert!(err.contains("font-size"), "{err}");
    let found = warnings(dir.path(), "color: blue\ntitel: A", template);
    assert_eq!(found.len(), 1, "{found:?}");
}

#[test]
fn keys_without_effect_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    let found = warnings(dir.path(), "cover: true\nsidebar: false", &[]);
    assert!(
        found.len() == 1
            && found[0].contains("\"cover\" in the header of the document has no effect"),
        "{found:?}"
    );
    // Shown by the footer.
    let found = warnings(dir.path(), "reference: R-1\nfooter: $reference$", &[]);
    assert!(found.is_empty(), "{found:?}");
    // Shared settings can be meant for the template that a document asks for.
    let config = dir.path().join("md2pdf.yaml");
    std::fs::write(&config, "organization: Example Ltd\n").unwrap();
    assert_eq!(warnings(dir.path(), "", &[]).len(), 1);
    assert!(warnings(dir.path(), "template: default", &[]).is_empty());
}

#[test]
fn all_keys_of_the_starter_template_are_known() {
    let dir = tempfile::tempdir().unwrap();
    let starter = include_str!("../templates/starter/template.yaml");
    // The lines in comments that are settings.
    for line in starter.lines() {
        let Some(line) = line.strip_prefix("# ") else {
            continue;
        };
        let top_level = line.split(':').next().unwrap();
        if !line.contains(": ") || top_level.contains(' ') || line.contains(".png") {
            continue;
        }
        let found = warnings(dir.path(), line.split("   ").next().unwrap(), REPORT);
        assert!(found.is_empty(), "{line}: {found:?}");
    }
    let start = starter.find("# alerts:").unwrap();
    let end = starter.find("# Fixed texts").unwrap();
    let block: String = starter[start..end]
        .lines()
        .filter(|line| !line.starts_with("# Foldable"))
        .map(|line| format!("{}\n", &line[2..]))
        .collect();
    let found = warnings(dir.path(), &block, REPORT);
    assert!(found.is_empty(), "{block}: {found:?}");
}

#[test]
fn pdf_has_a_title_and_authors_with_every_template() {
    let dir = tempfile::tempdir().unwrap();
    let brand = dir.path().join("brand");
    std::fs::create_dir(&brand).unwrap();
    std::fs::write(
        brand.join("template.typ"),
        "#let template(meta, body) = { body }\n",
    )
    .unwrap();
    for template in ["default", "report", brand.to_str().unwrap()] {
        for (header, title) in [
            ("", "Plan"),
            ("title: \"A \\\"b\\\" #c\"", "A \"b\" #c"),
            ("title: |\n    Two\n    **lines**", "Two lines"),
        ] {
            let header = format!("author: [Ana, Bo]\n{header}");
            let doc = document(dir.path(), &header, &["-t", template]).unwrap();
            let pdf = compile_doc(&doc.source, &doc.access, &doc.template).unwrap();
            assert_eq!(pdf.info().title.as_deref(), Some(title), "{template}");
            let authors: Vec<&str> = pdf.info().author.iter().map(|a| a.as_str()).collect();
            assert_eq!(authors, ["Ana", "Bo"], "{template}");
        }
    }
    // The title of the text is not repeated.
    let doc = document(dir.path(), "", &[]).unwrap();
    assert_eq!(joined(&doc).matches("Plan").count(), 1);
}

#[test]
fn default_template_follows_the_visual_settings() {
    let dir = tempfile::tempdir().unwrap();
    let header = "color: '#0b7a5a'\nfont: DejaVu Sans Mono\nfont-size: 8pt\n\
                  text-color: '#112233'\nwatermark: DRAFT\nheader: Top of $title$\n\
                  footer: { right: $page$ of $pages$ }\npage: { format: a5 }\n\
                  table: { header-text-color: '#ff0000' }";
    let check = |doc: Document| {
        let all = texts(&doc);
        let find = |word: &str| {
            let found = all.iter().find(|t| t.0.contains(word));
            found.unwrap_or_else(|| panic!("{word}: {all:?}")).clone()
        };
        let text = find("text");
        assert_eq!((text.1, text.2.as_str()), (8.0, "#112233"));
        assert_eq!(text.3, "DejaVu Sans Mono");
        assert_eq!(find("Part").2, "#0b7a5a");
        assert_eq!(find("Head").2, "#ff0000");
        assert!(joined(&doc).contains("DRAFT") && joined(&doc).contains("Top"));
        let pdf = compile_doc(&doc.source, &doc.access, &doc.template).unwrap();
        assert!((pdf.pages()[0].frame.width().to_mm() - 148.0).abs() < 0.1);
    };
    check(document(dir.path(), header, &[]).unwrap());
    // They apply over a style.
    let style = dir.path().join("s.typ");
    std::fs::write(
        &style,
        "#set page(paper: \"a3\", footer: [x])\n#set text(size: 20pt)\n\
         #show heading: set text(fill: red)\n",
    )
    .unwrap();
    let extra = ["-s", style.to_str().unwrap()];
    check(document(dir.path(), header, &extra).unwrap());
}

#[test]
fn title_is_not_numbered_with_the_sections() {
    let dir = tempfile::tempdir().unwrap();
    let text = joined(&document(dir.path(), "numbering: true", &[]).unwrap());
    assert!(
        text.contains("1 Part") && text.matches("Plan").count() == 1,
        "{text}"
    );
}

/// The document with an alert of each kind.
fn with_alerts(dir: &Path, header: &str, extra: &[&str]) -> Document {
    let mut doc = document(dir, header, extra).unwrap();
    let kinds = ["note", "tip", "important", "warning", "caution"];
    let alerts: String = kinds
        .iter()
        .map(|kind| format!("#md2pdf-alert(\"{kind}\")[Body of {kind}]\n\n"))
        .collect();
    doc.source.push_str(&alerts);
    doc.source
        .push_str("#md2pdf-details[Summary][Inside]\n\n#md2pdf-kbd[Ctrl]\n");
    doc
}

#[test]
fn alerts_have_a_translated_title() {
    let dir = tempfile::tempdir().unwrap();
    for template in ["default", "report"] {
        for (lang, words) in [
            (
                "fr",
                ["Note", "Astuce", "Important", "Avertissement", "Attention"],
            ),
            ("de", ["Hinweis", "Tipp", "Wichtig", "Warnung", "Achtung"]),
            ("pl", ["Note", "Tip", "Important", "Warning", "Caution"]),
        ] {
            let text = joined(&with_alerts(dir.path(), "", &["-t", template, "-l", lang]));
            for word in words {
                assert!(text.contains(word), "{lang}: {word}: {text}");
            }
            assert!(text.contains("Body of caution") && text.contains("Ctrl"));
        }
    }
}

#[test]
fn alerts_follow_the_settings() {
    let dir = tempfile::tempdir().unwrap();
    let color = |header: &str, word: &str| {
        let all = texts(&with_alerts(dir.path(), header, &[]));
        let found = all.iter().find(|t| t.0.contains(word));
        found.unwrap_or_else(|| panic!("{word}: {all:?}")).2.clone()
    };
    assert_eq!(color("color: '#0b7a5a'", "Note"), "#0b7a5a");
    let header = "color: '#0b7a5a'\nlabels: { tip: Hint }\n\
                  alerts: { color: '#111111', note: { color: '#222222', title: Info }, \
                  caution: { title: false } }";
    assert_eq!(color(header, "Info"), "#222222");
    assert_eq!(color(header, "Hint"), "#111111");
    let text = joined(&with_alerts(dir.path(), header, &[]));
    assert!(
        !text.contains("Caution") && !text.contains("Note"),
        "{text}"
    );
}

#[test]
fn alerts_work_on_a_cover_and_continue_on_the_next_page() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("cover.md"), "MARK\n").unwrap();
    let mut doc = document(dir.path(), "cover: cover.md\ntoc: false", REPORT).unwrap();
    doc.source = doc
        .source
        .replace("MARK", "#md2pdf-alert(\"warning\")[On the cover]");
    let long = "A line of text.\n\n".repeat(100);
    doc.source
        .push_str(&format!("#md2pdf-alert(\"note\")[{long}]\n"));
    assert!(joined(&doc).contains("On the cover"));
    let pdf = compile_doc(&doc.source, &doc.access, &doc.template).unwrap();
    assert!(pdf.pages().len() >= 4, "{}", pdf.pages().len());
}
