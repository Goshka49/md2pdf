//! PDF standards: archiving (PDF/A) and accessibility (PDF/UA).

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use typst::foundations::Datetime;
use typst_pdf::{PdfOptions, PdfStandard, PdfStandards, Timestamp};

use crate::attachments;
use crate::meta::{Metadata, Value};
use crate::settings::Kind::{self, *};

/// Settings key.
const KEY: &str = "pdf-standard";

/// What the `pdf-standard` setting accepts.
pub const KIND: Kind = Names;

/// Date used instead of the current one, so that the same document always gives
/// the same file: <https://reproducible-builds.org/specs/source-date-epoch/>.
const EPOCH: &str = "SOURCE_DATE_EPOCH";

/// Names of the standards, as they are written in the messages.
const STANDARDS: &[(&str, PdfStandard)] = &[
    ("a-1b", PdfStandard::A_1b),
    ("a-1a", PdfStandard::A_1a),
    ("a-2b", PdfStandard::A_2b),
    ("a-2u", PdfStandard::A_2u),
    ("a-2a", PdfStandard::A_2a),
    ("a-3b", PdfStandard::A_3b),
    ("a-3u", PdfStandard::A_3u),
    ("a-3a", PdfStandard::A_3a),
    ("a-4", PdfStandard::A_4),
    ("a-4f", PdfStandard::A_4f),
    ("a-4e", PdfStandard::A_4e),
    ("ua-1", PdfStandard::Ua_1),
];

/// Those that accept attached files.
const WITH_FILES: &[&str] = &["a-3b", "a-3u", "a-3a", "a-4f", "a-4e", "ua-1"];

/// Standards that the PDF has to follow.
#[derive(Debug, Clone, Default)]
pub struct Standards {
    names: Vec<&'static str>,
    /// Checked together. `None` without any standard.
    checked: Option<PdfStandards>,
    /// Date of the PDF, that PDF/A asks for.
    date: Option<Timestamp>,
}

impl Standards {
    /// Reads `--pdf-standard`, or else the settings. The files attached are
    /// checked here too: a standard can refuse them. `heading` is the title that
    /// stays in the text, if any.
    pub fn read(
        args: &[String],
        meta: &Metadata,
        heading: Option<&str>,
        warnings: &mut Vec<String>,
    ) -> Result<Self> {
        attachments::check(meta).context(attachments::KEY)?;
        let written = match args {
            [] => written(meta.get(KEY)),
            args => args.iter().map(String::as_str).collect(),
        };
        let place = if args.is_empty() {
            KEY
        } else {
            "--pdf-standard"
        };
        let names = read_names(&written).context(place)?;
        if names.is_empty() {
            return Ok(Self::default());
        }
        let checked = combine(&names).context(place)?;
        if let Some(name) = names.iter().find(|name| !WITH_FILES.contains(name)) {
            if attachments::is_used(meta) {
                bail!(
                    "{}: {} does not accept attached files: use {} instead",
                    attachments::KEY,
                    full_name(name),
                    if *name == "a-4" { "a-4f" } else { "a-3b" }
                );
            }
        }
        let has_title = meta.text("title").or(heading).is_some();
        if !has_title && !names.contains(&"ua-1") && names.iter().any(|name| name.ends_with('a')) {
            warnings.push(format!(
                "{KEY}: the document has no title, which readers and archives show: start it \
                 with `# My title`, or set `title`"
            ));
        }
        Ok(Self {
            names,
            checked: Some(checked),
            date: Some(date()?),
        })
    }

    /// Whether at least one standard is asked for: the PDF is then checked by
    /// `--dry-run` too.
    pub fn is_set(&self) -> bool {
        !self.names.is_empty()
    }

    /// Options of the PDF.
    pub fn options(&self) -> PdfOptions {
        PdfOptions {
            timestamp: self.date,
            standards: self.checked.clone().unwrap_or_default(),
            ..PdfOptions::default()
        }
    }
}

