//! Tables.

use super::*;

impl<'e> TypstWriter<'_, 'e> {
    /// Table to Typst table. Consumes up to its end.
    pub(super) fn table(&mut self, it: &mut Events<'e>, alignments: &[Alignment]) {
        let line = self.line;
        let mut rows: Vec<Row> = Vec::new();
        let mut depth = 0;
        let outer = self.anchors.replace(String::new());
        self.tables += 1;
        loop {
            match it.next() {
                Some(Event::Start(Tag::Row { header })) => {
                    depth += 1;
                    rows.push(Row {
                        header,
                        line: it.line,
                        cells: Vec::new(),
                    });
                }
                Some(Event::Start(Tag::Cell(cell))) => {
                    let words = cell_words(it.content());
                    let markup = self.apart(|w| w.blocks(it));
                    if let Some(row) = rows.last_mut() {
                        row.cells.push(Cell {
                            markup,
                            words,
                            place: cell,
                            x: 0,
                        });
                    }
                }
                Some(Event::Start(_)) => {
                    let caption = self.apart(|w| w.blocks(it));
                    self.table_caption = Some(caption);
                }
                Some(Event::End) if depth > 0 => depth -= 1,
                Some(Event::End) | None => break,
                Some(_) => {}
            }
        }
        self.tables -= 1;
        let anchors = std::mem::replace(&mut self.anchors, outer);
        self.add_anchors(anchors);
        self.line = line;
        let caption = self.table_caption.take();
        let grid = match Grid::new(rows) {
            Ok(grid) => grid,
            // Not a real table: one block for each cell.
            Err(cells) => {
                if !cells.is_empty() {
                    self.warn(
                        "table with too many columns or empty cells: its cells are shown as \
                         paragraphs"
                            .to_string(),
                    );
                }
                self.orient(false);
                for markup in caption.into_iter().chain(cells) {
                    self.sep();
                    self.out.push_str(&markup);
                    self.pending_sep = true;
                }
                return;
            }
        };
        let table = grid.table_call(alignments);
        // Without a caption, a table in a cell is laid out by Typst alone, like
        // one with merged cells.
        let nested = self.tables > 0;
        let (table, layout) = if nested {
            (table, BlockLayout::default())
        } else {
            let words = grid.words();
            let layout = self.measure(format!("table-probe({words}, {table})"));
            if grid.merged {
                (table, layout)
            } else {
                (format!("md2pdf-table({words}, {table})"), layout)
            }
        };
        self.orient(layout.wide);

        let landscape = self.landscape_open || matches!(self.zone, Some((Zone::Landscape, _)));
        let breakable = if landscape {
            layout.tall_landscape
        } else {
            layout.tall
        };
        self.sep();
        if caption.is_none() {
            // No number, even if something in the cells has one.
            self.opened.clear();
        }
        self.out.push_str(&match caption {
            None => format!("#block(breakable: {breakable})[#{table}]"),
            Some(caption) => format!(
                "#[\n#show figure: set block(breakable: {breakable})\n#figure(block({table}), \
                 kind: table, caption: [{caption}])\n]"
            ),
        });
        self.pending_sep = true;
    }
}

/// Table row.
pub(super) struct Row {
    pub(super) header: bool,
    pub(super) line: usize,
    pub(super) cells: Vec<Cell>,
}

/// Table cell.
#[derive(Default)]
pub(super) struct Cell {
    pub(super) markup: String,
    pub(super) words: Vec<Word>,
    /// Attributes: alignment, columns and rows that it takes.
    pub(super) place: html::Cell,
    /// First column.
    pub(super) x: usize,
}

/// Table where each cell has its place: Typst refuses cells that overlap or
/// leave the table.
pub(super) struct Grid {
    pub(super) rows: Vec<Row>,
    /// Number of rows in the header.
    pub(super) header: usize,
    pub(super) columns: usize,
    /// Some cells take several rows or columns.
    pub(super) merged: bool,
}

