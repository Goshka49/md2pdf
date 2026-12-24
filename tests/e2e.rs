//! End-to-end tests: run() produces a real PDF, with landscape pages.

use std::path::Path;

use clap::Parser;
use md2pdf::compile::compile_doc;
use md2pdf::{prepare, run, Args};

/// 1 mm in points.
const MM: f64 = 2.834645669291339;

fn test_args(input: &Path, output: &Path, style: Option<&Path>) -> Args {
    Args {
        output: Some(output.to_path_buf()),
        style: style.map(|p| p.to_path_buf()),
        ..Args::parse_from([std::ffi::OsStr::new("md2pdf"), input.as_os_str()])
    }
}

/// Pages (width, height) of a document, with extra arguments.
fn render(dir: &Path, md: &str, extra: &[&str]) -> Vec<(f64, f64)> {
    let input = dir.join("doc.md");
    std::fs::write(&input, md).unwrap();
    let mut argv = vec!["md2pdf", input.to_str().unwrap()];
    argv.extend(extra);
    let args = Args::parse_from(argv);
    let warnings = prepare(&args).unwrap().warnings;
    assert!(warnings.is_empty(), "{warnings:?}");
    pages_of(&args)
}

/// Pages (width, height) of an existing document.
fn page_sizes(input: &Path, style: Option<&Path>) -> Vec<(f64, f64)> {
    pages_of(&test_args(input, Path::new("unused.pdf"), style))
}

fn pages_of(args: &Args) -> Vec<(f64, f64)> {
    let doc = prepare(args).unwrap();
    compile_doc(&doc.source, &doc.access, &doc.template)
        .unwrap()
        .pages()
        .iter()
        .map(|p| (p.frame.size().x.to_pt(), p.frame.size().y.to_pt()))
        .collect()
}

fn markdown_mixed() -> String {
    let mut md = String::from("# Report\n\nAn introduction. **Bold** and accents: éàœ.\n\n");
    md.push_str("| Column A | Column B |\n|---|---|\n");
    md.push_str("| 1 | 2 |\n");
    // Very wide cell: forces landscape.
    md.push_str("| ");
    md.push_str(&"x".repeat(120));
    md.push_str(" | end |\n\n");
    md.push_str("Final paragraph.\n");
    md
}

#[test]
fn mixed_document_produces_portrait_landscape_portrait() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("mixed.md");
    let output = dir.path().join("mixed.pdf");
    std::fs::write(&input, markdown_mixed()).unwrap();

    run(test_args(&input, &output, None)).unwrap();

    let bytes = std::fs::read(&output).unwrap();
    assert!(bytes.starts_with(b"%PDF-"), "no PDF header");
    assert!(bytes.len() > 5000, "PDF too small: {} bytes", bytes.len());

    // Same source, inspected to check the page geometry.
    let pages = page_sizes(&input, None);

    assert!(pages.len() >= 3, "expected >= 3 pages, got {}", pages.len());
    assert!(
        pages[0].0 < pages[0].1,
        "page 0 is not portrait: {:?}",
        pages[0]
    );
    assert!(
        pages[1].0 > pages[1].1,
        "page 1 is not landscape: {:?}",
        pages[1]
    );
    let last = pages.last().unwrap();
    assert!(last.0 < last.1, "last page is not portrait: {:?}", last);
}

#[test]
fn empty_markdown_produces_valid_pdf() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("empty.md");
    let output = dir.path().join("empty.pdf");
    std::fs::write(&input, "").unwrap();

    run(test_args(&input, &output, None)).unwrap();

    let bytes = std::fs::read(&output).unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    let pages = page_sizes(&input, None);
    assert!(!pages.is_empty(), "PDF without pages");
}

#[test]
fn missing_image_warns_but_succeeds() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("missing_img.md");
    let output = dir.path().join("missing_img.pdf");
    std::fs::write(&input, "# Title\n\n![missing](nope.png)\n").unwrap();

    let result = prepare(&test_args(&input, &output, None)).unwrap();
    assert!(
        result.warnings.iter().any(|w| w.contains("nope.png")),
        "no warning about the missing image: {:?}",
        result.warnings
    );
    assert!(
        result.source.contains("missing image"),
        "no placeholder in the body"
    );

    run(test_args(&input, &output, None)).unwrap();
    let bytes = std::fs::read(&output).unwrap();
    assert!(
        bytes.starts_with(b"%PDF-"),
        "invalid PDF with a missing image"
    );
}

#[test]
fn footnote_and_quote_with_wide_blocks_produce_pdf() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("wide_blocks.md");
    let output = dir.path().join("wide_blocks.pdf");
    let md = format!(
        "# T\n\nA note.[^n] and a quote.\n\n> quote with a block\n>\n>     ```\n>     {}\n>     ```\n>\n> end.\n>\n\n[^n]: note with a block\n\n        ```\n        {}\n        ```\n",
        "z".repeat(100),
        "y".repeat(100)
    );
    std::fs::write(&input, md).unwrap();

    run(test_args(&input, &output, None)).unwrap();
    let bytes = std::fs::read(&output).unwrap();
    assert!(bytes.starts_with(b"%PDF-"), "invalid PDF");
}