/// Names in the setting: a text or a list. `false` is no standard.
fn written(value: Option<&Value>) -> Vec<&str> {
    let values = match value {
        Some(Value::List(values)) => values.as_slice(),
        Some(value) => std::slice::from_ref(value),
        None => &[],
    };
    values
        .iter()
        .filter_map(|value| match value {
            Value::Text(text) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

/// Standards, once each. `none` alone removes the one of the settings.
fn read_names(written: &[&str]) -> Result<Vec<&'static str>> {
    let mut names = Vec::new();
    let parts = written
        .iter()
        .flat_map(|text| text.split(','))
        .map(str::trim)
        .filter(|part| !part.is_empty());
    let parts: Vec<&str> = parts.collect();
    if let [only] = parts[..] {
        if only.eq_ignore_ascii_case("none") {
            return Ok(names);
        }
    }
    for part in parts {
        let name = read_name(part)?;
        if !names.contains(&name) {
            names.push(name);
        }
    }
    Ok(names)
}

/// Standard with this name, in any usual form: `a-2b`, `PDF/A-2b`, `pdfa2b`.
fn read_name(text: &str) -> Result<&'static str> {
    let short: String = text
        .chars()
        .filter(|c| !matches!(c, ' ' | '-' | '_' | '/'))
        .collect::<String>()
        .to_lowercase();
    let short = short.strip_prefix("pdf").unwrap_or(&short);
    let is = |name: &str| name.replace('-', "") == short;
    if let Some((name, _)) = STANDARDS.iter().find(|(name, _)| is(name)) {
        return Ok(name);
    }
    let shown: String = text.chars().take(30).collect();
    let known: Vec<&str> = STANDARDS.iter().map(|(name, _)| *name).collect();
    // `PDF/A` and `PDF/A-2` do not tell enough.
    let advice = match short {
        "a" | "a2" => " Did you mean a-2b?",
        "a1" => " Did you mean a-1b?",
        "a3" => " Did you mean a-3b?",
        "ua" => " Did you mean ua-1?",
        _ => "",
    };
    bail!(
        "unknown PDF standard \"{shown}\".{advice} Known standards: {}",
        known.join(", ")
    )
}

/// `a-2b` becomes `PDF/A-2b`.
fn full_name(name: &str) -> String {
    match name.split_once('-') {
        Some((family, level)) => format!("PDF/{}-{level}", family.to_uppercase()),
        None => name.to_string(),
    }
}

/// Checks that one PDF can follow all these standards.
fn combine(names: &[&'static str]) -> Result<PdfStandards> {
    let archives: Vec<String> = names
        .iter()
        .filter(|name| name.starts_with("a-"))
        .map(|name| full_name(name))
        .collect();
    if archives.len() > 1 {
        bail!(
            "a PDF follows only one PDF/A standard, not {}: keep one of them",
            archives.join(" and ")
        );
    }
    if let (true, Some(archive)) = (names.contains(&"ua-1"), archives.first()) {
        // PDF/UA-1 needs what came after PDF 1.4, and PDF/A-4 is made of PDF 2.0.
        if ["PDF/A-1", "PDF/A-4"]
            .iter()
            .any(|a| archive.starts_with(a))
        {
            bail!(
                "{archive} and PDF/UA-1 need different versions of PDF: use a-2a with ua-1 \
                 (or a-3a to attach files)"
            );
        }
    }
    let list: Vec<PdfStandard> = STANDARDS
        .iter()
        .filter(|(name, _)| names.contains(name))
        .map(|(_, standard)| *standard)
        .collect();
    PdfStandards::new(&list).map_err(|error| anyhow::anyhow!("{}", error.message()))
}

/// Date of the PDF.
fn date() -> Result<Timestamp> {
    let seconds = match std::env::var(EPOCH) {
        Ok(text) => {
            let seconds = text.trim().parse().ok();
            seconds.with_context(|| format!("{EPOCH} is not a number of seconds: \"{text}\""))?
        }
        Err(_) => {
            let now = SystemTime::now().duration_since(UNIX_EPOCH);
            now.map_or(0, |now| now.as_secs())
        }
    };
    let date = datetime(seconds).with_context(|| format!("{EPOCH} is too large: {seconds}"))?;
    Ok(Timestamp::new_utc(date))
}

/// Date and time, in UTC, of a number of seconds after the start of 1970.
fn datetime(seconds: u64) -> Option<Datetime> {
    let time = seconds % 86_400;
    // Years start in March: the day added every four years is then the last one.
    let days = i64::try_from(seconds / 86_400).ok()? + 719_468;
    let era = days / 146_097;
    let day = days % 146_097;
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + 400 * era + i64::from(month <= 2);
    // A PDF writes the year with four digits.
    let year = i32::try_from(year).ok().filter(|year| *year <= 9999)?;
    Datetime::from_ymd_hms(
        year,
        u8::try_from(month).ok()?,
        u8::try_from(day).ok()?,
        u8::try_from(time / 3600).ok()?,
        u8::try_from(time / 60 % 60).ok()?,
        u8::try_from(time % 60).ok()?,
    )
}

/// Messages of the PDF export: a part of each one, what to say instead, and what
/// to do.
const MESSAGES: &[(&str, &str, &[&str])] = &[
    (
        "missing alt text",
        "an image or a formula has no text that describes it",
        &[
            "in Markdown, write the text between the brackets: ![A red car](car.png)",
            "in a Typst file, add it to the call: image(\"car.png\", alt: \"A red car\"), or \
             pdf.artifact(image(\"line.png\")) for a decoration",
        ],
    ),
    (
        "missing document title",
        "the document has no title",
        &["start it with `# My title`, or write `title: My title` in its header"],
    ),
    (
        "missing document language",
        "the language of the document is not known",
        &["write it in the header, such as `lang: en`"],
    ),
    (
        "embedding PDFs is currently not supported",
        "a PDF file cannot be shown inside a PDF that follows a standard",
        &[
            "convert it to SVG or PNG: this is also needed for the cover, the last page and the \
             backgrounds",
        ],
    ),
    (
        "was not mapped to a code point",
        "this text could not be copied or read aloud: its font does not tell its letters",
        &["choose another font with `font`, or a standard that ends with b, such as a-2b"],
    ),
    (
        "missing codepoints",
        "a text could not be copied or read aloud: its font does not tell its letters",
        &["choose another font with `font`, or a standard that ends with b, such as a-2b"],
    ),
    (
        "disallowed codepoint",
        "a character of the text is not allowed",
        &["remove it: it is often invisible, and comes from a text copied from another program"],
    ),
    (
        "contains the codepoint",
        "a character has no meaning outside its font, as in a font of icons",
        &["replace it with an ordinary character or an image"],
    ),
    (
        "the image contains transparency",
        "the image is partly transparent",
        &[
            "use a-2b, which accepts transparency",
            "or save the image without transparency, as a JPEG file for example",
        ],
    ),
    (
        // Its place is not known.
        "the PDF contains transparency",
        "a part of the document is partly transparent",
        &["use a-2b, which accepts transparency"],
    ),
    (
        "transparency",
        "a color is partly transparent",
        &[
            "use a-2b, which accepts transparency",
            "or remove what is transparent, such as the watermark of the template",
        ],
    ),
    (
        "smooth scaling",
        "an image asks for a smooth scaling, which is not allowed",
        &["remove `scaling` from the style or the template"],
    ),
    (
        "is missing a CMYK profile",
        "a color or an image is made for print (CMYK)",
        &["convert it to RGB"],
    ),
    (
        "contains PostScript code",
        "an image has a kind of gradient that is not allowed",
        &["convert the image to PNG"],
    ),
    (
        "document contains an attached file",
        "this standard does not accept attached files",
        &["use a-3b instead"],
    ),
    (
        "the first heading must be of level 1",
        "the first heading is not at the first level",
        &["start with `#`, then use `##` for the parts under it"],
    ),
    (
        "skipped from heading level",
        "this heading skips a level",
        &["use the level just under the one of the heading above, such as `###` after `##`"],
    ),
    (
        "heading title is empty",
        "this heading has no text",
        &["write its text, or a text for its image: # ![My product](logo.png)"],
    ),
    (
        "heading title could not be determined",
        "this heading has no text that can be read aloud",
        &["write a text in it, besides its image or its reference"],
    ),
    (
        "cannot combine underline, overline, or strike",
        "a text is both underlined and struck through",
        &[
            "keep one of them: links are underlined, as in ~~[text](address)~~, and so can be the \
             headings",
        ],
    ),
    (
        "artifacts may not contain links",
        "a link, a reference or a footnote is in a part that screen readers skip",
        &["remove it from the header, the footer or the background"],
    ),
    (
        "tag would be split up",
        "this part is too complex to be described to screen readers",
        &["make it simpler: a table, a list or a break inside another element is often the cause"],
    ),
    (
        "a PDF string is longer than",
        "a text of the properties, or the one that describes an image, is too long",
        &["it can have about 32,000 characters"],
    ),
    (
        "a PDF array is longer than",
        "a part of the document is too large for this standard",
        &["use a-2b, which has no such limit"],
    ),
    (
        "a PDF dictionary has more than",
        "a part of the document is too large for this standard",
        &["use a-2b, which has no such limit"],
    ),
    (
        "too many indirect objects",
        "the document is too large for this standard",
        &["split it into several documents, or use a-4"],
    ),
    (
        "16 bit images are not supported",
        "an image with 16 bits per color is not allowed",
        &["save it with 8 bits per color"],
    ),
];

/// Clearer text for a message of the PDF export, for a person who writes
/// Markdown: `(message, hints)`. `None` keeps the ones of Typst.
pub fn reword(message: &str) -> Option<(String, Vec<String>)> {
    // `PDF/A-2a, PDF/UA-1 error: ...`
    let (names, problem) = match message.split_once(" error: ") {
        Some((names, problem)) if names.starts_with("PDF/") => (Some(names), problem),
        _ => (None, message),
    };
    let named = |text: String| match names {
        Some(names) => format!("{names}: {text}"),
        None => text,
    };
    // The compilation has messages of its own: without a standard, only the start
    // of a message is safe to compare.
    let is = |part: &str| match names {
        Some(_) => problem.contains(part),
        None => problem.starts_with(part),
    };
    let hints = |hints: &[&str]| hints.iter().map(|hint| hint.to_string()).collect();
    let glyph = names.and(problem.strip_prefix("the text "));
    if let Some((text, font)) =
        glyph.and_then(|rest| rest.split_once(" could not be displayed with "))
    {
        return Some((
            named(format!(
                "no font has the characters {} (tried {})",
                text.trim_matches('`'),
                font.replace('`', "")
            )),
            hints(&["remove them, or choose with `font` a font that has them"]),
        ));
    }
    if let Some(font) = problem
        .strip_prefix("license of ")
        .and_then(|rest| rest.strip_suffix(" is too restrictive"))
    {
        return Some((
            named(format!(
                "the license of {} does not let a PDF hold it",
                font.replace('`', "")
            )),
            hints(&["choose another one with `font`"]),
        ));
    }
    let (_, text, todo) = MESSAGES.iter().find(|(part, ..)| is(part))?;
    Some((named(text.to_string()), hints(todo)))
}