impl Grid {
    /// Gives the markup of the cells back when they do not make a table, or a
    /// table that is almost empty.
    pub(super) fn new(mut rows: Vec<Row>) -> Result<Self, Vec<String>> {
        pub(super) const MAX_SPAN: usize = 1000;
        pub(super) const MAX_EMPTY: usize = 20_000;
        /// Typst needs seconds, then gigabytes, for the tables with more columns.
        const MAX_COLUMNS: usize = 500;
        rows.retain(|row| !row.cells.is_empty());
        let count = rows.iter().take_while(|row| row.header).count();
        let all_headers = |row: &Row| row.cells.iter().all(|cell| cell.place.header);
        let header = if count > 0 {
            count
        } else {
            usize::from(rows.first().is_some_and(all_headers))
        };
        // First free row of each column, as in a browser.
        let mut free: Vec<usize> = Vec::new();
        let mut merged = false;
        let mut too_wide = false;
        let total = rows.len();
        for (y, row) in rows.iter_mut().enumerate() {
            let last_row = if y < header { header } else { total };
            let mut x = 0;
            for cell in &mut row.cells {
                while free.get(x).is_some_and(|f| *f > y) {
                    x += 1;
                }
                let columns = cell.place.columns.clamp(1, MAX_SPAN);
                let columns = (0..columns)
                    .take_while(|i| free.get(x + i).is_none_or(|f| *f <= y))
                    .count();
                // Zero is for all the rows that follow.
                let rows = match cell.place.rows {
                    0 => last_row - y,
                    n => n.min(last_row - y),
                };
                free.resize(free.len().max(x + columns), 0);
                free[x..x + columns].fill(y + rows);
                (cell.x, cell.place.columns, cell.place.rows) = (x, columns, rows);
                merged |= columns > 1 || rows > 1;
                x += columns;
            }
            // Each row reads the columns again.
            if free.len() > MAX_EMPTY {
                too_wide = true;
                break;
            }
        }
        // A column where no cell starts is only there because of a wrong
        // `colspan`.
        let mut starts = vec![0; free.len() + 1];
        for cell in rows.iter().flat_map(|row| &row.cells) {
            starts[cell.x + 1] = 1;
        }
        for x in 1..starts.len() {
            starts[x] += starts[x - 1];
        }
        let columns: usize = starts[free.len()];
        let cells: usize = rows.iter().map(|row| row.cells.len()).sum();
        too_wide |= columns > MAX_COLUMNS;
        if too_wide || columns == 0 || columns.saturating_mul(rows.len()) > MAX_EMPTY + 4 * cells {
            let cells = rows.into_iter().flat_map(|row| row.cells);
            return Err(cells.map(|cell| cell.markup).collect());
        }
        // Empty cells fill the rows that are too short.
        let mut free = vec![0; columns];
        for (y, row) in rows.iter_mut().enumerate() {
            let mut cells = std::mem::take(&mut row.cells).into_iter().peekable();
            let mut x = 0;
            while x < columns {
                if free[x] > y {
                    x += 1;
                    continue;
                }
                let next = cells.next_if(|cell| starts[cell.x] == x);
                let mut cell = next.unwrap_or_else(|| Cell {
                    place: html::Cell {
                        columns: 1,
                        rows: 1,
                        ..Default::default()
                    },
                    x: usize::MAX,
                    ..Default::default()
                });
                if cell.x != usize::MAX {
                    cell.place.columns = starts[cell.x + cell.place.columns] - x;
                }
                cell.x = x;
                free[x..x + cell.place.columns].fill(y + cell.place.rows);
                x += cell.place.columns;
                row.cells.push(cell);
            }
        }
        Ok(Self {
            rows,
            header,
            columns,
            merged,
        })
    }

