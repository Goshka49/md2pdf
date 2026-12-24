//! References to figures, tables and sections, and their lists.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use clap::Parser as _;
use md2pdf::compile::compile_doc;
use md2pdf::{prepare, Args};
use typst::layout::{Frame, FrameItem};

struct Output {
    /// Text of each page.
    pages: Vec<String>,
    warnings: Vec<String>,
}

impl Output {
    fn text(&self) -> String {
        self.pages.join(" ")
    }

    #[track_caller]
    fn shows(&self, text: &str) {
        assert!(self.text().contains(text), "{text}: {:?}", self.pages);
    }
}

fn frame_text(frame: &Frame, out: &mut String) {
    for (_, item) in frame.items() {
        match item {
            FrameItem::Group(group) => frame_text(&group.frame, out),
            FrameItem::Text(text) => {
                out.push_str(&text.text);
                out.push(' ');
            }
            _ => {}
        }
    }
}

fn folder() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("i.png"), include_bytes!("fixtures/1x1.png")).unwrap();
    // Wide enough to go to a landscape page.
    let mut wide = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_luma8(1600, 200)
        .write_to(&mut wide, image::ImageFormat::Png)
        .unwrap();
    fs::write(dir.path().join("wide.png"), wide.into_inner()).unwrap();
    fs::write(dir.path().join("secret.txt"), "TOPSECRET").unwrap();
    dir
}

/// Document in English, laid out with a template.
fn render(template: &str, md: &str) -> Output {
    let dir = folder();
    let input = dir.path().join("doc.md");
    fs::write(&input, md).unwrap();
    let args = [
        Path::new("md2pdf"),
        &input,
        Path::new("--template"),
        Path::new(template),
    ];
    let mut args = Args::parse_from(args);
    if !md.contains("lang:") {
        args.lang = Some("en".to_string());
    }
    let doc = prepare(&args).unwrap_or_else(|e| panic!("{md}: {e:#}"));
    let pages = compile_doc(&doc.source, &doc.access, &doc.template)
        .unwrap_or_else(|e| panic!("{md}: {e:#}\n{}", doc.source));
    let pages = pages.pages().iter().map(|page| {
        let mut text = String::new();
        frame_text(&page.frame, &mut text);
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    });
    Output {
        pages: pages.collect(),
        warnings: doc.warnings,
    }
}

const TABLE: &str = "| a |\n|---|\n| 1 |\n";

#[test]
fn an_empty_link_shows_the_reference() {
    for template in ["default", "report"] {
        let md = format!(
            "---\nnumbering: true\n---\n\
             # One\n\n## Part\n\nsee [](#v), [](#t), [](#part), [](#w).\n\n\
             ![](i.png \"First\")\n\n<a id=\"v\"></a>\n![](i.png \"View\")\n\n\
             Table: Zero\n\n{TABLE}\n<a id=\"t\"></a>\n\nTable: Sales\n\n{TABLE}\n\
             <a id=\"w\"></a>\n\n![](wide.png \"Wide\")\n\nafter [](#w), [](#t)\n\n# Two\n"
        );
        let out = render(template, &md);
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
        // The first heading is the title in the report.
        out.shows("see Figure 2 , Table 2 , Section 1.1 , Figure 3 .");
        out.shows("after Figure 3 , Table 2");
        out.shows("Figure 2: View");
    }
}

#[test]
fn a_reference_follows_the_language_and_the_labels() {
    let md = |header: &str| {
        format!(
            "---\nnumbering: true\n{header}\n---\n# A\n\ntext\n\n# Suite\n\n\
             voir [](#t), [](#v), [](#suite)\n\n\
             <a id=\"t\"></a>Table: Ventes\n\n{TABLE}\n<a id=v></a>![](i.png \"Vue\")\n"
        )
    };
    let out = render("default", &md("lang: fr"));
    out.shows("voir Tableau 1 , Fig. 1 , Section 2");
    let out = render("default", &md("lang: sv"));
    out.shows("voir Tabell 1 , Figur 1 , ");
    let own = "lang: fr\nlabels: { figure: Schéma, table: 'T\"#', section: '§' }";
    let out = render("report", &md(own));
    out.shows("voir T\"# 1 , Schéma 1 , § 2");
    out.shows("Schéma 1");
}

#[test]
fn a_number_sign_stands_for_the_number() {
    let md = format!(
        "Table: Zero\n\n{TABLE}\n<a id=\"t\"></a>\n\nTable: Sales\n\n{TABLE}\n\
         [the table #](#t) [**(#)** or C# #1 `#`](#t) [#](#t). [a # b](https://a.b)\n"
    );
    let out = render("default", &md);
    out.shows("the table 2 ( 2 ) or C# #1 # 2 . a # b");
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
}

