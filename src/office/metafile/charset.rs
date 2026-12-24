//! Characters of the 8-bit texts, from 0x80, and of the symbol fonts.

const CP1250: &str = "\
    €\u{fffd}‚\u{fffd}„…†‡\u{fffd}‰Š‹ŚŤŽŹ\u{fffd}‘’“”•–\u{2014}\u{fffd}™š›śťžź\u{a0}ˇ˘Ł¤Ą¦§¨©Ş«¬\u{ad}®Ż°±˛ł´µ¶·¸ąş»Ľ˝ľżŔÁÂĂÄĹĆÇČÉĘËĚÍÎĎĐŃŇÓÔŐÖ×ŘŮÚŰÜÝŢßŕáâăäĺćçčéęëěíîďđńňóôőö÷řůúűüýţ˙";
const CP1251: &str = "\
    ЂЃ‚ѓ„…†‡€‰Љ‹ЊЌЋЏђ‘’“”•–\u{2014}\u{fffd}™љ›њќћџ\u{a0}ЎўЈ¤Ґ¦§Ё©Є«¬\u{ad}®Ї°±Ііґµ¶·ё№є»јЅѕїАБВГДЕЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯабвгдежзийклмнопрстуфхцчшщъыьэюя";
const CP1252: &str = "\
    €\u{fffd}‚ƒ„…†‡ˆ‰Š‹Œ\u{fffd}Ž\u{fffd}\u{fffd}‘’“”•–\u{2014}˜™š›œ\u{fffd}žŸ\u{a0}¡¢£¤¥¦§¨©ª«¬\u{ad}®¯°±²³´µ¶·¸¹º»¼½¾¿ÀÁÂÃÄÅÆÇÈÉÊËÌÍÎÏÐÑÒÓÔÕÖ×ØÙÚÛÜÝÞßàáâãäåæçèéêëìíîïðñòóôõö÷øùúûüýþÿ";
const CP1253: &str = "\
    €\u{fffd}‚ƒ„…†‡\u{fffd}‰\u{fffd}‹\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}‘’“”•–\u{2014}\u{fffd}™\u{fffd}›\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{a0}΅Ά£¤¥¦§¨©\u{fffd}«¬\u{ad}®―°±²³΄µ¶·ΈΉΊ»Ό½ΎΏΐΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡ\u{fffd}ΣΤΥΦΧΨΩΪΫάέήίΰαβγδεζηθικλμνξοπρςστυφχψωϊϋόύώ\u{fffd}";
const CP1254: &str = "\
    €\u{fffd}‚ƒ„…†‡ˆ‰Š‹Œ\u{fffd}\u{fffd}\u{fffd}\u{fffd}‘’“”•–\u{2014}˜™š›œ\u{fffd}\u{fffd}Ÿ\u{a0}¡¢£¤¥¦§¨©ª«¬\u{ad}®¯°±²³´µ¶·¸¹º»¼½¾¿ÀÁÂÃÄÅÆÇÈÉÊËÌÍÎÏĞÑÒÓÔÕÖ×ØÙÚÛÜİŞßàáâãäåæçèéêëìíîïğñòóôõö÷øùúûüışÿ";
const CP1257: &str = "\
    €\u{fffd}‚\u{fffd}„…†‡\u{fffd}‰\u{fffd}‹\u{fffd}¨ˇ¸\u{fffd}‘’“”•–\u{2014}\u{fffd}™\u{fffd}›\u{fffd}¯˛\u{fffd}\u{a0}\u{fffd}¢£¤\u{fffd}¦§Ø©Ŗ«¬\u{ad}®Æ°±²³´µ¶·ø¹ŗ»¼½¾æĄĮĀĆÄÅĘĒČÉŹĖĢĶĪĻŠŃŅÓŌÕÖ×ŲŁŚŪÜŻŽßąįāćäåęēčéźėģķīļšńņóōõö÷ųłśūüżž˙";

/// Text of a string in the character set of its font.
pub fn decode(bytes: &[u8], charset: u8) -> Vec<char> {
    let high = match charset {
        238 => CP1250,
        204 => CP1251,
        161 => CP1253,
        162 => CP1254,
        186 => CP1257,
        _ => CP1252,
    };
    let high: Vec<char> = high.chars().collect();
    let one = |&byte: &u8| match byte.checked_sub(0x80) {
        None => char::from(byte),
        // The codes of a symbol font are kept: see `symbol`.
        Some(_) if charset == SYMBOL => char::from(byte),
        Some(index) => high.get(usize::from(index)).copied().unwrap_or(' '),
    };
    bytes.iter().map(one).collect()
}

