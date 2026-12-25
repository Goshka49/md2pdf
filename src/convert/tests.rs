use super::*;
use std::fs;

fn conv(md: &str) -> ConvertResult {
    let base = std::env::temp_dir().join("md2pdf-conv-tests");
    fs::create_dir_all(&base).unwrap();
    convert(
        md,
        &ConvertOptions {
            base_dir: base,
            ..Default::default()
        },
    )
}

fn conv_in(md: &str, base: &std::path::Path) -> ConvertResult {
    convert(
        md,
        &ConvertOptions {
            base_dir: base.to_path_buf(),
            ..Default::default()
        },
    )
}

/// Conversion where each measured block is too wide, or not.
fn conv_wide(md: &str, wide: &[bool]) -> ConvertResult {
    let layouts: Vec<BlockLayout> = wide
        .iter()
        .map(|w| BlockLayout {
            wide: *w,
            ..Default::default()
        })
        .collect();
    convert_with(md, &ConvertOptions::default(), &layouts)
}

fn titled(md: &str, known: Option<&str>) -> ConvertResult {
    convert(
        md,
        &ConvertOptions {
            extract_title: true,
            title: known.map(str::to_string),
            ..Default::default()
        },
    )
}

#[test]
fn heading_and_paragraph() {
    assert_eq!(
        conv("# Titre\n\nUn paragraphe.").body,
        "= Titre\n\nUn paragraphe.\n"
    );
}

#[test]
fn heading_level2() {
    assert_eq!(conv("## Sous-titre").body, "== Sous-titre\n");
}

#[test]
fn inline_marks() {
    assert_eq!(
        conv("Voici **du gras**, _de l'italique_ et `du code`.").body,
        "Voici *du gras*, _de l'italique_ et `du code`.\n"
    );
}

#[test]
fn softbreak_becomes_space() {
    assert_eq!(conv("ligne a\nligne b").body, "ligne a ligne b\n");
}

#[test]
fn hostile_text_is_escaped() {
    // Unpaired characters are literal text in CommonMark, and must come
    // out escaped in Typst.
    let r = conv("Symboles : # a*b 2_3 < et > @ ~ $ \\ `seul");
    assert_eq!(
        r.body,
        "Symboles : \\# a\\*b 2\\_3 \\< et \\> \\@ \\~ \\$ \\\\ \\`seul\n"
    );
}

#[test]
fn nested_and_ordered_lists() {
    assert_eq!(
        conv("- a\n- b\n  - b1\n\n1. premier\n2. deuxième").body,
        "- a\n- b\n  - b1\n\n+ premier\n+ deuxième\n"
    );
}

#[test]
fn task_lists() {
    assert_eq!(
        conv("- [x] fait\n- [ ] à faire").body,
        "- #text(font: \"DejaVu Sans Mono\", size: 1.25em)[☑] fait\n- #text(font: \"DejaVu Sans Mono\", size: 1.25em)[☐] à faire\n"
    );
}

#[test]
fn code_block_with_language() {
    assert_eq!(
        conv("```rust\nfn main() {}\n```").body,
        "```rust\nfn main() {}\n```\n"
    );
}

#[test]
fn code_block_with_backticks_gets_longer_fence() {
    assert_eq!(
        conv("````\ncontenu ``` triple\n````").body,
        "````\ncontenu ``` triple\n````\n"
    );
}

#[test]
fn indented_code_block_has_no_language() {
    assert_eq!(conv("    code simple").body, "```\ncode simple\n```\n");
}

#[test]
fn blockquote() {
    assert_eq!(
        conv("> Une citation").body,
        "#quote(block: true)[Une citation]\n"
    );
}

#[test]
fn rule_becomes_line() {
    assert!(conv("a\n\n---").body.starts_with("a\n\n#line("));
}

#[test]
fn link() {
    assert_eq!(
        conv("[Un lien](https://ex.fr)").body,
        "#link(\"https://ex.fr\")[Un lien]\n"
    );
}

