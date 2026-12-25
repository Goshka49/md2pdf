//! Hostile settings, in a document or in a template: they never run code, take
//! all the memory or crash the program.

use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const SECRET: &str = "TOPSECRET";
const O: &str = "xmlns:office=\"o\" xmlns:style=\"s\" xmlns:text=\"t\" xmlns:loext=\"l\"";

/// Runs the program with a home folder of its own.
fn md2pdf(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_md2pdf"))
        .args(args)
        .current_dir(dir)
        .env("HOME", dir)
        .env("APPDATA", dir.join("roaming"))
        .env_remove("XDG_CONFIG_HOME")
        .output()
        .unwrap()
}

/// Converts a document that has these settings, with the "report" template.
/// Returns the messages, as an error when there is no PDF.
fn convert(dir: &Path, settings: &str) -> Result<String, String> {
    let document =
        format!("---\n{settings}\n---\n# Plan\n\nText.\n\n| a | b |\n|---|---|\n| c | d |\n");
    std::fs::write(dir.join("doc.md"), document).unwrap();
    let out = md2pdf(dir, &["doc.md", "-t", "report", "-o", "doc.pdf"]);
    let messages = String::from_utf8_lossy(&out.stderr).into_owned();
    if out.status.success() {
        assert!(std::fs::read(dir.join("doc.pdf"))
            .unwrap()
            .starts_with(b"%PDF-"));
        Ok(messages)
    } else {
        assert_eq!(out.status.code(), Some(1), "{messages}");
        Err(messages)
    }
}

#[test]
fn lengths_are_never_run_as_code() {
    let dir = tempfile::tempdir().unwrap();
    let secret = dir.path().join("secret.txt");
    std::fs::write(&secret, SECRET).unwrap();
    // Typst accepts `/` on Windows too.
    let secret = secret.to_str().unwrap().replace('\\', "/");
    let code = format!("panic(read(\"{secret}\"))");
    for settings in [
        format!("font-size: '{code}'"),
        format!("paragraph-spacing: '{code}'"),
        format!("page: {{ margins: '{code}' }}"),
        format!("page: {{ margins: {{ top: '{code}' }} }}"),
        format!("headings: {{ level-1: {{ size: '{code}' }} }}"),
        format!("headings: {{ level-1: {{ above: '{code}' }} }}"),
        format!("table: {{ border-width: '{code}' }}"),
        format!("toc-style: {{ below: '{code}' }}"),
        format!(
            "revisions: [{{ version: 1 }}]\n\
             revisions-table: {{ columns: [{{ field: version, width: '{code}' }}] }}"
        ),
    ] {
        let err = convert(dir.path(), &settings).unwrap_err();
        assert!(
            err.contains("\"panic(read(") && err.contains("is not a length"),
            "{settings}: {err}"
        );
        assert!(!err.contains(SECRET), "{settings}: {err}");
    }
}

#[test]
fn invalid_lengths_are_explained() {
    let dir = tempfile::tempdir().unwrap();
    for value in [
        "11",
        "big",
        "pt",
        "1.2.3pt",
        "--1pt",
        "1pt + 1cm",
        "12px",
        "1e3pt",
        ".pt",
        "",
    ] {
        let err = convert(dir.path(), &format!("font-size: '{value}'")).unwrap_err();
        let expected =
            format!("font-size: \"{value}\" is not a length (expected a value such as 11pt");
        assert!(err.contains(&expected), "{value}: {err}");
    }
}

#[test]
fn usual_lengths_are_accepted() {
    let dir = tempfile::tempdir().unwrap();
    let settings = "font-size: ' 10.5pt '\n\
         paragraph-spacing: -1.5pt\n\
         page: { margins: { top: +2.5cm, bottom: .8in, left: 10%, right: 20 mm } }\n\
         headings: { level-1: { size: 1.5em, above: auto, below: 0 } }\n\
         table: { border-width: 0 }\n\
         revisions: [{ version: 1, author: Ana, date: today }]\n\
         revisions-table:\n  columns:\n\
         \x20   - { field: version, width: 25% }\n\
         \x20   - { field: author, width: 1fr }\n\
         \x20   - { field: date, width: auto }";
    let messages = convert(dir.path(), settings).unwrap();
    assert_eq!(messages.trim(), "");
    convert(dir.path(), "page: { margins: 2cm }").unwrap();
}

