//! Standards, attached files, sources and lists used together.

use clap::Parser;
use md2pdf::compile::Compiler;
use md2pdf::{prepare, Args};

const DOCUMENT: &str = "# T [@a]\n\n![](i.png \"View [@a, p. 6]\")\n\n\
    Table: Costs [@a]\n\n| a [@a] | $x$ |\n|---|---|\n| [](#b)[^1] | ~~c~~ |\n\n\
    <a id=\"b\"></a>\n\nFigure: Flow\n\n```mermaid\nflowchart LR\n  A --> B\n```\n\n\
    <!-- landscape -->\n\n- x\n  1. y [@a]\n- [x] z\n\n<!-- /landscape -->\n\n\
    > [!TIP]\n> alert @a\n\n[^1]: note [@a]\n";

#[test]
fn every_feature_follows_the_standards() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, data: &[u8]| std::fs::write(dir.path().join(name), data).unwrap();
    write("i.png", include_bytes!("fixtures/1x1.png"));
    write("d.csv", b"a,b\n");
    write(
        "s.bib",
        b"@book{a, author = {Lind, Oskar}, title = {On $x^2$}, year = {2021}}",
    );
    let input = dir.path().join("doc.md");
    for template in ["default", "report"] {
        for style in ["ieee", "apa", "chicago-notes"] {
            let header = format!(
                "---\nlang: en\npdf-standard: [a-3a, ua-1]\nattachments: d.csv\n\
                 bibliography: s.bib\ncitation-style: {style}\n\
                 lists: {{ bullets: [\"-\"], numbering: \"a)\", color: \"#1f5fa8\" }}\n---\n"
            );
            std::fs::write(&input, format!("{header}{DOCUMENT}")).unwrap();
            let args = ["md2pdf", input.to_str().unwrap(), "-t", template];
            let document = prepare(&Args::parse_from(args)).unwrap();
            assert_eq!(document.attached, ["d.csv"]);
            let compiler = Compiler::new(&document, "doc.md");
            let (doc, warnings) = compiler.compile();
            assert!(warnings.is_empty(), "{warnings:?}");
            let pdf = compiler.pdf(&doc.unwrap());
            pdf.unwrap_or_else(|e| panic!("{template}, {style}: {e:#}"));
        }
    }
}
