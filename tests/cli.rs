use std::path::Path;

#[test]
fn default_output_replaces_extension() {
    assert_eq!(
        md2pdf::default_output(Path::new("a/b.md")),
        Path::new("a/b.pdf")
    );
}

#[test]
fn default_output_appends_pdf_when_no_extension() {
    assert_eq!(
        md2pdf::default_output(Path::new("a/b")),
        Path::new("a/b.pdf")
    );
}