#[test]
fn alerts_never_run_their_settings_as_code() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("secret.txt"), SECRET).unwrap();
    // A text over several lines is not Markdown there: it is drawn as it is.
    let title = r##""> [!NOTE]\n> #panic(read(\"secret.txt\"))\n\n\")]; #panic()""##;
    for settings in [
        format!("alerts:\n  note:\n    title: {title}"),
        format!("labels:\n  note: {title}"),
    ] {
        convert(dir.path(), &settings).unwrap();
    }
    for settings in [
        "alerts: { note: { color: '#panic()' } }",
        "elements: { kbd: { border: 'red); panic(' } }",
        "alerts: { note: [a] }",
        "alerts: '#panic()'",
    ] {
        let err = convert(dir.path(), settings).unwrap_err();
        assert!(err.contains("is not"), "{settings}: {err}");
        assert!(!err.contains("Typst"), "{settings}: {err}");
    }
}

#[test]
fn long_values_are_cut_in_messages() {
    let dir = tempfile::tempdir().unwrap();
    let err = convert(dir.path(), &format!("color: {}", "é".repeat(5000))).unwrap_err();
    assert!(err.len() < 500, "{err}");
}

#[test]
fn choices_that_repeat_each_other_do_not_fill_the_memory() {
    let dir = tempfile::tempdir().unwrap();
    // Filled in, the last text would have 10^17 characters.
    let mut settings = String::from("t0: 0123456789\n");
    let mut choices = String::from("choices:\n");
    for i in 1..=16 {
        let field = format!("$t{}$", i - 1).repeat(10);
        settings.push_str(&format!("k{i}: a\n"));
        choices.push_str(&format!("  k{i}: {{ a: {{ t{i}: {field} }} }}\n"));
    }
    let messages = convert(dir.path(), &(settings + &choices)).unwrap();
    let count = messages
        .matches("texts of the choices are too long")
        .count();
    assert_eq!(count, 1, "{messages}");
}

#[test]
fn many_groups_inside_each_other_do_not_crash() {
    let dir = tempfile::tempdir().unwrap();
    for settings in [
        format!("a:\n  {}x", "- ".repeat(50_000)),
        format!("{}x: 1", "? ".repeat(50_000)),
        format!("a: {}1{}", "{a: ".repeat(120), "}".repeat(120)),
    ] {
        let err = convert(dir.path(), &settings).unwrap_err();
        assert!(err.contains("groups inside each other"), "{err}");
    }
    for (open, close) in [("{a: ", "}"), ("[", "]"), ("{a: [", "]}")] {
        let count = 49 / close.len();
        let deepest = format!("a: {}1{}", open.repeat(count), close.repeat(count));
        convert(dir.path(), &format!("{deepest}\nfooter: $a$")).unwrap();
    }
}

#[test]
fn numbers_without_limits_do_not_crash() {
    let dir = tempfile::tempdir().unwrap();
    let many = "9".repeat(400);
    for settings in [
        format!("page: {{ margins: {many}pt }}"),
        format!("page: {{ margins: {{ left: -{many}pt }} }}"),
        format!("page: {{ margins: {many}% }}"),
        format!("cover: {{ margins: {many}cm }}"),
        format!(
            "revisions: [{{ version: 1 }}]\n\
             revisions-table: {{ columns: [{{ field: version, width: {many}pt }}] }}"
        ),
    ] {
        convert(dir.path(), &settings).unwrap_or_else(|e| panic!("{settings}: {e}"));
    }
}

/// `999999999.` with a sign that is repeated would take gigabytes.
#[test]
fn numbers_of_a_list_do_not_fill_the_memory() {
    let dir = tempfile::tempdir().unwrap();
    for pattern in ["*", "\u{5d0}", "I", "\u{2460}", "1.*"] {
        let md = format!(
            "---\nlists: {{ numbering: '{pattern}' }}\n---\n0. a\n\ntext\n\n999999999. b\n   1. c\n"
        );
        std::fs::write(dir.path().join("doc.md"), md).unwrap();
        let out = md2pdf(dir.path(), &["doc.md"]);
        let messages = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{pattern}: {messages}");
        let size = std::fs::metadata(dir.path().join("doc.pdf")).unwrap().len();
        assert!(size < 1_000_000, "{pattern}: {size}");
    }
}

#[test]
fn a_wrong_value_stays_on_one_line_in_errors() {
    let dir = tempfile::tempdir().unwrap();
    for settings in [
        r#"color: "x\nnote: fake""#,
        r#"page: { "x\nnote: fake": 1, "x\nnote: fake": 2 }"#,
    ] {
        let err = convert(dir.path(), settings).unwrap_err();
        assert!(!err.contains("\nnote: fake"), "{settings}: {err}");
    }
}

