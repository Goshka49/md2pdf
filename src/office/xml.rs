//! Access to the XML elements, and checks of the values that they hold.

use roxmltree::Node;

/// Attribute by local name, whatever its namespace.
pub(super) fn attr<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == name)
        .map(|a| a.value())
}

/// First child element with this local name.
pub(super) fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children()
        .find(|n| n.is_element() && n.tag_name().name() == name)
}

/// Element reached by following local names.
pub(super) fn path<'a, 'i>(node: Node<'a, 'i>, names: &[&str]) -> Option<Node<'a, 'i>> {
    names.iter().try_fold(node, |n, name| child(n, name))
}

/// First descendant with this local name.
pub(super) fn find<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.descendants()
        .find(|n| n.is_element() && n.tag_name().name() == name)
}

/// Infinite and absurd values count as missing.
pub(super) fn number(value: Option<&str>) -> Option<f64> {
    let number: f64 = value?.trim().parse().ok()?;
    (number.abs() < 1e12).then_some(number)
}

/// Length of Word in points: it is in twentieths of a point.
pub(super) fn twips(value: Option<&str>) -> Option<f64> {
    number(value).map(|v| v / 20.0)
}

/// Font size in points. Word stops at 1638.
pub(super) fn font_size(size: f64) -> Option<f64> {
    (0.5..=2000.0).contains(&size).then_some(size)
}

/// Text on one line, without the characters that Typst, YAML or a terminal
/// could read as something else.
pub(super) fn clean(text: &str) -> String {
    let special = |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}');
    text.replace(special, " ")
}

pub(super) fn font_name(name: &str) -> Option<String> {
    let name = clean(name).trim().to_string();
    (!name.is_empty() && name.len() <= 200).then_some(name)
}

/// `en`, `fr-FR`… `None` for anything else.
pub(super) fn language(code: &str) -> Option<String> {
    let mut parts = code.split('-');
    let valid = |part: &str, letters: bool| {
        (1..=8).contains(&part.len())
            && part
                .chars()
                .all(|c| c.is_ascii_alphabetic() || (!letters && c.is_ascii_digit()))
    };
    (parts.next().is_some_and(|p| valid(p, true)) && parts.all(|p| valid(p, false)))
        .then(|| code.to_string())
}

/// `#rrggbb`, or `None` for an automatic color.
pub(super) fn hex(value: &str) -> Option<String> {
    let v = value.trim().trim_start_matches('#');
    (v.len() == 6 && v.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| format!("#{}", v.to_lowercase()))
}

/// A length in points. Percentages have no length of their own.
pub(super) fn length(value: &str) -> Option<f64> {
    let value = value.trim();
    let split = value
        .find(|c: char| c.is_ascii_alphabetic() || c == '%')
        .unwrap_or(value.len());
    let amount = number(Some(&value[..split]))?;
    let unit = match &value[split..] {
        "" | "pt" => 1.0,
        "cm" => 72.0 / 2.54,
        "mm" => 72.0 / 25.4,
        "in" => 72.0,
        "pc" => 12.0,
        "px" => 0.75,
        _ => return None,
    };
    Some(amount * unit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_language_codes_are_kept() {
        for code in ["en", "fr-FR", "zh-Hant-TW", "es-419"] {
            assert_eq!(language(code).as_deref(), Some(code));
        }
        for code in ["", "en\nx: 1", "a: b", "-", "en-", "123"] {
            assert_eq!(language(code), None, "{code}");
        }
    }

    #[test]
    fn lengths_are_converted_to_points() {
        assert_eq!(length("1in"), Some(72.0));
        assert_eq!(length(" 2.5pt "), Some(2.5));
        assert_eq!(length("-1pc"), Some(-12.0));
        assert_eq!(length("4px"), Some(3.0));
        assert_eq!(length("0"), Some(0.0));
        assert!((length("2.54cm").unwrap() - 72.0).abs() < 1e-9);
        assert!((length("25.4mm").unwrap() - 72.0).abs() < 1e-9);
    }

    #[test]
    fn other_values_are_not_lengths() {
        for value in ["50%", "auto", "", "solid", "#000000", "2em"] {
            assert_eq!(length(value), None, "{value}");
        }
    }
}
