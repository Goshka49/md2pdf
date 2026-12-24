//! Typst source of the document being converted, from one compilation to the next.
//!
//! Typst keeps the layout of each element in a cache, under the place of the
//! element in the source. A new source changes all the places. An edited one only
//! changes those near the edit: the rest is not laid out again.

use std::cell::RefCell;

use typst::syntax::{FileId, Source};

/// What a source is made for.
#[derive(Clone, Copy, PartialEq)]
pub enum Use {
    /// Blocks measured without their document.
    Blocks,
    /// The document, followed by probes.
    Probes,
    /// The document as it is in the PDF.
    Final,
}

/// Sources of the last conversion: the blocks, and the document.
type Last = [Option<(Source, Use)>; 2];

thread_local! {
    static LAST: RefCell<Last> = const { RefCell::new([None, None]) };
}

/// Source with this text, made from the last one of the same kind.
pub fn open(id: FileId, text: &str, goal: Use) -> Source {
    LAST.with_borrow_mut(|last| {
        let last = &mut last[usize::from(goal != Use::Blocks)];
        let source = match last {
            Some((source, _)) => edit(source, text),
            None => Source::new(id, text.to_string()),
        };
        // The probes are at the end. The next conversion starts from the source
        // that has them: only the lines that the user changes are then different.
        if goal != Use::Final || !matches!(last, Some((_, Use::Probes))) {
            *last = Some((source.clone(), goal));
        }
        source
    })
}

/// Forgets the last sources.
pub fn forget() {
    LAST.take();
}

/// The same source with another text.
fn edit(source: &Source, text: &str) -> Source {
    let mut edited = source.clone();
    let changed = edited.replace(text);
    // An edit does not always read a syntax error as a new source does.
    if edited.root().diagnosis().errors {
        return Source::new(source.id(), text.to_string());
    }
    // What Typst remembers is then of little use: two documents in the memory are
    // more than the time is worth.
    if changed.len() > text.len() / 2 {
        typst::comemo::evict(0);
    }
    edited
}

#[cfg(test)]
mod tests {
    use super::*;
    use typst::syntax::{parse, LinkedNode, Side, Span};

    fn id() -> FileId {
        Source::detached("").id()
    }

    /// Place of the element that starts with `text`.
    fn place(source: &Source, text: &str) -> Span {
        let at = source.text().find(text).unwrap();
        let root = LinkedNode::new(source.root());
        root.leaf_at(at, Side::After).unwrap().span()
    }

    #[test]
    fn an_edited_source_reads_as_a_new_one() {
        // Pieces of Typst, some of them wrong alone, in any order.
        const PIECES: &[&str] = &[
            "text",
            "= Title <a>",
            "",
            "#page(flipped: true)[",
            "]",
            "[",
            "- item",
            "  more",
            "```rust\nfn a() {\n```",
            "```",
            "#let a = (",
            ")",
            "$ x",
            "$",
            "/*",
            "*/",
            "// note ]",
            "*bold",
            "#{",
            "}",
            "\\[ é\u{2028}",
            "#block(breakable: false)[#table(columns: 2,\n  [a], [b],\n)]",
            "#f(\"[\")",
            "\"",
        ];
        let mut state = 1u32;
        let mut random = |max: usize| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (state >> 16) as usize % max
        };
        for _ in 0..2_000 {
            let mut lines: Vec<&str> = (0..20).map(|_| PIECES[random(PIECES.len())]).collect();
            let mut source = Source::new(id(), lines.join("\n"));
            for _ in 0..3 {
                let at = random(lines.len());
                lines[at] = PIECES[random(PIECES.len())];
                let text = lines.join("\n");
                source = edit(&source, &text);
                assert_eq!(source.text(), text);
                assert!(source.root().spanless_eq(&parse(&text)), "{text}");
            }
        }
    }

    #[test]
    fn what_has_not_changed_keeps_its_place() {
        let paragraphs =
            |from, to| -> String { (from..to).map(|n| format!("Paragraph {n}\n\n")).collect() };
        let old = Source::new(id(), paragraphs(0, 40));
        let new = format!("{}New\n\n{}", paragraphs(0, 20), paragraphs(20, 40));
        let edited = edit(&old, &new);
        for text in ["Paragraph 3\n", "Paragraph 35\n"] {
            assert_eq!(place(&old, text), place(&edited, text), "{text}");
        }
    }

    #[test]
    fn a_conversion_starts_from_the_source_with_probes() {
        let last = || LAST.with_borrow(|last| last[1].as_ref().unwrap().0.text().to_string());
        for text in ["a", "b"] {
            let probed = format!("{text}\nprobe\n");
            assert_eq!(open(id(), &probed, Use::Probes).text(), probed);
            assert_eq!(open(id(), text, Use::Final).text(), text);
            open(id(), "block", Use::Blocks);
            assert_eq!(last(), probed);
        }
        // Without probes, the last source is the one that counts.
        forget();
        for text in ["a", "b"] {
            open(id(), text, Use::Final);
            assert_eq!(last(), text);
        }
    }
}
