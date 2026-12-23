//! Tests de bout en bout : run() produit un PDF réel, avec bascule paysage.

use std::path::Path;

use clap::Parser;
use md2pdf::compile::compile_doc;
use md2pdf::{prepare, run, Args};

/// 1 mm en points.
const MM: f64 = 2.834645669291339;

fn test_args(input: &Path, output: &Path, style: Option<&Path>) -> Args {
    Args {
        output: Some(output.to_path_buf()),
        style: style.map(|p| p.to_path_buf()),
        ..Args::parse_from([std::ffi::OsStr::new("md2pdf"), input.as_os_str()])
    }
}

/// Pages (largeur, hauteur) d'un document, avec des arguments supplémentaires.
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

/// Pages (largeur, hauteur) d'un document existant.
fn page_sizes(input: &Path, style: Option<&Path>) -> Vec<(f64, f64)> {
    pages_of(&test_args(input, Path::new("inutile.pdf"), style))
}

fn pages_of(args: &Args) -> Vec<(f64, f64)> {
    let doc = prepare(args).unwrap();
    compile_doc(&doc.source, &doc.base_dir, &doc.template)
        .unwrap()
        .pages()
        .iter()
        .map(|p| (p.frame.size().x.to_pt(), p.frame.size().y.to_pt()))
        .collect()
}

fn markdown_mixed() -> String {
    let mut md =
        String::from("# Rapport\n\nUn paragraphe d'introduction. **Gras** et accents : éàœ.\n\n");
    md.push_str("| Colonne A | Colonne B |\n|---|---|\n");
    md.push_str("| 1 | 2 |\n");
    // Cellule très large : force le passage en paysage.
    md.push_str("| ");
    md.push_str(&"x".repeat(120));
    md.push_str(" | fin |\n\n");
    md.push_str("Paragraphe final, enfin.\n");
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
    assert!(bytes.starts_with(b"%PDF-"), "pas de magic PDF");
    assert!(
        bytes.len() > 5000,
        "PDF anormalement petit : {} octets",
        bytes.len()
    );

    // Même assemblage, introspecté pour vérifier la géométrie des pages.
    let pages = page_sizes(&input, None);

    assert!(
        pages.len() >= 3,
        "attendu >= 3 pages, obtenu {}",
        pages.len()
    );
    assert!(
        pages[0].0 < pages[0].1,
        "page 0 pas en portrait : {:?}",
        pages[0]
    );
    assert!(
        pages[1].0 > pages[1].1,
        "page 1 pas en paysage : {:?}",
        pages[1]
    );
    let last = pages.last().unwrap();
    assert!(
        last.0 < last.1,
        "dernière page pas en portrait : {:?}",
        last
    );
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
    assert!(!pages.is_empty(), "PDF vide sans pages");
}

#[test]
fn missing_image_warns_but_succeeds() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("missing_img.md");
    let output = dir.path().join("missing_img.pdf");
    std::fs::write(&input, "# Titre\n\n![image absente](nope.png)\n").unwrap();

    let result = prepare(&test_args(&input, &output, None)).unwrap();
    assert!(
        result.warnings.iter().any(|w| w.contains("nope.png")),
        "pas de warning sur l'image manquante : {:?}",
        result.warnings
    );
    assert!(
        result.source.contains("image introuvable"),
        "placeholder absent du corps"
    );

    run(test_args(&input, &output, None)).unwrap();
    let bytes = std::fs::read(&output).unwrap();
    assert!(
        bytes.starts_with(b"%PDF-"),
        "PDF invalide malgré l'image manquante"
    );
}

