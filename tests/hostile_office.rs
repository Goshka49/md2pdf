//! Hostile or broken office files: they are refused, or give a usable template.

use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

use clap::Parser;
use md2pdf::{prepare, run, Args};

const W: &str =
    "xmlns:w=\"w\" xmlns:r=\"r\" xmlns:v=\"v\" xmlns:wp=\"p\" xmlns:a=\"a\" xmlns:wps=\"s\"";
const O: &str = "xmlns:office=\"o\" xmlns:style=\"s\" xmlns:text=\"t\" xmlns:fo=\"f\" \
     xmlns:table=\"b\" xmlns:draw=\"d\" xmlns:svg=\"v\" xmlns:xlink=\"x\"";
const PAGE_BREAK: &str = "<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>";
const BODY: &str = "<w:p><w:pPr><w:pStyle w:val=\"H\"/></w:pPr><w:r><w:t>Part</w:t></w:r></w:p>";

fn archive(path: &Path, parts: &[(&str, &[u8])]) {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in parts {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(data).unwrap();
    }
    std::fs::write(path, zip.finish().unwrap().into_inner()).unwrap();
}

fn word(dir: &Path, body: &str) -> PathBuf {
    word_with(dir, body, "", "", &[])
}

/// Word document with more styles, relationships and parts.
fn word_with(
    dir: &Path,
    body: &str,
    styles: &str,
    links: &str,
    parts: &[(&str, &[u8])],
) -> PathBuf {
    let document = format!("<w:document {W}><w:body>{body}</w:body></w:document>");
    let rels = format!(
        "<Relationships><Relationship Id=\"s\" Type=\"x/styles\" Target=\"styles.xml\"/>\
         {links}</Relationships>"
    );
    let styles = format!(
        "<w:styles {W}><w:style w:type=\"paragraph\" w:styleId=\"H\">\
         <w:name w:val=\"heading 1\"/></w:style>{styles}</w:styles>"
    );
    let mut all: Vec<(&str, &[u8])> = vec![
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", rels.as_bytes()),
        ("word/styles.xml", styles.as_bytes()),
    ];
    all.extend(parts);
    let path = dir.join("model.docx");
    archive(&path, &all);
    path
}

fn libre(dir: &Path, styles: &str, body: &str, parts: &[(&str, &[u8])]) -> PathBuf {
    let content = format!(
        "<office:document-content {O}><office:body><office:text>{body}</office:text>\
         </office:body></office:document-content>"
    );
    let styles = format!("<office:document-styles {O}>{styles}</office:document-styles>");
    let mut all: Vec<(&str, &[u8])> = vec![
        ("content.xml", content.as_bytes()),
        ("styles.xml", styles.as_bytes()),
    ];
    all.extend(parts);
    let path = dir.join("model.odt");
    archive(&path, &all);
    path
}

fn try_import(dir: &Path, model: &Path) -> anyhow::Result<PathBuf> {
    let folder = dir.join("brand");
    run(Args::parse_from([
        "md2pdf".as_ref(),
        "--new-template".as_ref(),
        folder.as_os_str(),
        "--from".as_ref(),
        model.as_os_str(),
    ]))?;
    Ok(folder)
}

/// The import fails with this message and leaves nothing behind.
fn refused(dir: &Path, model: &Path, expected: &str) {
    let err = format!("{:#}", try_import(dir, model).unwrap_err());
    assert!(err.contains(expected), "{err}");
    assert!(!dir.join("brand").exists());
}

/// Text of a small document rendered with the template.
fn render(dir: &Path) -> String {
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
        "---\ntemplate: ./brand\n---\n# Plan\n\n## A\n\nText.\n",
    )
    .unwrap();
    let doc = prepare(&Args::parse_from(["md2pdf".as_ref(), input.as_os_str()])).unwrap();
    let pdf = md2pdf::compile::compile_doc(&doc.source, &doc.base_dir, &doc.template);
    let mut text = String::new();
    for page in pdf.unwrap().pages() {
        walk(&page.frame, &mut text);
    }
    text
}

fn read(folder: &Path, name: &str) -> String {
    std::fs::read_to_string(folder.join(name)).unwrap()
}

/// `inner` inside `count` pairs of tags.
fn nested(count: usize, open: &str, inner: &str, close: &str) -> String {
    format!("{}{inner}{}", open.repeat(count), close.repeat(count))
}

#[test]
fn oversized_parts_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let blank = " ".repeat(33 << 20);
    let model = word(dir.path(), &blank);
    assert!(std::fs::metadata(&model).unwrap().len() < 100_000);
    refused(dir.path(), &model, "word/document.xml\" is too large");
    let model = libre(dir.path(), &blank, "", &[]);
    refused(dir.path(), &model, "styles.xml\" is too large");
}

