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
fn unknown_option_exits_with_2() {
    let out = Command::new(env!("CARGO_BIN_EXE_md2pdf"))
        .arg("--nope")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("unexpected argument"), "stderr: {stderr}");
}

#[test]
fn missing_input_exits_with_1() {
    let out = Command::new(env!("CARGO_BIN_EXE_md2pdf"))
        .arg("no-such-file.md")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("does not exist"), "stderr: {stderr}");
}

#[test]
fn dry_run_does_not_write_pdf() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.md");
    let out = dir.path().join("out.pdf");
    std::fs::write(&input, "# T\n\ntext\n").unwrap();

    let status = Command::new(env!("CARGO_BIN_EXE_md2pdf"))
        .arg(&input)
        .arg("-o")
        .arg(&out)
        .arg("--dry-run")
        .status()
        .unwrap();
    assert!(status.success(), "dry run failed");
    assert!(!out.exists(), "dry run wrote a PDF");
}

#[test]
fn output_never_overwrites_the_input() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.md");
    let text = "# T\n\ntext\n";
    std::fs::write(&input, text).unwrap();
    // The same file, written in another way.
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    for output in [input.clone(), dir.path().join("sub/../in.md")] {
        let out = Command::new(env!("CARGO_BIN_EXE_md2pdf"))
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("input file"), "stderr: {stderr}");
        assert_eq!(std::fs::read_to_string(&input).unwrap(), text);
    }
}