    /// Longest words of each column, in the header (bold) and in the body, as a
    /// Typst array. Their real width depends on the font, so several are kept.
    pub(super) fn words(&self) -> String {
        pub(super) const MAX: usize = 20;
        let mut columns: Vec<[Vec<&Word>; 2]> = vec![Default::default(); self.columns];
        for (y, row) in self.rows.iter().enumerate() {
            for cell in row.cells.iter().filter(|cell| cell.place.columns == 1) {
                columns[cell.x][usize::from(y >= self.header)].extend(&cell.words);
            }
        }
        let longest = |words: &mut Vec<&Word>| -> String {
            words.sort_by(|a, b| (b.chars, &a.markup).cmp(&(a.chars, &b.markup)));
            words.dedup();
            let min = words.first().map_or(0, |w| w.chars / 2);
            let words = words.iter().take(MAX).filter(|w| w.chars >= min);
            let words: Vec<&str> = words.map(|w| w.markup.as_str()).collect();
            words.join(" \\ ")
        };
        let columns: Vec<String> = columns
            .iter_mut()
            .map(|[head, body]| format!("([{}], [{}])", longest(head), longest(body)))
            .collect();
        format!("({},)", columns.join(", "))
    }

    /// Full `table(...)` call.
    pub(super) fn table_call(&self, alignments: &[Alignment]) -> String {
        let mut out = format!("table(\n  columns: {},\n", self.columns);
        if alignments.iter().any(|a| *a != Alignment::None) {
            let names: Vec<&str> = alignments
                .iter()
                .map(|a| match a {
                    Alignment::None => "auto",
                    Alignment::Left => "left",
                    Alignment::Center => "center",
                    Alignment::Right => "right",
                })
                .collect();
            out.push_str(&format!("  align: ({},),\n", names.join(", ")));
        }
        for (y, row) in self.rows.iter().enumerate() {
            let mark = format!("{MARK}{}{MARK}", row.line);
            let cells = row.cells.iter().map(|c| self.cell_call(c, y));
            let cells = cells.collect::<Vec<_>>().join(", ");
            let first = if y == 0 && self.header > 0 {
                "table.header("
            } else {
                ""
            };
            let last = if y + 1 == self.header { ")" } else { "" };
            // A row can only hold cells of the rows above.
            let comma = if cells.is_empty() && last.is_empty() {
                ""
            } else {
                ","
            };
            out.push_str(&format!("  {mark}{first}{cells}{last}{comma}\n"));
        }
        out.push(')');
        out
    }

    pub(super) fn cell_call(&self, cell: &Cell, y: usize) -> String {
        let place = &cell.place;
        let mut args: Vec<String> = Vec::new();
        if place.columns > 1 {
            args.push(format!("colspan: {}", place.columns));
        }
        if place.rows > 1 {
            args.push(format!("rowspan: {}", place.rows));
        }
        if let Some(align) = place.align {
            args.push(format!("align: {align}"));
        }
        let content = if place.header && y >= self.header {
            format!("[#strong[{}]]", cell.markup)
        } else if y == 0 && self.header == 0 && !cell.markup.is_empty() {
            // The styles write the first row in bold.
            format!("[#text(weight: \"regular\")[{}]]", cell.markup)
        } else {
            format!("[{}]", cell.markup)
        };
        if args.is_empty() {
            content
        } else {
            format!("table.cell({}){content}", args.join(", "))
        }
    }
}

/// Part of a cell that stays on one line.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Word {
    /// Typst markup, with the style of the text: bold and code are wider.
    pub(super) markup: String,
    pub(super) chars: usize,
}