#[test]
fn oversized_images_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let image = vec![0; (50 << 20) + 1];
    let body = "<text:p><draw:frame svg:width=\"1cm\" svg:height=\"1cm\">\
         <draw:image xlink:href=\"Pictures/a.png\"/></draw:frame></text:p>";
    let model = libre(dir.path(), "", body, &[("Pictures/a.png", &image)]);
    refused(dir.path(), &model, "Pictures/a.png\" is too large");
}

#[test]
fn too_many_elements_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let model = word(dir.path(), &"<w:p/>".repeat(2_100_000));
    refused(dir.path(), &model, "too complex");
    let model = libre(dir.path(), "", &"<text:p/>".repeat(2_100_000), &[]);
    refused(dir.path(), &model, "too complex");
}

#[test]
fn elements_used_again_and_again_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let header = format!("<w:hdr {W}>{}</w:hdr>", "<w:p/>".repeat(10_000));
    let section = "<w:p><w:pPr><w:sectPr/></w:pPr></w:p>";
    let body = format!(
        "<w:p><w:pPr><w:sectPr><w:headerReference r:id=\"h\"/></w:sectPr></w:pPr></w:p>{}",
        section.repeat(10_000)
    );
    let link = "<Relationship Id=\"h\" Type=\"x/header\" Target=\"header.xml\"/>";
    let parts: [(&str, &[u8]); 1] = [("word/header.xml", header.as_bytes())];
    let model = word_with(dir.path(), &body, "", link, &parts);
    refused(dir.path(), &model, "too complex");

    let styles = format!(
        "<style:style style:name=\"P\" style:family=\"paragraph\" style:master-page-name=\"M\"/>\
         <style:master-page style:name=\"M\"><style:header>{}</style:header></style:master-page>",
        "<text:p/>".repeat(10_000)
    );
    let body = "<text:p text:style-name=\"P\">a</text:p>".repeat(10_000);
    let model = libre(dir.path(), &styles, &body, &[]);
    refused(dir.path(), &model, "too complex");
}

#[test]
fn attributes_that_choke_the_parser_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let list: String = (0..60_000).map(|i| format!(" a{i}=\"\"")).collect();
    let model = word(dir.path(), &format!("<w:p{list}/>").repeat(20));
    refused(dir.path(), &model, "too many attributes");
    // Each inner element would copy all the namespaces of the outer one.
    let names: String = (0..900).map(|i| format!(" xmlns:n{i}=\"{i}\"")).collect();
    let inner = "<b xmlns:z=\"z\"/>".repeat(100_000);
    let model = word(dir.path(), &format!("<w:p{names}>{inner}</w:p>"));
    refused(dir.path(), &model, "too many attributes");
}

#[test]
fn deep_nesting_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    for (open, inner, close) in [
        ("<w:ins>", "<w:p/>", "</w:ins>"),
        ("<w:sdt><w:sdtContent>", "", "</w:sdtContent></w:sdt>"),
        ("<w:tbl><w:tr><w:tc>", "", "</w:tc></w:tr></w:tbl>"),
        ("<x>", "", "</x>"),
    ] {
        let model = word(dir.path(), &nested(3000, open, inner, close));
        refused(dir.path(), &model, "nested too deeply");
    }
    let ins = nested(3000, "<w:ins>", "", "</w:ins>");
    let model = word(dir.path(), &format!("<w:p>{ins}</w:p>"));
    refused(dir.path(), &model, "nested too deeply");
    for (open, close) in [
        ("<text:section>", "</text:section>"),
        ("<draw:g>", "</draw:g>"),
        ("<text:p><text:span>", "</text:span></text:p>"),
    ] {
        let model = libre(dir.path(), "", &nested(3000, open, "", close), &[]);
        refused(dir.path(), &model, "nested too deeply");
    }
}

/// Also when the part is one that a template could do without.
#[test]
fn deep_nesting_is_refused_in_every_part() {
    let dir = tempfile::tempdir().unwrap();
    let header = nested(3000, "<w:ins>", "", "</w:ins>");
    let header = format!("<w:hdr {W}>{header}</w:hdr>");
    let link = "<Relationship Id=\"h\" Type=\"x/header\" Target=\"header.xml\"/>";
    let body = "<w:sectPr><w:headerReference r:id=\"h\"/></w:sectPr>";
    let parts: [(&str, &[u8]); 1] = [("word/header.xml", header.as_bytes())];
    let model = word_with(dir.path(), body, "", link, &parts);
    refused(dir.path(), &model, "nested too deeply");
}

