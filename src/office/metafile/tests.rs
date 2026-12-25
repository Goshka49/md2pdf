use super::dib;
use super::svg::{Budget, Canvas};
use super::to_svg;

const LOGO_EMF: &[u8] = include_bytes!("../../../tests/fixtures/metafile/logo.emf");
const LOGO_WMF: &[u8] = include_bytes!("../../../tests/fixtures/metafile/logo.wmf");

// --- Files written record by record ---

fn longs(values: &[i32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn shorts(values: &[i32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|v| (*v as i16).to_le_bytes())
        .collect()
}

fn floats(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn join(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// EMF of 100 x 50 pixels, one pixel being a point, without its last record.
struct Emf(Vec<u8>);

impl Emf {
    fn new() -> Self {
        Self::framed([0, 0, 2540, 1270])
    }

    /// Frame in hundredths of millimeter.
    fn framed(frame: [i32; 4]) -> Self {
        let mut emf = Self(Vec::new());
        let header = join(&[
            &longs(&[0, 0, 99, 49]),
            &longs(&frame),
            b" EMF",
            &longs(&[0x10000, 0, 0, 0, 0, 0, 0]),
            &longs(&[1000, 1000, 254, 254]),
        ]);
        emf.record(1, &header);
        emf
    }

    fn record(&mut self, kind: i32, content: &[u8]) -> &mut Self {
        let mut content = content.to_vec();
        content.resize(content.len().next_multiple_of(4), 0);
        self.0.extend(longs(&[kind, content.len() as i32 + 8]));
        self.0.extend(content);
        self
    }

    fn long(&mut self, kind: i32, values: &[i32]) -> &mut Self {
        self.record(kind, &longs(values))
    }

    /// Red brush, no pen.
    fn red(&mut self) -> &mut Self {
        self.long(39, &[1, 0, 0x0000ff, 0])
            .long(37, &[1])
            .long(37, &[i32::MIN + 8])
    }

    /// Records of the newer format.
    fn plus(&mut self, records: &[u8]) -> &mut Self {
        let len = longs(&[records.len() as i32 + 4]);
        self.record(70, &join(&[&len, b"EMF+", records]))
    }

    fn bytes(&self) -> Vec<u8> {
        let mut emf = Self(self.0.clone());
        emf.long(14, &[0, 0, 20]);
        emf.0
    }

    fn svg(&self) -> String {
        svg(&self.bytes())
    }
}

/// Record of the newer format.
fn plus(kind: i32, flags: i32, content: &[u8]) -> Vec<u8> {
    let len = content.len() as i32;
    join(&[&shorts(&[kind, flags]), &longs(&[len + 12, len]), content])
}

/// First record of the newer format, for a file that also has the older records or
/// not.
fn plus_header(dual: bool) -> Vec<u8> {
    let version = 0xdbc0_1002u32 as i32;
    plus(0x4001, i32::from(dual), &longs(&[version, 0, 96, 96]))
}

/// WMF of 100 x 50 units, 72 of them in an inch.
struct Wmf(Vec<u8>);

impl Wmf {
    fn placed() -> Self {
        let mut wmf = Self(vec![0xd7, 0xcd, 0xc6, 0x9a]);
        wmf.0.extend(shorts(&[0, 0, 0, 100, 50, 72, 0, 0, 0]));
        wmf.start()
    }

    fn bare() -> Self {
        Self(Vec::new()).start()
    }

    fn start(mut self) -> Self {
        self.0.extend(shorts(&[1, 9, 0x300, 0, 0, 5, 0, 0, 0]));
        self
    }

    fn record(&mut self, function: i32, content: &[u8]) -> &mut Self {
        let mut content = content.to_vec();
        content.resize(content.len().next_multiple_of(2), 0);
        self.0.extend(longs(&[content.len() as i32 / 2 + 3]));
        self.0.extend(shorts(&[function]));
        self.0.extend(content);
        self
    }

    fn short(&mut self, function: i32, values: &[i32]) -> &mut Self {
        self.record(function, &shorts(values))
    }

    fn red(&mut self) -> &mut Self {
        self.short(0x02fc, &[0, 0xff, 0, 0])
            .short(0x012d, &[0])
            .short(0x02fa, &[5, 0, 0, 0, 0])
            .short(0x012d, &[1])
    }

    fn bytes(&self) -> Vec<u8> {
        let mut wmf = Self(self.0.clone());
        wmf.record(0, &[]);
        wmf.0
    }

    fn svg(&self) -> String {
        svg(&self.bytes())
    }
}

/// Bitmap with its header, its colors and its pixels.
fn dib(size: [i32; 2], depth: i32, compression: i32, rest: &[u8]) -> Vec<u8> {
    join(&[
        &longs(&[40, size[0], size[1]]),
        &shorts(&[1, depth]),
        &longs(&[compression, 0, 0, 0, 0, 0]),
        rest,
    ])
}

/// Content of a record that stretches a bitmap without colors on the page.
fn stretch(raster: i32, bitmap: &[u8], source: [i32; 4], place: [i32; 4]) -> Vec<u8> {
    let [x, y, width, height] = place;
    let [src_x, src_y, src_width, src_height] = source;
    let bits = bitmap.len() as i32 - 40;
    join(&[
        &longs(&[0, 0, 99, 49, x, y, src_x, src_y, src_width, src_height]),
        &longs(&[80, 40, 120, bits, 0, raster, width, height]),
        bitmap,
    ])
}

fn svg(data: &[u8]) -> String {
    let svg = to_svg(data).expect("no image");
    check(&svg);
    String::from_utf8(svg).unwrap()
}

/// What every SVG must respect, even that of a broken file.
fn check(svg: &[u8]) {
    let text = std::str::from_utf8(svg).unwrap();
    let options = roxmltree::ParsingOptions {
        nodes_limit: 1_000_000,
        ..Default::default()
    };
    let doc = roxmltree::Document::parse_with_options(text, options).unwrap();
    for node in doc.descendants().filter(|n| n.is_element()) {
        let name = node.tag_name().name();
        let known = [
            "svg",
            "defs",
            "clipPath",
            "g",
            "path",
            "image",
            "text",
            "pattern",
            "linearGradient",
            "radialGradient",
            "stop",
        ];
        assert!(known.contains(&name), "{name}");
        for attribute in node.attributes() {
            let value = attribute.value();
            match attribute.name() {
                "href" => assert!(value.starts_with("data:image/"), "{value}"),
                "d" | "x" | "y" | "width" | "height" | "viewBox" | "transform" => {
                    for wrong in ["NaN", "inf", "e"] {
                        assert!(!value.contains(wrong), "{value}");
                    }
                }
                _ => {}
            }
        }
    }
}

fn has(svg: &str, expected: &str) {
    assert!(svg.contains(expected), "{expected} missing:\n{svg}");
}

fn lacks(svg: &str, unexpected: &str) {
    assert!(!svg.contains(unexpected), "{unexpected} found:\n{svg}");
}

fn count(svg: &str, text: &str) -> usize {
    svg.matches(text).count()
}

// --- EMF ---

#[test]
fn the_page_is_the_frame_of_the_header() {
    let svg = Emf::new().red().long(43, &[10, 10, 50, 30]).svg();
    has(
        &svg,
        "width=\"72pt\" height=\"36pt\" viewBox=\"0 0 1000 500\"",
    );
    has(&svg, "fill=\"#ff0000\"");
    has(&svg, "d=\"M100 100L500 100L500 300L100 300Z\"");
    lacks(&svg, "stroke=");

    // The frame starts at 5 pixels.
    let svg = Emf::framed([127, 127, 2667, 1397])
        .red()
        .long(43, &[10, 10, 50, 30])
        .svg();
    has(&svg, "M50 50L450 50L450 250");
}

#[test]
fn a_wrong_frame_is_replaced_with_the_bounds() {
    for frame in [[0, 0, 0, 0], [90_000, 90_000, 99_000, 99_000]] {
        let svg = Emf::framed(frame).red().long(43, &[10, 10, 50, 30]).svg();
        has(&svg, "viewBox=\"0 0 1000 500\"");
        has(&svg, "M100 100L500 100");
    }
}

#[test]
fn a_picture_without_thickness_can_be_displayed() {
    // Its height is far under a thousandth of its width.
    for frame in [[0, 0, i32::MAX, 1], [0, 0, 1, i32::MAX]] {
        let mut emf = Emf::framed(frame);
        emf.red().long(43, &[-10, -10, 200, 200]);
        let svg = to_svg(&emf.bytes()).expect("no image");
        check(&svg);
        assert!(typst::visualize::SvgImage::new(typst::foundations::Bytes::new(svg)).is_ok());
    }
}

#[test]
fn windows_and_transforms_place_the_shapes() {
    // A window of 1000 units on the 100 pixels, whose vertical axis goes up.
    let mut emf = Emf::new();
    emf.red()
        .long(17, &[8])
        .long(9, &[1000, -500])
        .long(10, &[0, 500])
        .long(11, &[100, 50])
        .long(43, &[0, 500, 100, 400]);
    has(&emf.svg(), "d=\"M0 0L100 0L100 100L0 100Z\"");

    // Twice larger, then moved; then as before.
    let mut emf = Emf::new();
    emf.red()
        .long(33, &[])
        .record(35, &floats(&[2.0, 0.0, 0.0, 2.0, 0.0, 0.0]))
        .record(
            36,
            &join(&[&floats(&[1.0, 0.0, 0.0, 1.0, 10.0, 0.0]), &longs(&[3])]),
        )
        .long(43, &[0, 0, 5, 5])
        .long(34, &[-1])
        .long(43, &[0, 0, 5, 5]);
    let svg = emf.svg();
    has(&svg, "d=\"M100 0L200 0L200 100L100 100Z\"");
    has(&svg, "d=\"M0 0L50 0L50 50L0 50Z\"");

    // Tenths of millimeter, from the top to the bottom under 0.
    let mut emf = Emf::new();
    emf.red().long(17, &[2]).long(43, &[0, 0, 127, -127]);
    has(&emf.svg(), "d=\"M0 0L500 0L500 500L0 500Z\"");
}

#[test]
fn pens_have_a_width_ends_and_dashes() {
    let mut emf = Emf::new();
    // Wide pen, flat ends, sharp corners, dashes of 2 and 1 widths.
    emf.long(
        95,
        &[
            1,
            0,
            0,
            0,
            0,
            0x10000 | 0x200 | 0x2000 | 7,
            4,
            0,
            0xff0000,
            0,
            2,
            8,
            4,
        ],
    )
    .long(37, &[1])
    .long(4, &[0, 0, 0, 0, 3, 10, 10, 50, 10, 50, 40])
    .long(38, &[2, 0, 2, 0, 0x00ff00])
    .long(37, &[2])
    .long(27, &[0, 0])
    .long(54, &[10, 10])
    .long(54, &[20, 0]);
    let svg = emf.svg();
    has(
        &svg,
        "stroke=\"#0000ff\" stroke-width=\"40\" stroke-miterlimit=\"10\" stroke-dasharray=\"80 40\"",
    );
    // The two lines make one.
    has(
        &svg,
        "stroke=\"#00ff00\" stroke-width=\"20\" stroke-linecap=\"round\"",
    );
    has(&svg, "d=\"M0 0L100 100L200 0\"");
    lacks(&svg, "fill=\"#");
}

#[test]
fn shapes_are_curves() {
    let mut emf = Emf::new();
    emf.red()
        .long(42, &[0, 0, 40, 40])
        .long(44, &[50, 0, 90, 40, 10, 10])
        // From the right to the top, counterclockwise.
        .long(47, &[0, 0, 40, 40, 40, 20, 20, 0])
        .long(46, &[0, 0, 40, 40, 40, 20, 20, 0]);
    let svg = emf.svg();
    has(&svg, "M400 200C400 310.46 310.46 400 200 400");
    has(&svg, "M400 200C400 89.54 310.46 0 200 0L200 200Z");
    has(&svg, "M400 200C400 89.54 310.46 0 200 0Z");
    assert_eq!(count(&svg, "<path fill="), 4);

    // Clockwise, the pie has the other three quarters.
    let mut emf = Emf::new();
    emf.red()
        .long(57, &[2])
        .long(47, &[0, 0, 40, 40, 40, 20, 20, 0]);
    has(&emf.svg(), "M400 200C400 310.46");
}

#[test]
fn several_polygons_make_one_shape_with_holes() {
    let points = shorts(&[0, 0, 20, 0, 20, 20, 0, 20, 5, 5, 15, 5, 15, 15, 5, 15]);
    let mut emf = Emf::new();
    emf.red()
        .record(91, &join(&[&longs(&[0, 0, 0, 0, 2, 8, 4, 4]), &points]));
    let svg = emf.svg();
    has(
        &svg,
        "fill-rule=\"evenodd\" d=\"M0 0L200 0L200 200L0 200ZM50 50L150 50L150 150L50 150Z\"",
    );
    // Without holes.
    let mut emf = Emf::new();
    emf.red()
        .long(19, &[2])
        .record(91, &join(&[&longs(&[0, 0, 0, 0, 2, 8, 4, 4]), &points]));
    lacks(&emf.svg(), "evenodd");
}

#[test]
fn paths_are_filled_or_clip() {
    let mut emf = Emf::new();
    emf.red()
        .long(59, &[])
        .long(27, &[0, 0])
        .long(54, &[20, 0])
        .long(5, &[0, 0, 0, 0, 3, 20, 10, 10, 20, 0, 20])
        .long(61, &[])
        .long(60, &[])
        .long(62, &[0, 0, 0, 0])
        .long(33, &[])
        .long(59, &[])
        .long(42, &[0, 0, 40, 40])
        .long(60, &[])
        .long(67, &[5])
        .long(30, &[0, 0, 30, 30])
        .long(43, &[0, 0, 100, 50])
        .long(34, &[-1])
        .long(43, &[50, 0, 60, 10]);
    let svg = emf.svg();
    has(&svg, "d=\"M0 0L200 0C200 100 100 200 0 200Z\"");
    has(
        &svg,
        "<clipPath id=\"d1\"><path d=\"M0 0L300 0L300 300L0 300Z\"/></clipPath>",
    );
    has(
        &svg,
        "<g clip-path=\"url(#d1)\"><g clip-path=\"url(#d2)\"><path fill=\"#ff0000\"",
    );
    has(
        &svg,
        "</g>\n</g>\n<path fill=\"#ff0000\" fill-rule=\"evenodd\" d=\"M500 0L600 0",
    );
}

#[test]
fn hatches_and_patterns_fill_shapes() {
    let mut emf = Emf::new();
    let bitmap = dib(
        [2, 2],
        24,
        0,
        &[0, 0, 255, 0, 255, 0, 0, 0, 255, 0, 0, 0, 0, 0, 0, 0],
    );
    let brush = join(&[&longs(&[2, 0, 32, 40, 72, 16]), &bitmap]);
    emf.long(39, &[1, 2, 0xff, 4])
        .long(18, &[1])
        .long(37, &[1])
        .long(43, &[0, 0, 40, 40])
        .record(94, &brush)
        .long(37, &[2])
        .long(43, &[50, 0, 90, 40]);
    let svg = emf.svg();
    assert_eq!(count(&svg, "<pattern "), 2);
    has(&svg, "stroke=\"#ff0000\"");
    has(&svg, "fill=\"url(#d1)\"");
    has(&svg, "fill=\"url(#d2)\"");
    has(&svg, "data:image/png;base64,");
}

/// Font 1, then a text at a point, with the distance between its characters.
fn text(emf: &mut Emf, family: &str, charset: i32, at: [i32; 2], text: &str, step: i32) {
    let mut name = utf16(family);
    name.resize(64, 0);
    let font = join(&[
        &longs(&[1, -10, 0, 0, 0, 700]),
        &[1, 0, 0, charset as u8, 0, 0, 0, 0],
        &name,
    ]);
    let mut string = utf16(text);
    let len = string.len() as i32 / 2;
    string.resize(string.len().next_multiple_of(4), 0);
    let spaces = if step > 0 {
        76 + string.len() as i32
    } else {
        0
    };
    let head = longs(&[
        0, 0, 0, 0, 1, 0, 0, at[0], at[1], len, 76, 0, 0, 0, -1, -1, spaces,
    ]);
    emf.record(82, &font).long(37, &[1]).long(18, &[1]).record(
        84,
        &join(&[&head, &string, &longs(&vec![step; len as usize])]),
    );
}

#[test]
fn texts_keep_their_places_and_are_escaped() {
    let mut emf = Emf::new();
    emf.long(22, &[24]).long(24, &[0xff]);
    text(&mut emf, "Arial\"><script>", 0, [10, 20], "A<&\u{1}é", 7);
    let svg = emf.svg();
    has(&svg, "font-family=\"'Arialscript', sans-serif\"");
    has(
        &svg,
        "font-size=\"100\" font-weight=\"700\" font-style=\"italic\" fill=\"#ff0000\"",
    );
    has(
        &svg,
        "x=\"100 170 240 310 380\" y=\"200\">A&lt;&amp; é</text>",
    );

    // Aligned to the right, without known widths.
    let mut emf = Emf::new();
    emf.long(22, &[24 | 2]);
    text(&mut emf, "Arial", 0, [90, 20], "ACME", 0);
    has(
        &emf.svg(),
        "font-family=\"'Arial', 'Liberation Sans', sans-serif\"",
    );
    has(
        &emf.svg(),
        "text-anchor=\"end\" fill=\"#000000\" x=\"900\" y=\"200\">ACME",
    );

    // Symbols become real characters.
    let mut emf = Emf::new();
    text(&mut emf, "Symbol", 2, [0, 0], "ab\u{f0b7}", 7);
    has(&emf.svg(), ">αβ•</text>");
}

#[test]
fn a_mask_and_its_image_make_one_image_with_holes() {
    // Black, then white; red, then black.
    let mask = dib([2, 1], 24, 0, &[0, 0, 0, 255, 255, 255, 0, 0]);
    let image = dib([2, 1], 24, 0, &[0, 0, 255, 0, 0, 0, 0, 0]);
    let place = |raster, bitmap| stretch(raster, bitmap, [0, 0, 2, 1], [10, 10, 20, 10]);
    let mut emf = Emf::new();
    emf.record(81, &place(0x008800c6, &mask))
        .long(21, &[3])
        .record(81, &place(0x00ee0086, &image));
    let svg = emf.svg();
    assert_eq!(count(&svg, "<image "), 1);
    has(&svg, "transform=\"matrix(200 0 0 100 100 100)\"");
}

#[test]
fn a_part_of_an_image_can_be_drawn() {
    let image = dib([2, 2], 24, 0, &[0; 16]);
    let mut emf = Emf::new();
    // Twice wider than the image: only a half of the place is covered.
    emf.record(
        81,
        &stretch(0x00cc0020, &image, [0, 0, 4, 2], [0, 0, 40, 20]),
    );
    has(&emf.svg(), "transform=\"matrix(200 0 0 200 0 0)\"");
}

#[test]
fn gradients_between_two_colors() {
    let mut emf = Emf::new();
    let corner = |x: i32, y: i32, red: i32| join(&[&longs(&[x, y]), &shorts(&[red << 8, 0, 0, 0])]);
    emf.record(
        118,
        &join(&[
            &longs(&[0, 0, 0, 0, 2, 1, 0]),
            &corner(0, 0, 255),
            &corner(50, 50, 0),
            &longs(&[0, 1]),
        ]),
    );
    let svg = emf.svg();
    has(&svg, "x1=\"0\" y1=\"0\" x2=\"50\" y2=\"0\"");
    has(
        &svg,
        "<stop offset=\"0\" stop-color=\"#ff0000\"/><stop offset=\"1\" stop-color=\"#000000\"/>",
    );
}

// --- EMF+ ---

const RED: i32 = 0xffff_0000u32 as i32;

fn plus_rect(color: i32, rect: [f32; 4]) -> Vec<u8> {
    // The color is in the record.
    plus(
        0x400a,
        0x8000,
        &join(&[&longs(&[color, 1]), &floats(&rect)]),
    )
}

#[test]
fn newer_records_are_drawn_alone() {
    let mut emf = Emf::new();
    emf.plus(&plus_header(false))
        .plus(&plus_rect(0x80ff0000u32 as i32, [10.0, 10.0, 40.0, 20.0]))
        // Not part of the drawing.
        .long(43, &[0, 0, 99, 49]);
    let svg = emf.svg();
    has(
        &svg,
        "fill=\"#ff0000\" fill-opacity=\"0.502\" d=\"M100 100L500 100L500 300L100 300Z\"",
    );
    assert_eq!(count(&svg, "<path fill"), 1);
}

#[test]
fn the_best_of_the_two_drawings_is_chosen() {
    let mut emf = Emf::new();
    emf.plus(&plus_header(true))
        .plus(&plus_rect(RED, [10.0, 10.0, 40.0, 20.0]))
        .long(42, &[0, 0, 50, 50]);
    lacks(&emf.svg(), "C");
    // Something is not understood in the newer records.
    emf.plus(&plus(0x4038, 0, &[0; 4]));
    has(&emf.svg(), "C");
}

#[test]
fn paths_gradients_and_pens_of_the_newer_records() {
    let version = longs(&[0xdbc0_1002u32 as i32]);
    let brush = join(&[
        &version,
        &longs(&[4, 0, 4]),
        &floats(&[10.0, 0.0, 20.0, 10.0]),
        &longs(&[RED, 0xff00_00ffu32 as i32, 0, 0]),
    ]);
    let path = join(&[
        &version,
        &longs(&[4, 0x4000]),
        &shorts(&[0, 0, 40, 0, 40, 40, 0, 40]),
        &[0, 1, 1, 0x81],
    ]);
    // Width, end, corner, and the color of its brush.
    let pen = join(&[
        &version,
        &longs(&[0, 0x2 | 0x8, 0]),
        &floats(&[3.0]),
        &longs(&[2, 2]),
        &version,
        &longs(&[0, RED]),
    ]);
    let mut emf = Emf::new();
    emf.plus(&join(&[
        &plus_header(false),
        &plus(0x4008, 0x0101, &brush),
        &plus(0x4008, 0x0302, &path),
        &plus(0x4008, 0x0203, &pen),
        // Moved by 5.
        &plus(0x402d, 0, &floats(&[5.0, 0.0])),
        &plus(0x4014, 2, &longs(&[1])),
        &plus(0x4015, 2, &longs(&[3])),
    ]));
    let svg = emf.svg();
    has(&svg, "gradientTransform=\"matrix(200 0 0 100 150 0)\"");
    has(&svg, "<stop offset=\"1\" stop-color=\"#0000ff\"/>");
    has(
        &svg,
        "fill=\"url(#d1)\" fill-rule=\"evenodd\" d=\"M50 0L450 0L450 400L50 400Z\"",
    );
    has(
        &svg,
        "stroke=\"#ff0000\" stroke-width=\"30\" stroke-linecap=\"round\" stroke-linejoin=\"round\"",
    );
}

#[test]
fn images_and_clipping_of_the_newer_records() {
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(4, 4, image::Rgba([0, 0, 255, 128]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let object = join(&[
        &longs(&[0xdbc0_1002u32 as i32, 1, 0, 0, 0, 0, 1]),
        png.get_ref(),
    ]);
    // Cut in two parts, each one after the whole size.
    let total = longs(&[object.len() as i32]);
    let (first, second) = object.split_at(40);
    let draw = join(&[
        &longs(&[0, 2]),
        &floats(&[0.0, 0.0, 4.0, 4.0, 10.0, 10.0, 20.0, 20.0]),
    ]);
    let mut emf = Emf::new();
    emf.plus(&join(&[
        &plus_header(false),
        &plus(0x4008, 0x8501, &join(&[&total, first])),
        &plus(0x4008, 0x8501, &join(&[&total, second])),
        &plus(0x4032, 0x0100, &floats(&[0.0, 0.0, 20.0, 20.0])),
        &plus(0x401a, 1, &draw),
    ]));
    let svg = emf.svg();
    has(
        &svg,
        "<g clip-path=\"url(#d1)\"><image width=\"1\" height=\"1\"",
    );
    has(&svg, "transform=\"matrix(200 0 0 200 100 100)\"");
}

#[test]
fn a_drawing_can_hold_others_up_to_a_depth() {
    let mut inner = Emf::new().red().long(43, &[0, 0, 50, 50]).bytes();
    let hold = |inner: &[u8]| {
        let image = join(&[
            &longs(&[0xdbc0_1002u32 as i32, 2, 3, inner.len() as i32]),
            inner,
        ]);
        let draw = join(&[
            &longs(&[0, 2]),
            &floats(&[0.0, 0.0, 4.0, 4.0, 0.0, 0.0, 100.0, 50.0]),
        ]);
        Emf::new()
            .plus(&join(&[
                &plus_header(false),
                &plus(0x4008, 0x0501, &image),
                &plus(0x401a, 1, &draw),
            ]))
            .bytes()
    };
    for depth in 1..200 {
        inner = hold(&inner);
        match depth {
            1..=3 => has(&svg(&inner), "data:image/svg+xml;base64,"),
            _ => assert!(to_svg(&inner).is_none(), "{depth}"),
        }
    }
}

// --- WMF ---

#[test]
fn wmf_with_its_size() {
    let mut wmf = Wmf::placed();
    wmf.red()
        .short(0x041b, &[30, 50, 10, 10])
        // The window is changed: ten units in each of the first ones.
        .short(0x020c, &[500, 1000])
        .short(0x0324, &[3, 0, 0, 100, 0, 100, 100]);
    let svg = wmf.svg();
    has(
        &svg,
        "width=\"100pt\" height=\"50pt\" viewBox=\"0 0 1000 500\"",
    );
    has(
        &svg,
        "fill=\"#ff0000\" fill-rule=\"evenodd\" d=\"M100 100L500 100L500 300L100 300Z\"",
    );
    has(&svg, "d=\"M0 0L100 0L100 100Z\"");
}

#[test]
fn wmf_without_its_size() {
    // From its window, whose vertical axis goes up.
    let mut wmf = Wmf::bare();
    wmf.short(0x0103, &[8])
        .short(0x020b, &[50, 0])
        .short(0x020c, &[-50, 100])
        .red()
        .short(0x041b, &[40, 50, 50, 0]);
    let svg = wmf.svg();
    has(&svg, "viewBox=\"0 0 1000 500\"");
    has(&svg, "d=\"M0 0L500 0L500 100L0 100Z\"");

    // From what is drawn.
    let mut wmf = Wmf::bare();
    wmf.red().short(0x041b, &[40, 60, 20, 20]);
    let svg = wmf.svg();
    has(
        &svg,
        "width=\"30pt\" height=\"15pt\" viewBox=\"0 0 1000 500\"",
    );
    has(&svg, "d=\"M0 0L1000 0L1000 500L0 500Z\"");
}

#[test]
fn wmf_texts_use_the_character_set_of_their_font() {
    for (charset, expected) in [(0, "é€"), (204, "йЂ")] {
        let mut wmf = Wmf::placed();
        let font = join(&[
            &shorts(&[-10, 0, 0, 0, 400]),
            &[0, 0, 0, charset, 0, 0, 0, 0],
            b"Arial\0",
        ]);
        wmf.record(0x02fb, &font)
            .short(0x012d, &[0])
            .short(0x012e, &[24])
            .record(
                0x0521,
                &join(&[&shorts(&[2]), &[0xe9, 0x80], &shorts(&[20, 10])]),
            );
        has(&wmf.svg(), &format!("x=\"100\" y=\"200\">{expected}"));
    }
}

#[test]
fn wmf_places_objects_in_the_first_free_number() {
    let mut wmf = Wmf::placed();
    wmf.red()
        .short(0x01f0, &[0])
        // Blue, in place of the red one.
        .short(0x02fc, &[0, 0, 0xff, 0])
        .short(0x012d, &[0])
        .short(0x0418, &[40, 40, 0, 0]);
    has(&wmf.svg(), "fill=\"#0000ff\"");
}

#[test]
fn wmf_bitmaps() {
    let pixels = [0, 0, 255, 0, 255, 0, 0, 0, 255, 0, 0, 0, 0, 0, 0, 0];
    let mut wmf = Wmf::placed();
    wmf.record(
        0x0f43,
        &join(&[
            &longs(&[0x00cc0020]),
            &shorts(&[0, 2, 2, 0, 0, 20, 20, 10, 10]),
            &dib([2, 2], 24, 0, &pixels),
        ]),
    );
    has(&wmf.svg(), "transform=\"matrix(200 0 0 200 100 100)\"");
}

// --- Bitmaps ---

fn budget() -> Budget {
    Canvas::new((100.0, 100.0), 0).budget
}

/// Colors of a bitmap of 2 x 2 pixels, from the top.
fn colors(depth: i32, compression: i32, rest: &[u8]) -> Vec<[u8; 3]> {
    let data = dib([2, 2], depth, compression, rest);
    let picture = dib::read_packed(&data, &mut budget()).unwrap();
    let pixels = picture.image.pixels();
    pixels.map(|p| [p[0], p[1], p[2]]).collect()
}

#[test]
fn bitmaps_of_each_depth() {
    const R: [u8; 3] = [255, 0, 0];
    const G: [u8; 3] = [0, 255, 0];
    const B: [u8; 3] = [0, 0, 255];
    const W: [u8; 3] = [255; 3];
    // The lowest row comes first: blue and white, then red and green.
    let expected = vec![R, G, B, W];
    let palette = |count: usize| {
        let mut colors = vec![0, 0, 255, 0, 0, 255, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0];
        colors.resize(count * 4, 0);
        colors
    };
    let with = |count, bits: &[u8]| join(&[&palette(count), bits]);
    assert_eq!(
        colors(4, 0, &with(16, &[0x23, 0, 0, 0, 0x01, 0, 0, 0])),
        expected
    );
    assert_eq!(
        colors(8, 0, &with(256, &[2, 3, 0, 0, 0, 1, 0, 0])),
        expected
    );
    let bits = [0x1f, 0, 0xff, 0x7f, 0, 0x7c, 0xe0, 0x03];
    assert_eq!(colors(16, 0, &bits), expected);
    let bits = [255, 0, 0, 255, 255, 255, 0, 0, 0, 0, 255, 0, 255, 0, 0, 0];
    assert_eq!(colors(24, 0, &bits), expected);
    let bits = [255, 0, 0, 9, 255, 255, 255, 9, 0, 0, 255, 9, 0, 255, 0, 9];
    assert_eq!(colors(32, 0, &bits), expected);
    // Red and blue are in each other's place.
    let masks = longs(&[0xff, 0xff00, 0xff0000]);
    assert_eq!(colors(32, 3, &join(&[&masks, &bits])), vec![B, G, R, W]);
    // Two colors.
    let bits = [0, 0, 0, 0, 255, 255, 255, 0, 0x40, 0, 0, 0, 0x80, 0, 0, 0];
    let k = [0; 3];
    assert_eq!(colors(1, 0, &bits), vec![W, k, k, W]);
    // Repeated values: one, then a row as it is.
    let lengths = [1, 2, 1, 3, 0, 0, 0, 4, 0, 1, 0, 1, 0, 1];
    assert_eq!(colors(8, 1, &with(256, &lengths)), expected);
    let lengths = [2, 0x23, 0, 0, 0, 3, 0x01, 0x00, 0, 1];
    assert_eq!(colors(4, 2, &with(16, &lengths)), expected);
}

#[test]
fn large_bitmaps_are_refused_before_they_take_memory() {
    for size in [
        [i32::MAX, i32::MAX],
        [i32::MIN, i32::MIN],
        [20_000, 20_000],
        [0, 1],
    ] {
        let data = dib(size, 8, 1, &[0; 1024]);
        assert!(dib::read_packed(&data, &mut budget()).is_none(), "{size:?}");
    }
    // Each one is accepted, not all of them.
    // The colors, and an end without pixels.
    let one = dib([4000, 2000], 8, 1, &[0; 1024]);
    let mut budget = budget();
    let read = (0..10).filter(|_| dib::read_packed(&one, &mut budget).is_some());
    assert_eq!(read.count(), 3);
    assert!(budget.exceeded);
}

// --- Whole files ---

#[test]
fn logos_exported_by_an_office_suite() {
    for data in [LOGO_EMF, LOGO_WMF] {
        let svg = svg(data);
        has(&svg, "#1e5aa0");
        has(&svg, "#f08c14");
        has(&svg, "'Liberation Sans'");
        has(&svg, ">ACME</text>");
    }
}

#[test]
fn compressed_files() {
    let pack = |data: &[u8]| {
        let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut gzip, data).unwrap();
        gzip.finish().unwrap()
    };
    assert_eq!(to_svg(&pack(LOGO_EMF)), to_svg(LOGO_EMF));
    assert_eq!(to_svg(&pack(LOGO_WMF)), to_svg(LOGO_WMF));
    // A small file that becomes a huge one.
    let mut bomb = LOGO_EMF.to_vec();
    bomb.resize(super::MAX_INPUT + 1, 0);
    assert!(to_svg(&pack(&bomb)).is_none());
}

#[test]
fn files_that_show_nothing() {
    assert!(to_svg(b"").is_none());
    assert!(to_svg(b"\x89PNG\r\n\x1a\n").is_none());
    assert!(to_svg(&Emf::new().bytes()).is_none());
    assert!(to_svg(&Wmf::placed().bytes()).is_none());
    // Out of the page, with a header whose bounds are the same page.
    let outside = Emf::new().red().long(43, &[500, 500, 600, 600]).bytes();
    assert!(to_svg(&outside).is_none());
}

// --- Hostile files ---

#[test]
fn false_counts_are_refused() {
    for count in [-1, i32::MAX, 0x4000_0000, 0x2000_0001] {
        let mut emf = Emf::new();
        emf.red()
            .long(3, &[0, 0, 0, 0, count, 1, 1])
            .long(8, &[0, 0, 0, 0, count, count, 1, 1])
            .long(75, &[count, 5, 32, 1, count, count, 0, 0, 0, 0])
            .long(
                84,
                &[0, 0, 0, 0, 1, 0, 0, 0, 0, count, 76, 0, 0, 0, 0, 0, count],
            )
            .long(118, &[0, 0, 0, 0, count, count, 0])
            .plus(&plus_header(true))
            .plus(&plus(0x400a, 0x8000, &longs(&[RED, count])))
            .plus(&plus(0x4008, 0x0301, &longs(&[0, count, 0x1000, 1, 1])))
            .plus(&plus(0x4008, 0x0302, &longs(&[0, count, 0x0800, 1, 1])))
            .long(43, &[0, 0, 10, 10]);
        has(&emf.svg(), "M0 0L100 0L100 100");
    }
}

#[test]
fn a_drawing_without_end_is_refused() {
    // Many shapes.
    let mut emf = Emf::new();
    emf.red();
    for _ in 0..200_001 {
        emf.long(43, &[0, 0, 10, 10]);
    }
    assert!(to_svg(&emf.bytes()).is_none());

    // A clipping that grows with each record.
    let mut emf = Emf::new();
    emf.red().long(30, &[0, 0, 5, 5]);
    for i in 0..100_000 {
        let x = i % 90;
        emf.long(75, &[48, 2, 32, 1, 1, 16, 0, 0, 0, 0, x, 0, x + 1, 9]);
    }
    emf.long(43, &[0, 0, 10, 10]);
    assert!(to_svg(&emf.bytes()).is_none());

    // States that are only saved.
    let mut emf = Emf::new();
    emf.red().long(43, &[0, 0, 10, 10]);
    for _ in 0..100_000 {
        emf.long(33, &[]);
    }
    assert!(to_svg(&emf.bytes()).is_none());

    // The same path drawn many times.
    let version = longs(&[0xdbc0_1002u32 as i32]);
    let count = 20_000;
    let path = join(&[
        &version,
        &longs(&[count, 0x4000]),
        &shorts(&vec![7; count as usize * 2]),
        &vec![1; count as usize - 1],
        &[0],
    ]);
    let mut kinds = path.clone();
    let start = path.len() - count as usize;
    kinds[start] = 0;
    let mut records = join(&[&plus_header(false), &plus(0x4008, 0x0301, &kinds)]);
    for _ in 0..50_000 {
        records.extend(plus(0x4014, 0x8001, &longs(&[RED])));
    }
    assert!(to_svg(&Emf::new().plus(&records).bytes()).is_none());
}

/// Files that use most of the records.
fn samples() -> Vec<Vec<u8>> {
    let pixels = [0, 0, 255, 0, 255, 0, 0, 0, 255, 0, 0, 0, 0, 0, 0, 0];
    let mut emf = Emf::new();
    emf.red()
        .long(17, &[8])
        .long(9, &[100, 50])
        .long(11, &[100, 50])
        .long(42, &[0, 0, 40, 40])
        .long(44, &[50, 0, 90, 40, 10, 10])
        .long(47, &[0, 0, 40, 40, 40, 20, 20, 0])
        .long(59, &[])
        .long(41, &[20, 20, 10, 0, 0x4334_0000])
        .long(60, &[])
        .long(67, &[1])
        .long(75, &[48, 2, 32, 1, 1, 16, 0, 0, 0, 0, 0, 0, 50, 50])
        .record(
            81,
            &stretch(
                0x00cc0020,
                &dib([2, 2], 24, 0, &pixels),
                [0, 0, 2, 2],
                [0, 0, 40, 20],
            ),
        );
    text(&mut emf, "Arial", 0, [10, 20], "ACME", 7);

    let mut newer = Emf::new();
    let version = longs(&[0xdbc0_1002u32 as i32]);
    newer.plus(&join(&[
        &plus_header(false),
        &plus_rect(RED, [10.0, 10.0, 40.0, 20.0]),
        &plus(
            0x4008,
            0x0101,
            &join(&[
                &version,
                &longs(&[4, 4, 0]),
                &floats(&[10.0, 0.0, 20.0, 10.0]),
                &longs(&[RED, 255, 0, 0, 2]),
                &floats(&[0.0, 1.0]),
                &longs(&[RED, 0]),
            ]),
        ),
        &plus(
            0x4010,
            0,
            &join(&[&longs(&[1]), &floats(&[0.0, 90.0, 0.0, 0.0, 90.0, 40.0])]),
        ),
        &plus(
            0x4008,
            0x0402,
            &join(&[
                &version,
                &longs(&[2, 1, 0x1000_0000]),
                &floats(&[0.0, 0.0, 9.0, 9.0]),
                &longs(&[0x1000_0003]),
            ]),
        ),
        &plus(0x4034, 0x0102, &[]),
        &plus(0x4009, 0, &longs(&[RED])),
    ]));

    let mut wmf = Wmf::bare();
    wmf.red()
        .short(0x020c, &[50, 100])
        .short(0x0418, &[40, 40, 0, 0])
        .short(0x0817, &[0, 20, 20, 40, 40, 40, 0, 0])
        .short(0x0538, &[2, 3, 3, 0, 0, 9, 0, 9, 9, 2, 2, 4, 2, 4, 4])
        .short(0x06ff, &[0, 6, 0, 0, 0, 1, 0, 0, 0, 9, 9, 2, 0, 9, 0, 9, 2])
        .short(0x012c, &[2])
        .record(
            0x0a32,
            &join(&[
                &shorts(&[10, 10, 4, 6, 0, 0, 90, 40]),
                b"ACME",
                &shorts(&[7, 7, 7, 7]),
            ]),
        )
        .record(
            0x0b41,
            &join(&[
                &longs(&[0x00cc0020]),
                &shorts(&[2, 2, 0, 0, 20, 20, 10, 10]),
                &dib([2, 2], 24, 0, &pixels),
            ]),
        );
    vec![emf.bytes(), newer.bytes(), wmf.bytes()]
}

/// Converts a broken file, which must give nothing or a correct SVG.
fn try_broken(data: &[u8]) {
    if let Some(svg) = to_svg(data) {
        check(&svg);
    }
}

#[test]
fn files_cut_anywhere() {
    for sample in samples() {
        svg(&sample);
        for len in 0..sample.len() {
            try_broken(&sample[..len]);
        }
    }
    for logo in [LOGO_EMF, LOGO_WMF] {
        for len in (0..logo.len()).step_by(211) {
            try_broken(&logo[..len]);
        }
    }
}

#[test]
fn files_changed_anywhere() {
    const VALUES: [u32; 9] = [
        0,
        1,
        0xff,
        0xffff,
        0x7fff_ffff,
        0x8000_0000,
        0xffff_ffff,
        // The largest real number, and one that is not a number.
        0x7f7f_ffff,
        0x7fc0_0000,
    ];
    let mut state = 0x2545_f491_4f6c_dd1du64;
    let mut random = move |end: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % end as u64) as usize
    };
    let mut files = samples();
    // Each value at each place, then several changes at random.
    for sample in &files {
        for at in (0..sample.len() - 4).step_by(2) {
            for value in VALUES {
                let mut data = sample.clone();
                data[at..at + 4].copy_from_slice(&value.to_le_bytes());
                try_broken(&data);
            }
        }
    }
    files.extend([LOGO_EMF.to_vec(), LOGO_WMF.to_vec()]);
    for round in 0..3000 {
        let mut data = files[round % files.len()].clone();
        for _ in 0..1 + random(6) {
            let at = random(data.len() - 4);
            match random(3) {
                0 => data[at] = random(256) as u8,
                1 => data[at..at + 4].copy_from_slice(&VALUES[random(9)].to_le_bytes()),
                _ => {
                    let from = random(data.len() - 4);
                    data.copy_within(from..from + 4, at);
                }
            }
        }
        try_broken(&data);
    }
}

#[test]
fn a_bitmap_that_holds_itself_is_refused() {
    // A BMP whose pixels are a file, which starts where the BMP does.
    let mut bmp = join(&[b"BM", &longs(&[0, 0, 0])]);
    bmp.extend(dib([1, 1], 24, 4, &[0; 64]));
    assert!(dib::file(&bmp, &mut budget()).is_none());
    let bitmap = dib([1, 1], 24, 5, &bmp);
    assert!(dib::read_packed(&bitmap, &mut budget()).is_none());
}

#[test]
fn shapes_that_are_only_kept_are_counted() {
    // Regions of a WMF, each one with 4000 rectangles.
    let mut region = shorts(&[0, 6, 0, 0, 0, 1, 0, 0, 0, 9, 9, 8000, 0, 9]);
    region.extend([1, 0].repeat(8001));
    let mut wmf = Wmf::placed();
    wmf.red().short(0x041b, &[30, 50, 10, 10]);
    for _ in 0..10 {
        wmf.record(0x06ff, &region);
    }
    wmf.svg();
    for _ in 0..300 {
        wmf.record(0x06ff, &region);
    }
    assert!(to_svg(&wmf.bytes()).is_none());

    // One region that would take much more memory than the file.
    let count = 300_000;
    let mut emf = Emf::new();
    emf.red().long(43, &[0, 0, 10, 10]);
    emf.record(
        75,
        &join(&[
            &longs(&[32 + count * 16, 5, 32, 1, count, 0, 0, 0, 0, 0]),
            &vec![0; count as usize * 16],
        ]),
    );
    lacks(&emf.svg(), "<clipPath id=\"d");
}