#[test]
fn custom_style_with_include_works() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("inc.md");
    let output = dir.path().join("inc.pdf");
    let style_path = dir.path().join("style.typ");
    let partial_path = dir.path().join("partial.typ");
    std::fs::write(&partial_path, "#set text(size: 10pt)\n").unwrap();
    std::fs::write(
        &style_path,
        "#include \"partial.typ\"\n#set page(width: 148mm, height: 210mm)\n",
    )
    .unwrap();
    std::fs::write(&input, "# T\n\nBody.\n").unwrap();

    run(test_args(&input, &output, Some(&style_path))).unwrap();
    let bytes = std::fs::read(&output).unwrap();
    assert!(bytes.starts_with(b"%PDF-"), "invalid PDF with #include");
}

#[test]
fn sample_document_renders_with_landscape_pages() {
    let dir = tempfile::tempdir().unwrap();
    let input = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/sample.md");
    let output = dir.path().join("sample.pdf");

    run(test_args(&input, &output, None)).unwrap();

    let bytes = std::fs::read(&output).unwrap();
    assert!(bytes.starts_with(b"%PDF-"), "no PDF header");

    let pages = page_sizes(&input, None);

    assert!(pages.len() >= 3, "expected >= 3 pages, got {}", pages.len());
    assert!(
        pages.iter().any(|(w, h)| w > h),
        "no landscape page in the sample: {:?}",
        pages
    );
    assert!(
        pages.iter().any(|(w, h)| w < h),
        "no portrait page in the sample: {:?}",
        pages
    );
}

#[test]
fn custom_style_replaces_default_and_derives_landscape() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("custom.md");
    let output = dir.path().join("custom.pdf");
    let style_path = dir.path().join("style.typ");
    std::fs::write(
        &style_path,
        "// Minimal style: A5.\n#set page(width: 148mm, height: 210mm)\n",
    )
    .unwrap();
    std::fs::write(&input, markdown_mixed()).unwrap();

    run(test_args(&input, &output, Some(&style_path))).unwrap();
    let bytes = std::fs::read(&output).unwrap();
    assert!(bytes.starts_with(b"%PDF-"));

    let pages = page_sizes(&input, Some(&style_path));

    let portrait_w = 148.0 * MM;
    let landscape_w = 210.0 * MM;
    assert!(
        (pages[0].0 - portrait_w).abs() < 1.0,
        "page 0 width {} != 148mm",
        pages[0].0
    );
    assert!(
        pages
            .iter()
            .any(|(w, h)| (w - landscape_w).abs() < 1.0 && h < w),
        "no landscape page 210mm wide: {:?}",
        pages
    );
}

#[test]
fn quasi_empty_inputs_produce_single_page_pdf() {
    for (name, md) in [
        ("empty", ""),
        ("blank", "\n\n   \n"),
        ("heading", "# T\n"),
        ("rule", "---\n"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join(format!("{name}.md"));
        let output = dir.path().join(format!("{name}.pdf"));
        std::fs::write(&input, md).unwrap();

        run(test_args(&input, &output, None)).unwrap();
        assert!(
            std::fs::read(&output).unwrap().starts_with(b"%PDF-"),
            "{name}: no PDF"
        );

        let pages = page_sizes(&input, None);
        assert_eq!(pages.len(), 1, "{name}: {} pages", pages.len());
    }
}

#[test]
fn accents_and_missing_image_still_produce_pdf() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("accents.md");
    let output = dir.path().join("accents.pdf");
    std::fs::write(&input, "Café naïve : éàœ ![missing](none.png)\n").unwrap();

    run(test_args(&input, &output, None)).unwrap();
    assert!(
        std::fs::read(&output).unwrap().starts_with(b"%PDF-"),
        "invalid PDF with accents and a missing image"
    );
}

#[test]
fn wide_narrow_wide_switches_twice() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("switch.md");
    let output = dir.path().join("switch.pdf");
    let md = format!(
        "```\n{}\n```\n\ntext\n\n```\n{}\n```\n",
        "y".repeat(100),
        "z".repeat(100)
    );
    std::fs::write(&input, &md).unwrap();

    run(test_args(&input, &output, None)).unwrap();
    assert!(std::fs::read(&output).unwrap().starts_with(b"%PDF-"));

    let pages = page_sizes(&input, None);
    assert_eq!(pages.len(), 3, "pages: {:?}", pages);
    assert!(pages[0].0 > pages[0].1, "page 0 landscape: {:?}", pages[0]);
    assert!(pages[1].0 < pages[1].1, "page 1 portrait: {:?}", pages[1]);
    assert!(pages[2].0 > pages[2].1, "page 2 landscape: {:?}", pages[2]);
}