#[test]
fn link_with_markup_label() {
    assert_eq!(
        conv("[**gras** en lien](https://ex.fr)").body,
        "#link(\"https://ex.fr\")[*gras* en lien]\n"
    );
}

#[test]
fn inline_footnote_is_inlined_at_reference() {
    assert_eq!(
        conv("Un mot[^1].\n\n[^1]: la définition").body,
        "Un mot#footnote[la définition].\n"
    );
}

#[test]
fn missing_image_gives_placeholder_and_warning() {
    let r = conv("![alt](inconnu.png)");
    assert_eq!(
        r.body,
        "#block(stroke: 0.5pt, inset: 8pt)[⚠ missing image: inconnu.png]\n"
    );
    assert_eq!(r.warnings.len(), 1);
    assert!(r.warnings[0].contains("inconnu.png"));
}

#[test]
fn existing_image_is_referenced() {
    let base = std::env::temp_dir().join("md2pdf-conv-img-ok");
    fs::create_dir_all(&base).unwrap();
    fs::write(
        base.join("img.png"),
        include_bytes!("../../tests/fixtures/1x1.png"),
    )
    .unwrap();
    let r = conv_in("![alt](img.png)", &base);
    assert_eq!(r.body, "#align(center, image(\"img.png\", alt: \"alt\"))\n");
    assert!(r.warnings.is_empty());
}

#[test]
fn empty_markdown() {
    let r = conv("");
    assert_eq!(r.body, "");
    assert!(r.warnings.is_empty());
}

#[test]
fn html_is_read_and_words_in_brackets_stay() {
    let r = conv("<div>x</div>\n\na <b>gras</b> Vec<T>");
    assert_eq!(r.body, "x\n\na *gras* Vec\\<T\\>\n");
    assert!(r.warnings.is_empty());
}

#[test]
fn base64_goes_both_ways() {
    for data in ["", "a", "ab", "abc", "abcd\u{ff}"] {
        let encoded = encode_base64(data.as_bytes());
        assert_eq!(decode_base64(encoded.as_bytes()).unwrap(), data.as_bytes());
    }
    assert_eq!(encode_base64(b"ab"), "YWI=");
    assert_eq!(decode_base64(b"YW\nI").unwrap(), b"ab");
    assert_eq!(decode_base64(b"YW\"I"), None);
}

#[test]
fn simple_table() {
    assert_eq!(
        conv("| A | B |\n|---|---|\n| 1 | 2 |").body,
        "#block(breakable: false)[#md2pdf-table((([A], [1]), ([B], [2]),), table(\n  columns: 2,\n  table.header([A], [B]),\n  [1], [2],\n))]\n"
    );
}

#[test]
fn table_cell_with_markup_chars() {
    // `\|` and `\*` are escaped Markdown: literal, then escaped again
    // for Typst.
    let r = conv("| a\\|b \\*x\\* | ok |\n|---|---|\n| y | z |");
    assert_eq!(
        r.body,
        "#block(breakable: false)[#md2pdf-table((([\\*x\\* \\ a| \\ b], [y]), ([ok], [z]),), table(\n  columns: 2,\n  table.header([a|b \\*x\\*], [ok]),\n  [y], [z],\n))]\n"
    );
}

#[test]
fn table_empty_cell() {
    assert_eq!(
        conv("|  |  |\n|---|---|\n| y | z |").body,
        "#block(breakable: false)[#md2pdf-table((([], [y]), ([], [z]),), table(\n  columns: 2,\n  table.header([], []),\n  [y], [z],\n))]\n"
    );
}

#[test]
fn table_cell_with_inline_markup() {
    let r = conv("| **gras** | [lien](u) |\n|---|---|\n| y | z |");
    assert_eq!(
        r.body,
        "#block(breakable: false)[#md2pdf-table((([#strong[gras];], [y]), ([lien], [z]),), table(\n  columns: 2,\n  table.header([*gras*], [#link(\"u\")[lien]]),\n  [y], [z],\n))]\n"
    );
}

