//! Formulas, diagrams, references, merge and settings used together.

use clap::Parser;
use md2pdf::compile::Compiler;
use md2pdf::{prepare, Args};
use std::ffi::OsString;
use std::path::Path;

/// Typst source and warnings of the conversion, layout included.
fn convert(dir: &Path, options: &[&str], files: &[(&str, &str)]) -> (String, Vec<String>) {
    let mut args = vec![OsString::from("md2pdf")];
    args.extend(options.iter().map(OsString::from));
    for (name, text) in files {
        std::fs::write(dir.join(name), text).unwrap();
        if name.ends_with(".md") && !name.starts_with('_') {
            args.push(dir.join(name).into());
        }
    }
    let document = prepare(&Args::parse_from(args)).unwrap();
    let (doc, warnings) = Compiler::new(&document, "doc.md").compile();
    doc.unwrap();
    let mut all = document.warnings.clone();
    all.extend(warnings);
    (document.source, all)
}

const DOCUMENT: &str = "---\ntitle: Notes\nmath: { numbering: \"(1)\", size: 12pt, color: \"#224466\" }\n\
    figures: { list: true, tables-list: true }\n---\n\n\
    # Results for $E = mc^2$\n\n\
    See [](#energy), [](#flow), [](#costs) and [](#results-for-e--mc2).\n\n\
    <a id=\"energy\"></a>\n\n$$\nE = mc^2\n$$\n\n\
    <a id=\"flow\"></a>\n\nFigure: The flow of $x$\n\n```mermaid\nflowchart LR\n  A --> B\n```\n\n\
    <a id=\"costs\"></a>\n\nTable: Costs in $\\alpha$\n\n| a | $\\frac{x}{2}$ |\n|---|---|\n| $5 | $10 |\n";

#[test]
fn numbered_elements_of_every_kind_have_references() {
    for template in ["default", "report"] {
        let dir = tempfile::tempdir().unwrap();
        let (_, warnings) = convert(dir.path(), &["-t", template], &[("a.md", DOCUMENT)]);
        // Sections have no number here: the reference shows the title, with a warning.
        assert!(
            warnings.iter().all(|w| w.contains("#results-for")),
            "{warnings:?}"
        );
    }
}

#[test]
fn merged_chapters_can_hold_formulas_and_diagrams() {
    let dir = tempfile::tempdir().unwrap();
    let second = DOCUMENT.split("---\n\n").nth(1).unwrap();
    let files = [("a.md", DOCUMENT), ("b.md", second)];
    let (_, warnings) = convert(dir.path(), &["--merge"], &files);
    assert!(
        warnings.iter().all(|w| w.contains("#results-for")),
        "{warnings:?}"
    );
}

#[test]
fn a_field_of_a_cover_is_not_a_formula() {
    let dir = tempfile::tempdir().unwrap();
    let files = [
        (
            "a.md",
            "---\ntitle: T\ncover: { content: _cover.md }\n---\n\nText $x$\n",
        ),
        ("_cover.md", "# $title$\n\n$date$\n"),
    ];
    let (source, _) = convert(dir.path(), &["-t", "report"], &files);
    assert_eq!(source.matches("#md2pdf-math(").count(), 1, "{source}");
}

#[test]
fn values_of_the_merge_setting_are_checked() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.md");
    std::fs::write(&file, "---\nmerge: { page-break: maybe }\n---\n\nA\n").unwrap();
    let args = Args::parse_from([OsString::from("md2pdf"), file.into()]);
    let error = format!("{:#}", prepare(&args).err().unwrap());
    assert!(error.contains("merge.page-break"), "{error}");
}