#[test]
fn trailing_wide_block_leaves_last_page_landscape() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("trailing.md");
    let output = dir.path().join("trailing.pdf");
    let md = format!("text\n\n```\n{}\n```\n", "q".repeat(100));
    std::fs::write(&input, &md).unwrap();

    run(test_args(&input, &output, None)).unwrap();
    assert!(std::fs::read(&output).unwrap().starts_with(b"%PDF-"));

    let pages = page_sizes(&input, None);
    let last = pages.last().unwrap();
    assert!(last.0 > last.1, "last page is not landscape: {:?}", pages);
}

#[test]
fn ordered_list_with_start_produces_pdf() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("ordered.md");
    let output = dir.path().join("ordered.pdf");
    std::fs::write(&input, "3. one\n4. two\n\n   - nested\n").unwrap();

    run(test_args(&input, &output, None)).unwrap();
    assert!(
        std::fs::read(&output).unwrap().starts_with(b"%PDF-"),
        "invalid PDF with a list starting at 3"
    );

    let result = prepare(&test_args(&input, &output, None)).unwrap();
    assert!(
        result.source.contains("#enum(start: 3)"),
        "list start not applied: {}",
        result.source
    );
}

const REPORT: &str = "---
title: Report
confidential: |
    **Restricted** circulation

    Second paragraph.
author: A
recipients:
  - name: B
revisions:
  - version: 1.10
---

## Part

Text.
";

#[test]
fn report_has_cover_contents_and_history_pages() {
    let dir = tempfile::tempdir().unwrap();
    // Cover, contents, body, revisions.
    assert_eq!(render(dir.path(), REPORT, &["-t", "report"]).len(), 4);
    assert_eq!(
        render(dir.path(), REPORT, &["-t", "report", "--no-toc"]).len(),
        3
    );
}

#[test]
fn report_without_metadata_has_no_cover() {
    let dir = tempfile::tempdir().unwrap();
    let pages = render(dir.path(), "# T\n", &["-t", "report", "--no-toc"]);
    assert_eq!(pages.len(), 1);
}

#[test]
fn metadata_can_select_a_template_folder_based_on_report() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("brand");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("logo.png"), include_bytes!("fixtures/1x1.png")).unwrap();
    std::fs::write(
        folder.join("template.typ"),
        "#import \"/@templates/report/template.typ\": report\n\
         #let template(meta, body) = report(meta, body, logo: image(\"logo.png\"))\n",
    )
    .unwrap();
    let md = "---\ntitle: T\ntemplate: ./brand\ntoc: false\n---\ntext\n";
    assert_eq!(render(dir.path(), md, &[]).len(), 2);
}

#[test]
fn image_outside_the_document_folder_is_found() {
    let dir = tempfile::tempdir().unwrap();
    let docs = dir.path().join("docs");
    std::fs::create_dir(&docs).unwrap();
    std::fs::write(
        dir.path().join("my image.png"),
        include_bytes!("fixtures/1x1.png"),
    )
    .unwrap();
    let allow = dir.path().to_str().unwrap();
    render(&docs, "![](../my%20image.png)\n", &["--allow", allow]);
}

#[test]
fn style_adjusts_a_template() {
    let dir = tempfile::tempdir().unwrap();
    let style = dir.path().join("a5.typ");
    std::fs::write(&style, "#set page(paper: \"a5\")\n").unwrap();
    let pages = render(
        dir.path(),
        "text\n",
        &["-t", "report", "--no-toc", "-s", style.to_str().unwrap()],
    );
    assert!((pages[0].0 - 148.0 * MM).abs() < 1.0, "{pages:?}");
}

const LANDSCAPE: fn(&(f64, f64)) -> bool = |(w, h)| w > h;

fn table(columns: usize, cell: &str, rows: usize) -> String {
    let row = |c: &str| format!("{}|\n", format!("| {c} ").repeat(columns));
    format!("{}{}{}", row(cell), row("---"), row(cell).repeat(rows))
}

#[test]
fn table_orientation_follows_the_real_page_width() {
    let dir = tempfile::tempdir().unwrap();
    let md = table(5, "identifier", 2);
    assert!(!render(dir.path(), &md, &[]).iter().any(LANDSCAPE));
    // The same table no longer fits on an A6 page.
    let style = dir.path().join("a6.typ");
    std::fs::write(&style, "#set page(paper: \"a6\")\n").unwrap();
    let a6 = render(dir.path(), &md, &["-s", style.to_str().unwrap()]);
    assert!(a6.iter().all(LANDSCAPE), "{a6:?}");
}

#[test]
fn long_sentences_do_not_force_landscape() {
    let dir = tempfile::tempdir().unwrap();
    let md = table(2, &"some short words ".repeat(20), 2);
    assert!(!render(dir.path(), &md, &[]).iter().any(LANDSCAPE));
}