#[test]
fn words_of_a_cell_follow_the_line_breaks_and_the_style() {
    let md = "| A |\n|---|\n| ZZ80-44 pre-fix **bo**ld `a_b c` |";
    let items = html::read(md, true, true).items;
    let start = |(e, _): &Item| matches!(e, Event::Text(t) if t.starts_with("ZZ"));
    let start = items.iter().position(start).unwrap();
    let words: Vec<String> = cell_words(&items[start..])
        .into_iter()
        .map(|w| w.markup)
        .collect();
    // No break between a hyphen and a digit.
    let expected = [
        "ZZ80\\-44",
        "pre-",
        "fix",
        "#strong[bo];ld",
        "#raw(\"a_b\");",
        "#raw(\"c\");",
    ];
    assert_eq!(words, expected);
}

#[test]
fn table_column_count_variants() {
    let one = conv("| x |\n|---|\n| y |");
    assert!(one.body.contains("columns: 1,"));
    let eight = conv("| a | b | c | d | e | f | g | h |\n|---|---|---|---|---|---|---|---|\n| 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 |");
    assert!(eight.body.contains("columns: 8,"));
}

#[test]
fn wide_code_wraps_in_landscape() {
    let long = "x".repeat(100);
    let md = format!("intro\n\n```x\n{long}\n```\n\noutro");
    let expected = format!("intro\n\n#page(flipped: true)[\n```x\n{long}\n```\n]\n\noutro\n");
    assert_eq!(conv_wide(&md, &[true, true]).body, expected);
}

#[test]
fn wide_table_wraps_in_landscape() {
    let long = "c".repeat(100);
    let md = format!("| {long} |\n|---|\n| y |");
    let expected = format!(
        "#page(flipped: true)[\n#block(breakable: false)[#md2pdf-table((([{long}], [y]),), table(\n  columns: 1,\n  table.header([{long}]),\n  [y],\n))]\n]\n"
    );
    assert_eq!(conv_wide(&md, &[true, true]).body, expected);
}

#[test]
fn adjacent_wide_blocks_share_one_landscape_section() {
    let long = "c".repeat(100);
    let md = format!("| {long} |\n|---|\n| y |\n\n```x\n{long}\n```");
    let expected = format!(
        "#page(flipped: true)[\n#block(breakable: false)[#md2pdf-table((([{long}], [y]),), table(\n  columns: 1,\n  table.header([{long}]),\n  [y],\n))]\n\n```x\n{long}\n```\n]\n"
    );
    assert_eq!(conv_wide(&md, &[true, true]).body, expected);
}

#[test]
fn hostile_text_survives_block_and_inline() {
    // `]` must be escaped: it would close a content block or a link.
    let r = conv("crochet ] fermé");
    assert_eq!(r.body, "crochet \\] fermé\n");
}

#[test]
fn strikethrough_renders_strike() {
    let r = conv("un ~barré~ et **gras**");
    assert!(r.body.contains("#strike[barré]"), "body: {}", r.body);
}

#[test]
fn ordered_list_with_start_uses_enum() {
    let r = conv("3. un\n4. deux\n");
    assert!(r.body.contains("#enum(start: 3)"), "body: {}", r.body);
    assert!(
        r.body.contains("un") && r.body.contains("deux"),
        "body: {}",
        r.body
    );
    let r1 = conv("1. un\n2. deux\n");
    assert!(!r1.body.contains("#enum"), "liste 1..2 : {}", r1.body);
    assert!(r1.body.contains("+ "), "body: {}", r1.body);
}

#[test]
fn wide_narrow_wide_switches_twice() {
    let md = format!(
        "```\n{}\n```\n\ntexte\n\n```\n{}\n```\n",
        "y".repeat(100),
        "z".repeat(100)
    );
    let r = conv_wide(&md, &[true, true]);
    assert_eq!(
        r.body.matches("#page(flipped: true)[").count(),
        2,
        "body: {}",
        r.body
    );
    assert!(r.body.trim_end().ends_with(']'), "body: {}", r.body);
}

