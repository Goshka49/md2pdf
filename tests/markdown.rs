//! Markdown beyond the basics: alerts, HTML, definition lists, footnotes inside
//! footnotes, images written in the document, and line numbers.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use clap::Parser as _;
use md2pdf::compile::{compile_doc, Compiler};
use md2pdf::convert::{convert, ConvertOptions, ConvertResult};
use md2pdf::{prepare, Args, Document};
use typst::layout::{Frame, FrameItem};

const PNG: &[u8] = include_bytes!("fixtures/1x1.png");

fn conv(md: &str) -> ConvertResult {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("ok.png"), PNG).unwrap();
    convert(
        md,
        &ConvertOptions {
            base_dir: dir.path().to_path_buf(),
            ..Default::default()
        },
    )
}

/// Typst source of a Markdown that gives no warning.
fn body(md: &str) -> String {
    let result = conv(md);
    assert!(result.warnings.is_empty(), "{md:?}: {:?}", result.warnings);
    result.body
}

fn document(dir: &Path, md: &str) -> Document {
    let input = dir.join("doc.md");
    fs::write(&input, md).unwrap();
    prepare(&Args::parse_from([Path::new("md2pdf"), &input])).unwrap()
}

/// Text of the pages, and warnings.
fn render(md: &str) -> (String, Vec<String>) {
    fn walk(frame: &Frame, out: &mut String) {
        for (_, item) in frame.items() {
            match item {
                FrameItem::Group(group) => walk(&group.frame, out),
                FrameItem::Text(text) => {
                    out.push_str(&text.text);
                    out.push(' ');
                }
                _ => {}
            }
        }
    }
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("ok.png"), PNG).unwrap();
    let doc = document(dir.path(), md);
    let pages = compile_doc(&doc.source, &doc.access, &doc.template)
        .unwrap_or_else(|e| panic!("{md:.300}: {e:#}\n{:.3000}", doc.source));
    let mut text = String::new();
    pages.pages().iter().for_each(|p| walk(&p.frame, &mut text));
    (text, doc.warnings)
}

fn text(md: &str) -> String {
    let (text, warnings) = render(md);
    assert!(warnings.is_empty(), "{md:.300}: {warnings:?}");
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    // Page number.
    text.trim_end_matches(" 1 / 1").to_string()
}

// Alerts

#[test]
fn alerts_have_their_kind() {
    for kind in ["NOTE", "TIP", "IMPORTANT", "WARNING", "CAUTION"] {
        assert_eq!(
            body(&format!("> [!{kind}]\n> a **b**\n>\n> - c")),
            format!("#md2pdf-alert(\"{}\")[a *b*\n\n- c]\n", kind.to_lowercase())
        );
    }
    assert_eq!(body("> [!note]\n> a"), "#md2pdf-alert(\"note\")[a]\n");
    assert!(body("> [!OTHER]\n> a").starts_with("#quote(block: true)["));
    assert!(body("> [!NOTE] a").starts_with("#quote(block: true)["));
}

#[test]
fn nesting_never_passes_the_limit_of_typst() {
    let repeat = |open: &str, close: &str| {
        let n = 80;
        format!("{}\n\ndeep\n\n{}", open.repeat(n), close.repeat(n))
    };
    let alerts: String = (0..30).map(|i| "> ".repeat(i + 1) + "[!NOTE]\n").collect();
    let documents = [
        format!("{alerts}{}deep", "> ".repeat(31)),
        repeat("<details><summary>s</summary>", "</details>"),
        repeat(
            "<details><summary>s</summary><ul><li>",
            "</li></ul></details>",
        ),
        repeat("<div align=center>", "</div>"),
        repeat("<blockquote>", "</blockquote>"),
        repeat("<ul><li>", "</li></ul>"),
        repeat("<table><tr><td>", "</td></tr></table>"),
        repeat("<table><tr><td><details>", "</details></td></tr></table>"),
        repeat("<dl><dt>t</dt><dd>", "</dd></dl>"),
        repeat(
            "<blockquote><table><tr><td><ul><li>",
            "</li></ul></td></tr></table></blockquote>",
        ),
        repeat("<b><kbd>", "</kbd></b>").replace("\n\n", ""),
        repeat("<u><mark><sub>", "</sub></mark></u>").replace("\n\n", ""),
    ];
    for md in documents {
        // The deepest place can hold a table and code.
        for content in ["deep", "| a |\n|---|\n| `deep` |", "```\ndeep\n```"] {
            if content != "deep" && !md.contains("\n\ndeep") {
                continue;
            }
            let md = md.replace("\n\ndeep", &format!("\n\n{content}"));
            let (text, warnings) = render(&md);
            assert_eq!(text.matches("deep").count(), 1, "{md:.60}");
            assert_eq!(warnings.len(), 1, "{md:.60}: {warnings:?}");
        }
    }
}