#[test]
fn code_turns_only_when_its_lines_would_wrap() {
    let dir = tempfile::tempdir().unwrap();
    let code = |n: usize| format!("```\n{}\n```\n", "x".repeat(n));
    for template in ["default", "report"] {
        let args = ["-t", template, "--no-toc"];
        assert!(!render(dir.path(), &code(80), &args).iter().any(LANDSCAPE));
        assert!(render(dir.path(), &code(120), &args).iter().any(LANDSCAPE));
    }
}

#[test]
fn long_table_continues_on_the_next_pages() {
    let dir = tempfile::tempdir().unwrap();
    assert!(render(dir.path(), &table(2, "a", 100), &[]).len() >= 3);
}

#[test]
fn page_break_inside_a_landscape_zone() {
    let dir = tempfile::tempdir().unwrap();
    let md = "<!-- landscape -->\na\n<!-- page-break -->\nb\n<!-- /landscape -->\n\nc\n";
    let pages = render(dir.path(), md, &[]);
    assert_eq!(
        pages.iter().map(LANDSCAPE).collect::<Vec<_>>(),
        [true, true, false]
    );
}

#[test]
fn shared_settings_are_read_from_a_parent_folder() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("logo.png"),
        include_bytes!("fixtures/1x1.png"),
    )
    .unwrap();
    std::fs::write(
        dir.path().join("md2pdf.yaml"),
        "template: report\nlogo: logo.png\ntoc: false\n",
    )
    .unwrap();
    let docs = dir.path().join("a/b");
    std::fs::create_dir_all(&docs).unwrap();
    // Cover (title taken from the document) and body.
    assert_eq!(render(&docs, "# T\n\ntext\n", &[]).len(), 2);
    // The document takes precedence over shared settings.
    let md = "---\ntoc: true\n---\n# T\n\n## A\n";
    assert_eq!(render(&docs, md, &[]).len(), 3);
}

#[test]
fn new_template_is_usable_as_is() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("brand");
    run(Args::parse_from([
        "md2pdf",
        "--new-template",
        folder.to_str().unwrap(),
    ]))
    .unwrap();
    let md =
        "---\ntemplate: ./brand\nauthor: A\ndate: B\nreference: C\nlogo: l.png\n---\n# T\n\n## A\n";
    std::fs::write(dir.path().join("l.png"), include_bytes!("fixtures/1x1.png")).unwrap();
    // Cover, contents, body, last page.
    assert_eq!(render(dir.path(), md, &[]).len(), 4);
    // An existing folder is never overwritten.
    let again = Args::parse_from(["md2pdf", "--new-template", folder.to_str().unwrap()]);
    assert!(run(again).is_err());
}

#[test]
fn cover_and_last_page_accept_every_kind_of_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name);
    std::fs::write(path("background.png"), include_bytes!("fixtures/1x1.png")).unwrap();
    std::fs::write(path("source.md"), "cover\n").unwrap();
    run(test_args(&path("source.md"), &path("cover.pdf"), None)).unwrap();
    std::fs::write(path("page.md"), "# $title$\n\n$page$ / $pages$\n").unwrap();
    std::fs::write(path("page.typ"), "#let page(meta) = [End of #meta.title]\n").unwrap();
    for page in [
        "background.png",
        "cover.pdf",
        "page.md",
        "page.typ",
        "{ background: cover.pdf, content: page.md, align: bottom left }",
    ] {
        let md = format!("---\ntoc: false\ncover: {page}\nlast-page: {page}\n---\n# T\n\ntext\n");
        let pages = render(dir.path(), &md, &["-t", "report"]);
        assert_eq!(pages.len(), 3, "{page}");
    }
    let md = "---\ntoc: false\ncover: false\n---\n# T\n\ntext\n";
    assert_eq!(render(dir.path(), md, &["-t", "report"]).len(), 1);
}

#[test]
fn page_settings_can_be_overridden_by_the_document() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("brand");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(
        folder.join("template.yaml"),
        "cover: false\ntoc: false\nfont-size: 12pt\nwatermark: X\nnumbering: true\n\
         page:\n  format: a5\n  margins: { top: 1cm }\nfooter: $page$\n",
    )
    .unwrap();
    let md = "---\ntemplate: ./brand\n---\ntext\n";
    assert!((render(dir.path(), md, &[])[0].0 - 148.0 * MM).abs() < 1.0);
    let md = "---\ntemplate: ./brand\npage: { format: letter }\nfooter: false\n---\ntext\n";
    assert!((render(dir.path(), md, &[])[0].0 - 612.0).abs() < 1.0);
}

