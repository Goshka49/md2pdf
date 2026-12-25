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
    render_text(dir, "# Plan\n\n## A\n\nText.\n")
}

fn render_text(dir: &Path, body: &str) -> String {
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
    std::fs::write(&input, format!("---\ntemplate: ./brand\n---\n{body}")).unwrap();
    let doc = prepare(&Args::parse_from(["md2pdf".as_ref(), input.as_os_str()])).unwrap();
    let pdf = md2pdf::compile::compile_doc(&doc.source, &doc.access, &doc.template);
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

/// The same with a space before the values.
#[test]
fn spaced_attributes_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let list: String = (0..60_000).map(|i| format!(" a{i}= \"\"")).collect();
    let model = word(dir.path(), &format!("<w:p{list}/>").repeat(8));
    refused(dir.path(), &model, "too many attributes");
}

/// Files of a few kilobytes, once zipped, that ask for a lot of work.
#[test]
fn small_files_do_not_take_a_long_time() {
    let dir = tempfile::tempdir().unwrap();
    let start = std::time::Instant::now();
    let import = |model: &Path| {
        let done = try_import(dir.path(), model);
        if let Ok(folder) = &done {
            std::fs::remove_dir_all(folder).unwrap();
        }
        let time = start.elapsed().as_secs();
        assert!(time < 60, "{time} seconds");
        done.is_ok()
    };
    // Many sections, and controls with their own names.
    let sections = "<w:p><w:pPr><w:sectPr/></w:pPr></w:p>".repeat(400_000);
    assert!(import(&word(dir.path(), &sections)));
    let controls: String = (0..300_000)
        .map(|i| format!("<w:sdt><w:sdtPr><w:dataBinding w:xpath=\"n{i}\"/></w:sdtPr><w:sdtContent/></w:sdt>"))
        .collect();
    assert!(import(&word(dir.path(), &format!("<w:p>{controls}</w:p>"))));

    // Styles that take long to resolve, for many paragraphs.
    let tabs = |kind: &str| -> String {
        let tab = |i| format!("<w:tab w:val=\"{kind}\" w:pos=\"{}\"/>", i * 100);
        (0..64).map(tab).collect()
    };
    let (set, cleared) = (tabs("left"), tabs("clear"));
    let style = |id: String, parent: String, tabs: &str| {
        format!(
            "<w:style w:type=\"paragraph\" w:styleId=\"{id}\"><w:basedOn w:val=\"{parent}\"/>\
             <w:pPr><w:tabs>{tabs}</w:tabs></w:pPr></w:style>"
        )
    };
    let mut styles = style("s0".into(), "s1".into(), &cleared);
    for i in 1..20 {
        styles += &style(format!("s{i}"), format!("s{}", i + 1), &set);
    }
    let body = "<w:p><w:pPr><w:pStyle w:val=\"s0\"/></w:pPr></w:p>".repeat(300_000);
    let model = word_with(dir.path(), &body, &styles, "", &[]);
    refused(dir.path(), &model, "too complex");
    let long = "x".repeat(1_000_000);
    let mut styles = style("s0".into(), format!("{long}0"), "");
    for i in 0..15 {
        styles += &style(format!("{long}{i}"), format!("{long}{}", i + 1), "");
    }
    assert!(import(&word_with(dir.path(), &body, &styles, "", &[])));

    // Cells whose styles hold many properties.
    let properties: String = (0..900)
        .map(|i| format!(" a{i}=\"{}\"", &long[..1000]))
        .collect();
    let styles: String = (0..20)
        .map(|i| {
            format!(
                "<style:style style:name=\"s{i}\" style:family=\"table-cell\" \
                 style:parent-style-name=\"s{}\"><x{properties}/></style:style>",
                i + 1
            )
        })
        .collect();
    let cells = "<table:table-cell table:style-name=\"s0\"/>".repeat(300_000);
    let table = format!("<table:table><table:table-row>{cells}</table:table-row></table:table>");
    let model = libre(dir.path(), &styles, &table, &[]);
    refused(dir.path(), &model, "too complex");

    // Lists that share a large definition without any level.
    let items: String = (1..1100)
        .map(|i| ITEM.replace("numId w:val=\"1\"", &format!("numId w:val=\"{i}\"")))
        .collect();
    let numbers: String = (1..1100)
        .map(|i| format!("<w:num w:numId=\"{i}\"><w:abstractNumId w:val=\"0\"/></w:num>"))
        .collect();
    let shared = format!(
        "<w:abstractNum w:abstractNumId=\"0\">{}</w:abstractNum>{numbers}",
        "<x/>".repeat(1_500_000)
    );
    assert!(import(&numbered(dir.path(), &items, "", &shared)));
}