// HTML

#[test]
fn styles() {
    for (html, typst) in [
        ("<b>a</b> <strong>a</strong>", "*a* *a*"),
        ("<i>a</i> <em>a</em>", "_a_ _a_"),
        ("<u>a</u><ins>a</ins>", "#underline[a]#underline[a]"),
        (
            "<s>a</s> <del>a</del> <strike>a</strike>",
            "#strike[a] #strike[a] #strike[a]",
        ),
        ("<mark>a</mark>", "#highlight[a]"),
        ("H<sub>2</sub>O m<sup>2</sup>", "H#sub[2]O m#super[2]"),
        ("<small>a</small>", "#text(0.85em)[a]"),
        (
            "<kbd>Ctrl</kbd> <kbd>C</kbd>",
            "#md2pdf-kbd[Ctrl] #md2pdf-kbd[C]",
        ),
        ("<code>a &lt; **b**</code>", "`a < b`"),
        ("<B>a</B><BR/>b", "*a*\\\nb"),
        ("<span style=\"color:red\">a</span>", "a"),
        ("**a <u>b** c</u>", "*a #underline[b]* c"),
    ] {
        assert_eq!(body(html), format!("{typst}\n"), "{html}");
    }
}

#[test]
fn details_hold_markdown() {
    let md = "<details>\n<summary>More <b>info</b></summary>\n\n## T\n\n- a\n\n```sh\nx\n```\n\n\
              <details><summary>In</summary>b</details>\n\n</details>\n\nend";
    assert_eq!(
        body(md),
        "#md2pdf-details([More *info*])[== T\n\n- a\n\n```sh\nx\n```\n\n\
         #md2pdf-details([In])[b]]\n\nend\n"
    );
    assert_eq!(
        body("<details>\na\n</details>"),
        "#md2pdf-details(none)[a]\n"
    );
    // A heading in the summary, in Markdown too.
    for summary in ["<h3>S</h3>", "\n\n### S\n\n"] {
        let md = format!("<details><summary>{summary}</summary>\n\na\n\n</details>");
        assert_eq!(body(&md), "#md2pdf-details([*S*])[a]\n");
    }
}

#[test]
fn blocks() {
    for (html, typst) in [
        (
            "<p align=\"center\">\n  a\n  b\n</p>",
            "#align(center)[a b]",
        ),
        (
            "<div align='right'>\n\n**a**\n\n</div>\n\nb",
            "#align(right)[*a*]\n\nb",
        ),
        ("<center>a</center>", "#align(center)[a]"),
        (
            "<div style='text-align: center'>a</div>",
            "#align(center)[a]",
        ),
        (
            "<div>\n\n<!-- page-break -->\n\n</div>",
            "#pagebreak(weak: true)",
        ),
        ("<p>a<p>b", "a\n\nb"),
        ("a\n\n<br>\n\nb", "a\n\nb"),
        ("<h2>T</h2>\na", "== T\n\na"),
        (
            "<h1 align=\"center\">T<br>u</h1>",
            "#align(center)[= T#linebreak();u]",
        ),
        (
            "<blockquote>a<p>b</p></blockquote>",
            "#quote(block: true)[a\n\nb]",
        ),
        (
            "<ul>\n<li>a\n<li>b <i>c</i>\n<ol><li>d</li></ol></li>\n</ul>",
            "- a\n- b _c_ \n  + d",
        ),
        (
            "<ol start=\"3\"><li>a</li><li>b</li></ol>",
            "#enum(start: 3)[a][b]",
        ),
        (
            "<pre><code class=\"language-rust\">a\n  &lt;b&gt;</code></pre>",
            "```rust\na\n  <b>\n```",
        ),
        (
            "<pre lang=\"sh\">\na\n\nVec<T>\n</pre>",
            "```sh\na\n\nVec<T>\n```",
        ),
        (
            "a &eacute;&#233; &amp;lt; &nope; &\n\n<p>&eacute;&#233; &amp;lt; &nope; &</p>",
            "a éé &lt; &nope; &\n\néé &lt; &nope; &",
        ),
        (
            "<dl><dt>a</dt><dd>b</dd></dl>",
            "#terms(\n  terms.item([a], [b]),\n)",
        ),
        ("text <div>a</div> b", "text \n\na\n\nb"),
        ("- <p>a</p>\n- b", "- a\n- b"),
    ] {
        assert_eq!(body(html), format!("{typst}\n"), "{html}");
    }
    assert!(body("a\n<hr>\nb").contains("a\n\n#line("));
}