/// The document can show any setting: a link would let it read other files.
#[cfg(unix)]
#[test]
fn shared_settings_are_not_read_through_a_link() {
    let dir = tempfile::tempdir().unwrap();
    let docs = dir.path().join("docs");
    std::fs::create_dir(&docs).unwrap();
    let secret = format!("password: {SECRET}\n");
    std::fs::write(dir.path().join("secret.yaml"), secret).unwrap();
    let link = docs.join("md2pdf.yaml");
    std::os::unix::fs::symlink("../secret.yaml", &link).unwrap();
    std::fs::create_dir(docs.join("in")).unwrap();
    for input in ["docs/doc.md", "docs/in/doc.md"] {
        std::fs::write(
            dir.path().join(input),
            "---\nfooter: $password$\n---\n# T\n",
        )
        .unwrap();
        let out = md2pdf(dir.path(), &[input]);
        let messages = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{messages}");
        assert!(messages.contains("--allow"), "{messages}");
        assert!(!messages.contains(SECRET), "{messages}");
        let out = md2pdf(dir.path(), &[input, "--allow", "."]);
        assert!(out.status.success(), "{out:?}");
    }
    // A link that stays in the folder.
    std::fs::remove_file(&link).unwrap();
    std::fs::write(docs.join("shared.yaml"), "author: Ana\n").unwrap();
    std::os::unix::fs::symlink("shared.yaml", &link).unwrap();
    let out = md2pdf(dir.path(), &["docs/doc.md"]);
    assert!(out.status.success(), "{out:?}");
}

/// Files of the template made from a LibreOffice document with this body.
fn import(body: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let content = format!(
        "<office:document-content {O}><office:body><office:text>{body}</office:text>\
         </office:body></office:document-content>"
    );
    let styles = format!("<office:document-styles {O}></office:document-styles>");
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in [("content.xml", content), ("styles.xml", styles)] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    let model = zip.finish().unwrap().into_inner();
    std::fs::write(dir.path().join("model.odt"), model).unwrap();
    let out = md2pdf(
        dir.path(),
        &["--new-template", "./brand", "--from", "model.odt"],
    );
    let messages = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{body}: {messages}");
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir.path().join("brand"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "typ"))
        .collect();
    files.sort();
    files
        .iter()
        .map(|path| std::fs::read_to_string(path).unwrap())
        .collect()
}

#[test]
fn a_page_break_inside_a_placeholder_is_accepted() {
    let control = |inside: &str| {
        format!(
            "<text:p>Before <loext:content-control loext:alias=\"Client\" \
             loext:showing-place-holder=\"true\">{inside}</loext:content-control> after</text:p>\
             <text:p><text:soft-page-break/></text:p>\
             <text:h text:outline-level=\"1\">Part</text:h>"
        )
    };
    // The cover ends at the first break: the field is there when its text
    // starts before.
    for (inside, field) in [
        ("<text:soft-page-break/>", false),
        ("<text:soft-page-break/>Click here", false),
        ("Click <text:soft-page-break/>here", true),
        (
            "Click <text:soft-page-break/>h<text:tab/>e<text:tab/>r<text:soft-page-break/>e",
            true,
        ),
    ] {
        let cover = import(&control(inside));
        assert!(cover.contains("Before"), "{inside}: {cover}");
        assert_eq!(cover.contains("client"), field, "{inside}: {cover}");
        assert!(!cover.contains("Click"), "{inside}: {cover}");
    }
}

#[test]
fn wrong_images_are_named_and_do_not_fill_the_memory() {
    const HUGE_GIF: &[u8] = b"GIF89a\xff\xff\xff\xff\x80\0\0\0\0\0\xff\xff\xff\
        ,\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;";
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("huge.gif"), HUGE_GIF).unwrap();
    std::fs::write(dir.path().join("text.png"), "hello").unwrap();
    for (key, before, after) in [
        ("logo", "logo: ", ""),
        ("cover", "cover: ", ""),
        ("last-page", "last-page: { background: ", " }"),
        ("page", "page: { background: ", " }"),
    ] {
        for (file, problem) in [
            ("huge.gif", "image too large"),
            ("text.png", "unreadable image"),
        ] {
            let err = convert(dir.path(), &format!("{before}{file}{after}")).unwrap_err();
            assert!(err.contains(&format!("{key}: {problem}: ")), "{err}");
            assert!(err.contains(file), "{err}");
        }
    }
}