#[test]
fn captions_number_figures_and_tables() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("i.png"), include_bytes!("fixtures/1x1.png")).unwrap();
    std::fs::write(
        dir.path().join("doc.md"),
        "Table: The *lots*\n\n| a |\n|---|\n| 1 |\n\n![](i.png \"View\")\n",
    )
    .unwrap();
    let args = test_args(&dir.path().join("doc.md"), Path::new("x.pdf"), None);
    let source = prepare(&args).unwrap().source;
    assert!(source.contains("caption: [The _lots_]"), "{source}");
    assert!(source.contains("caption: [View]"), "{source}");
    pages_of(&args);
}

/// Whole text of the rendered document.
fn text_of(dir: &Path, md: &str, extra: &[&str]) -> String {
    fn walk(frame: &typst::layout::Frame, out: &mut String) {
        for (_, item) in frame.items() {
            match item {
                typst::layout::FrameItem::Group(group) => walk(&group.frame, out),
                typst::layout::FrameItem::Text(text) => {
                    out.push_str(&text.text);
                    out.push(' ');
                }
                _ => {}
            }
        }
    }
    let input = dir.join("doc.md");
    std::fs::write(&input, md).unwrap();
    let mut argv = vec!["md2pdf", input.to_str().unwrap()];
    argv.extend(extra);
    let doc = prepare(&Args::parse_from(argv)).unwrap();
    let compiled = compile_doc(&doc.source, &doc.access, &doc.template).unwrap();
    let mut out = String::new();
    for page in compiled.pages() {
        walk(&page.frame, &mut out);
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn generated_texts_follow_the_document_language() {
    let dir = tempfile::tempdir().unwrap();
    let doc = |header: &str, text: &str| {
        format!(
            "---\n{header}recipients: [{{ name: A }}]\nrevisions: [{{ version: 1 }}]\n---\n\
             # T\n\n{text}\n\nTable: X\n\n| a |\n|---|\n| 1 |\n"
        )
    };
    let en = "This document describes the results of the yearly security review.";
    let fr = "Ce document présente les résultats de la vérification annuelle de sécurité.";
    let de = "Dieses Dokument beschreibt die Ergebnisse der jährlichen Überprüfung.";
    let report = ["-t", "report", "--toc"];
    for (header, text, extra, expected) in [
        (
            "",
            en,
            None,
            ["Contents", "Recipients", "Revision history", "Table 1"],
        ),
        (
            "",
            fr,
            None,
            [
                "Table des matières",
                "Destinataires",
                "Évolution",
                "Tableau 1",
            ],
        ),
        (
            "",
            de,
            None,
            [
                "Inhaltsverzeichnis",
                "Empfänger",
                "Änderungsverlauf",
                "Tabelle 1",
            ],
        ),
        // The setting wins over detection, and the command line over both.
        (
            "lang: es\n",
            en,
            None,
            ["Índice", "Destinatarios", "Historial", "Tabla 1"],
        ),
        (
            "lang: es\n",
            en,
            Some("pt-BR"),
            ["Sumário", "Destinatários", "Histórico", "Tabela 1"],
        ),
    ] {
        let mut args = report.to_vec();
        if let Some(lang) = extra {
            args.extend(["--lang", lang]);
        }
        let out = text_of(dir.path(), &doc(header, text), &args);
        for word in expected {
            assert!(out.contains(word), "{word} missing from: {out}");
        }
    }
}

#[test]
fn labels_are_available_and_can_be_overridden() {
    let dir = tempfile::tempdir().unwrap();
    let md = "---\nlang: fr\nfooter: $notice$\n---\n# T\n";
    let out = text_of(dir.path(), md, &["-t", "report"]);
    assert!(out.contains("Tous droits réservés"), "{out}");
    let md =
        "---\nlang: pl\nlabels: { recipients: Odbiorcy }\nrecipients: [{ name: A }]\n---\n# T\n";
    let out = text_of(dir.path(), md, &["-t", "report"]);
    assert!(out.contains("Odbiorcy") && out.contains("Company"), "{out}");
}

#[test]
fn typst_files_draw_the_margins_and_backgrounds() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["header", "footer", "background", "cover"] {
        std::fs::write(
            dir.path().join(format!("{name}.typ")),
            format!("#let page(meta) = [#place(top + left)[{name}: \\$client\\$]]\n"),
        )
        .unwrap();
    }
    let settings = "page: { background: background.typ, background-landscape: background.typ }\n\
         header: header.typ\nfooter: footer.typ\ntoc: false\n\
         cover: { background: background.typ, content: cover.typ }\n";
    let md = format!("---\nclient: ACME\n{settings}---\n# T\n\ntext\n");
    let out = text_of(dir.path(), &md, &["-t", "report"]);
    for (word, count) in [
        ("header: ACME", 1),
        ("footer: ACME", 1),
        ("background: ACME", 2),
        ("cover: ACME", 1),
    ] {
        assert_eq!(out.matches(word).count(), count, "{word} in {out}");
    }
    let input = dir.path().join("doc.md");
    std::fs::write(&input, format!("---\n{settings}---\n# T\n")).unwrap();
    let args = Args::parse_from(["md2pdf", input.to_str().unwrap(), "-t", "report"]);
    let warnings = prepare(&args).unwrap().warnings;
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("header: field $client$")),
        "{warnings:?}"
    );
}