#[test]
fn footnote_and_quote_with_wide_blocks_produce_pdf() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("wide_blocks.md");
    let output = dir.path().join("wide_blocks.pdf");
    let md = format!(
        "# T\n\nUne note.[^n] et une citation.\n\n> citation avec bloc\n>\n>     ```\n>     {}\n>     ```\n>\n> fin.\n>\n\n[^n]: note avec bloc\n\n        ```\n        {}\n        ```\n",
        "z".repeat(100),
        "y".repeat(100)
    );
    std::fs::write(&input, md).unwrap();

    run(test_args(&input, &output, None)).unwrap();
    let bytes = std::fs::read(&output).unwrap();
    assert!(bytes.starts_with(b"%PDF-"), "PDF invalide");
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
    std::fs::write(&input, "# T\n\nCorps.\n").unwrap();

    run(test_args(&input, &output, Some(&style_path))).unwrap();
    let bytes = std::fs::read(&output).unwrap();
    assert!(bytes.starts_with(b"%PDF-"), "PDF invalide avec #include");
}

#[test]
fn sample_document_renders_with_landscape_pages() {
    let dir = tempfile::tempdir().unwrap();
    let input = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/sample.md");
    let output = dir.path().join("sample.pdf");

    run(test_args(&input, &output, None)).unwrap();

    let bytes = std::fs::read(&output).unwrap();
    assert!(bytes.starts_with(b"%PDF-"), "pas de magic PDF");

    let pages = page_sizes(&input, None);

    assert!(
        pages.len() >= 3,
        "attendu >= 3 pages, obtenu {}",
        pages.len()
    );
    assert!(
        pages.iter().any(|(w, h)| w > h),
        "aucune page paysage dans le sample : {:?}",
        pages
    );
    assert!(
        pages.iter().any(|(w, h)| w < h),
        "aucune page portrait dans le sample : {:?}",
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
        "// Style minimal : A5 paysage par défaut, sans page de garde.\n#set page(width: 148mm, height: 210mm)\n",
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
        "page 0 largeur {} != 148mm",
        pages[0].0
    );
    assert!(
        pages
            .iter()
            .any(|(w, h)| (w - landscape_w).abs() < 1.0 && h < w),
        "aucune page paysage dérivée de 210mm : {:?}",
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
            "{name} : pas de PDF"
        );

        let pages = page_sizes(&input, None);
        assert_eq!(pages.len(), 1, "{name} : {} pages", pages.len());
    }
}

#[test]
fn accents_and_missing_image_still_produce_pdf() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("accents.md");
    let output = dir.path().join("accents.pdf");
    std::fs::write(&input, "Café naïve : éàœ — ![absente](rien.png)\n").unwrap();

    run(test_args(&input, &output, None)).unwrap();
    assert!(
        std::fs::read(&output).unwrap().starts_with(b"%PDF-"),
        "PDF invalide avec accents + image manquante"
    );
}

#[test]
fn wide_narrow_wide_switches_twice() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("switch.md");
    let output = dir.path().join("switch.pdf");
    let md = format!(
        "```\n{}\n```\n\ntexte\n\n```\n{}\n```\n",
        "y".repeat(100),
        "z".repeat(100)
    );
    std::fs::write(&input, &md).unwrap();

    run(test_args(&input, &output, None)).unwrap();
    assert!(std::fs::read(&output).unwrap().starts_with(b"%PDF-"));

    let pages = page_sizes(&input, None);
    assert_eq!(pages.len(), 3, "pages : {:?}", pages);
    assert!(pages[0].0 > pages[0].1, "page 0 paysage : {:?}", pages[0]);
    assert!(pages[1].0 < pages[1].1, "page 1 portrait : {:?}", pages[1]);
    assert!(pages[2].0 > pages[2].1, "page 2 paysage : {:?}", pages[2]);
}

#[test]
fn trailing_wide_block_leaves_last_page_landscape() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("trailing.md");
    let output = dir.path().join("trailing.pdf");
    let md = format!("texte\n\n```\n{}\n```\n", "q".repeat(100));
    std::fs::write(&input, &md).unwrap();

    run(test_args(&input, &output, None)).unwrap();
    assert!(std::fs::read(&output).unwrap().starts_with(b"%PDF-"));

    let pages = page_sizes(&input, None);
    let last = pages.last().unwrap();
    assert!(
        last.0 > last.1,
        "dernière page pas en paysage (bloc large final) : {:?}",
        pages
    );
}