/// Words of a cell, cut where Typst can break a line.
pub(super) fn cell_words(items: &[Item]) -> Vec<Word> {
    // Text and its style, in pieces: (text, bold, italic, code).
    let mut pieces: Vec<(Cow<str>, bool, bool, bool)> = Vec::new();
    // Open elements: whether each one changes the style.
    let mut open: Vec<[usize; 3]> = Vec::new();
    let mut style = [0usize; 3];
    for (at, (event, _)) in items.iter().enumerate() {
        let [bold, italic, code] = style.map(|n| n > 0);
        match event {
            Event::Start(tag) => {
                if matches!(tag, Tag::Link(url) if url.starts_with('#')) && {
                    let content = &items[at + 1..];
                    is_blank(&content[..end_of(content).unwrap_or(0)])
                } {
                    // About the width of the reference that this link shows.
                    pieces.push(("Equation\u{a0}00".into(), true, italic, false));
                }
                let change = [
                    matches!(tag, Tag::Strong | Tag::Heading { .. }),
                    matches!(tag, Tag::Emphasis),
                    matches!(tag, Tag::CodeBlock(_)),
                ]
                .map(usize::from);
                style = std::array::from_fn(|i| style[i] + change[i]);
                open.push(change);
                if !tag.is_inline() {
                    pieces.push(("\n".into(), false, false, false));
                }
            }
            Event::End => {
                let change = open.pop().unwrap_or_default();
                style = std::array::from_fn(|i| style[i] - change[i]);
            }
            Event::Text(t) => pieces.push((Cow::Borrowed(t), bold, italic, code)),
            Event::Cite(citation) => {
                pieces.push((Cow::Borrowed(&*citation.source), bold, italic, false));
            }
            Event::Code(t) => pieces.push((Cow::Borrowed(t), bold, italic, true)),
            Event::Math { latex, .. } => {
                pieces.push((formula_text(latex).into(), false, false, false));
            }
            Event::HardBreak => pieces.push(("\n".into(), false, false, false)),
            Event::SoftBreak => pieces.push((" ".into(), false, false, false)),
            _ => {}
        }
    }
    let text: String = pieces.iter().map(|p| p.0.as_ref()).collect();
    let segmenter = LineSegmenter::new_for_non_complex_scripts(Default::default());
    let mut words = Vec::new();
    let mut start = 0;
    // First piece of the word, and its place in the text.
    let (mut first, mut first_offset) = (0, 0);
    for end in segmenter.segment_str(&text).filter(|end| *end > 0) {
        let end_of_word = start + text[start..end].trim_end().len();
        let mut markup = String::new();
        while first < pieces.len() && first_offset + pieces[first].0.len() <= start {
            first_offset += pieces[first].0.len();
            first += 1;
        }
        let mut offset = first_offset;
        for (piece, bold, italic, code) in &pieces[first..] {
            if offset >= end_of_word {
                break;
            }
            let from = start.max(offset);
            let to = end_of_word.min(offset + piece.len());
            if from < to {
                let part = &piece[from - offset..to - offset];
                let mut part = if *code {
                    raw_call(part)
                } else {
                    escape_text(part)
                };
                if *italic {
                    part = format!("#emph[{part}];");
                }
                if *bold {
                    part = format!("#strong[{part}];");
                }
                markup.push_str(&part);
            }
            offset += piece.len();
        }
        if !markup.is_empty() {
            words.push(Word {
                markup,
                chars: text[start..end_of_word].chars().count(),
            });
        }
        start = end;
    }
    words
}

/// Caption: a `Table: …` or `Figure: …` paragraph right before the element.
pub(super) fn caption_of<'e>(name: &str, items: &[Item<'e>]) -> Option<Vec<Item<'e>>> {
    let Some((Event::Text(first), line)) = items.first() else {
        return None;
    };
    let rest = first.strip_prefix(name)?.trim_start().strip_prefix(':')?;
    let mut caption = vec![(Event::Text(rest.trim_start().to_string().into()), *line)];
    caption.extend_from_slice(&items[1..]);
    Some(caption)
}

/// Text about as wide as a formula, in one word: a command is one symbol.
fn formula_text(latex: &str) -> String {
    let mut out = String::new();
    let mut chars = latex.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                while chars.next_if(char::is_ascii_alphabetic).is_some() {}
                out.push('x');
            }
            c if c.is_alphanumeric() => out.push(c),
            '{' | '}' | '^' | '_' | '&' => {}
            c if c.is_whitespace() => {}
            _ => out.push('x'),
        }
    }
    out
}