#[test]
fn blocks_inside_a_cell_or_a_heading() {
    let md = "| a |\n|---|\n| x<ul><li>b</li><li>c</li></ul>d<p>e</p> |";
    assert!(
        body(md).contains("[x\\\n• b\\\n• c\\\nd\\\ne]"),
        "{}",
        body(md)
    );
    let md = "# a <div>b</div>\n\nc";
    assert_eq!(body(md), "= a #linebreak();b\n\nc\n");
}

#[test]
fn links_and_anchors() {
    assert_eq!(
        body("<a href=\"https://a.b/?x&amp;y\">c</a>"),
        "#link(\"https://a.b/?x&y\")[c]\n"
    );
    // The target of an anchor before or inside a heading is the heading.
    for md in [
        "[x](#t)\n\n<a name=\"t\"></a>\n## Title",
        "[x](#t)\n\n<a id=\"t\"></a>\n\n## Title",
        "[x](#t)\n\n## <a name=\"t\"></a>Title",
        "[x](#t)\n\n<h2 id=\"t\">Title</h2>",
    ] {
        let out = body(md);
        assert!(
            out.starts_with("#link(<heading-1>)[x]\n\n== T"),
            "{md}: {out}"
        );
        assert!(out.ends_with(" <heading-1>\n"), "{md}: {out}");
        text(md);
    }
    let md = "[x](#t) [y](#u)\n\na <a name=t></a>b\n\n<table><tr><th><a id=u></a>c</th></tr><tr><td>d</td></tr></table>";
    assert_eq!(text(md), "x y a b c d");
    text("<a name=\"t\" href=\"#t\">a</a> [b <a id=u></a>](#u)");
    // Without a link to it, nothing is written.
    assert_eq!(body("<a name=\"t\"></a>a"), "a\n");
}

#[test]
fn refused_links_keep_their_text() {
    for url in [
        "javascript:alert(1)",
        " JAVA&#115;cript:x",
        "java\nscript:x",
        "file:///etc/passwd",
        "data:text/html,x",
        "//server/x",
        "",
    ] {
        let result = conv(&format!("<a href=\"{url}\">text</a>"));
        assert_eq!(result.body, "text\n", "{url}");
        assert_eq!(result.warnings.len(), 1, "{url}");
    }
}

#[test]
fn images_in_html() {
    let image = "image(\"ok.png\", alt: \"A\"";
    for (html, typst) in [
        ("<p align=\"center\"><img src=\"ok.png\" alt=\"A\" width=\"40\"></p>", format!("#align(center)[#align(center, layout(area => {image}, width: calc.min(30pt, area.width))))]")),
        ("<a href=\"u\"><img src=ok.png alt=A height=40></a>", format!("#link(\"u\")[#box({image}, height: 30pt));]")),
        ("<picture>\n  <source media=\"(prefers-color-scheme: dark)\" srcset=\"dark.png\">\n  <img src=\"ok.png\" alt=\"A\">\n</picture>", format!("#align(center, {image}))")),
    ] {
        assert_eq!(body(html), format!("{typst}\n"), "{html}");
    }
    // On the same line in an aligned paragraph.
    let badges = body("<p align=\"center\">\n<img src=\"ok.png\">\n<img src=\"ok.png\">\n</p>");
    assert_eq!(badges.matches("#box(").count(), 2, "{badges}");
    text("<p align=center><img src=ok.png width=5000> a <img src=ok.png width=50%></p>");
}

