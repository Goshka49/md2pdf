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

const SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\">\
     <rect width=\"10\" height=\"10\" fill=\"@\"/></svg>";

fn archive(path: &Path, parts: &[(&str, String)]) {
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, text) in parts {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

const HEADER: &str = "<w:p><w:r><w:t>ACME (Paris)</w:t></w:r><w:r><w:pict><v:shape>\
     <v:textpath string=\"DRAFT\"/></v:shape></w:pict></w:r></w:p>";

fn word(dir: &Path, body: &str) -> PathBuf {
    word_with(dir, body, "", HEADER)
}

/// Word document with more styles and another header, which can use the images
/// `logo` and `pattern`.
fn word_with(dir: &Path, body: &str, styles: &str, header: &str) -> PathBuf {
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
                     {styles}</w:styles>"
                ),
            ),
            (
                "word/header.xml",
                format!(
                    "<w:hdr {W}>{}</w:hdr>",
                    header.replace("@", par)
                ),
            ),
            (
                "word/_rels/header.xml.rels",
                format!(
                    "<Relationships>{}{}</Relationships>",
                    rel("logo", "image", "media/logo.svg"),
                    rel("pattern", "image", "media/pattern.svg")
                ),
            ),
            ("word/media/logo.svg", SVG.replace('@', "red")),
            ("word/media/pattern.svg", SVG.replace('@', "blue")),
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
    pages_with(dir, "")
}