#[test]
fn ordered_list_with_start_produces_pdf() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("ordered.md");
    let output = dir.path().join("ordered.pdf");
    std::fs::write(&input, "3. un\n4. deux\n\n   - imbriqué\n").unwrap();

    run(test_args(&input, &output, None)).unwrap();
    assert!(
        std::fs::read(&output).unwrap().starts_with(b"%PDF-"),
        "PDF invalide avec liste ordonnée à partir de 3"
    );

    let result = prepare(&test_args(&input, &output, None)).unwrap();
    assert!(
        result.source.contains("#enum(start: 3)"),
        "départ de liste non appliqué : {}",
        result.source
    );
}

const REPORT: &str = "---
title: Rapport
confidential: |
    Diffusion **restreinte**

    Second paragraphe.
author: A
destinataires:
  - nom: B
evolutions:
  - version: 1.10
---

## Partie

Texte.
";

#[test]
fn report_has_cover_contents_and_history_pages() {
    let dir = tempfile::tempdir().unwrap();
    // Garde, sommaire, corps, évolutions.
    assert_eq!(render(dir.path(), REPORT, &["-t", "rapport"]).len(), 4);
    assert_eq!(
        render(dir.path(), REPORT, &["-t", "rapport", "--no-toc"]).len(),
        3
    );
}

#[test]
fn report_without_metadata_has_no_cover() {
    let dir = tempfile::tempdir().unwrap();
    let pages = render(dir.path(), "# T\n", &["-t", "rapport", "--no-toc"]);
    assert_eq!(pages.len(), 1);
}

#[test]
fn metadata_can_select_a_template_folder_based_on_report() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("charte");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("logo.png"), include_bytes!("fixtures/1x1.png")).unwrap();
    std::fs::write(
        folder.join("template.typ"),
        "#import \"/@templates/rapport/template.typ\": rapport\n\
         #let template(meta, body) = rapport(meta, body, logo: image(\"logo.png\"))\n",
    )
    .unwrap();
    let md = "---\ntitle: T\ntemplate: ./charte\ntoc: false\n---\ntexte\n";
    assert_eq!(render(dir.path(), md, &[]).len(), 2);
}

#[test]
fn image_outside_the_document_folder_is_found() {
    let dir = tempfile::tempdir().unwrap();
    let docs = dir.path().join("docs");
    std::fs::create_dir(&docs).unwrap();
    std::fs::write(
        dir.path().join("mon image.png"),
        include_bytes!("fixtures/1x1.png"),
    )
    .unwrap();
    render(&docs, "![](../mon%20image.png)\n", &[]);
}

#[test]
fn style_adjusts_a_template() {
    let dir = tempfile::tempdir().unwrap();
    let style = dir.path().join("a5.typ");
    std::fs::write(&style, "#set page(paper: \"a5\")\n").unwrap();
    let pages = render(
        dir.path(),
        "texte\n",
        &["-t", "rapport", "--no-toc", "-s", style.to_str().unwrap()],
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
    let md = table(5, "identifiant", 2);
    assert!(!render(dir.path(), &md, &[]).iter().any(LANDSCAPE));
    // Le même tableau ne tient plus sur une page A6.
    let style = dir.path().join("a6.typ");
    std::fs::write(&style, "#set page(paper: \"a6\")\n").unwrap();
    let a6 = render(dir.path(), &md, &["-s", style.to_str().unwrap()]);
    assert!(a6.iter().all(LANDSCAPE), "{a6:?}");
}

#[test]
fn long_sentences_do_not_force_landscape() {
    let dir = tempfile::tempdir().unwrap();
    let md = table(2, &"des mots courts ".repeat(20), 2);
    assert!(!render(dir.path(), &md, &[]).iter().any(LANDSCAPE));
}

#[test]
fn code_turns_only_when_its_lines_would_wrap() {
    let dir = tempfile::tempdir().unwrap();
    let code = |n: usize| format!("```\n{}\n```\n", "x".repeat(n));
    for template in ["default", "rapport"] {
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
    let md = "<!-- paysage -->\na\n<!-- saut-de-page -->\nb\n<!-- /paysage -->\n\nc\n";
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
        "template: rapport\nlogo: logo.png\ntoc: false\n",
    )
    .unwrap();
    let docs = dir.path().join("a/b");
    std::fs::create_dir_all(&docs).unwrap();
    // Garde (titre pris dans le document) et corps.
    assert_eq!(render(&docs, "# T\n\ntexte\n", &[]).len(), 2);
    // Le document passe avant les réglages communs.
    let md = "---\ntoc: true\n---\n# T\n\n## A\n";
    assert_eq!(render(&docs, md, &[]).len(), 3);
}

#[test]
fn new_template_is_usable_as_is() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("charte");
    run(Args::parse_from([
        "md2pdf",
        "--nouveau-template",
        folder.to_str().unwrap(),
    ]))
    .unwrap();
    let md = "---\ntemplate: ./charte\nauthor: A\ndate: B\nreference: C\nlogo: l.png\n---\n# T\n\n## A\n";
    std::fs::write(dir.path().join("l.png"), include_bytes!("fixtures/1x1.png")).unwrap();
    // Garde, sommaire, corps, dernière page.
    assert_eq!(render(dir.path(), md, &[]).len(), 4);
    // Un dossier existant n'est jamais écrasé.
    let again = Args::parse_from(["md2pdf", "--nouveau-template", folder.to_str().unwrap()]);
    assert!(run(again).is_err());
}