/// Font sizes and colors of the letters of a word, in document order.
fn looks_of(dir: &Path, header: &str, body: &str, word: &str) -> Vec<(f64, String)> {
    fn walk(frame: &typst::layout::Frame, word: &str, out: &mut Vec<(f64, String)>) {
        for (_, item) in frame.items() {
            match item {
                typst::layout::FrameItem::Group(group) => walk(&group.frame, word, out),
                typst::layout::FrameItem::Text(text) if text.text.contains(word) => {
                    let fill = match &text.fill {
                        typst::visualize::Paint::Solid(color) => color.to_hex().to_string(),
                        other => format!("{other:?}"),
                    };
                    out.push((text.size.to_pt(), fill));
                }
                _ => {}
            }
        }
    }
    let input = dir.join("doc.md");
    std::fs::write(&input, format!("---\n{header}\n---\n{body}")).unwrap();
    let args = Args::parse_from([
        "md2pdf",
        input.to_str().unwrap(),
        "-t",
        "report",
        "--no-toc",
    ]);
    let doc = prepare(&args).unwrap();
    let compiled = compile_doc(&doc.source, &doc.access, &doc.template).unwrap();
    let mut out = Vec::new();
    for page in compiled.pages() {
        walk(&page.frame, word, &mut out);
    }
    out
}

#[test]
fn text_and_heading_levels_can_be_styled() {
    let dir = tempfile::tempdir().unwrap();
    let header = "cover: false\ntext-color: \"#112233\"\nline-spacing: 1.15\n\
         paragraph-spacing: 8pt\nfont: [IBM Plex Sans, DejaVu Sans Mono]\nnumbering: \"I.a\"\n\
         headings:\n  underline: false\n  font: IBM Plex Sans\n\
         \x20 level-1: { size: 20pt, color: \"#445566\", bold: false, italic: true, \
         underline: true, uppercase: true, align: center, above: 24pt, below: 6pt }\n\
         \x20 level-2: { size: 15pt }";
    let body = "# T\n\n## One\n\nplain\n\n### Two\n\nend\n";
    let look = |word: &str| looks_of(dir.path(), header, body, word);
    let heading = look("ONE");
    assert_eq!(heading[0].0, 20.0, "{heading:?}");
    assert!(heading[0].1.contains("#445566"), "{heading:?}");
    assert_eq!(look("Two")[0].0, 15.0);
    assert!(look("plain")[0].1.contains("#112233"));
    let text = text_of(
        dir.path(),
        &format!("---\n{header}\n---\n{body}"),
        &["-t", "report", "--no-toc"],
    );
    assert!(text.contains("I ONE") && text.contains("I.a"), "{text}");
}

#[test]
fn tables_can_be_styled() {
    let dir = tempfile::tempdir().unwrap();
    let body = "| Head |\n|---|\n| cell |\n";
    let header = "table: { header-color: \"#0b3d2e\", header-text-color: \"#ffeedd\", \
                  border: \"#999999\", border-width: 0.5pt }";
    let look = looks_of(dir.path(), header, body, "Head");
    assert!(look[0].1.contains("#ffeedd"), "{look:?}");
    looks_of(dir.path(), "table: { border: false }", body, "Head");
}

#[test]
fn title_is_shown_without_a_cover() {
    let dir = tempfile::tempdir().unwrap();
    let title = |header: &str| looks_of(dir.path(), header, "# Name\n\ntext\n", "Name");
    // Once on the page, once more in the footer.
    let default = title("cover: false");
    assert_eq!(default[0].0, 19.0, "{default:?}");
    let styled =
        title("cover: false\ntitle-style: { size: 30pt, color: \"#1f5fa8\", bold: false }");
    assert_eq!(styled[0].0, 30.0, "{styled:?}");
    assert!(styled[0].1.contains("#1f5fa8"), "{styled:?}");
}

#[test]
fn choices_are_made_in_yaml_only() {
    let dir = tempfile::tempdir().unwrap();
    let brand = dir.path().join("brand");
    std::fs::create_dir(&brand).unwrap();
    std::fs::write(
        brand.join("template.yaml"),
        "level: A\nfooter: { left: $level$, center: $legal$ }\nchoices:\n  level:\n    \
         A: { level: Public }\n    \
         B: { level: B - Internal, legal: \"$title$, property of $client$\" }\n",
    )
    .unwrap();
    let brand = brand.to_str().unwrap();
    let text = |header: &str| {
        let md = format!("---\n{header}lang: en\n---\n# Plan\n\nText.\n");
        let out = text_of(dir.path(), &md, &["-t", brand]);
        let input = dir.path().join("doc.md");
        let argv = ["md2pdf", input.to_str().unwrap(), "-t", brand];
        (prepare(&Args::parse_from(argv)).unwrap().warnings, out)
    };
    let (warnings, out) = text("");
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(out.contains("Public"), "{out}");
    let (warnings, out) = text("level: B\nclient: Acme\n");
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(out.contains("B - Internal"), "{out}");
    assert!(out.contains("property of Acme"), "{out}");
    let (warnings, out) = text("level: false\n");
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(!out.contains("Public"), "{out}");
}

