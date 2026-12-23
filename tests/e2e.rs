//! Tests de bout en bout : run() produit un PDF réel, avec bascule paysage.

use std::path::Path;

use clap::Parser;
use md2pdf::compile::compile_doc;
use md2pdf::convert::{convert, ConvertOptions};
use md2pdf::template::Template;
use md2pdf::{prepare, run, Args, DEFAULT_STYLE};

/// 1 mm en points.
const MM: f64 = 2.834645669291339;

fn test_args(input: &Path, output: &Path, style: Option<&Path>) -> Args {
    Args {
        output: Some(output.to_path_buf()),
        style: style.map(|p| p.to_path_buf()),
        ..Args::parse_from([std::ffi::OsStr::new("md2pdf"), input.as_os_str()])
    }
}

/// Source complet avec le template par défaut et sans métadonnées.
fn assemble(style: &str, body: &str) -> String {
    md2pdf::assemble(&Template::default(), Some(style), "(:)", body)
}

/// Pages (largeur, hauteur) d'un document, avec des arguments supplémentaires.
fn render(dir: &Path, md: &str, extra: &[&str]) -> Vec<(f64, f64)> {
    let input = dir.join("doc.md");
    std::fs::write(&input, md).unwrap();
    let mut argv = vec!["md2pdf", input.to_str().unwrap()];
    argv.extend(extra);
    let doc = prepare(&Args::parse_from(argv)).unwrap();
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    compile_doc(&doc.source, &doc.base_dir, &doc.template)
        .unwrap()
        .pages()
        .iter()
        .map(|p| (p.frame.size().x.to_pt(), p.frame.size().y.to_pt()))
        .collect()
}

fn page_sizes(source: &str, root: &Path) -> Vec<(f64, f64)> {
    let doc = compile_doc(source, root, &Template::default()).unwrap();
    doc.pages()
        .iter()
        .map(|page| {
            let size = page.frame.size();
            (size.x.to_pt(), size.y.to_pt())
        })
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
    let opts = ConvertOptions {
        landscape_threshold: 90,
        base_dir: dir.path().to_path_buf(),
        ..Default::default()
    };
    let result = convert(&markdown_mixed(), &opts);
    let source = assemble(DEFAULT_STYLE, &result.body);
    let pages = page_sizes(&source, dir.path());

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
    let pages = page_sizes(&assemble(DEFAULT_STYLE, ""), dir.path());
    assert!(!pages.is_empty(), "PDF vide sans pages");
}

#[test]
fn missing_image_warns_but_succeeds() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("missing_img.md");
    let output = dir.path().join("missing_img.pdf");
    std::fs::write(&input, "# Titre\n\n![image absente](nope.png)\n").unwrap();

    let opts = ConvertOptions {
        landscape_threshold: 90,
        base_dir: dir.path().to_path_buf(),
        ..Default::default()
    };
    let result = convert("# Titre\n\n![image absente](nope.png)\n", &opts);
    assert!(
        result.warnings.iter().any(|w| w.contains("nope.png")),
        "pas de warning sur l'image manquante : {:?}",
        result.warnings
    );
    assert!(
        result.body.contains("image introuvable"),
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

    let md = std::fs::read_to_string(&input).unwrap();
    let opts = ConvertOptions {
        landscape_threshold: 90,
        base_dir: input.parent().unwrap().to_path_buf(),
        ..Default::default()
    };
    let result = convert(&md, &opts);
    let source = assemble(DEFAULT_STYLE, &result.body);
    let pages = page_sizes(&source, dir.path());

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

    let opts = ConvertOptions {
        landscape_threshold: 90,
        base_dir: dir.path().to_path_buf(),
        ..Default::default()
    };
    let result = convert(&markdown_mixed(), &opts);
    let source = assemble(&std::fs::read_to_string(&style_path).unwrap(), &result.body);
    let pages = page_sizes(&source, dir.path());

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

        let opts = ConvertOptions {
            landscape_threshold: 90,
            base_dir: dir.path().to_path_buf(),
            ..Default::default()
        };
        let result = convert(md, &opts);
        let pages = page_sizes(&assemble(DEFAULT_STYLE, &result.body), dir.path());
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

    let opts = ConvertOptions {
        landscape_threshold: 90,
        base_dir: dir.path().to_path_buf(),
        ..Default::default()
    };
    let result = convert(&md, &opts);
    let pages = page_sizes(&assemble(DEFAULT_STYLE, &result.body), dir.path());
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

    let opts = ConvertOptions {
        landscape_threshold: 90,
        base_dir: dir.path().to_path_buf(),
        ..Default::default()
    };
    let result = convert(&md, &opts);
    let pages = page_sizes(&assemble(DEFAULT_STYLE, &result.body), dir.path());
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

    let opts = ConvertOptions {
        landscape_threshold: 90,
        base_dir: dir.path().to_path_buf(),
        ..Default::default()
    };
    let result = convert("# T\n\n3. un\n4. deux\n", &opts);
    assert!(
        result.body.contains("#enum(start: 3)"),
        "départ de liste non appliqué : {}",
        result.body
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
