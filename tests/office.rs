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
    pages_of(dir, header, "# My plan\n\n## Part\n\nText.\n")
}

/// Same, with this Markdown text.
fn pages_of(dir: &Path, header: &str, body: &str) -> Vec<String> {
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
        format!("---\ntemplate: ./brand\nauthor: Ada\ndate: today\n{header}---\n{body}"),
    )
    .unwrap();
    let doc = prepare(&Args::parse_from(["md2pdf".as_ref(), input.as_os_str()])).unwrap();
    md2pdf::compile::compile_doc(&doc.source, &doc.access, &doc.template)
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

/// The parts of a file are found from its links, wherever they are.
#[test]
fn parts_are_found_in_unusual_places() {
    let dir = tempfile::tempdir().unwrap();
    let header = format!("<w:p>{}</w:p>", picture("logo", 0, 0, 1, 0));
    let model = word_with(dir.path(), BODY, "", &header);
    let mut old = zip::ZipArchive::new(std::fs::File::open(&model).unwrap()).unwrap();
    let mut parts = Vec::new();
    for i in 0..old.len() {
        let mut part = old.by_index(i).unwrap();
        let mut text = String::new();
        std::io::Read::read_to_string(&mut part, &mut text).unwrap();
        // The document at the root, and addresses that start from its folder.
        let text = text
            .replace("\"word/", "\"")
            .replace("\"media/", "\"./media/../media/");
        parts.push((part.name().unwrap().replace("word/", ""), text));
    }
    let parts: Vec<_> = (parts.iter())
        .map(|(name, text)| (name.as_str(), text.clone()))
        .collect();
    archive(&model, &parts);
    let (folder, settings) = import(dir.path(), &model);
    assert!(settings.contains("Libertinus Serif"), "{settings}");
    assert!(folder.join("images/image-1.svg").exists());
}

