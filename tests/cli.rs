use std::path::Path;
use std::process::Command;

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

#[test]
fn unknown_option_is_french_and_exit_2() {
    let out = Command::new(env!("CARGO_BIN_EXE_md2pdf"))
        .arg("--nope")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("inconnu"), "stderr : {stderr}");
    assert!(
        !stderr.contains("unexpected argument"),
        "message anglais resté : {stderr}"
    );
}

#[test]
fn missing_input_is_french_and_exit_1() {
    let out = Command::new(env!("CARGO_BIN_EXE_md2pdf"))
        .arg("fichier-inexistant.md")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("n'existe pas"),
        "message non francisé : {stderr}"
    );
}

#[test]
fn dry_run_does_not_write_pdf() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.md");
    let out = dir.path().join("out.pdf");
    std::fs::write(&input, "# T\n\ntexte\n").unwrap();

    let status = Command::new(env!("CARGO_BIN_EXE_md2pdf"))
        .arg(&input)
        .arg("-o")
        .arg(&out)
        .arg("--dry-run")
        .status()
        .unwrap();
    assert!(status.success(), "dry-run en échec");
    assert!(!out.exists(), "dry-run a écrit un PDF");
}