#[test]
fn trailing_wide_block_is_closed() {
    let md = format!("texte\n\n```\n{}\n```\n", "q".repeat(120));
    let r = conv_wide(&md, &[true, true]);
    assert_eq!(
        r.body.matches("#page(flipped: true)[").count(),
        1,
        "body: {}",
        r.body
    );
    assert!(r.body.trim_end().ends_with(']'), "body: {}", r.body);
}

#[test]
fn table_cell_with_backticks_renders_raw_inline() {
    let r = conv("| `code` | x |\n|---|---|\n| 1 | 2 |\n");
    assert!(r.body.contains("`code`"), "body: {}", r.body);
    assert!(r.body.contains("columns: 2"), "body: {}", r.body);
}

#[test]
fn absolute_image_path_is_referenced() {
    let base = std::env::temp_dir().join("md2pdf-conv-abs-img");
    fs::create_dir_all(&base).unwrap();
    let abs = base.join("abs.png");
    fs::write(&abs, include_bytes!("../../tests/fixtures/1x1.png")).unwrap();
    let opts = ConvertOptions {
        base_dir: PathBuf::from("/nonexistent"),
        access: Access::new(&base),
        ..Default::default()
    };
    let r = convert(&format!("![alt]({})", abs.display()), &opts);
    assert!(r.body.contains("image(\""), "body: {}", r.body);
    assert!(!r.body.contains("missing image"), "body: {}", r.body);
    assert!(r.warnings.is_empty(), "warnings : {:?}", r.warnings);
}

#[test]
fn task_list_with_paragraphs_keeps_its_boxes() {
    assert_eq!(
        conv("- [x] a\n\n- [ ] b").body,
        "- #text(font: \"DejaVu Sans Mono\", size: 1.25em)[☑] a\n- #text(font: \"DejaVu Sans Mono\", size: 1.25em)[☐] b\n"
    );
}

#[test]
fn numbered_list_continues_after_a_code_block() {
    assert_eq!(
        conv("1. un\n\n   ```sh\n   a\n     b\n   ```\n2. deux").body,
        "+ un\n\n  ```sh\n  a\n    b\n  ```\n+ deux\n"
    );
}

#[test]
fn cell_text_after_markup_is_kept() {
    let r = conv("| a |\n|---|\n| **b** c<br>d |");
    assert!(r.body.contains("[*b* c\\\nd]"), "{}", r.body);
    assert!(r.warnings.is_empty());
}

#[test]
fn column_alignment_is_kept() {
    let r = conv("| a | b |\n|:-:|---|\n| 1 | 2 |");
    assert!(r.body.contains("align: (center, auto,)"), "{}", r.body);
}

#[test]
fn heading_follows_its_wide_block() {
    let long = "x".repeat(100);
    let r = conv_wide(&format!("intro\n\n## T\n\n```\n{long}\n```"), &[true]);
    assert!(
        r.body
            .starts_with("intro\n\n#page(flipped: true)[\n== T\n\n```"),
        "{}",
        r.body
    );
}

#[test]
fn landscape_and_page_break_markers() {
    assert_eq!(
        conv("a\n\n<!-- landscape -->\nb\n<!-- /landscape -->\n\nc\n<!-- page-break -->\nd").body,
        "a\n\n#page(flipped: true)[\nb\n]\n\nc\n\n#pagebreak(weak: true)\n\nd\n"
    );
}

#[test]
fn portrait_marker_keeps_a_wide_block_in_portrait() {
    let md = "<!-- portrait -->\n```\nx\n```\n<!-- /portrait -->\n\n```\ny\n```";
    let r = conv_wide(md, &[true, true]);
    assert!(r.body.starts_with("```\nx\n```"), "{}", r.body);
    assert_eq!(r.body.matches("#page(").count(), 1);
}

#[test]
fn unbalanced_markers_warn() {
    assert_eq!(conv("<!-- landscape -->\na").warnings.len(), 1);
    assert_eq!(conv("a\n\n<!-- /landscape -->").warnings.len(), 1);
    assert_eq!(conv("- a\n\n  <!-- landscape -->\n").warnings.len(), 1);
    assert_eq!(conv("::: landscape\na\n:::").warnings.len(), 1);
}

