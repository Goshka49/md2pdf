//! Bullets and numbers of the lists of the model, and the `lists` setting that
//! gives them to the documents.

use std::collections::HashMap;
use std::hash::Hash;
use std::str::FromStr;

use typst::model::NumberingPattern;

use super::model::TextStyle;
use super::write::{pt, quoted};
use super::xml::clean;
use crate::lists::{levels, BULLETS};

/// Levels of a list, in Word as in LibreOffice (which has a tenth one).
pub const MAX_LEVELS: usize = 9;

/// Longest bullet, in characters. Longer ones are texts.
const MAX_BULLET: usize = 8;

/// Longest indent, in points. More than that is a damaged value.
const MAX_INDENT: f64 = 300.0;

/// What starts an item.
#[derive(Debug, Clone, PartialEq)]
pub enum Mark {
    Bullet(String),
    /// Typst pattern of the number, with the ones of the parent levels or not.
    Number {
        pattern: String,
        full: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Level {
    pub mark: Mark,
    /// Look of the bullet or number.
    pub text: TextStyle,
    /// From the margin to the text.
    pub left: f64,
    /// From the bullet or number to the text.
    pub hanging: f64,
}

/// List of the model. It has at least one level.
#[derive(Debug, Clone, PartialEq)]
pub struct List {
    pub levels: Vec<Level>,
    /// Space between two items, more than between two lines.
    pub spacing: Option<f64>,
}

impl List {
    pub fn is_bullets(&self) -> bool {
        matches!(self.levels.first().map(|l| &l.mark), Some(Mark::Bullet(_)))
    }
}

/// Chooses the bullets and the numbers of the template: those of the usual
/// styles, or else those of the longest lists of the model.
pub struct Choice<K> {
    /// Definition of a list, and its number of items.
    used: Vec<(K, usize)>,
    /// Place of each definition in `used`.
    places: HashMap<K, usize>,
}

/// Lists told apart in one model. Real ones have less than a hundred.
const MAX_USED: usize = 1000;

impl<K> Default for Choice<K> {
    fn default() -> Self {
        Choice {
            used: Vec::new(),
            places: HashMap::new(),
        }
    }
}

impl<K: Clone + Eq + Hash> Choice<K> {
    /// Counts items of the text.
    pub fn count(&mut self, key: K, items: usize) {
        match self.places.get(&key) {
            Some(place) => self.used[*place].1 += items,
            None if self.used.len() == MAX_USED => {}
            None => {
                self.places.insert(key.clone(), self.used.len());
                self.used.push((key, items));
            }
        }
    }

    /// The bullets, then the numbers. `styled` are the lists of the styles.
    pub fn finish(
        &self,
        styled: [Option<List>; 2],
        mut read: impl FnMut(&K) -> Option<List>,
    ) -> [Option<List>; 2] {
        let mut found = [None, None];
        for list in styled.into_iter().flatten() {
            let place = &mut found[usize::from(!list.is_bullets())];
            place.get_or_insert(list);
        }
        let mut used: Vec<&(K, usize)> = self.used.iter().collect();
        // The first one of the text comes first among equals.
        used.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        for (key, _) in used {
            if found.iter().all(Option::is_some) {
                break;
            }
            let Some(list) = read(key) else { continue };
            let place = &mut found[usize::from(!list.is_bullets())];
            place.get_or_insert(list);
        }
        found
    }
}

/// Unicode text of a bullet. `font` tells what the characters of the fonts of
/// symbols show: they have no meaning of their own.
pub fn bullet(text: &str, font: Option<&str>) -> String {
    let font = font.unwrap_or("").to_lowercase();
    let text: String = clean(text)
        .trim()
        .chars()
        .take(MAX_BULLET)
        .map(|c| symbol(c, &font))
        .collect();
    text.trim().to_string()
}

fn symbol(c: char, font: &str) -> char {
    let code = u32::from(c);
    let symbols = ["symbol", "wingdings", "webdings"];
    let named = symbols.iter().any(|name| font.contains(name));
    let code = match code {
        0xF020..=0xF0FF => code - 0xF000,
        // LibreOffice writes real characters with its font OpenSymbol.
        0x21..=0xFF if named && font != "opensymbol" => code,
        // Another character of a private font.
        0xE000..=0xF8FF => return '•',
        // Word draws the hollow bullet of its lists with this letter.
        0x6F if font.contains("courier") => return '◦',
        _ => return c,
    };
    let known: &[(u32, char)] = if font.contains("wingdings 2") {
        &[
            (0x4F, '✗'),
            (0x50, '✓'),
            (0x52, '☑'),
            (0x53, '☒'),
            (0x97, '●'),
            (0xA2, '■'),
            (0xA3, '□'),
        ]
    } else if font.contains("wingdings 3") {
        &[
            (0x22, '→'),
            (0x70, '▲'),
            (0x71, '▼'),
            (0x74, '◀'),
            (0x75, '▶'),
            (0x7D, '▶'),
            (0x84, '▶'),
        ]
    } else if font.contains("wingdings") {
        &[
            (0x46, '☞'),
            (0x6C, '●'),
            (0x6D, '○'),
            (0x6E, '■'),
            (0x6F, '□'),
            (0x70, '□'),
            (0x71, '❑'),
            (0x72, '❒'),
            (0x73, '⬧'),
            (0x74, '⧫'),
            (0x75, '◆'),
            (0x76, '❖'),
            (0x77, '◆'),
            (0x9E, '·'),
            (0x9F, '•'),
            (0xA1, '○'),
            (0xA7, '▪'),
            (0xA8, '□'),
            (0xAB, '★'),
            (0xD8, '➢'),
            (0xDC, '➲'),
            (0xE0, '→'),
            (0xE8, '➔'),
            (0xF0, '⇨'),
            (0xFB, '✗'),
            (0xFC, '✓'),
            (0xFD, '☒'),
            (0xFE, '☑'),
        ]
    } else if font.contains("webdings") {
        &[
            (0x34, '▶'),
            (0x61, '✓'),
            (0x63, '□'),
            (0x67, '■'),
            (0x6E, '●'),
        ]
    } else {
        &[
            (0x2A, '∗'),
            (0x2B, '+'),
            (0x2D, '−'),
            (0x3E, '>'),
            (0xA7, '♣'),
            (0xA8, '♦'),
            (0xA9, '♥'),
            (0xAA, '♠'),
            (0xAE, '→'),
            (0xB0, '°'),
            (0xB7, '•'),
            (0xD7, '⋅'),
            (0xDE, '⇒'),
            (0xE0, '◊'),
        ]
    };
    let found = known.iter().find(|(from, _)| *from == code);
    found.map_or('•', |(_, to)| *to)
}

/// Typst pattern of a number, written in the model as `text` where `%1` to `%9`
/// are the numbers of the levels. `counter` gives the ones of a level, such as
/// `a`.
pub fn number(text: &str, level: usize, counter: impl Fn(usize) -> &'static str) -> Mark {
    let text = clean(text);
    let own = format!("%{}", level + 1);
    let used = (0..level).filter(|i| text.contains(&format!("%{}", i + 1)));
    let full = used.count() > 0;
    let mut pattern = text.trim().chars().take(100).collect::<String>();
    let plain: String = pattern.chars().filter(|c| !c.is_ascii_digit()).collect();
    for i in 0..=level {
        pattern = pattern.replace(&format!("%{}", i + 1), counter(i));
    }
    // Some letters around the numbers would be read as numbers.
    let read = NumberingPattern::from_str(&pattern);
    let expected = if full { level + 1 } else { 1 };
    let same = read.is_ok_and(|p| p.pieces() == expected)
        && NumberingPattern::from_str(&plain).is_err()
        && (full || levels(&pattern) == [pattern.as_str()]);
    if !text.contains(&own) || !same {
        pattern = format!("{}.", counter(level));
        return Mark::Number {
            pattern,
            full: false,
        };
    }
    Mark::Number { pattern, full }
}

/// Counter of Typst for the name that Word gives to it.
pub fn word_counter(format: &str) -> &'static str {
    match format {
        "upperRoman" => "I",
        "lowerRoman" => "i",
        "upperLetter" => "A",
        "lowerLetter" => "a",
        _ => "1",
    }
}

/// First values, up to where they start again.
fn cycle(values: &[String]) -> &[String] {
    let again = |n: &usize| (*n..values.len()).all(|i| values[i] == values[i - n]);
    let period = (1..values.len()).find(again).unwrap_or(values.len());
    // The last levels, which are hardly used, are often all the same.
    let last = values.last();
    let same = values.iter().rev().take_while(|v| Some(*v) == last).count();
    let kept = (values.len() + 1).saturating_sub(same).max(4);
    &values[..period.min(kept)]
}

/// Lines of the `lists` setting, without those that change nothing. `None` when
/// the model has no list. `text` is the look of the text.
pub fn setting(lists: [&Option<List>; 2], text: &TextStyle) -> Option<String> {
    let [bullets, numbers] = lists.map(Option::as_ref);
    let main = bullets.or(numbers)?;
    let mut out = String::new();
    let mut line = |key: &str, value: String| {
        out.push_str(&format!("  {key}: {value}\n"));
    };

    if let Some(list) = bullets {
        let marks: Vec<String> = (list.levels.iter())
            .map_while(|level| match &level.mark {
                Mark::Bullet(text) => Some(text.clone()),
                Mark::Number { .. } => None,
            })
            .collect();
        let marks = cycle(&marks);
        if marks != BULLETS {
            let marks: Vec<String> = marks.iter().map(|m| quoted(m)).collect();
            line("bullets", format!("[{}]", marks.join(", ")));
        }
    }
    if let Some(list) = numbers {
        let marks: Vec<(&String, bool)> = (list.levels.iter())
            .map_while(|level| match &level.mark {
                Mark::Number { pattern, full } => Some((pattern, *full)),
                Mark::Bullet(_) => None,
            })
            .collect();
        // The second level tells whether the numbers are joined.
        match marks.get(1) {
            Some((pattern, true)) => {
                line("numbering", quoted(pattern));
                line("full-numbering", "true".to_string());
            }
            _ => {
                let marks = marks.iter().take_while(|(_, full)| !full);
                let marks: Vec<String> = marks.map(|(p, _)| p.to_string()).collect();
                let marks = cycle(&marks);
                if marks != ["1."] {
                    line("numbering", quoted(&together(marks)));
                }
            }
        }
    }

    let first = &main.levels[0];
    if first.text.color.is_some() && first.text.color != text.color {
        let color = first.text.color.as_deref().unwrap_or_default();
        line("color", quoted(color));
    }
    if first
        .text
        .bold
        .is_some_and(|b| b != (text.bold == Some(true)))
    {
        line("bold", (first.text.bold == Some(true)).to_string());
    }
    let fits = |value: f64| value.abs() <= MAX_INDENT;
    let start = first.left - first.hanging;
    if fits(start) {
        line("indent", pt(start));
    }
    if first.hanging > 0.0 && fits(first.hanging) {
        line("text-indent", pt(first.hanging));
    }
    if let Some(second) = main.levels.get(1) {
        // From the text of the first level.
        let nested = second.left - second.hanging - first.left;
        if (nested - start).abs() > 0.5 && fits(nested) {
            line("nested-indent", pt(nested));
        }
    }
    if let Some(spacing) = main.spacing.filter(|s| fits(*s)) {
        line("spacing", pt(spacing));
    }
    Some(out)
}

/// One pattern for all the levels, or for the first ones that can be told apart.
fn together(marks: &[String]) -> String {
    let mut count = marks.len();
    loop {
        let pattern = marks[..count].concat();
        if count == 1 || levels(&pattern) == marks[..count] {
            return pattern;
        }
        count -= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbols_become_unicode() {
        for (text, font, expected) in [
            ("\u{f0b7}", "Symbol", "•"),
            ("\u{b7}", "Symbol", "•"),
            ("\u{f0a7}", "Wingdings", "▪"),
            ("\u{f0d8}", "Wingdings", "➢"),
            ("\u{f0fc}", "Wingdings", "✓"),
            ("\u{f050}", "Wingdings 2", "✓"),
            ("o", "Courier New", "◦"),
            ("o", "Arial", "o"),
            ("–", "Calibri", "–"),
            ("■", "OpenSymbol", "■"),
            ("\u{e4c4}", "OpenSymbol", "•"),
            ("\u{f0ff}", "Wingdings", "•"),
            (" \n ", "Arial", ""),
        ] {
            assert_eq!(bullet(text, Some(font)), expected, "{font}");
        }
        assert_eq!(bullet(&"x".repeat(100), None).len(), MAX_BULLET);
    }

    #[test]
    fn numbers_become_patterns() {
        let counter = |level: usize| ["1", "a", "i"][level.min(2)];
        let read = |text: &str, level| match number(text, level, counter) {
            Mark::Number { pattern, full } => (pattern, full),
            Mark::Bullet(_) => unreachable!(),
        };
        assert_eq!(read("%1.", 0), ("1.".to_string(), false));
        assert_eq!(read("(%2)", 1), ("(a)".to_string(), false));
        assert_eq!(read("%1.%2", 1), ("1.a".to_string(), true));
        // `i` would count, and the last one has no number.
        for wrong in ["Article %1", "%1 i", "", "none", "%2"] {
            assert_eq!(read(wrong, 0), ("1.".to_string(), false), "{wrong}");
        }
    }

    #[test]
    fn repeated_levels_are_written_once() {
        let values = |text: &str| -> Vec<String> { text.chars().map(String::from).collect() };
        assert_eq!(cycle(&values("abcabcabc")), values("abc"));
        assert_eq!(cycle(&values("aaaa")), values("a"));
        assert_eq!(cycle(&values("abca")), values("abc"));
        assert_eq!(cycle(&values("abb")), values("abb"));
        assert_eq!(cycle(&values("abcdddddd")), values("abcd"));
        assert_eq!(cycle(&values("abcaaaaaa")), values("abca"));
        assert_eq!(cycle(&values("abbbbbbbb")), values("abbb"));
        assert!(cycle(&[]).is_empty());
    }
}