#[test]
fn tables() {
    let table = body("<table>\n<thead><tr><th>A</th><th align=\"right\">B</th></tr></thead>\n<tbody>\n<tr><td>1</td><td>\n\n- **2**\n\n</td></tr></tbody></table>");
    assert!(table.contains("#md2pdf-table((([A], [1]), ([B], [#strong[2];]),), table(\n  columns: 2,\n  table.header([A], table.cell(align: right)[B]),\n  [1], [- *2*],\n))"), "{table}");
    let merged = body("<table><caption>C</caption><tr><th colspan=2>A</th></tr><tr><td rowspan=5>1<td>2<tr><td>3</table>");
    assert!(
        merged.contains(
            "table.header(table.cell(colspan: 2)[A]),\n  table.cell(rowspan: 2)[1], [2],\n  [3],\n"
        ),
        "{merged}"
    );
    assert!(merged.contains("caption: [C]"), "{merged}");
    // Rows of any length, and spans that make no sense.
    for md in [
        "<table><tr><td>a<tr><td>b<td>c</table>",
        "<table><tr><td colspan=9999 rowspan=0>a<tr><td>b<tr><td>c<td>d</table>",
        "<table><tr><td rowspan=2>a<td>b<td rowspan=2>c<tr><td colspan=3>d</table>",
        "<table><thead><tr><th rowspan=9>a<th>b</thead><tr><td>c<tr><td>d</table>",
        "<table><tr><td rowspan=3>a<tr><td>b</td><td>c</td><td>d</td></tr></table>",
        "<table>a<tr>b<td>c</td>d</table>",
        "<table><tr><td><table><tr><td>a</td><td>b</td></tr></table></td><td>c</td><td>d</td></tr></table>",
        "<td>a</td><li>b</li><tr>c<td>d",
    ] {
        let mut letters: Vec<char> = text(md).chars().filter(char::is_ascii_lowercase).collect();
        letters.sort();
        let expected: Vec<char> = "abcd".chars().take(letters.len().max(3)).collect();
        assert_eq!(letters, expected, "{md}");
    }
}

#[test]
fn text_in_angle_brackets_stays() {
    for shown in [
        "a < b",
        "Vec<T>",
        "Box<A>",
        "<name>",
        "cp <source> <file>",
        "<your-token>",
        "if a<b",
    ] {
        for md in [
            shown.to_string(),
            format!("<div>{shown}</div>"),
            format!("- {shown}"),
        ] {
            assert!(text(&md).ends_with(shown), "{md}: {}", text(&md));
        }
    }
}

#[test]
fn other_tags_are_dropped_with_one_warning() {
    let md = "a\n\n<video src=\"a.mp4\">b</video> <Tabs value=\"1\">c</Tabs> <iframe src=x></iframe>\n\n<video src=\"c\"></video>\n\nd";
    let result = conv(md);
    assert_eq!(result.body, "a\n\nb c \n\nd\n");
    let expected = "HTML tags ignored, only their text is shown: <video>, <tabs>, <iframe>";
    assert_eq!(result.warnings, [expected]);
    let result = conv("<style>\np { x }\n</style>\n\n<script>\n\"<b>\" + 1\n\n# x\n</script>\n\na <script>b</script>c");
    assert_eq!(result.body, "a c\n");
    assert_eq!(
        result.warnings,
        ["HTML ignored with its content: <style>, <script>"]
    );
    let result = conv("a\n\n<!-- b\n\nc");
    assert_eq!((result.body.as_str(), result.warnings.len()), ("a\n", 1));
}

#[test]
fn headings_in_html_count() {
    let opts = ConvertOptions {
        extract_title: true,
        ..Default::default()
    };
    for md in [
        "<h1 align=\"center\">My <i>title</i></h1>\n\n## A\n\n<h3>B</h3>",
        "<div align=\"center\">\n\n# My *title*\n\n</div>\n\n## A\n\n### B",
    ] {
        let result = convert(md, &opts);
        assert_eq!(result.title.as_deref(), Some("My title"), "{md}");
        assert!(result.body.ends_with("= A\n\n== B\n"), "{}", result.body);
    }
}

#[test]
fn unclosed_elements_stop_somewhere() {
    assert_eq!(body("<h1>a\n\nb\n\n<h2>c</h2>"), "= a\n\nb\n\n== c\n");
    assert_eq!(body("<h1>a<p>b</p>"), "= a\n\nb\n");
    assert_eq!(body("<p align=center>a\n\nb"), "#align(center)[a]\n\nb\n");
    assert_eq!(body("<b>a\n\nb"), "*a*\n\nb\n");
    assert_eq!(
        body("> <div align=center>a\n\nb"),
        "#quote(block: true)[#align(center)[a]]\n\nb\n"
    );
    assert_eq!(body("a</b></div></table>\n\n</p>\n\nb"), "a\n\nb\n");
}