#[test]
fn nothing_is_required_from_a_document() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md");
    std::fs::write(&path, "Only a text.\n").unwrap();
    let starter = dir.path().join("starter");
    md2pdf::template::Template::create(&starter).unwrap();
    for template in ["default", "report", starter.to_str().unwrap()] {
        let argv = ["md2pdf", path.to_str().unwrap(), "-t", template];
        let doc = prepare(&Args::parse_from(argv)).unwrap();
        assert!(doc.warnings.is_empty(), "{template}: {:?}", doc.warnings);
        compile_doc(&doc.source, &doc.access, &doc.template).unwrap();
    }
}

#[test]
fn columns_of_the_tables_are_chosen_in_yaml() {
    let dir = tempfile::tempdir().unwrap();
    let data = "recipients:\n  - { name: Ana, team: Network, role: [reader] }\n  - Bo\n\
                revisions: [{ version: 1.10, ticket: T-42, author: Hidden }]\n";
    let text = |settings: &str| {
        let md = format!("---\nlang: en\n{data}{settings}---\n# Plan\n\nText.\n");
        text_of(dir.path(), &md, &["-t", "report", "--no-toc"])
    };
    let out = text("");
    for expected in ["Company", "Approver", "Ver.", "Approval", "Hidden", "Bo"] {
        assert!(out.contains(expected), "{expected}: {out}");
    }
    let out = text(
        "revisions-table:\n  font-size: 9pt\n  header-color: \"#336699\"\n  columns:\n    \
         - version\n    - { field: ticket, title: Request, width: 1fr, align: left }\n\
         recipients-table: { columns: [name, team, reader] }\n",
    );
    for expected in ["Ver.", "Request", "T-42", "team", "Network", "Network X"] {
        assert!(out.contains(expected), "{expected}: {out}");
    }
    assert!(!out.contains("Approv") && !out.contains("Hidden"), "{out}");
    let out = text("revisions-table: false\nrecipients-table: false\n");
    assert!(
        !out.contains("Revision history") && !out.contains("Recipients"),
        "{out}"
    );
}