#[test]
fn cover_and_last_page_accept_every_kind_of_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name);
    std::fs::write(path("fond.png"), include_bytes!("fixtures/1x1.png")).unwrap();
    std::fs::write(path("source.md"), "couverture\n").unwrap();
    run(test_args(&path("source.md"), &path("couverture.pdf"), None)).unwrap();
    std::fs::write(path("page.md"), "# $title$\n\n$page$ / $pages$\n").unwrap();
    std::fs::write(path("page.typ"), "#let page(meta) = [Fin de #meta.title]\n").unwrap();
    for page in [
        "fond.png",
        "couverture.pdf",
        "page.md",
        "page.typ",
        "{ fond: couverture.pdf, contenu: page.md, alignement: bas gauche }",
    ] {
        let md = format!("---\ntoc: false\ngarde: {page}\nfin: {page}\n---\n# T\n\ntexte\n");
        let pages = render(dir.path(), &md, &["-t", "rapport"]);
        assert_eq!(pages.len(), 3, "{page}");
    }
    let md = "---\ntoc: false\ngarde: false\n---\n# T\n\ntexte\n";
    assert_eq!(render(dir.path(), md, &["-t", "rapport"]).len(), 1);
}

#[test]
fn page_settings_can_be_overridden_by_the_document() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("charte");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(
        folder.join("template.yaml"),
        "garde: false\ntoc: false\ntaille: 12pt\nfiligrane: X\nnumerotation: true\n\
         page:\n  format: a5\n  marges: { haut: 1cm }\npied: $page$\n",
    )
    .unwrap();
    let md = "---\ntemplate: ./charte\n---\ntexte\n";
    assert!((render(dir.path(), md, &[])[0].0 - 148.0 * MM).abs() < 1.0);
    let md = "---\ntemplate: ./charte\npage: { format: a4 }\npied: false\n---\ntexte\n";
    assert!((render(dir.path(), md, &[])[0].0 - 210.0 * MM).abs() < 1.0);
}

#[test]
fn captions_number_figures_and_tables() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("i.png"), include_bytes!("fixtures/1x1.png")).unwrap();
    std::fs::write(
        dir.path().join("doc.md"),
        "Tableau : Les *lots*\n\n| a |\n|---|\n| 1 |\n\n![](i.png \"Vue\")\n",
    )
    .unwrap();
    let args = test_args(&dir.path().join("doc.md"), Path::new("x.pdf"), None);
    let source = prepare(&args).unwrap().source;
    assert!(source.contains("caption: [Les _lots_]"), "{source}");
    assert!(source.contains("caption: [Vue]"), "{source}");
    pages_of(&args);
}