#[test]
fn huge_html_is_read_in_a_short_time() {
    let n = 40_000;
    let start = Instant::now();
    for unit in [
        "<b>",
        "</b>",
        "<b></i>",
        "<div>",
        "<div><p>",
        "<p>",
        "<span>",
        "<table>",
        "<td>",
        "<tr>",
        "<li>",
        "<ul>",
        "<a href=\"",
        "<a b='",
        "<a ",
        "< ",
        "<",
        "&",
        "&#",
        "<!--",
        "<!-- landscape --> ",
        "<![CDATA[",
        "<table><tr><td>",
        "<a href=x>",
        "<td colspan=1000 rowspan=1000>",
        "<script>",
        "<code>",
        "<h1>",
        "<x y=z>",
        "<details><summary>",
        "<br>",
        "<a name=x>",
        "<a href=\"#x\">",
        "[a](javascript:)",
        "\n: ",
        "\n\n: ",
        "\n\n:",
        "**<div>",
        "<span>**",
        "[^1]",
        "> [!NOTE]\n",
    ] {
        for prefix in ["", "<div>\n", "**", "| a |\n|---|\n| "] {
            let md = format!("{prefix}{}", unit.repeat(n));
            let one = Instant::now();
            conv(&md);
            assert!(
                one.elapsed() < Duration::from_secs(8),
                "{prefix:?} {unit:?}: {:?}",
                one.elapsed()
            );
        }
    }
    eprintln!("{:?}", start.elapsed());
}

// Definition lists

#[test]
fn definition_lists() {
    assert_eq!(
        body("Term *a*\n: One\n: Two\n\nB\n\n: - x"),
        "#terms(\n  terms.item([Term _a_], [One\n\nTwo]),\n  terms.item([B], [- x]),\n)\n"
    );
    assert_eq!(text("A\n: `b`\n\n  c"), "A b c");
}

#[test]
fn ordinary_colons_are_not_definitions() {
    for (md, typst) in [
        (": a", ": a"),
        (":warning: a", ":warning: a"),
        ("a\n\n:warning: b", "a\n\n:warning: b"),
        ("a\n:b:", "a :b:"),
        (
            "One line\nand another\n: b\n: c",
            "One line and another : b : c",
        ),
        ("> a\n> b\n> : c", "#quote(block: true)[a b : c]"),
        ("a:\n\n:", "a:\n\n:"),
        ("- a\n  b\n  : c", "- a b : c"),
    ] {
        assert_eq!(body(md), format!("{typst}\n"), "{md}");
    }
    let table = "Table: x\n\n| a |\n|---|\n| b |\n\n: c";
    assert!(body(table).contains("caption: [x]") && body(table).ends_with("\n\n: c\n"));
}

// Links

#[test]
fn email_addresses_open_a_message() {
    assert_eq!(
        body("<name@example.com>"),
        "#link(\"mailto:name@example.com\")[name\\@example.com]\n"
    );
}

// Footnotes

#[test]
fn footnotes_inside_footnotes() {
    let md = "a[^1] b[^2] c[^3] d[^1]\n\n[^1]: One[^3]\n\n[^2]: Two\n\n[^3]: Three";
    let out = text(md);
    for note in ["One", "Two", "Three"] {
        assert_eq!(out.matches(note).count(), 1, "{out}");
    }
    // One is 1 and the note inside it 2, so Two is 3.
    assert!(out.starts_with("a 1 b 3 c 2 d 1"), "{out}");
    for md in [
        "a[^1] b[^1]\n\n[^1]: One[^1]",
        "a[^1]\n\n[^1]: One[^2]\n\n[^2]: Two[^1]",
        "a[^1] b[^2]\n\n[^1]: One[^2]\n\n[^2]: Two[^1]",
    ] {
        assert_eq!(text(md).matches("One").count(), 1, "{md}");
    }
}

#[test]
fn repeated_footnotes_in_headings_and_table_headers() {
    let dir = tempfile::tempdir().unwrap();
    let rows = "| x |\n".repeat(150);
    let md = format!("---\ntoc: true\n---\n# T[^1]\n\nb[^1] c[^2]\n\n| h[^2] |\n|---|\n{rows}\n\n[^1]: One\n\n[^2]: Two");
    let doc = document(dir.path(), &md);
    compile_doc(&doc.source, &doc.access, &doc.template).unwrap();
}

