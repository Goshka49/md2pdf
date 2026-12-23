//! Régression : cas signalés par la revue finale (blocs dans les items de liste,
//! footnotes/citations avec blocs larges, références multiples, #include).

use md2pdf::convert::{convert, ConvertOptions, ConvertResult};

fn opts() -> ConvertOptions {
    ConvertOptions {
        landscape_threshold: 90,
        base_dir: std::env::temp_dir(),
        ..Default::default()
    }
}

fn conv(md: &str) -> ConvertResult {
    convert(md, &opts())
}

/// Convertit dans un thread pour détecter un éventuel blocage (boucle infinie).
fn convert_with_timeout(md: &str) -> Result<ConvertResult, &'static str> {
    let (tx, rx) = std::sync::mpsc::channel();
    let md = md.to_string();
    std::thread::spawn(move || {
        let _ = tx.send(conv(&md));
    });
    rx.recv_timeout(std::time::Duration::from_secs(5))
        .map_err(|_| "conversion bloquée (boucle infinie probable)")
}

#[test]
fn item_with_code_block_does_not_hang() {
    let md = "- item\n\n    ```rust\n    let x = 1;\n    ```\n";
    let result = convert_with_timeout(md).expect("conversion bloquée : item avec bloc de code");
    assert!(result.body.contains("```rust"), "code absent du corps");
}

#[test]
fn item_with_heading_quote_and_table_does_not_hang() {
    let md = "\
- un titre

    # Sous-titre

- une citation

    > du texte cité

- un tableau

    | a | b |
    | --- | --- |
    | 1 | 2 |
";
    let result = convert_with_timeout(md).expect("conversion bloquée : item avec bloc");
    assert!(result.body.contains("Sous-titre"));
    assert!(result.body.contains("du texte cité"));
    assert!(result.body.contains("columns: 2"));
}

#[test]
fn item_two_paragraphs_are_separated() {
    let result = conv("- premier\n\n  deuxième\n");
    assert!(
        !result.body.contains("premierdeuxième"),
        "paragraphes collés : {}",
        result.body
    );
    assert!(result.body.contains("premier"));
    assert!(result.body.contains("deuxième"));
    assert!(
        result.body.contains("\n\n") || result.body.contains("#super"),
        "absence de séparation entre paragraphes : {}",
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
        "section paysage non fermée dans la footnote : {}",
        result.body
    );
}

#[test]
fn footnote_reference_twice_defines_once() {
    let md = "# T\n\nUn[^1] et deux[^1].\n\n[^1]: La note.\n";
    let result = conv(md);
    assert_eq!(
        result.body.matches("#footnote[").count(),
        1,
        "note dupliquée : {}",
        result.body
    );
    assert!(
        result.body.contains("#super["),
        "renvoi de note absent : {}",
        result.body
    );
}

#[test]
fn quote_with_wide_block_does_not_open_landscape() {
    let md = format!(
        "# T\n\n> citation\n>\n>     ```\n>     {}\n>     ```\n",
        "z".repeat(100)
    );
    let result = conv(&md);
    assert!(
        !result.body.contains("#page(flipped: true)["),
        "#page dans #quote : {}",
        result.body
    );
}
