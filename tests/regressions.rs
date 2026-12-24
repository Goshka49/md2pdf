//! Regressions: blocks in list items, footnotes and quotes with wide blocks,
//! repeated references.

use md2pdf::convert::{convert, ConvertOptions, ConvertResult};

fn opts() -> ConvertOptions {
    ConvertOptions {
        base_dir: std::env::temp_dir(),
        ..Default::default()
    }
}

fn conv(md: &str) -> ConvertResult {
    convert(md, &opts())
}

/// Converts in a thread, to detect an infinite loop.
fn convert_with_timeout(md: &str) -> Result<ConvertResult, &'static str> {
    let (tx, rx) = std::sync::mpsc::channel();
    let md = md.to_string();
    std::thread::spawn(move || {
        let _ = tx.send(conv(&md));
    });
    rx.recv_timeout(std::time::Duration::from_secs(5))
        .map_err(|_| "conversion is stuck (likely an infinite loop)")
}

#[test]
fn item_with_code_block_does_not_hang() {
    let md = "- item\n\n    ```rust\n    let x = 1;\n    ```\n";
    let result = convert_with_timeout(md).expect("stuck: item with a code block");
    assert!(
        result.body.contains("```rust"),
        "code missing from the body"
    );
}

#[test]
fn item_with_heading_quote_and_table_does_not_hang() {
    let md = "\
- a heading

    # Subheading

- a quote

    > quoted text

- a table

    | a | b |
    | --- | --- |
    | 1 | 2 |
";
    let result = convert_with_timeout(md).expect("stuck: item with a block");
    assert!(result.body.contains("Subheading"));
    assert!(result.body.contains("quoted text"));
    assert!(result.body.contains("columns: 2"));
}

#[test]
fn item_two_paragraphs_are_separated() {
    let result = conv("- first\n\n  second\n");
    assert!(
        !result.body.contains("firstsecond"),
        "merged paragraphs: {}",
        result.body
    );
    assert!(result.body.contains("first"));
    assert!(result.body.contains("second"));
    assert!(
        result.body.contains("\n\n") || result.body.contains("#super"),
        "paragraphs not separated: {}",
        result.body
    );
}

#[test]
fn footnote_with_wide_block_does_not_leave_open_landscape() {
    let md = format!(
        "# T\n\n[^n]\n\n[^n]:\n\n        ```\n        {}\n        ```\n",
        "y".repeat(100)
    );
    let result = conv(&md);
    assert!(
        !result.body.contains("#page(flipped: true)["),
        "landscape section left open in the footnote: {}",
        result.body
    );
}

#[test]
fn footnote_reference_twice_defines_once() {
    let md = "# T\n\nOne[^1] and two[^1].\n\n[^1]: The note.\n";
    let result = conv(md);
    assert_eq!(
        result.body.matches("#footnote[").count(),
        1,
        "duplicated note: {}",
        result.body
    );
    assert!(
        result.body.contains("query(<footnote-1>)"),
        "missing note reference: {}",
        result.body
    );
}

#[test]
fn quote_with_wide_block_does_not_open_landscape() {
    let md = format!(
        "# T\n\n> quote\n>\n>     ```\n>     {}\n>     ```\n",
        "z".repeat(100)
    );
    let result = conv(&md);
    assert!(
        !result.body.contains("#page(flipped: true)["),
        "#page inside #quote: {}",
        result.body
    );
}