#[test]
fn a_long_chain_of_footnotes_compiles() {
    let mut md = "a[^0]\n\n".to_string();
    for i in 0..300 {
        md.push_str(&format!("[^{i}]: note[^{}]\n\n", i + 1));
    }
    md.push_str("[^300]: end");
    let (text, warnings) = render(&md);
    assert_eq!(text.matches("note").count(), 8);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
}

// Images in the document

fn base64(data: &[u8]) -> String {
    const DIGITS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    data.chunks(3)
        .flat_map(|c| {
            let bits = (0..3).fold(0, |bits, i| bits << 8 | u32::from(*c.get(i).unwrap_or(&0)));
            (0..4).map(move |i| {
                if i > c.len() {
                    '='
                } else {
                    DIGITS[(bits >> (18 - 6 * i) & 63) as usize] as char
                }
            })
        })
        .collect()
}

const SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"9\" height=\"9\">";

#[test]
fn images_written_in_the_document_are_shown() {
    let png = base64(PNG);
    let svg = format!("{SVG}<rect width=\"9\" height=\"9\"/></svg>");
    let plain = svg
        .replace('<', "%3C")
        .replace('>', "%3E")
        .replace('"', "'");
    let dir = tempfile::tempdir().unwrap();
    for md in [
        format!("![a](data:image/png;base64,{png})"),
        format!("a ![a](DATA:image/png;base64,{png}) b"),
        format!("<img src=\"data:image/png;base64,{png}\" width=\"50\">"),
        format!("![a](data:image/svg+xml;base64,{})", base64(svg.as_bytes())),
        format!("<img src=\"data:image/svg+xml;utf8,{plain}\">"),
        format!("| ![a](data:image/png;base64,{png}) |\n|---|\n| a |"),
    ] {
        let doc = document(dir.path(), &md);
        assert!(doc.warnings.is_empty(), "{md:.60}: {:?}", doc.warnings);
        assert!(doc.source.contains("image(bytes("), "{md:.60}");
        let compiler = Compiler::new(&doc, "a.md");
        compiler.pdf(&compiler.compile().0.unwrap()).unwrap();
    }
}

#[test]
fn wrong_images_in_the_document_leave_a_short_message() {
    let secret = "<image href=\"ok.png\" width=\"9\" height=\"9\"/></svg>";
    let huge = {
        // A PNG header of 60000 x 60000 pixels.
        let mut data = PNG.to_vec();
        data[16..24].copy_from_slice(&[0, 0, 0xea, 0x60, 0, 0, 0xea, 0x60]);
        data
    };
    let long = "A".repeat(300);
    for (url, problem) in [
        (
            format!("data:image/png;base64,{long}"),
            "unsupported image format",
        ),
        (
            format!("data:image/png;base64,{}", base64(&PNG[..PNG.len() / 2])),
            "unreadable image",
        ),
        (format!("data:image/png;base64,*{long}"), "unreadable image"),
        (format!("data:{long}"), "unreadable image"),
        (
            format!("data:image/png;base64,{}", base64(&huge)),
            "image too large",
        ),
        (
            format!(
                "data:image/svg+xml;base64,{}",
                base64(format!("{SVG}{secret}").as_bytes())
            ),
            "unreadable image",
        ),
        (
            format!(
                "data:image/svg+xml;base64,{}",
                base64(b"\x1f\x8b\x08 gzip data")
            ),
            "unreadable image",
        ),
        (
            format!("data:application/pdf;base64,{}", base64(b"%PDF-1.7")),
            "unsupported image format",
        ),
    ] {
        let (text, warnings) = render(&format!("![a]({url})\n\nend"));
        assert_eq!(warnings.len(), 1, "{url:.60}: {warnings:?}");
        assert!(warnings[0].contains(problem), "{url:.60}: {warnings:?}");
        assert!(warnings[0].len() < 110, "{warnings:?}");
        assert!(
            text.contains(problem) && text.contains("end") && text.len() < 110,
            "{text}"
        );
    }
}

// Lines

/// Line given for each word of the final source.
fn lines_of(result: &ConvertResult, words: &[&str]) -> Vec<usize> {
    let find = |word: &&str| {
        let at = result
            .body
            .rfind(*word)
            .unwrap_or_else(|| panic!("{word} in {}", result.body));
        let next = result.lines.partition_point(|(start, _)| *start <= at);
        result.lines[next - 1].1
    };
    words.iter().map(find).collect()
}

