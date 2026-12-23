//! Templates created from Word and LibreOffice documents.

use std::io::Write;
use std::path::{Path, PathBuf};

use clap::Parser;
use md2pdf::{prepare, run, Args};

const W: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
     xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
     xmlns:v=\"urn:schemas-microsoft-com:vml\"";
const O: &str = "xmlns:office=\"o\" xmlns:style=\"s\" xmlns:text=\"t\" xmlns:fo=\"f\" \
     xmlns:table=\"b\" xmlns:draw=\"d\" xmlns:svg=\"v\" xmlns:xlink=\"x\"";

fn archive(path: &Path, parts: &[(&str, String)]) {
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, text) in parts {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

fn word(dir: &Path, body: &str) -> PathBuf {
    let rel = |id: &str, kind: &str, target: &str| {
        format!("<Relationship Id=\"{id}\" Type=\"http://x/{kind}\" Target=\"{target}\"/>")
    };
    let path = dir.join("model.docx");
    let par = "<w:pPr><w:pStyle w:val=";
    archive(
        &path,
        &[
            (
                "_rels/.rels",
                format!("<Relationships>{}</Relationships>", rel("a", "officeDocument", "word/document.xml")),
            ),
            (
                "word/_rels/document.xml.rels",
                format!(
                    "<Relationships>{}{}{}</Relationships>",
                    rel("s", "styles", "styles.xml"),
                    rel("h", "header", "header.xml"),
                    rel("f", "footer", "footer.xml")
                ),
            ),
            (
                "word/styles.xml",
                format!(
                    "<w:styles {W}>\
                     <w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/>\
                     <w:pPr><w:spacing w:after=\"120\"/><w:jc w:val=\"both\"/></w:pPr>\
                     <w:rPr><w:rFonts w:ascii=\"Libertinus Serif\"/><w:sz w:val=\"24\"/></w:rPr></w:style>\
                     <w:style w:type=\"paragraph\" w:styleId=\"Titre\"><w:name w:val=\"Title\"/><w:basedOn w:val=\"Normal\"/></w:style>\
                     <w:style w:type=\"paragraph\" w:styleId=\"Titre1\"><w:name w:val=\"heading 1\"/><w:basedOn w:val=\"Normal\"/>\
                     <w:rPr><w:b/><w:color w:val=\"AA0033\"/><w:sz w:val=\"40\"/></w:rPr></w:style>\
                     </w:styles>"
                ),
            ),
            (
                "word/header.xml",
                format!(
                    "<w:hdr {W}><w:p><w:r><w:t>ACME (Paris)</w:t></w:r><w:r><w:pict><v:shape>\
                     <v:textpath string=\"DRAFT\"/></v:shape></w:pict></w:r></w:p></w:hdr>"
                ),
            ),
            (
                "word/footer.xml",
                format!(
                    "<w:ftr {W}><w:p><w:r><w:fldChar w:fldCharType=\"begin\"/></w:r>\
                     <w:r><w:instrText> PAGE </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>\
                     <w:r><w:t>7</w:t></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r></w:p></w:ftr>"
                ),
            ),
            (
                "word/document.xml",
                format!(
                    "<w:document {W}><w:body>{}<w:sectPr><w:headerReference w:type=\"default\" r:id=\"h\"/>\
                     <w:footerReference w:type=\"default\" r:id=\"f\"/><w:pgSz w:w=\"12240\" w:h=\"15840\"/>\
                     <w:pgMar w:top=\"1440\" w:right=\"720\" w:bottom=\"1440\" w:left=\"720\" w:header=\"720\" w:footer=\"720\"/>\
                     </w:sectPr></w:body></w:document>",
                    body.replace("@", par)
                ),
            ),
        ],
    );
    path
}

fn import(dir: &Path, model: &Path) -> (PathBuf, String) {
    let folder = dir.join("brand");
    run(Args::parse_from([
        "md2pdf".as_ref(),
        "--new-template".as_ref(),
        folder.as_os_str(),
        "--from".as_ref(),
        model.as_os_str(),
    ]))
    .unwrap();
    let settings = std::fs::read_to_string(folder.join("template.yaml")).unwrap();
    (folder, settings)
}

/// Text of each page of a small document rendered with the template.
fn pages(dir: &Path) -> Vec<String> {
    fn walk(frame: &typst::layout::Frame, out: &mut String) {
        for (_, item) in frame.items() {
            match item {
                typst::layout::FrameItem::Group(group) => walk(&group.frame, out),
                typst::layout::FrameItem::Text(text) => out.push_str(&text.text),
                _ => {}
            }
        }
    }
    let input = dir.join("doc.md");
    std::fs::write(
        &input,
        "---\ntemplate: ./brand\nauthor: Ada\ndate: today\n---\n# My plan\n\n## Part\n\nText.\n",
    )
    .unwrap();
    let doc = prepare(&Args::parse_from(["md2pdf".as_ref(), input.as_os_str()])).unwrap();
    md2pdf::compile::compile_doc(&doc.source, &doc.base_dir, &doc.template)
        .unwrap()
        .pages()
        .iter()
        .map(|page| {
            let mut text = String::new();
            walk(&page.frame, &mut text);
            text
        })
        .collect()
}

const COVER: &str = "<w:p>@\"Titre\"/></w:pPr><w:r><w:t>Sample title</w:t></w:r></w:p>\
     <w:p><w:r><w:t>23/12/2026</w:t></w:r></w:p>\
     <w:p><w:r><w:t>Fixed [text]</w:t></w:r><w:r><w:br w:type=\"page\"/></w:r></w:p>";
const BODY: &str = "<w:p>@\"Titre1\"/></w:pPr><w:r><w:t>Sample heading</w:t></w:r></w:p>\
     <w:p><w:r><w:t>Sample body</w:t></w:r></w:p>";

#[test]
fn word_document_becomes_a_template() {
    let dir = tempfile::tempdir().unwrap();
    let last = "<w:p><w:r><w:br w:type=\"page\"/></w:r><w:r><w:t>Goodbye</w:t></w:r></w:p>";
    let model = word(dir.path(), &format!("{COVER}{BODY}{last}"));
    let (_, settings) = import(dir.path(), &model);
    for expected in [
        "format: letter",
        "right: 36pt",
        "font: \"Libertinus Serif\"",
        "font-size: 12pt",
        "justify: true",
        "level-1: { size: 20pt, color: \"#aa0033\", bold: true",
        "watermark: \"DRAFT\"",
    ] {
        assert!(
            settings.contains(expected),
            "{expected} missing: {settings}"
        );
    }
    let pages = pages(dir.path());
    assert_eq!(pages.len(), 3, "{pages:?}");
    assert!(pages[0].contains("My plan"), "{pages:?}");
    assert!(pages[0].contains("today"), "{pages:?}");
    assert!(pages[0].contains("Fixed [text]"), "{pages:?}");
    assert!(pages[1].contains("ACME (Paris)"), "{pages:?}");
    assert!(pages[1].contains("2"), "{pages:?}");
    assert!(pages[2].contains("Goodbye"), "{pages:?}");
    assert!(!pages.concat().contains("Sample"), "{pages:?}");
}

#[test]
fn letter_without_cover_keeps_the_title_on_the_first_page() {
    let dir = tempfile::tempdir().unwrap();
    let model = word(dir.path(), BODY);
    let (_, settings) = import(dir.path(), &model);
    assert!(settings.contains("cover: false"), "{settings}");
    let pages = pages(dir.path());
    assert_eq!(pages.len(), 1);
    assert!(pages[0].contains("My plan"), "{pages:?}");
}

#[test]
fn libreoffice_document_becomes_a_template() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("model.ott");
    let styles = format!(
        "<office:document-styles {O}><office:styles>\
         <style:style style:name=\"Standard\" style:family=\"paragraph\">\
         <style:text-properties fo:font-size=\"10pt\" fo:color=\"#223344\"/></style:style>\
         <style:style style:name=\"Title\" style:family=\"paragraph\" style:parent-style-name=\"Standard\"/>\
         <style:style style:name=\"Heading_20_1\" style:family=\"paragraph\" style:parent-style-name=\"Standard\">\
         <style:text-properties fo:font-size=\"180%\" fo:font-weight=\"bold\"/></style:style>\
         </office:styles><office:automatic-styles><style:page-layout style:name=\"L\">\
         <style:page-layout-properties fo:page-width=\"21cm\" fo:page-height=\"29.7cm\" fo:margin-top=\"2cm\" \
         fo:margin-bottom=\"2cm\" fo:margin-left=\"3cm\" fo:margin-right=\"1in\"/></style:page-layout>\
         </office:automatic-styles><office:master-styles><style:master-page style:name=\"Standard\" \
         style:page-layout-name=\"L\"><style:footer><text:p text:style-name=\"Standard\">Page \
         <text:page-number>1</text:page-number> of <text:page-count>9</text:page-count></text:p>\
         </style:footer></style:master-page></office:master-styles></office:document-styles>"
    );
    let content = format!(
        "<office:document-content {O}><office:automatic-styles>\
         <style:style style:name=\"P1\" style:family=\"paragraph\" style:parent-style-name=\"Heading_20_1\">\
         <style:paragraph-properties fo:break-before=\"page\"/></style:style></office:automatic-styles>\
         <office:body><office:text><text:p text:style-name=\"Title\"><text:title>Sample</text:title></text:p>\
         <text:h text:style-name=\"P1\" text:outline-level=\"1\">Sample heading</text:h>\
         </office:text></office:body></office:document-content>"
    );
    archive(&model, &[("styles.xml", styles), ("content.xml", content)]);
    let (_, settings) = import(dir.path(), &model);
    for expected in [
        "format: a4",
        "right: 72pt",
        "text-color: \"#223344\"",
        "level-1: { size: 18pt",
    ] {
        assert!(
            settings.contains(expected),
            "{expected} missing: {settings}"
        );
    }
    let pages = pages(dir.path());
    assert_eq!(pages.len(), 2, "{pages:?}");
    assert!(pages[0].contains("My plan"), "{pages:?}");
    assert!(pages[1].contains("Page 2 of 2"), "{pages:?}");
}

#[test]
fn unusable_models_are_refused_without_leaving_a_folder() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("brand");
    for (name, expected) in [
        ("old.doc", "save the document as .docx"),
        ("broken.docx", "not a valid office document"),
        ("notes.txt", "expected a .docx"),
        ("missing.odt", "cannot read"),
    ] {
        let file = dir.path().join(name);
        if name != "missing.odt" {
            std::fs::write(&file, "not a document").unwrap();
        }
        let err = run(Args::parse_from([
            "md2pdf".as_ref(),
            "--new-template".as_ref(),
            folder.as_os_str(),
            "--from".as_ref(),
            file.as_os_str(),
        ]))
        .unwrap_err();
        assert!(format!("{err:#}").contains(expected), "{err:#}");
        assert!(!folder.exists());
    }
}