/// Same, with more lines in the header of the document.
fn pages_with(dir: &Path, header: &str) -> Vec<String> {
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
        format!(
            "---\ntemplate: ./brand\nauthor: Ada\ndate: today\n{header}---\n\
             # My plan\n\n## Part\n\nText.\n"
        ),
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

/// Content control named `label`, still showing its placeholder.
fn control(label: &str) -> String {
    format!(
        "<w:sdt><w:sdtPr><w:alias w:val=\"{label}\"/><w:showingPlcHdr/></w:sdtPr>\
         <w:sdtContent><w:r><w:t>Sample value</w:t></w:r></w:sdtContent></w:sdt>"
    )
}

/// Picture of the header, `dx` and `dy` points away from the margin and from
/// its paragraph.
fn picture(image: &str, dx: i32, dy: i32, order: u32, behind: u8) -> String {
    format!(
        "<w:r><w:drawing><wp:anchor xmlns:wp=\"wp\" xmlns:a=\"a\" xmlns:pic=\"pic\" \
         simplePos=\"0\" relativeHeight=\"{order}\" behindDoc=\"{behind}\">\
         <wp:positionH relativeFrom=\"margin\"><wp:posOffset>{}</wp:posOffset></wp:positionH>\
         <wp:positionV relativeFrom=\"paragraph\"><wp:posOffset>{}</wp:posOffset></wp:positionV>\
         <wp:extent cx=\"635000\" cy=\"254000\"/><wp:wrapNone/><a:graphic><a:graphicData><pic:pic>\
         <pic:blipFill><a:blip r:embed=\"{image}\"/></pic:blipFill>\
         <pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"635000\" cy=\"254000\"/></a:xfrm></pic:spPr>\
         </pic:pic></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r>",
        dx * 12700,
        dy * 12700
    )
}

const PAGE_BREAK: &str = "<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>";

#[test]
fn title_control_gives_a_cover_even_when_styled_as_a_heading() {
    let dir = tempfile::tempdir().unwrap();
    let styles =
        "<w:style w:type=\"paragraph\" w:styleId=\"Front\"><w:name w:val=\"Front title\"/>\
         <w:basedOn w:val=\"Titre1\"/></w:style>";
    let title = control("Title");
    let body = format!("<w:p>@\"Front\"/></w:pPr>{title}</w:p>{PAGE_BREAK}{BODY}");
    let model = word_with(dir.path(), &body, styles, HEADER);
    let (_, settings) = import(dir.path(), &model);
    assert!(settings.contains("content: cover.typ"), "{settings}");
    let pages = pages(dir.path());
    assert_eq!(pages.len(), 2, "{pages:?}");
    assert!(pages[0].contains("My plan"), "{pages:?}");
    assert!(!pages[1].contains("My plan"), "{pages:?}");
}

#[test]
fn cleared_tabs_are_not_inherited() {
    let dir = tempfile::tempdir().unwrap();
    let styles = "<w:style w:type=\"paragraph\" w:styleId=\"Header\"><w:name w:val=\"header\"/>\
         <w:pPr><w:tabs><w:tab w:val=\"center\" w:pos=\"4680\"/><w:tab w:val=\"right\" w:pos=\"9360\"/>\
         </w:tabs></w:pPr></w:style>";
    let text = "<w:r><w:t>Near</w:t></w:r><w:r><w:tab/></w:r><w:r><w:t>Far</w:t></w:r></w:p>";
    let header = format!(
        "<w:p>@\"Header\"/></w:pPr>{text}\
         <w:p>@\"Header\"/><w:tabs><w:tab w:val=\"clear\" w:pos=\"4680\"/></w:tabs></w:pPr>{text}"
    );
    let model = word_with(dir.path(), BODY, styles, &header);
    let (folder, _) = import(dir.path(), &model);
    let header = std::fs::read_to_string(folder.join("header.typ")).unwrap();
    assert!(header.contains("#zones[Near][Far][]"), "{header}");
    assert!(header.contains("#zones[Near][][Far]"), "{header}");
}

#[test]
fn most_used_paragraph_style_becomes_the_text_of_documents() {
    let dir = tempfile::tempdir().unwrap();
    let styles = "<w:style w:type=\"paragraph\" w:styleId=\"Prose\"><w:name w:val=\"Prose\"/>\
         <w:basedOn w:val=\"Normal\"/><w:pPr><w:spacing w:after=\"200\"/></w:pPr>\
         <w:rPr><w:color w:val=\"112233\"/><w:sz w:val=\"18\"/></w:rPr></w:style>";
    let prose = "<w:p>@\"Prose\"/></w:pPr><w:r><w:t>A longer sample sentence</w:t></w:r></w:p>";
    let model = word_with(dir.path(), &format!("{BODY}{prose}{prose}"), styles, HEADER);
    let (_, settings) = import(dir.path(), &model);
    for expected in [
        "font-size: 9pt",
        "text-color: \"#112233\"",
        "paragraph-spacing: 10pt",
    ] {
        assert!(
            settings.contains(expected),
            "{expected} missing: {settings}"
        );
    }
}

#[test]
fn title_of_the_contents_is_kept() {
    let styles = "<w:style w:type=\"paragraph\" w:styleId=\"Toc\"><w:name w:val=\"TOC Heading\"/>\
         <w:rPr><w:color w:val=\"00AA55\"/><w:sz w:val=\"36\"/></w:rPr></w:style>\
         <w:style w:type=\"paragraph\" w:styleId=\"Toc1\"><w:name w:val=\"toc 1\"/></w:style>";
    let toc = "<w:p>@\"Toc\"/></w:pPr><w:r><w:t>In this guide</w:t></w:r></w:p>\
         <w:p>@\"Toc1\"/></w:pPr><w:r><w:t>Sample heading</w:t></w:r></w:p>";
    // Word puts the contents it creates in a control.
    let block = format!(
        "<w:sdt><w:sdtPr><w:docPartObj><w:docPartGallery w:val=\"Table of Contents\"/></w:docPartObj>\
         </w:sdtPr><w:sdtContent>{toc}</w:sdtContent></w:sdt>"
    );
    for contents in [toc, &block] {
        let dir = tempfile::tempdir().unwrap();
        let body = format!("{COVER}{contents}{PAGE_BREAK}{BODY}");
        let model = word_with(dir.path(), &body, styles, HEADER);
        let (_, settings) = import(dir.path(), &model);
        for expected in [
            "toc: true",
            "toc-title: { en: \"In this guide\" }",
            "toc-style: { size: 18pt, color: \"#00aa55\"",
        ] {
            assert!(
                settings.contains(expected),
                "{expected} missing: {settings}"
            );
        }
        let pages = pages_with(dir.path(), "lang: en\n");
        assert!(pages[1].contains("In this guide"), "{pages:?}");
    }
}

#[test]
fn creation_date_and_version_have_a_default_value() {
    let dir = tempfile::tempdir().unwrap();
    let title = "<w:p>@\"Titre\"/></w:pPr><w:r><w:t>Sample title</w:t></w:r></w:p>";
    let line = |label: &str, field: &str| {
        let field = control(field);
        format!("<w:p><w:r><w:t xml:space=\"preserve\">{label} </w:t></w:r>{field}</w:p>")
    };
    let body = format!(
        "{title}{}{}{PAGE_BREAK}{BODY}",
        line("Written", "Created"),
        line("Release", "Version")
    );
    let model = word(dir.path(), &body);
    import(dir.path(), &model);
    let revisions =
        "revisions:\n  - { version: 1.0, date: before }\n  - { version: 2.5, date: now }\n";
    let cover = &pages_with(dir.path(), revisions)[0];
    assert!(cover.contains("Written today"), "{cover}");
    assert!(cover.contains("Release 2.5"), "{cover}");
    let given = format!("created: long ago\nversion: beta\n{revisions}");
    let cover = &pages_with(dir.path(), &given)[0];
    assert!(cover.contains("Written long ago"), "{cover}");
    assert!(cover.contains("Release beta"), "{cover}");
}

#[test]
fn drawings_of_the_header_go_to_the_page_background() {
    let dir = tempfile::tempdir().unwrap();
    let header = format!(
        "<w:p>{}<w:r><w:t>Header text</w:t></w:r></w:p>",
        picture("logo", 10, -6, 1, 0)
    );
    let model = word_with(dir.path(), BODY, "", &header);
    let (folder, settings) = import(dir.path(), &model);
    assert!(
        settings.contains("background: background.typ"),
        "{settings}"
    );
    let background = std::fs::read_to_string(folder.join("background.typ")).unwrap();
    // 36pt from the left margin and from the top of the header.
    assert!(
        background.contains("#place(top + left, dx: 46pt, dy: 30pt, image("),
        "{background}"
    );
    let header = std::fs::read_to_string(folder.join("header.typ")).unwrap();
    assert!(header.contains("Header text"), "{header}");
    assert!(!header.contains("image("), "{header}");
    assert_eq!(pages(dir.path()).len(), 1);
}

#[test]
fn drawings_are_stacked_as_in_the_model() {
    for (order, behind) in [(100, 1), (100, 0), (300, 1)] {
        let dir = tempfile::tempdir().unwrap();
        let header = format!(
            "<w:p>{}{}</w:p>",
            picture("logo", 10, -6, 200, 0),
            picture("pattern", 0, 0, order, behind)
        );
        let model = word_with(dir.path(), BODY, "", &header);
        let (folder, _) = import(dir.path(), &model);
        let background = std::fs::read_to_string(folder.join("background.typ")).unwrap();
        let logo = background.find("dx: 46pt, dy: 30pt").unwrap();
        let pattern = background.find("dx: 36pt, dy: 36pt").unwrap();
        assert!(
            pattern < logo,
            "order {order}, behind {behind}: {background}"
        );
    }
}

#[test]
fn unknown_sans_fonts_fall_back_to_the_embedded_one() {
    let dir = tempfile::tempdir().unwrap();
    let styles = "<w:style w:type=\"paragraph\" w:styleId=\"Titre2\"><w:name w:val=\"heading 2\"/>\
         <w:rPr><w:rFonts w:ascii=\"Nowhere Display\"/></w:rPr></w:style>\
         <w:style w:type=\"paragraph\" w:styleId=\"Titre3\"><w:name w:val=\"heading 3\"/>\
         <w:rPr><w:rFonts w:ascii=\"Nowhere Serif\"/></w:rPr></w:style>";
    let model = word_with(dir.path(), BODY, styles, HEADER);
    let (_, settings) = import(dir.path(), &model);
    for expected in [
        "level-2: { font: [\"Nowhere Display\", \"IBM Plex Sans\"]",
        "level-3: { font: \"Nowhere Serif\"",
    ] {
        assert!(
            settings.contains(expected),
            "{expected} missing: {settings}"
        );
    }
}

#[test]
fn rules_keep_their_distance_from_the_text() {
    let dir = tempfile::tempdir().unwrap();
    let header = "<w:p><w:pPr><w:pBdr><w:bottom w:val=\"single\" w:sz=\"6\" w:space=\"4\" \
                  w:color=\"336699\"/></w:pBdr></w:pPr><w:r><w:t>Header text</w:t></w:r></w:p>";
    let model = word_with(dir.path(), BODY, "", header);
    let (folder, _) = import(dir.path(), &model);
    let header = std::fs::read_to_string(folder.join("header.typ")).unwrap();
    assert!(header.contains("bottom: 4pt"), "{header}");
    assert_eq!(pages(dir.path()).len(), 1);
}

#[test]
fn lines_without_information_are_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let header = format!(
        "<w:p><w:r><w:t>About </w:t></w:r>{}</w:p>",
        control("Subtitle")
    );
    let model = word_with(dir.path(), BODY, "", &header);
    import(dir.path(), &model);
    assert!(!pages(dir.path()).concat().contains("About"));
    let with_subtitle = pages_with(dir.path(), "subtitle: Ana\n").concat();
    assert!(with_subtitle.contains("About"), "{with_subtitle}");
    assert!(with_subtitle.contains("Ana"), "{with_subtitle}");
}