#[test]
fn each_block_has_its_line() {
    let md = "# title\n\npara\nsecond\n\n- item1\n- item2\n\n  inner\n  - sub\n\n> quote\n\n```\ncode\n```\n\n\
              | head |\n|---|\n| row1 |\n| row2 |\n\n![](no1.png)\n![](no2.png)\n\n<div>\n<p>html1</p>\n\n\
              <p>html2</p>\n</div>\n\nterm\n: desc\n\nref[^1] x\n\nlast\n\n[^1]: note\n";
    let result = conv(md);
    let line = |word: &str| 1 + md.lines().position(|l| l.contains(word)).unwrap();
    let words = [
        "title", "para", "item1", "item2", "inner", "sub", "quote", "code", "head", "row1", "row2",
        "no1", "no2", "html1", "html2", "term", "ref", "note", "last",
    ];
    let mut expected: Vec<usize> = words.iter().map(|w| line(w)).collect();
    // A block of code is found by its start.
    expected[7] -= 1;
    // The same word can come first in the Typst code.
    let body = result.body.replace("terms", "TERMS");
    let result = ConvertResult { body, ..result };
    assert_eq!(
        lines_of(&result, &words),
        expected,
        "{}\n{:?}",
        result.body,
        result.lines
    );
    assert!(result.lines.windows(2).all(|w| w[0].0 < w[1].0));
    assert!(result
        .lines
        .iter()
        .all(|(at, _)| result.body.is_char_boundary(*at)));
}

#[test]
fn lines_follow_the_landscape_pages_and_the_header() {
    let dir = tempfile::tempdir().unwrap();
    let long = "x".repeat(300);
    let md = format!("---\ntitle: T\n---\n\nintro\n\n## head\n\n```\n{long}\n```\n\nend\n");
    let doc = document(dir.path(), &md);
    assert!(
        doc.source.contains("#page(flipped: true)[\n== head") || doc.source.contains("[\n= head")
    );
    let line = |word: &str| {
        let at = doc.source.rfind(word).unwrap();
        let next = doc.lines.partition_point(|(start, _)| *start <= at);
        doc.lines[next - 1].1
    };
    let got = [line("intro"), line("= head"), line(&long), line("end\n")];
    assert_eq!(got, [5, 7, 9, 13], "{}", doc.source);
}

#[test]
fn warnings_tell_their_line() {
    let md = "a\n\n![](no.png) b\nc [d]()\n\n[e](#none)[^1]\n\n| ![](cell.png) |\n|---|\n\n[^1]: f\n    ![](note.png)\n\n\
              <p>\n<img src=\"html.png\">\n</p>\n\n<!-- /landscape -->\n\n::: x\n\n<video a=b>\n\n<!-- portrait -->\n";
    let dir = tempfile::tempdir().unwrap();
    let result = convert(
        md,
        &ConvertOptions {
            base_dir: dir.path().to_path_buf(),
            first_line: Some(11),
            ..Default::default()
        },
    );
    let starts = [
        "line 13: missing image: no.png",
        "line 14: link without an address",
        "line 16: internal link",
        "line 18: missing image: cell.png",
        "line 22: missing image: note.png",
        "line 25: missing image: html.png",
        "line 28: <!-- /landscape -->",
        "line 30: `:::`",
        "line 32: HTML tags ignored",
        "line 34: <!-- portrait --> is not closed",
    ];
    assert_eq!(
        result.warnings.len(),
        starts.len(),
        "{:#?}",
        result.warnings
    );
    for (warning, start) in result.warnings.iter().zip(starts) {
        assert!(
            warning.starts_with(start),
            "{start}: {:#?}",
            result.warnings
        );
    }
    // Without a line, the messages stay the same.
    assert!(conv("![](no.png)").warnings[0].starts_with("missing image"));
}

#[test]
fn blocks_of_pandoc_are_reported_out_of_the_code() {
    let fences = |md: &str| conv(md).warnings;
    assert!(fences("a\n\n```\n::: tip\n```\n\n    ::: tip").is_empty());
    for md in ["::: tip\na\n:::", "a\n::: tip"] {
        assert_eq!(fences(md).len(), 1, "{md}");
        assert!(fences(md)[0].contains("`:::` blocks are not supported"));
    }
}