/// Lines drawn in the text color of links: distance below the baseline of the
/// link and length, both in points.
fn link_lines(template: &str, link: &str) -> Vec<(f64, f64)> {
    use typst::layout::{Frame, FrameItem, Point};
    use typst::visualize::Geometry;
    fn walk(frame: &Frame, at: Point, texts: &mut Vec<f64>, lines: &mut Vec<(f64, f64)>) {
        for (pos, item) in frame.items() {
            let pos = at + *pos;
            match item {
                FrameItem::Group(group) => walk(&group.frame, pos, texts, lines),
                FrameItem::Text(text) if text.text.contains("group") => texts.push(pos.y.to_pt()),
                FrameItem::Shape(shape, _) => {
                    if let Geometry::Line(end) = shape.geometry {
                        lines.push((pos.y.to_pt(), end.x.to_pt()));
                    }
                }
                _ => {}
            }
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("doc.md");
    let md = format!("---\ncover: false\nfooter: false\nheader: false\n---\n\n{link}\n");
    std::fs::write(&input, md).unwrap();
    let args = Args::parse_from([
        "md2pdf",
        input.to_str().unwrap(),
        "-t",
        template,
        "--no-toc",
    ]);
    let doc = prepare(&args).unwrap();
    let compiled = compile_doc(&doc.source, &doc.access, &doc.template).unwrap();
    let (mut texts, mut lines) = (Vec::new(), Vec::new());
    for page in compiled.pages() {
        walk(&page.frame, Point::zero(), &mut texts, &mut lines);
    }
    assert_eq!(texts.len(), 1, "one line of text is expected");
    lines.iter().map(|(y, len)| (y - texts[0], *len)).collect()
}

#[test]
fn links_have_an_unbroken_line_clear_of_the_letters() {
    for template in ["report", "default"] {
        let lines = link_lines(template, "[documentation, group page](https://example.org)");
        assert_eq!(lines.len(), 1, "{template}: broken line {lines:?}");
        let (below, length) = lines[0];
        // Round letters go slightly below the baseline: the line stays away.
        assert!((1.5..3.0).contains(&below), "{template}: {lines:?}");
        assert!(length > 80.0, "{template}: {lines:?}");
    }
}

/// Pieces of text of each page: (text, left, right, baseline).
fn positions_of(dir: &Path, md: &str, extra: &[&str]) -> Vec<Vec<(String, f64, f64, f64)>> {
    fn walk(frame: &typst::layout::Frame, x: f64, y: f64, out: &mut Vec<(String, f64, f64, f64)>) {
        for (point, item) in frame.items() {
            let (x, y) = (x + point.x.to_pt(), y + point.y.to_pt());
            match item {
                typst::layout::FrameItem::Group(group) => walk(&group.frame, x, y, out),
                typst::layout::FrameItem::Text(text) => {
                    out.push((text.text.to_string(), x, x + text.width().to_pt(), y));
                }
                _ => {}
            }
        }
    }
    let input = dir.join("doc.md");
    std::fs::write(&input, md).unwrap();
    let mut argv = vec!["md2pdf", input.to_str().unwrap()];
    argv.extend(extra);
    let doc = prepare(&Args::parse_from(argv)).unwrap();
    let compiled = compile_doc(&doc.source, &doc.access, &doc.template).unwrap();
    let pages = compiled.pages().iter();
    pages
        .map(|page| {
            let mut out = Vec::new();
            walk(&page.frame, 0.0, 0.0, &mut out);
            out
        })
        .collect()
}

/// No text runs over another one on the same line.
fn assert_no_overlap(pages: &[Vec<(String, f64, f64, f64)>]) {
    for page in pages {
        for (i, a) in page.iter().enumerate() {
            for b in &page[i + 1..] {
                let same_line = (a.3 - b.3).abs() < 2.0;
                let overlap = a.2.min(b.2) - a.1.max(b.1);
                assert!(!same_line || overlap < 0.1, "{a:?} overlaps {b:?}");
            }
        }
    }
}

#[test]
fn words_never_run_over_the_next_column() {
    let dir = tempfile::tempdir().unwrap();
    let md = "---\njustify: true\n---\n\n\
        | Name | Serial | Model | Role | Start of the identifier |\n|---|---|---|---|---|\n\
        | sda | X7KQ2MNP | ABC204080XYZ700 | Pool | 11aa22bb |\n\
        | sdb | T0P1R2QA0000Z55555AB | **ZZ8002CLJH-44E2** | Pool, shown as `sdf2` | 22bb33cc |\n\
        | sdc | 098765432109 | Hypervisor (USB, 256 GB) | Startup, `boot-pool` | 33cc44dd |\n";
    for template in ["default", "report"] {
        let pages = positions_of(dir.path(), md, &["-t", template, "--no-toc"]);
        assert_no_overlap(&pages);
        // The other columns give enough room: the words stay whole.
        for word in ["T0P1R2QA0000Z55555AB", "ABC204080XYZ700", "ZZ8002CLJH-44E2"] {
            let mut texts = pages.iter().flatten().map(|t| &t.0);
            assert!(texts.any(|t| t == word), "{template}: {word} is split");
        }
    }
}

#[test]
fn words_too_long_for_the_page_are_split() {
    let dir = tempfile::tempdir().unwrap();
    let (hash, code) = ("A1B2C3D4".repeat(8), "e5f6".repeat(11));
    let md = format!(
        "---\nauto-landscape: false\n---\n\n\
         | Hash | Code | Note |\n|---|---|---|\n| {hash} | `{code}` | plain text |\n"
    );
    for template in ["default", "report"] {
        let pages = positions_of(dir.path(), &md, &["-t", template, "--no-toc"]);
        assert_no_overlap(&pages);
        let all: String = pages.iter().flatten().map(|t| t.0.as_str()).collect();
        let all = all.replace('\u{200b}', "");
        assert!(all.contains(&hash) && all.contains(&code), "{all}");
    }
}

#[test]
fn blocks_measured_apart_and_in_the_document_keep_their_order() {
    let dir = tempfile::tempdir().unwrap();
    let wide = format!("| {} | end |\n|---|---|\n| a | b |\n", "x".repeat(120));
    let small = "| a | b |\n|---|---|\n| 1 | 2 |\n";
    // A note needs the whole document, unlike the other tables.
    let noted = wide.replace("| b |", "| b[^1] |");
    let md = format!(
        "# Report\n\n{small}\nText.\n\n{noted}\nText.\n\n{small}\nText.\n\n{wide}\nText.\n\n\
         [^1]: A note.\n"
    );
    let flipped: Vec<bool> = render(dir.path(), &md, &[])
        .iter()
        .map(|(width, height)| width > height)
        .collect();
    assert_eq!(flipped, [false, true, false, true, false]);
}

#[test]
fn nothing_of_the_measurements_stays_in_the_document() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("doc.md");
    let md = "---\nfigures: {list: true}\n---\n# A\n\n[](#b)\n\n| a |\n|---|\n| x[^1] |\n\n\
              ```\ncode\n```\n\n## B\n\n[^1]: Note.\n";
    std::fs::write(&input, md).unwrap();
    let args = test_args(&input, Path::new("unused.pdf"), None);
    let source = prepare(&args).unwrap().source;
    assert!(!source.contains("probe"), "{source}");
}
