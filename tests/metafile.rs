//! Word models whose images are in the vector formats of Windows (EMF, WMF).

use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

use clap::Parser;
use md2pdf::{prepare, run, Args};

const EMF: &[u8] = include_bytes!("fixtures/metafile/logo.emf");
const WMF: &[u8] = include_bytes!("fixtures/metafile/logo.wmf");

fn gzip(data: &[u8]) -> Vec<u8> {
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gzip.write_all(data).unwrap();
    gzip.finish().unwrap()
}

/// Word document with these images in its page header.
fn word(dir: &Path, images: &[(&str, &[u8])]) -> PathBuf {
    let space = "xmlns:w=\"w\" xmlns:r=\"r\" xmlns:v=\"v\"";
    let mut pictures = String::new();
    let mut links = String::new();
    let mut parts: Vec<(String, Vec<u8>)> = Vec::new();
    for (i, (name, data)) in images.iter().enumerate() {
        pictures += &format!(
            "<w:p><w:r><w:pict><v:shape style=\"width:120pt;height:44pt\">\
             <v:imagedata r:id=\"i{i}\"/></v:shape></w:pict></w:r></w:p>"
        );
        links += &format!("<Relationship Id=\"i{i}\" Type=\"x/image\" Target=\"media/{name}\"/>");
        parts.push((format!("word/media/{name}"), data.to_vec()));
    }
    let texts = [
        (
            "word/document.xml",
            format!(
                "<w:document {space}><w:body><w:p><w:pPr><w:pStyle w:val=\"H\"/></w:pPr>\
                 <w:r><w:t>Part</w:t></w:r></w:p><w:sectPr>\
                 <w:headerReference w:type=\"default\" r:id=\"h\"/></w:sectPr></w:body></w:document>"
            ),
        ),
        (
            "word/_rels/document.xml.rels",
            "<Relationships><Relationship Id=\"s\" Type=\"x/styles\" Target=\"styles.xml\"/>\
             <Relationship Id=\"h\" Type=\"x/header\" Target=\"header.xml\"/></Relationships>"
                .to_string(),
        ),
        (
            "word/styles.xml",
            format!(
                "<w:styles {space}><w:style w:type=\"paragraph\" w:styleId=\"H\">\
                 <w:name w:val=\"heading 1\"/></w:style></w:styles>"
            ),
        ),
        ("word/header.xml", format!("<w:hdr {space}>{pictures}</w:hdr>")),
        (
            "word/_rels/header.xml.rels",
            format!("<Relationships>{links}</Relationships>"),
        ),
    ];
    parts.extend(texts.map(|(name, text)| (name.to_string(), text.into_bytes())));
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in parts {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&data).unwrap();
    }
    let path = dir.join("model.docx");
    std::fs::write(&path, zip.finish().unwrap().into_inner()).unwrap();
    path
}

fn import(dir: &Path, images: &[(&str, &[u8])]) -> PathBuf {
    let model = word(dir, images);
    let folder = dir.join("brand");
    run(Args::parse_from([
        "md2pdf".as_ref(),
        "--new-template".as_ref(),
        folder.as_os_str(),
        "--from".as_ref(),
        model.as_os_str(),
    ]))
    .unwrap();
    folder
}

#[test]
fn logos_are_converted_and_displayed() {
    let dir = tempfile::tempdir().unwrap();
    let (emz, wmz) = (gzip(EMF), gzip(WMF));
    let folder = import(
        dir.path(),
        &[
            ("a.emf", EMF),
            ("b.WMF", WMF),
            ("c.emz", &emz),
            ("d.wmz", &wmz),
        ],
    );
    for i in 1..=4 {
        let svg = std::fs::read_to_string(folder.join(format!("images/image-{i}.svg"))).unwrap();
        assert!(svg.contains("ACME</text>"), "{svg}");
    }

    let input = dir.path().join("doc.md");
    std::fs::write(&input, "---\ntemplate: ./brand\n---\n\n# Plan\n\nText.\n").unwrap();
    let doc = prepare(&Args::parse_from(["md2pdf".as_ref(), input.as_os_str()])).unwrap();
    let pages = md2pdf::compile::compile_doc(&doc.source, &doc.access, &doc.template).unwrap();
    let mut images = 0;
    count_images(&pages.pages()[0].frame, &mut images);
    assert_eq!(images, 4);

    // A kind of PDF for archives accepts them.
    let output = dir.path().join("doc.pdf");
    run(Args::parse_from([
        "md2pdf".as_ref(),
        input.as_os_str(),
        "-o".as_ref(),
        output.as_os_str(),
        "--pdf-standard".as_ref(),
        "a-2b".as_ref(),
    ]))
    .unwrap();
    assert!(std::fs::read(output).unwrap().starts_with(b"%PDF"));
}

fn count_images(frame: &typst::layout::Frame, count: &mut usize) {
    for (_, item) in frame.items() {
        match item {
            typst::layout::FrameItem::Group(group) => count_images(&group.frame, count),
            typst::layout::FrameItem::Image(..) => *count += 1,
            _ => {}
        }
    }
}

#[test]
fn unreadable_drawings_are_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let folder = import(
        dir.path(),
        &[
            ("a.emf", b"not a drawing"),
            ("b.wmf", &WMF[..30]),
            ("c.emz", &[0x1f, 0x8b, 8]),
        ],
    );
    let left = std::fs::read_dir(folder.join("images")).map_or(0, |files| files.count());
    assert_eq!(left, 0);
}