/// The deepest accepted files fit in the stack, here the small one of a test.
#[test]
fn accepted_nesting_does_not_overflow() {
    let dir = tempfile::tempdir().unwrap();
    let text_box = "<w:p><w:r><w:drawing><wp:inline><a:graphic><a:graphicData><wps:wsp>\
         <wps:txbxContent>";
    let end = "</wps:txbxContent></wps:wsp></a:graphicData></a:graphic></wp:inline></w:drawing>\
         </w:r></w:p>";
    for (open, close, count) in [
        (text_box, end, 30),
        ("<w:tbl><w:tr><w:tc>", "</w:tc></w:tr></w:tbl>", 80),
        ("<w:ins>", "</w:ins>", 240),
    ] {
        let inner = "<w:p><w:r><w:t>Deep</w:t></w:r></w:p>";
        let last = nested(count, open, inner, close);
        let model = word(dir.path(), &format!("{BODY}{PAGE_BREAK}{last}"));
        let folder = try_import(dir.path(), &model).unwrap();
        assert!(read(&folder, "last-page.typ").contains("Deep"));
        std::fs::remove_dir_all(folder).unwrap();
    }
    let last = nested(
        120,
        "<text:p><draw:rect>",
        "<text:p>Deep</text:p>",
        "</draw:rect></text:p>",
    );
    let model = libre(
        dir.path(),
        "",
        &format!("<text:h text:outline-level=\"1\">A</text:h><text:soft-page-break/>{last}"),
        &[],
    );
    let folder = try_import(dir.path(), &model).unwrap();
    assert!(read(&folder, "last-page.typ").contains("Deep"));
}

#[test]
fn nested_tables_and_text_boxes_still_work() {
    let dir = tempfile::tempdir().unwrap();
    let table = |inner: &str| {
        nested(
            4,
            "<w:tbl><w:tr><w:tc><w:p/>",
            inner,
            "<w:p/></w:tc></w:tr></w:tbl>",
        )
    };
    let last = table("<w:p><w:r><w:t>Inside</w:t></w:r></w:p>");
    let model = word(dir.path(), &format!("{BODY}{PAGE_BREAK}{last}"));
    try_import(dir.path(), &model).unwrap();
    assert!(render(dir.path()).contains("Inside"));
}

#[test]
fn spans_and_repeats_are_bounded() {
    let dir = tempfile::tempdir().unwrap();
    let cell = "<w:tc><w:tcPr><w:gridSpan w:val=\"100000000\"/></w:tcPr>\
         <w:p><w:r><w:t>Wide</w:t></w:r></w:p></w:tc>";
    let table = format!("<w:tbl><w:tr>{cell}</w:tr><w:tr/><w:tr>{cell}{cell}</w:tr></w:tbl>");
    let model = word(dir.path(), &format!("{BODY}{PAGE_BREAK}{table}"));
    let folder = try_import(dir.path(), &model).unwrap();
    assert!(read(&folder, "last-page.typ").len() < 10_000);
    assert!(render(dir.path()).contains("Wide"));
    std::fs::remove_dir_all(folder).unwrap();

    let body = "<text:h text:outline-level=\"1\">A</text:h><text:soft-page-break/><table:table>\
         <table:table-column table:number-columns-repeated=\"4000000000\"/>\
         <table:table-column table:number-columns-repeated=\"1e300\"/>\
         <table:table-row table:number-rows-repeated=\"4000000000\">\
         <table:table-cell table:number-columns-spanned=\"4000000000\"><text:p>Wide\
         <text:s text:c=\"4000000000\"/></text:p></table:table-cell></table:table-row></table:table>";
    let model = libre(dir.path(), "", body, &[]);
    let folder = try_import(dir.path(), &model).unwrap();
    assert!(read(&folder, "last-page.typ").len() < 10_000);
    assert!(render(dir.path()).contains("Wide"));
}

#[test]
fn oversized_last_pages_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let cell = "<w:tc><w:tcPr><w:gridSpan w:val=\"63\"/></w:tcPr></w:tc>";
    let rows = "<w:tr/>".repeat(100_000);
    let table = format!("<w:tbl><w:tr>{cell}</w:tr>{rows}</w:tbl>");
    let model = word(dir.path(), &format!("{BODY}{PAGE_BREAK}{table}"));
    refused(
        dir.path(),
        &model,
        "the last page of the model is too large",
    );
}

/// Text that would run as Typst code, or change the settings.
const EVIL: &str = "#panic(1) ] } \\ $ x &quot;) // /* `a` &#8232;= b &#133; &#10;&#10;evil: true";