#[test]
fn title_is_taken_from_the_document() {
    let r = titled("# Mon *titre*\n\n## A\n\n### B", None);
    assert_eq!(r.title.as_deref(), Some("Mon titre"));
    assert_eq!(r.body, "= A\n\n== B\n");
}

#[test]
fn what_the_title_loses_is_reported() {
    let md = "\n\n# ![a](data:x) T[^1]\n\n[^1]: Note";
    let opts = ConvertOptions {
        extract_title: true,
        first_line: Some(1),
        ..Default::default()
    };
    assert_eq!(
        convert(md, &opts).warnings,
        [
            "line 3: footnote in the title of the document: not shown",
            "line 3: image in the title of the document: not shown"
        ]
    );
    assert!(conv(md).body.contains("Note"));
    assert!(titled("# T\n\n[^1]: Note", None).warnings.is_empty());
}

#[test]
fn several_top_headings_are_not_a_title() {
    let r = titled("# A\n\n# B", None);
    assert_eq!(r.title, None);
    assert_eq!(r.body, "= A\n\n= B\n");
}

#[test]
fn known_title_is_not_repeated() {
    assert_eq!(titled("# T\n\n## A", Some("T")).body, "= A\n");
    // The title of the metadata replaces the one of the document.
    assert_eq!(titled("# X\n\n## A", Some("T")).body, "= A\n");
}

#[test]
fn html_images_carry_a_width() {
    let base = tempfile::tempdir().unwrap();
    fs::write(
        base.path().join("i.png"),
        include_bytes!("../../tests/fixtures/1x1.png"),
    )
    .unwrap();
    let r = conv_in("<img src=\"i.png\" alt=\"A b\" width=\"50%\">", base.path());
    assert_eq!(
        r.body,
        "#align(center, image(\"i.png\", alt: \"A b\", width: 50%))\n"
    );
    let r = conv_in("un <img src='i.png' width=20 /> icône", base.path());
    assert_eq!(
        r.body,
        "un #box(pdf.artifact(image(\"i.png\", width: 15pt))); icône\n"
    );
    assert!(r.warnings.is_empty());
}

#[test]
fn wide_block_in_manual_landscape_opens_nothing_more() {
    let r = conv_wide(
        "<!-- landscape -->\n```\nx\n```\n<!-- /landscape -->",
        &[true],
    );
    assert_eq!(r.body.matches("#page(").count(), 1);
}

#[test]
fn auto_landscape_can_be_disabled() {
    let opts = ConvertOptions {
        auto_landscape: false,
        ..Default::default()
    };
    let wide = BlockLayout {
        wide: true,
        ..Default::default()
    };
    assert!(!convert_with("```\nx\n```", &opts, &[wide])
        .body
        .contains("#page("));
}

#[test]
fn internal_links_reach_headings() {
    let r = conv("[a](#détails) [b](#1-intro) [c](#intro) [d](#rien)\n\n# 1. Intro\n\n# Détails");
    assert_eq!(
        r.body,
        "#link(<heading-2>)[a] #link(<heading-1>)[b] #link(<heading-1>)[c] d\n\n\
         = 1\\. Intro <heading-1>\n\n= Détails <heading-2>\n"
    );
    assert_eq!(r.warnings.len(), 1);
}

#[test]
fn emphasis_inside_a_word() {
    assert_eq!(conv("**gras**partiel").body, "#strong[gras]partiel\n");
}

#[test]
fn text_after_a_call_is_not_code() {
    assert_eq!(conv("[a](u)(b)").body, "#link(\"u\")[a];(b)\n");
}

#[test]
fn bare_url_is_a_link() {
    assert_eq!(
        conv("Voir (https://a.fr/b_c).").body,
        "Voir (#link(\"https://a.fr/b_c\")[https:\\//a.fr/b\\_c]).\n"
    );
}

#[test]
fn html_comments_are_dropped() {
    let r = conv("a\n\n<!-- note -->\n\nb");
    assert_eq!(r.body, "a\n\nb\n");
    assert!(r.warnings.is_empty());
}