/// Character set of the symbol fonts.
pub const SYMBOL: u8 = 2;

/// Greek letters of the Symbol font, from `A` and from `a`.
const GREEK: [&str; 2] = ["ΑΒΧΔΕΦΓΗΙϑΚΛΜΝΟΠΘΡΣΤΥςΩΞΨΖ", "αβχδεφγηιϕκλμνοπθρστυϖωξψζ"];

/// Whether `symbol` knows the font.
pub fn is_known(family: &str) -> bool {
    ["Symbol", "Wingdings"]
        .iter()
        .any(|known| family.eq_ignore_ascii_case(known))
}

/// Character that a symbol font shows for a code. These fonts are rarely
/// installed out of Windows. `None` when it is not known.
pub fn symbol(family: &str, code: char) -> Option<char> {
    let code = match u32::from(code) {
        code @ 0xf000..=0xf0ff => code - 0xf000,
        code => code,
    };
    let code = u8::try_from(code).ok()?;
    if code == b' ' {
        return Some(' ');
    }
    let known: &[(u8, char)] = if family.eq_ignore_ascii_case("Symbol") {
        match code {
            b'A'..=b'Z' => return GREEK[0].chars().nth(usize::from(code - b'A')),
            b'a'..=b'z' => return GREEK[1].chars().nth(usize::from(code - b'a')),
            b'!'
            | b'#'
            | b'%'..=b'&'
            | b'('..=b')'
            | b'+'..=b','
            | b'.'..=b'?'
            | b'['
            | b']'
            | b'_'
            | b'{'..=b'}' => return Some(char::from(code)),
            _ => &[
                (b'*', '∗'),
                (b'-', '−'),
                (b'"', '∀'),
                (b'$', '∃'),
                (b'@', '≅'),
                (b'^', '⊥'),
                (b'~', '∼'),
                (0xa2, '′'),
                (0xa3, '≤'),
                (0xa5, '∞'),
                (0xab, '↔'),
                (0xac, '←'),
                (0xad, '↑'),
                (0xae, '→'),
                (0xaf, '↓'),
                (0xb0, '°'),
                (0xb1, '±'),
                (0xb2, '″'),
                (0xb3, '≥'),
                (0xb4, '×'),
                (0xb5, '∝'),
                (0xb6, '∂'),
                (0xb7, '•'),
                (0xb8, '÷'),
                (0xb9, '≠'),
                (0xba, '≡'),
                (0xbb, '≈'),
                (0xbc, '…'),
                (0xc7, '∩'),
                (0xc8, '∪'),
                (0xce, '∈'),
                (0xd1, '∇'),
                (0xd2, '®'),
                (0xd3, '©'),
                (0xd4, '™'),
                (0xd5, '∏'),
                (0xd6, '√'),
                (0xd7, '⋅'),
                (0xde, '⇒'),
                (0xe5, '∑'),
                (0xf2, '∫'),
                (0xe6, '⎛'),
                (0xe7, '⎜'),
                (0xe8, '⎝'),
                (0xe9, '⎡'),
                (0xea, '⎢'),
                (0xeb, '⎣'),
                (0xec, '⎧'),
                (0xed, '⎨'),
                (0xee, '⎩'),
                (0xef, '⎪'),
                (0xf3, '⌠'),
                (0xf4, '⎮'),
                (0xf5, '⌡'),
                (0xf6, '⎞'),
                (0xf7, '⎟'),
                (0xf8, '⎠'),
                (0xf9, '⎤'),
                (0xfa, '⎥'),
                (0xfb, '⎦'),
                (0xfc, '⎫'),
                (0xfd, '⎬'),
                (0xfe, '⎭'),
            ],
        }
    } else if family.eq_ignore_ascii_case("Wingdings") {
        &[
            (b'l', '●'),
            (b'n', '■'),
            (b'q', '❑'),
            (b'u', '◆'),
            (b'v', '❖'),
            (0x9f, '•'),
            (0xa7, '▪'),
            (0xa8, '◻'),
            (0xd8, '➢'),
            (0xe0, '→'),
            (0xfb, '✗'),
            (0xfc, '✓'),
            (0xfe, '☑'),
        ]
    } else {
        // Other fonts of this kind have their own drawings.
        return None;
    };
    known.iter().find(|(k, _)| *k == code).map(|(_, c)| *c)
}