#[test]
fn texts_of_a_word_document_stay_texts() {
    let dir = tempfile::tempdir().unwrap();
    let run = |text: &str| format!("<w:r><w:t>{text}</w:t></w:r>");
    let italic = |text: &str| format!("<w:r><w:rPr><w:i/></w:rPr><w:t>{text}</w:t></w:r>");
    let tab = "<w:r><w:tab/></w:r>";
    let last = format!(
        "<w:p>{}{tab}{}{tab}{}{}{}</w:p>\
         <w:p><w:r><w:rPr><w:rFonts w:ascii=\"X&quot;)#panic(2)&#10;\\\"/><w:color w:val=\"&quot;)#p\"/>\
         </w:rPr><w:t>{EVIL}</w:t></w:r></w:p>",
        run("a"),
        run("(panic(3))"),
        run(".at(4)"),
        italic("i"),
        run("(panic(5))"),
    );
    let styles = "<w:docDefaults><w:rPrDefault><w:rPr>\
         <w:rFonts w:ascii=\"A&quot;&#10;evil: true&#10;\\\"/>\
         <w:lang w:val=\"en&#10;evil: true\"/></w:rPr></w:rPrDefault></w:docDefaults>";
    let properties = format!("<p><title>{EVIL}</title><creator>{EVIL}</creator></p>");
    let company = format!("<p><Company>{EVIL}</Company></p>");
    let model = word_with(
        dir.path(),
        &format!("{BODY}{PAGE_BREAK}{last}"),
        styles,
        "",
        &[
            ("docProps/core.xml", properties.as_bytes()),
            ("docProps/app.xml", company.as_bytes()),
        ],
    );
    let folder = try_import(dir.path(), &model).unwrap();
    let settings = read(&folder, "template.yaml");
    assert!(!settings.contains("\nevil"), "{settings}");
    let text = render(dir.path());
    for expected in [
        "(panic(3))",
        ".at(4)",
        "(panic(5))",
        "#panic(1) ] } \\ $ x",
        "evil: true",
    ] {
        assert!(text.contains(expected), "{expected} missing: {text}");
    }
    assert!(!text.contains(";("), "{text}");
}

#[test]
fn texts_of_a_libreoffice_document_stay_texts() {
    let dir = tempfile::tempdir().unwrap();
    let styles = format!(
        "<style:font-face style:name=\"F\" svg:font-family=\"X&quot;)#panic(2)&#10;\\\">\
         <svg:font-face-uri xlink:href=\"Fonts/..\"/></style:font-face>\
         <style:default-style style:family=\"paragraph\"><style:text-properties \
         fo:language=\"en&#10;evil: true\" fo:country=\"&quot;: {{\" style:font-name=\"F\"/></style:default-style>\
         <style:style style:name=\"C\" style:family=\"text\"><style:text-properties \
         fo:color=\"#&quot;)#pa\" fo:font-family=\"&quot;)#panic(6)\" fo:font-size=\"NaN\"/></style:style>\
         <style:page-layout style:name=\"L\"><style:page-layout-properties fo:page-width=\"infcm\" \
         fo:margin-top=\"NaNcm\"/></style:page-layout>\
         <style:master-page style:name=\"Standard\" style:page-layout-name=\"L\"><style:footer>\
         <text:p>{EVIL}</text:p></style:footer></style:master-page>"
    );
    let body = format!(
        "<text:h text:outline-level=\"1\">A</text:h><text:soft-page-break/>\
         <text:p>a<text:tab/>(panic(3)) <text:span text:style-name=\"C\">{EVIL}</text:span>(panic(5))</text:p>"
    );
    let model = libre(dir.path(), &styles, &body, &[("Fonts/..", b"font")]);
    let folder = try_import(dir.path(), &model).unwrap();
    assert!(!read(&folder, "template.yaml").contains("\nevil"));
    let text = render(dir.path());
    for expected in [
        "(panic(3))",
        "(panic(5))",
        "#panic(1) ] } \\ $ x",
        "evil: true",
    ] {
        assert!(text.contains(expected), "{expected} missing: {text}");
    }
}

#[test]
fn damaged_drawings_still_give_a_valid_template() {
    let dir = tempfile::tempdir().unwrap();
    let last = "<w:p><w:r><w:drawing><wp:inline><wp:extent cx=\"1e300\" cy=\"914400\"/><a:graphic>\
         <a:graphicData><wps:wsp><wps:spPr><a:xfrm rot=\"NaN\"/><a:gradFill><a:gsLst>\
         <a:gs pos=\"200000\"><a:srgbClr val=\"FF0000\"/></a:gs><a:gs pos=\"-5\"><a:srgbClr val=\"00FF00\"/>\
         </a:gs></a:gsLst><a:lin ang=\"inf\"/></a:gradFill></wps:spPr></wps:wsp></a:graphicData>\
         </a:graphic></wp:inline></w:drawing></w:r><w:r><w:t>Shape</w:t></w:r></w:p>";
    let model = word(dir.path(), &format!("{BODY}{PAGE_BREAK}{last}"));
    try_import(dir.path(), &model).unwrap();
    assert!(render(dir.path()).contains("Shape"));
}