#[test]
fn a_target_without_a_number_gives_a_warning() {
    let md = format!(
        "# The *title*\n\n[](#the-title) [part #](#the-title) [x](#the-title)\n\n\
         <a id=\"t\"></a>\n\n{TABLE}\n[](#t) [](#no) [](#u)\n\n\
         <a id=\"u\"></a>\n![](no.png \"Lost\")\n\n![](i.png \"Other\")\n"
    );
    let out = render("default", &md);
    out.shows("The title part # x");
    out.shows("t no u");
    let warnings = out.warnings.join("\n");
    assert_eq!(out.warnings.len(), 6, "{warnings}");
    for start in [
        "line 3: link to something without a number: #the-title",
        "line 11: link to something without a number: #t",
        "line 11: internal link without a matching heading: #no",
        "line 11: link to something without a number: #u",
    ] {
        assert!(warnings.contains(start), "{start}: {warnings}");
    }
}

#[test]
fn references_work_everywhere() {
    let md = format!(
        "---\ntoc: true\nnumbering: \"1.1.\"\n---\n# Title\n\n## Links to [](#t)\n\n\
         <!-- landscape -->\n<a id=\"l\"></a>\n\nTable: In landscape\n\n{TABLE}\n<!-- /landscape -->\n\n\
         note[^1] [](#c)\n\n[^1]: see [](#t) and [#](#l)\n\n\
         | cell | other |\n|---|---|\n| [](#t) | [n. #](#links-to) |\n\n\
         <table><tr><td>\n\n<a id=\"c\"></a>\n![](i.png \"In a cell\")\n\n</td></tr></table>\n\n\
         - item\n\n  <a id=\"t\"></a>\n\n  Table: In a list\n\n  | a |\n  |---|\n  | 1 |\n\n\
         > quote [](#t)\n\n<p align=\"center\"><a id=\"p\"></a><img src=\"i.png\" title=\"P\"></p>\n\n[](#p)\n"
    );
    let out = render("default", &md);
    out.shows("Links to Table 2");
    out.shows("see Table 2 and 1");
    out.shows("Figure 1 cell");
    out.shows("Table 2 n. 1");
    out.shows("quote Table 2");
    out.shows("Figure 2: P Figure 2");
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
}

#[test]
fn an_anchor_does_not_move_the_document() {
    for template in ["default", "report"] {
        let body = |anchor: &str, link: &str| {
            format!(
                "Text\n\n{anchor}![](i.png \"A\")\n\nText\n\n{anchor}\n\nTable: B\n\n{TABLE}\n\
                 [{link}](#x)\n\n# x\n"
            )
        };
        let place = |md: &str| {
            let dir = folder();
            let input = dir.path().join("doc.md");
            fs::write(&input, md).unwrap();
            let args = [
                "md2pdf",
                input.to_str().unwrap(),
                "-l",
                "en",
                "-t",
                template,
            ];
            let doc = prepare(&Args::parse_from(args)).unwrap();
            let doc = compile_doc(&doc.source, &doc.access, &doc.template).unwrap();
            let mut places = Vec::new();
            for page in doc.pages() {
                texts(&page.frame, typst::layout::Point::zero(), &mut places);
            }
            places
        };
        let without = place(&body("", "#a"));
        let with = place(&body("<a id=\"y\"></a>\n", "#a").replace("(#x)", "(#y)"));
        assert_eq!(without, with);
        let numbered = place(&body("<a id=\"y\"></a>\n", "#").replace("(#x)", "(#y)"));
        let link = without.iter().position(|(text, _)| text == "#a").unwrap();
        assert_eq!(without[..link], numbered[..link]);
    }
}

fn texts(frame: &Frame, at: typst::layout::Point, out: &mut Vec<(String, String)>) {
    for (place, item) in frame.items() {
        match item {
            FrameItem::Group(group) => texts(&group.frame, at + *place, out),
            FrameItem::Text(text) => {
                out.push((text.text.to_string(), format!("{:?}", at + *place)));
            }
            _ => {}
        }
    }
}

#[test]
fn lists_of_figures_and_tables() {
    let body = format!(
        "![](i.png \"First view\")\n\nTable: The **sales**[^1]\n\n{TABLE}\n[^1]: Note\n\n![](i.png)\n"
    );
    for template in ["default", "report"] {
        let md = format!(
            "---\nlang: fr\n---\n<!-- list-of-figures -->\n\n<!-- list-of-tables -->\n\n{body}"
        );
        let out = render(template, &md);
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
        out.shows("Liste des figures Fig. 1 First");
        out.shows("Liste des tableaux Tableau 1 The sales");
        out.shows("The sales 1 ");
        out.shows("1 1 Note");
        // The note is only at the table, with its number.
        assert_eq!(out.text().matches("Note").count(), 1, "{:?}", out.pages);
        let header = "---\nlang: en\ntoc: true\nfigures: { list: true, tables-list: yes }\n\
                      labels: { list-of-tables: My tables }\n---\n";
        let out = render(template, &format!("{header}\n## A\n\n{body}"));
        out.shows("Contents");
        out.shows("List of figures Figure 1 First");
        out.shows("My tables Table 1 The sales");
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    }
}