/// Office suites cut a text where its look changes, even when nothing shows it.
#[test]
fn a_text_cut_anywhere_stays_the_same() {
    let dir = tempfile::tempdir().unwrap();
    let cut = |first: &str, second: &str| {
        format!(
            "<w:p><w:r><w:t>{first}</w:t></w:r><w:r><w:rPr><w:b w:val=\"0\"/></w:rPr>\
             <w:t>{second}</w:t></w:r></w:p>"
        )
    };
    let lines = [
        cut("7", ". x"),
        cut("t -", "1"),
        cut("u.", ".."),
        cut("v -", "?"),
    ];
    let body = format!("{}{COVER}{BODY}", lines.concat());
    import(dir.path(), &word(dir.path(), &body));
    let cover = &pages(dir.path())[0];
    for text in ["7. x", "t -1", "u...", "v -?"] {
        assert!(cover.contains(text), "{text}: {cover}");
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

/// Content of `numbering.xml`: one definition for each list, numbered from 1.
fn numbering(lists: &[String]) -> String {
    let lists: String =
        (lists.iter().enumerate())
            .map(|(i, levels)| {
                format!(
                    "<w:abstractNum w:abstractNumId=\"{0}\">{levels}</w:abstractNum>",
                    i + 1
                )
            })
            .chain((1..=lists.len()).map(|i| {
                format!("<w:num w:numId=\"{i}\"><w:abstractNumId w:val=\"{i}\"/></w:num>")
            }))
            .collect();
    format!("<w:numbering {W}>{lists}</w:numbering>")
}

/// Level of a list, with its indents in points.
fn level(at: usize, format: &str, text: &str, left: i32, hanging: i32, look: &str) -> String {
    format!(
        "<w:lvl w:ilvl=\"{at}\"><w:numFmt w:val=\"{format}\"/><w:lvlText w:val=\"{text}\"/>\
         <w:pPr><w:ind w:left=\"{}\" w:hanging=\"{}\"/></w:pPr><w:rPr>{look}</w:rPr></w:lvl>",
        left * 20,
        hanging * 20
    )
}

fn item(list: usize, level: usize) -> String {
    format!(
        "<w:p><w:pPr><w:numPr><w:ilvl w:val=\"{level}\"/><w:numId w:val=\"{list}\"/></w:numPr></w:pPr>\
         <w:r><w:t>Sample item</w:t></w:r></w:p>"
    )
}

/// Adds parts and their links to a Word document, and `section` to the
/// properties of its pages.
fn extend(model: &Path, links: &[(&str, &str)], parts: &[(&str, String)], section: &str) {
    let links: String = (links.iter())
        .map(|(kind, target)| {
            format!("<Relationship Id=\"{target}\" Type=\"x/{kind}\" Target=\"{target}\"/>")
        })
        .collect();
    let mut old = zip::ZipArchive::new(std::fs::File::open(model).unwrap()).unwrap();
    let mut all = Vec::new();
    for i in 0..old.len() {
        let mut part = old.by_index(i).unwrap();
        let mut text = String::new();
        std::io::Read::read_to_string(&mut part, &mut text).unwrap();
        let name = part.name().unwrap().to_string();
        let text = match name.as_str() {
            "word/_rels/document.xml.rels" => {
                text.replace("</Relationships>", &format!("{links}</Relationships>"))
            }
            "word/document.xml" => text.replace("<w:sectPr>", &format!("<w:sectPr>{section}")),
            _ => text,
        };
        all.push((name, text));
    }
    drop(old);
    let old = all.iter().map(|(name, text)| (name.as_str(), text.clone()));
    let all: Vec<(&str, String)> = old.chain(parts.iter().cloned()).collect();
    archive(model, &all);
}

/// Settings of the template made from a Word document with these lists.
fn word_lists(dir: &Path, body: &str, styles: &str, lists: &[String]) -> String {
    let model = word_with(dir, &format!("{BODY}{body}"), styles, HEADER);
    let link = [("numbering", "numbering.xml")];
    extend(
        &model,
        &link,
        &[("word/numbering.xml", numbering(lists))],
        "",
    );
    import(dir, &model).1
}

/// The `lists` group of the settings.
fn lists_of(settings: &str) -> String {
    let start = settings.find("\nlists:\n").expect("no lists");
    let lines = settings[start + 8..].lines();
    let lines: Vec<&str> = lines
        .take_while(|l| l.starts_with("  "))
        .map(str::trim)
        .collect();
    lines.join("; ")
}

#[test]
fn list_styles_of_word_are_taken_over() {
    let dir = tempfile::tempdir().unwrap();
    // The names of the styles do not depend on the language, their ids do.
    let styles = "<w:style w:type=\"paragraph\" w:styleId=\"Listepuces\"><w:name w:val=\"List Bullet\"/>\
         <w:pPr><w:numPr><w:numId w:val=\"1\"/></w:numPr><w:spacing w:after=\"80\"/></w:pPr></w:style>\
         <w:style w:type=\"paragraph\" w:styleId=\"Listenumros\"><w:name w:val=\"List Number\"/>\
         <w:pPr><w:numPr><w:numId w:val=\"2\"/></w:numPr></w:pPr></w:style>";
    let symbol = "<w:rFonts w:ascii=\"Symbol\"/><w:color w:val=\"C81E3C\"/>";
    let wingdings = "<w:rFonts w:ascii=\"Wingdings\"/>";
    let lists = [
        level(0, "bullet", "\u{f0b7}", 30, 18, symbol)
            + &level(1, "bullet", "\u{f0d8}", 60, 18, wingdings),
        level(0, "decimal", "%1)", 30, 18, "") + &level(1, "lowerLetter", "(%2)", 60, 18, ""),
        level(0, "bullet", "#", 10, 5, ""),
    ];
    let body = item(3, 0).repeat(5);
    let settings = word_lists(dir.path(), &body, styles, &lists);
    assert_eq!(
        lists_of(&settings),
        "bullets: [\"•\", \"➢\"]; numbering: \"1)(a)\"; color: \"#c81e3c\"; indent: 12pt; \
         text-indent: 18pt; spacing: 4pt"
    );
    assert_eq!(pages(dir.path()).len(), 1);
}

#[test]
fn most_used_lists_are_taken_over_without_list_styles() {
    let dir = tempfile::tempdir().unwrap();
    let lists = [
        level(0, "bullet", "rare", 36, 18, ""),
        level(0, "bullet", "–", 36, 18, "") + &level(1, "bullet", "–", 54, 18, ""),
        level(0, "decimal", "%1", 36, 18, "") + &level(1, "decimal", "%1.%2", 72, 18, ""),
    ];
    let body = [item(1, 0), item(2, 0), item(2, 1), item(2, 0), item(3, 0)].concat();
    let settings = word_lists(dir.path(), &body, "", &lists);
    assert_eq!(
        lists_of(&settings),
        "bullets: [\"–\"]; numbering: \"1.1\"; full-numbering: true; indent: 18pt; \
         text-indent: 18pt; nested-indent: 0pt; spacing: 6pt"
    );
}

#[test]
fn list_styles_of_each_level_are_put_together() {
    let dir = tempfile::tempdir().unwrap();
    let style = |name: &str, list: usize| {
        format!(
            "<w:style w:type=\"paragraph\" w:styleId=\"L{list}\"><w:name w:val=\"{name}\"/><w:pPr>\
             <w:numPr><w:numId w:val=\"{list}\"/></w:numPr><w:contextualSpacing/></w:pPr></w:style>"
        )
    };
    let styles = style("List Bullet", 1) + &style("List Bullet 2", 2);
    let lists = [
        level(0, "bullet", "+", 18, 18, ""),
        level(0, "bullet", "~", 36, 18, ""),
    ];
    let settings = word_lists(dir.path(), "", &styles, &lists);
    assert_eq!(
        lists_of(&settings),
        "bullets: [\"+\", \"~\"]; indent: 0pt; text-indent: 18pt; spacing: 0pt"
    );
}

#[test]
fn a_model_without_list_gives_no_setting() {
    let dir = tempfile::tempdir().unwrap();
    let (_, settings) = import(dir.path(), &word(dir.path(), BODY));
    assert!(!settings.contains("lists:"), "{settings}");
}

/// LibreOffice document with this content and master page.
fn libre(dir: &Path, styles: &str, master: &str, body: &str) -> PathBuf {
    let model = dir.join("model.odt");
    let styles = format!(
        "<office:document-styles {O}><office:styles>{styles}</office:styles>\
         <office:automatic-styles><style:page-layout style:name=\"L\"><style:page-layout-properties \
         fo:page-width=\"21cm\" fo:page-height=\"29.7cm\" fo:margin=\"2cm\"/></style:page-layout>\
         </office:automatic-styles><office:master-styles><style:master-page style:name=\"Standard\" \
         style:page-layout-name=\"L\">{master}</style:master-page></office:master-styles>\
         </office:document-styles>"
    );
    let content = format!(
        "<office:document-content {O}><office:body><office:text>{body}</office:text></office:body>\
         </office:document-content>"
    );
    let logo = SVG.replace('@', "red");
    archive(
        &model,
        &[
            ("styles.xml", styles),
            ("content.xml", content),
            ("Pictures/logo.svg", logo),
        ],
    );
    model
}

#[test]
fn lists_of_libreoffice_are_taken_over() {
    let place = |left: u32| {
        format!(
            "<style:list-level-properties text:list-level-position-and-space-mode=\"label-alignment\">\
             <style:list-level-label-alignment fo:text-indent=\"-10pt\" fo:margin-left=\"{left}pt\"/>\
             </style:list-level-properties>"
        )
    };
    let styles = format!(
        "<style:style style:name=\"Mark\" style:family=\"text\"><style:text-properties \
         fo:color=\"#008040\" fo:font-weight=\"bold\"/></style:style>\
         <text:list-style style:name=\"B\"><text:list-level-style-bullet text:level=\"1\" \
         text:style-name=\"Mark\" text:bullet-char=\"✓\">{}</text:list-level-style-bullet>\
         <text:list-level-style-image text:level=\"2\">{}</text:list-level-style-image></text:list-style>\
         <text:list-style style:name=\"N\"><text:list-level-style-number text:level=\"1\" \
         style:num-format=\"I\" style:num-suffix=\".\"><style:list-level-properties \
         text:space-before=\"5pt\" text:min-label-width=\"12pt\"/></text:list-level-style-number>\
         </text:list-style>",
        place(30),
        place(40)
    );
    let list = |name: &str| {
        format!(
            "<text:list text:style-name=\"{name}\"><text:list-item><text:p>Sample</text:p>\
             </text:list-item></text:list>"
        )
    };
    let dir = tempfile::tempdir().unwrap();
    let body = format!(
        "<text:h text:outline-level=\"1\">Part</text:h>{}{}",
        list("B"),
        list("N")
    );
    let (_, settings) = import(dir.path(), &libre(dir.path(), &styles, "", &body));
    assert_eq!(
        lists_of(&settings),
        "bullets: [\"✓\", \"•\"]; numbering: \"I.\"; color: \"#008040\"; bold: true; indent: 20pt; \
         text-indent: 10pt; nested-indent: 0pt; spacing: 0pt"
    );
    assert_eq!(pages(dir.path()).len(), 1);
}

/// Texts of a document of three pages.
fn three_pages(dir: &Path) -> Vec<String> {
    let text = "# My plan\n\nOne\n\n<!-- page-break -->\n\nTwo\n\n<!-- page-break -->\n\nThree\n";
    pages_of(dir, "", text)
}

fn band(kind: &str, text: &str) -> String {
    format!("<w:{kind} {W}><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:{kind}>")
}

/// Letter with other headers on the first page and on the even ones.
fn letter(dir: &Path, body: &str) -> PathBuf {
    let model = word(dir, body);
    let more = "<w:headerReference w:type=\"first\" r:id=\"first.xml\"/>\
         <w:footerReference w:type=\"first\" r:id=\"none.xml\"/>\
         <w:headerReference w:type=\"even\" r:id=\"even.xml\"/>\
         <w:footerReference w:type=\"even\" r:id=\"foot.xml\"/><w:titlePg/>";
    let settings = format!("<w:settings {W}><w:evenAndOddHeaders/></w:settings>");
    let links = [
        ("header", "first.xml"),
        ("header", "even.xml"),
        ("footer", "foot.xml"),
        ("footer", "none.xml"),
        ("settings", "settings.xml"),
    ];
    let first = band("hdr", "First only")
        .replace("<w:p>", &format!("<w:p>{}", picture("logo", 0, 0, 1, 0)));
    let rels = "<Relationships><Relationship Id=\"logo\" Type=\"x/image\" Target=\"media/logo.svg\"/></Relationships>";
    extend(
        &model,
        &links,
        &[
            ("word/first.xml", first),
            ("word/_rels/first.xml.rels", rels.to_string()),
            ("word/none.xml", band("ftr", "")),
            ("word/even.xml", band("hdr", "Even side")),
            ("word/foot.xml", band("ftr", "Even foot")),
            ("word/settings.xml", settings),
        ],
        more,
    );
    model
}

#[test]
fn first_and_even_pages_keep_their_header() {
    let dir = tempfile::tempdir().unwrap();
    let model = letter(dir.path(), BODY);
    let (folder, settings) = import(dir.path(), &model);
    assert!(settings.contains("cover: false"), "{settings}");
    let pages = three_pages(dir.path());
    assert_eq!(pages.len(), 3, "{pages:?}");
    assert!(pages[0].contains("First only"), "{pages:?}");
    assert!(
        !pages[0].contains("ACME") && !pages[0].contains("Even"),
        "{pages:?}"
    );
    assert!(
        pages[1].contains("Even side") && pages[1].contains("Even foot"),
        "{pages:?}"
    );
    assert!(
        pages[2].contains("ACME (Paris)") && !pages[2].contains("First"),
        "{pages:?}"
    );
    // Its logo is on the first page only.
    let background = std::fs::read_to_string(folder.join("background.typ")).unwrap();
    assert!(
        background.contains("if here().page() == 1 ["),
        "{background}"
    );
}

#[test]
fn the_first_header_goes_to_the_cover_when_there_is_one() {
    let dir = tempfile::tempdir().unwrap();
    let model = letter(dir.path(), &format!("{COVER}{BODY}"));
    let (folder, _) = import(dir.path(), &model);
    let read = |name: &str| std::fs::read_to_string(folder.join(name)).unwrap();
    assert!(read("cover.typ").contains("First only"));
    assert!(!read("header.typ").contains("First only"));
}

#[test]
fn first_page_of_libreoffice_keeps_its_header() {
    let dir = tempfile::tempdir().unwrap();
    let text =
        |name: &str, text: &str| format!("<style:{name}><text:p>{text}</text:p></style:{name}>");
    let master = text("header", "Usual")
        + &text("header-left", "Left side")
        + &text("header-first", "First only")
        + &text("footer", "Foot");
    let body = "<text:h text:outline-level=\"1\">Part</text:h>";
    import(dir.path(), &libre(dir.path(), "", &master, body));
    let pages = three_pages(dir.path());
    assert!(
        pages[0].contains("First only") && !pages[0].contains("Foot"),
        "{pages:?}"
    );
    assert!(
        pages[1].contains("Left side") && pages[1].contains("Foot"),
        "{pages:?}"
    );
    assert!(
        pages[2].contains("Usual") && pages[2].contains("Foot"),
        "{pages:?}"
    );
}

#[test]
fn images_of_the_cover_are_described_or_decorative() {
    let frame = |alt: &str| {
        format!(
            "<text:p><draw:frame text:anchor-type=\"as-char\" svg:width=\"1cm\" svg:height=\"1cm\">\
             <draw:image xlink:href=\"Pictures/logo.svg\"/>{alt}</draw:frame></text:p>"
        )
    };
    let body = format!(
        "<text:p text:style-name=\"Title\"><text:title>Sample</text:title></text:p>{}{}\
         <text:p><text:soft-page-break/></text:p><text:h text:outline-level=\"1\">Part</text:h>",
        frame("<svg:title>Logo</svg:title><svg:desc>Logo of \"ACME\" #panic(1)</svg:desc>"),
        frame("")
            + "<text:p>A shape <draw:rect text:anchor-type=\"as-char\" svg:width=\"1cm\" \
               svg:height=\"1cm\" draw:style-name=\"Box\"/></text:p>"
    );
    let styles = "<style:style style:name=\"Title\" style:family=\"paragraph\"/>\
         <style:style style:name=\"Box\" style:family=\"graphic\"><style:graphic-properties \
         draw:fill=\"solid\" draw:fill-color=\"#1a365d\"/></style:style>";
    let dir = tempfile::tempdir().unwrap();
    let (folder, _) = import(dir.path(), &libre(dir.path(), styles, "", &body));
    let cover = std::fs::read_to_string(folder.join("cover.typ")).unwrap();
    let alt = "alt: \"Logo of \\\"ACME\\\" #panic(1)\"";
    assert!(cover.contains(alt), "{cover}");
    assert!(cover.contains("pdf.artifact(image("), "{cover}");
    assert!(cover.contains("rect("), "{cover}");
    // PDF/UA refuses an image without description.
    let input = dir.path().join("doc.md");
    std::fs::write(
        &input,
        "---\ntemplate: ./brand\nauthor: Ada\nlang: en\n---\n# Plan\n\nText.\n",
    )
    .unwrap();
    let doc = prepare(&Args::parse_from(["md2pdf".as_ref(), input.as_os_str()])).unwrap();
    let pages = md2pdf::compile::compile_doc(&doc.source, &doc.access, &doc.template).unwrap();
    let options = typst_pdf::PdfOptions {
        standards: typst_pdf::PdfStandards::new(&[typst_pdf::PdfStandard::Ua_1]).unwrap(),
        ..Default::default()
    };
    if let Err(errors) = typst_pdf::pdf(&pages, &options) {
        panic!("{errors:?}");
    }
}