#[test]
fn images_are_read_whatever_their_name() {
    let picture = image::RgbImage::new(20, 10);
    let mut jpeg = Cursor::new(Vec::new());
    picture
        .write_to(&mut jpeg, image::ImageFormat::Jpeg)
        .unwrap();
    let jpeg = jpeg.into_inner();
    let linked = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"9\" height=\"9\">\
         <image width=\"5\" height=\"5\" href=\"other.png\"/></svg>";
    let show = |id: &str| {
        format!(
            "<w:r><w:drawing><wp:inline><wp:extent cx=\"127000\" cy=\"127000\"/><a:graphic>\
             <a:graphicData><a:pic><a:blip r:embed=\"{id}\"/></a:pic></a:graphicData></a:graphic>\
             </wp:inline></w:drawing></w:r>"
        )
    };
    let link = |id: &str| format!("<Relationship Id=\"{id}\" Type=\"x/image\" Target=\"{id}\"/>");
    let body = format!(
        "<w:p><w:r><w:t>Cover</w:t></w:r>{}{}{}{}</w:p>{PAGE_BREAK}{BODY}",
        show("a.png"),
        show("b.png"),
        show("c.svg"),
        show("d.jpg")
    );
    let links = ["a.png", "b.png", "c.svg", "d.jpg"].map(link).concat();
    let parts: [(&str, &[u8]); 4] = [
        ("word/a.png", &jpeg),
        ("word/b.png", b"not an image"),
        ("word/c.svg", linked.as_bytes()),
        ("word/d.jpg", &jpeg[..30]),
    ];
    let dir = tempfile::tempdir().unwrap();
    let model = word_with(dir.path(), &body, "", &links, &parts);
    let folder = try_import(dir.path(), &model).unwrap();
    let images: Vec<_> = std::fs::read_dir(folder.join("images"))
        .unwrap()
        .map(|file| file.unwrap().file_name())
        .collect();
    assert_eq!(images, ["image-1.jpg"]);
    assert!(render(dir.path()).contains("Cover"));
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

fn numbered(dir: &Path, body: &str, styles: &str, numbering: &str) -> PathBuf {
    let numbering = format!("<w:numbering {W}>{numbering}</w:numbering>");
    let link = "<Relationship Id=\"n\" Type=\"x/numbering\" Target=\"numbering.xml\"/>";
    let parts: [(&str, &[u8]); 1] = [("word/numbering.xml", numbering.as_bytes())];
    word_with(dir, &format!("{BODY}{body}"), styles, link, &parts)
}

const ITEM: &str =
    "<w:p><w:pPr><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/></w:numPr></w:pPr>\
     <w:r><w:t>Item</w:t></w:r></w:p>";

/// A document with lists rendered with the template.
fn render_lists(dir: &Path) -> String {
    render_text(dir, "- one\n  - two\n\n1. a\n   1. b\n")
}

#[test]
fn lists_that_lead_to_themselves_end() {
    let dir = tempfile::tempdir().unwrap();
    let styles = "<w:style w:type=\"numbering\" w:styleId=\"A\"><w:name w:val=\"List Bullet\"/>\
         <w:basedOn w:val=\"A\"/><w:pPr><w:numPr><w:numId w:val=\"1\"/></w:numPr></w:pPr></w:style>";
    let numbering =
        "<w:abstractNum w:abstractNumId=\"0\"><w:numStyleLink w:val=\"A\"/></w:abstractNum>\
         <w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>";
    let model = numbered(dir.path(), ITEM, styles, numbering);
    let folder = try_import(dir.path(), &model).unwrap();
    assert!(!read(&folder, "template.yaml").contains("lists:"));
    render_lists(dir.path());
}

/// Bullets and numbers of the model are never Typst or YAML code.
#[test]
fn odd_marks_of_lists_stay_texts() {
    let evil = "&quot;]&#10;evil: true&#8232;#{panic(1)}\\";
    let level = |at: usize, format: &str, text: &str| {
        format!(
            "<w:lvl w:ilvl=\"{at}\"><w:numFmt w:val=\"{format}\"/><w:lvlText w:val=\"{text}\"/>\
             <w:pPr><w:ind w:left=\"1e300\" w:hanging=\"NaN\"/></w:pPr>\
             <w:rPr><w:color w:val=\"&quot;)#p\"/></w:rPr></w:lvl>"
        )
    };
    let list = |levels: &str| {
        format!(
            "<w:abstractNum w:abstractNumId=\"0\">{levels}</w:abstractNum>\
             <w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>"
        )
    };
    for levels in [
        level(0, "bullet", evil) + &level(1, "bullet", "\\&quot;, #x"),
        level(0, "decimal", &format!("%1{evil}")) + &level(1, "decimal", "%1&quot;\\%2"),
        level(0, "decimal", &"%1".repeat(100_000)),
        level(0, "bullet", &"x".repeat(1_000_000)),
        level(0, "&quot;", "%9%8%7"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let model = numbered(dir.path(), ITEM, "", &list(&levels));
        let folder = try_import(dir.path(), &model).unwrap();
        let settings = read(&folder, "template.yaml");
        assert!(!settings.contains("\nevil"), "{settings}");
        assert!(settings.len() < 5000, "{}", settings.len());
        render_lists(dir.path());
    }
}

#[test]
fn many_lists_are_read_in_a_short_time() {
    let dir = tempfile::tempdir().unwrap();
    let count = 20_000;
    let numbering: String = (0..count)
        .map(|i| {
            format!(
                "<w:abstractNum w:abstractNumId=\"{i}\"/><w:num w:numId=\"{i}\">\
                 <w:abstractNumId w:val=\"{i}\"/></w:num>"
            )
        })
        .collect();
    let body: String = (1..count)
        .map(|i| ITEM.replace("numId w:val=\"1\"", &format!("numId w:val=\"{i}\"")))
        .collect();
    let model = numbered(dir.path(), &body, "", &numbering);
    let start = std::time::Instant::now();
    try_import(dir.path(), &model).unwrap();
    assert!(start.elapsed().as_secs() < 60, "{:?}", start.elapsed());
}

#[test]
fn damaged_libreoffice_lists_are_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let styles = "<text:list-style style:name=\"B\"><text:list-level-style-bullet text:level=\"1\" \
         text:bullet-char=\"&quot;&#10;evil: true\"><style:list-level-properties \
         text:space-before=\"infcm\" text:min-label-width=\"-9e11cm\"/></text:list-level-style-bullet>\
         <text:list-level-style-number text:level=\"2\" style:num-format=\"1\" \
         text:display-levels=\"4000000000\" style:num-prefix=\"&quot;]\"/></text:list-style>\
         <text:list-style style:name=\"N\"><text:list-level-style-number text:level=\"1\" \
         style:num-format=\"1\" text:display-levels=\"-5\" style:num-suffix=\"&quot;&#10;evil: 1\"/>\
         </text:list-style>";
    let nested = nested(
        40,
        "<text:list text:style-name=\"B\"><text:list-item>",
        "<text:p>a</text:p>",
        "</text:list-item></text:list>",
    );
    let body = format!(
        "<text:h text:outline-level=\"1\">A</text:h>{nested}<text:list text:style-name=\"N\">\
         <text:list-item><text:p>b</text:p></text:list-item></text:list><text:list/>\
         <text:list text:style-name=\"missing\"><text:list-item><text:p/></text:list-item></text:list>"
    );
    let model = libre(dir.path(), styles, &body, &[]);
    let folder = try_import(dir.path(), &model).unwrap();
    let settings = read(&folder, "template.yaml");
    assert!(!settings.contains("\nevil"), "{settings}");
    render_lists(dir.path());
}

#[test]
fn descriptions_of_images_stay_texts() {
    let dir = tempfile::tempdir().unwrap();
    let image = b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"9\" height=\"9\"/>";
    let last = format!(
        "<text:p>End<draw:frame text:anchor-type=\"as-char\" svg:width=\"1cm\" svg:height=\"1cm\">\
         <draw:image xlink:href=\"Pictures/a.svg\"/><svg:desc>{EVIL} {}</svg:desc></draw:frame></text:p>",
        "long ".repeat(100_000)
    );
    let body = format!("<text:h text:outline-level=\"1\">A</text:h><text:soft-page-break/>{last}");
    let model = libre(dir.path(), "", &body, &[("Pictures/a.svg", image)]);
    let folder = try_import(dir.path(), &model).unwrap();
    let page = read(&folder, "last-page.typ");
    assert!(page.contains("alt: \"#panic(1)"), "{page}");
    assert!(page.len() < 5000);
    assert!(render(dir.path()).contains("End"));
}