#[test]
fn an_empty_list_is_not_shown() {
    let md = "---\nfigures: { list: true }\n---\ntext\n\n<!-- list-of-tables -->\n\n![](i.png)\n";
    for template in ["default", "report"] {
        let out = render(template, md);
        assert!(!out.text().contains("List of"), "{:?}", out.pages);
        let warnings = out.warnings.join("\n");
        assert!(
            warnings.contains("line 6: <!-- list-of-tables -->: the document has no tables"),
            "{warnings}"
        );
        assert!(
            warnings.contains("figures.list: the document has no figures"),
            "{warnings}"
        );
        assert_eq!(out.warnings.len(), 2);
    }
}

#[test]
fn the_numbers_and_captions_are_settings() {
    let body =
        format!("[](#v)\n\n<a id=\"v\"></a>\n![](i.png \"View\")\n\nTable: Sales\n\n{TABLE}");
    let with = |value: &str| {
        let header = format!("---\nfigures: {value}\n---\n");
        render("default", &format!("{header}{body}"))
    };
    with("{ numbering: A }").shows("Figure A Figure A: View a 1 Table A: Sales");
    let out = with("{ table-position: top, position: top, caption: { bold: true, uppercase: true, align: left, size: 8pt } }");
    let text = out.text();
    assert!(text.contains("TABLE 1: SALES a 1"), "{text}");
    // The caption is what is left to show.
    let out = with("false");
    out.shows("View View");
    out.shows("Sales");
    assert!(!out.text().contains("Figure"));
    assert_eq!(out.warnings.len(), 1, "{:?}", out.warnings);
}

#[test]
fn hostile_names_and_captions() {
    let bad = [
        "\"][#read(\\\"secret.txt\\\")]",
        "#read(&quot;secret.txt&quot;)",
        "a-from",
        "anchor-1",
        "\\",
        "x>]#panic()",
    ];
    for name in bad {
        let md = format!(
            "[](#{0}) [#](<#{0}>) <a href='#{0}'>#</a>\n\n<a id='{0}'></a>\n![](i.png \"#panic() ] $x\")\n\n[](#nope\"\\])\n\n\
             <!-- list-of-figures -->\n",
            name
        );
        for template in ["default", "report"] {
            let out = render(template, &md);
            assert!(!out.text().contains("TOPSECRET"), "{:?}", out.pages);
            out.shows("#panic() ] $x");
        }
    }
    let labels = "---\nlabels: { figure: '\")#panic(\"', section: \"#panic()\", list-of-figures: \"]#panic()\" }\n\
                  figures: { numbering: '1\"#' }\n---\n\
                  <!-- list-of-figures -->\n\n<a id=a></a>![](i.png \"x\")\n\n[](#a)\n";
    render("report", labels).shows("]#panic()");
}

#[test]
fn a_target_inside_its_own_caption_or_note_is_harmless() {
    for md in [
        "<a id=t></a>\n\nTable: see [](#t)\n\n| a |\n|---|\n| [](#t) |\n\n<!-- list-of-tables -->\n",
        "a[^1] [](#n)\n\n[^1]: <a id=n></a>![](i.png \"x\") [^1] [](#n)\n",
        "<table><tr><th><a id=u></a>\n\n![](i.png \"x\")\n\n</th></tr><tr><td>[](#u)</td></tr></table>\n",
        "[<a id=z></a>](#z)\n\n<a id=y></a>\n\n<a id=y></a>\n",
        "# [](#a)\n\n# A\n\n[](#a) [](#)\n",
    ] {
        render("default", md);
        render("report", md);
    }
}

#[test]
fn many_references_stay_fast() {
    let mut md = "<a id=t></a>\n\n".repeat(3000);
    md.push_str(&format!("Table: x\n\n{TABLE}\n"));
    for i in 0..400 {
        md.push_str(&format!("<a id=f{i}></a>\n![](i.png \"c\")\n\n[](#f{i}) "));
        md.push_str(&"[](#t) [# #](#t)".repeat(10));
        md.push_str("\n\n");
    }
    let start = Instant::now();
    render("default", &md).shows("Figure 400");
    assert!(
        start.elapsed() < Duration::from_secs(60),
        "{:?}",
        start.elapsed()
    );
}
