//! Mermaid diagrams, drawn as SVG images without a browser.
//!
//! The source comes from the document: it is hostile. A diagram is drawn in its
//! own thread, with limits on its size, its time and its stack, and the image
//! is checked before Typst sees it.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::str::FromStr;
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use merman::svg::{RenderResourcePolicy, SvgOutputProfile, SvgPipeline, TextStyle};
use merman::{MermaidConfig, OperationControl, RenderError, RenderOutput, RenderRequest, Renderer};
use typst::foundations::Bytes;
use typst::text::{Font, FontStyle, FontVariant, FontWeight};
use typst::visualize::{Color, SvgImage};
use typst_kit::fonts::{embedded, system, FontStore};

use crate::compile::substitute;
use crate::meta::{Metadata, Value};
use crate::settings::{self, Kind};
use crate::template::embedded_fonts;

/// What the `mermaid` setting accepts.
pub const KIND: Kind = Kind::OrFlag(&Kind::Group(&[
    ("theme", Kind::Text),
    ("color", Kind::Color),
    ("background", Kind::OrFalse(&Kind::Color)),
    ("width", Kind::Side),
    ("font", Kind::Fonts),
    ("font-size", Kind::Size),
]));

/// Theme with the color of the document, used by default.
const DOCUMENT: &str = "document";

/// Themes of Mermaid.
const THEMES: &[&str] = &["default", "neutral", "forest", "base", "dark"];

/// Color of the default theme, when the document has none.
const COLOR: [u8; 3] = [0x1a, 0x36, 0x5d];

/// Font of the diagrams, when the document has none: a font of the program, with
/// Latin, Greek and Cyrillic letters.
const FONT: &str = "IBM Plex Sans";

/// Size of an ordinary text of a diagram, in the units of its image.
const TEXT: f64 = 16.0;

/// Look of the diagrams.
#[derive(Debug, Clone)]
pub struct Options {
    /// Whether diagrams are drawn.
    pub enabled: bool,
    theme: String,
    color: [u8; 3],
    /// Color behind the diagrams, or none. Unset, it depends on the theme.
    background: Option<Option<String>>,
    /// Width asked for all the diagrams, as Typst code.
    width: Option<String>,
    fonts: Vec<String>,
    /// Size of the text, as Typst code.
    font_size: String,
    /// What is wrong in the settings.
    pub problem: Option<String>,
    /// Shared by all the conversions of a document.
    drawn: Arc<Mutex<Drawn>>,
}

impl Default for Options {
    fn default() -> Self {
        Self::read(&Metadata::default())
    }
}

/// Diagrams already drawn: a document can be converted twice.
#[derive(Debug, Default)]
struct Drawn {
    diagrams: HashMap<String, Result<Arc<Drawing>, String>>,
    time: Duration,
}

/// Diagram ready for Typst.
#[derive(Debug)]
pub struct Drawing {
    pub svg: String,
    pub width: f64,
    pub height: f64,
    /// Text for the people who cannot see the diagram.
    pub alt: String,
    /// Drawn with light lines, for a dark page.
    dark: bool,
}

impl Options {
    pub fn read(meta: &Metadata) -> Self {
        let value = meta.get("mermaid");
        let empty = Metadata::default();
        let group = match value {
            Some(Value::Map(map)) => Metadata(map.clone()),
            _ => empty,
        };
        let color = |meta: &Metadata| meta.text("color").and_then(read_color);
        let named = group.text("theme").map(|t| t.trim().to_lowercase());
        let known = |theme: &str| theme == DOCUMENT || THEMES.contains(&theme);
        let problem = named.as_deref().filter(|t| !known(t)).map(|theme| {
            format!(
                "unknown mermaid theme: {theme} (known themes: {DOCUMENT}, {})",
                THEMES.join(", ")
            )
        });
        let theme = named.filter(|t| known(t)).unwrap_or(DOCUMENT.to_string());
        let background = match group.get("background") {
            Some(Value::Text(text)) => read_color(text).map(|color| Some(hex(color))),
            Some(Value::Bool(false)) => Some(None),
            _ => None,
        };
        let mut fonts = read_fonts(&group);
        if fonts.is_empty() {
            fonts = read_fonts(meta);
        }
        Self {
            enabled: !settings::is_false(value),
            theme,
            color: color(&group).or(color(meta)).unwrap_or(COLOR),
            background,
            width: group.text("width").and_then(read_length),
            fonts,
            font_size: group
                .text("font-size")
                .and_then(read_length)
                // A little smaller than the text around it.
                .unwrap_or("0.9em".to_string()),
            problem,
            drawn: Arc::default(),
        }
    }

    /// Draws a diagram, once for each source. An error tells why it cannot be
    /// drawn, in one line.
    pub fn draw(&self, source: &str) -> Result<Arc<Drawing>, String> {
        /// Time for all the diagrams of a document.
        const ALL: Duration = Duration::from_secs(30);

        let mut drawn = self.drawn.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(result) = drawn.diagrams.get(source) {
            return result.clone();
        }
        let result = if drawn.time >= ALL {
            Err("the diagrams of the document take too long to draw".to_string())
        } else {
            let start = Instant::now();
            let result = self.draw_apart(source).map(Arc::new);
            drawn.time += start.elapsed();
            result
        };
        drawn.diagrams.insert(source.to_string(), result.clone());
        result
    }

    /// Draws in a thread: a panic stays there, a deep nesting has enough stack,
    /// and a drawing that never ends is abandoned.
    fn draw_apart(&self, source: &str) -> Result<Drawing, String> {
        const STACK: usize = 128 * 1024 * 1024;
        const MAX_SOURCE: usize = 100_000;

        if source.len() > MAX_SOURCE {
            return Err(TOO_LARGE.to_string());
        }
        let (sender, receiver) = mpsc::channel();
        let (look, text) = (self.look(source), source.to_string());
        std::thread::Builder::new()
            .name("mermaid".to_string())
            .stack_size(STACK)
            .spawn(move || sender.send(look.draw(&text)))
            .map_err(|e| format!("cannot draw: {e}"))?;
        match receiver.recv_timeout(2 * TIME) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Timeout) => Err(TOO_LONG.to_string()),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err("the drawing failed".to_string()),
        }
    }

    /// Look of a diagram, which can choose its own theme.
    fn look(&self, source: &str) -> Look {
        let chosen = chosen_theme(source);
        Look {
            dark: chosen.unwrap_or(&self.theme) == "dark",
            theme: match chosen {
                Some(_) => "default".to_string(),
                None => self.theme.clone(),
            },
            color: self.color,
            fonts: self.fonts.clone(),
        }
    }

    /// Call that shows a diagram.
    pub fn call(&self, drawing: &Drawing) -> String {
        let dark = drawing.dark.then(|| "#1f2020".to_string());
        let background = self.background.clone().unwrap_or(dark);
        format!(
            // The image is written here so that an error about it gives this line.
            "md2pdf-diagram(width => image(bytes(\"{}\"), format: \"svg\", width: width, \
             alt: \"{}\"), {}, {}, {}, {}, {})",
            crate::escape::escape_string(&drawing.svg),
            crate::escape::escape_string(&drawing.alt),
            drawing.width / TEXT,
            drawing.height / TEXT,
            self.font_size,
            self.width.as_deref().unwrap_or("none"),
            match background {
                Some(color) => format!("rgb(\"{color}\")"),
                None => "none".to_string(),
            }
        )
    }

    /// Probe that tells whether a diagram has to be turned: only one much wider
    /// than the page, whose text would be too small, and that fills the width of
    /// a landscape page. `None` if it never does.
    pub fn probe(&self, drawing: &Drawing) -> Option<String> {
        /// Below, all pages have enough room.
        const SMALL: f64 = 700.0;
        let flat = drawing.width > SMALL && drawing.width >= 1.5 * drawing.height;
        (flat && self.width.is_none()).then(|| {
            format!(
                "(({} * {}).to-absolute() > 1.6 * w and lw > w, false, false)",
                drawing.width / TEXT,
                self.font_size
            )
        })
    }
}

/// Typst code that the diagrams need, before the template.
///
/// `md2pdf-diagram` shows an image at the size where its text has the size
/// `size`, or at the width asked, and never larger than the page. `picture`
/// gives the image from its width, `across` and
/// `down` are its dimensions, in heights of text. Some height is kept for a
/// caption.
pub fn head(_meta: &Metadata) -> String {
    r#"#let md2pdf-diagram(picture, across, down, size, width, fill) = layout(area => {
  let inset = if fill == none { 0pt } else { 8pt }
  let wide = if width in (none, auto) { across * size.to-absolute() } else {
    let width = width + 0% + 0pt
    width.length.to-absolute() + if width.ratio == 0% { 0pt } else { width.ratio * area.width }
  }
  let tall = calc.max(area.height - 5em.to-absolute(), area.height / 2) - 2 * inset
  let wide = calc.max(1pt, calc.min(wide, area.width - 2 * inset, tall * across / down))
  box(fill: fill, inset: inset, radius: 3pt, picture(wide))
})
"#
    .to_string()
}

const SVG: &str = "http://www.w3.org/2000/svg";

/// Time for one diagram.
const TIME: Duration = Duration::from_secs(5);

const TOO_LARGE: &str = "the diagram is too large";

const TOO_LONG: &str = "the diagram takes too long to draw";

/// Look of one diagram.
struct Look {
    dark: bool,
    theme: String,
    color: [u8; 3],
    fonts: Vec<String>,
}

impl Look {
    fn draw(&self, source: &str) -> Result<Drawing, String> {
        let source = simplify(source);
        let faces = Arc::new(Faces::find(&self.fonts));
        let control = OperationControl::new().with_deadline(TIME);
        // The first renderer writes simple images, but does not know everything:
        // the second one draws what it refuses.
        let mut problem = String::new();
        for compact in [true, false] {
            match self.render(&source, compact, &faces, &control) {
                Ok(svg) => {
                    return finish(&svg, &self.font_family()).map(|(svg, width, height)| Drawing {
                        alt: alt(&source, &svg),
                        svg,
                        width,
                        height,
                        dark: self.dark,
                    })
                }
                Err(error) => {
                    problem = describe(&error);
                    if !matches!(error, RenderError::Svg(_)) {
                        break;
                    }
                }
            }
        }
        Err(problem)
    }

    fn render(
        &self,
        source: &str,
        compact: bool,
        faces: &Arc<Faces>,
        control: &OperationControl,
    ) -> Result<String, RenderError> {
        let faces = Arc::clone(faces);
        let builder = Renderer::builder()
            .with_site_config(self.config())
            .with_render_resource_policy(RenderResourcePolicy::constrained())
            .with_line_width_measurer(move |text, style| Some(faces.width(text, style)));
        let builder = if compact {
            builder.with_output_profile(SvgOutputProfile::NativeCompact)
        } else {
            // Labels in HTML become texts, which Typst can show.
            builder
                .with_output_profile(SvgOutputProfile::MermaidV12Parity)
                .with_svg_pipeline(SvgPipeline::resvg_safe())
        };
        let renderer = builder.build().map_err(|_| RenderError::NoDiagram)?;
        let request = renderer.default_svg_request();
        match renderer.render(RenderRequest::svg(source, control.clone(), request))? {
            RenderOutput::Svg(Some(output)) => Ok(output.svg().to_string()),
            _ => Err(RenderError::NoDiagram),
        }
    }

    /// Configuration of Mermaid. A diagram can change the parts that are not
    /// locked.
    fn config(&self) -> MermaidConfig {
        /// What a diagram cannot change: what Typst cannot draw, and the font.
        const LOCKED: &[&str] = &[
            "secure",
            "securityLevel",
            "startOnLoad",
            "maxTextSize",
            "suppressErrorRendering",
            "maxEdges",
            "htmlLabels",
            "look",
            "layout",
            "themeCSS",
            "fontFamily",
        ];
        let mut config = MermaidConfig::empty_object();
        config.set_value("secure", LOCKED.to_vec().into());
        config.set_value("securityLevel", "strict".into());
        config.set_value("look", "classic".into());
        for path in ["htmlLabels", "flowchart.htmlLabels", "class.htmlLabels"] {
            config.set_value(path, false.into());
        }
        config.set_value("sankey.linkColor", "source".into());
        if self.theme == DOCUMENT {
            config.set_value("theme", "base".into());
            for (name, color) in palette(self.color) {
                config.set_value(&format!("themeVariables.{name}"), color.into());
            }
        } else {
            config.set_value("theme", self.theme.clone().into());
        }
        config
    }

    /// Fonts of the text, for the image.
    fn font_family(&self) -> String {
        let mut names: Vec<String> = Vec::new();
        for font in &self.fonts {
            names.push(font.clone());
            names.extend(substitute(font).map(str::to_string));
        }
        names.push(FONT.to_string());
        let quoted: Vec<String> = names.iter().map(|n| format!("'{n}'")).collect();
        quoted.join(", ")
    }
}

/// Color of a series: the one of the document, then calm ones.
fn series(color: [u8; 3], i: usize) -> [u8; 3] {
    const SERIES: [[u8; 3]; 7] = [
        [0x2f, 0x8f, 0x8b],
        [0xc9, 0x8a, 0x2b],
        [0x7b, 0x5e, 0xa7],
        [0xb4, 0x54, 0x4a],
        [0x5a, 0x8f, 0x4e],
        [0x64, 0x74, 0x8b],
        [0xb0, 0x56, 0x7f],
    ];
    match i % 8 {
        0 => color,
        i => SERIES[i - 1],
    }
}

/// Colors of the default theme: light tints of one color, and dark text.
fn palette(color: [u8; 3]) -> Vec<(String, String)> {
    const INK: &str = "#1f2937";
    const LINE: &str = "#4b5563";
    let fill = hex(tint(color, 0.9));
    let middle = hex(tint(color, 0.78));
    let border = hex(tint(color, 0.35));
    let mut out: Vec<(String, String)> = Vec::new();
    let mut set = |names: &[&str], value: &str| {
        out.extend(names.iter().map(|n| (n.to_string(), value.to_string())));
    };
    set(
        &["background", "edgeLabelBackground", "labelBackgroundColor"],
        "#ffffff",
    );
    set(
        &["primaryColor", "mainBkg", "actorBkg", "labelBoxBkgColor"],
        &fill,
    );
    set(
        &[
            "primaryBorderColor",
            "nodeBorder",
            "actorBorder",
            "labelBoxBorderColor",
        ],
        &border,
    );
    set(&["secondaryColor", "activationBkgColor"], &middle);
    set(
        &[
            "secondaryBorderColor",
            "activationBorderColor",
            "tertiaryBorderColor",
        ],
        &border,
    );
    set(&["tertiaryColor", "clusterBkg", "altBackground"], "#f6f7f9");
    set(&["clusterBorder"], "#c3cad4");
    set(
        &[
            "primaryTextColor",
            "secondaryTextColor",
            "tertiaryTextColor",
            "textColor",
            "titleColor",
            "nodeTextColor",
            "actorTextColor",
            "signalTextColor",
            "labelTextColor",
            "loopTextColor",
            "noteTextColor",
            "classText",
            "pieTitleTextColor",
            "pieSectionTextColor",
            "pieLegendTextColor",
            "taskTextColor",
            "taskTextDarkColor",
            "taskTextLightColor",
            "taskTextOutsideColor",
            "commitLabelColor",
            "tagLabelColor",
        ],
        INK,
    );
    set(
        &[
            "lineColor",
            "signalColor",
            "arrowheadColor",
            "actorLineColor",
            "defaultLinkColor",
        ],
        LINE,
    );
    set(&["sequenceNumberColor"], "#ffffff");
    set(&["noteBkgColor"], "#fdf6e0");
    set(&["noteBorderColor"], "#d9c27a");
    set(&["sectionBkgColor", "sectionBkgColor2"], "#f3f5f8");
    set(&["altSectionBkgColor"], "#ffffff");
    set(&["taskBkgColor"], &middle);
    set(&["activeTaskBkgColor"], &hex(tint(color, 0.6)));
    set(&["taskBorderColor", "activeTaskBorderColor"], &border);
    set(&["doneTaskBkgColor"], "#e2e5ea");
    set(&["doneTaskBorderColor"], "#a3abb8");
    set(&["critBkgColor"], "#f3cfca");
    set(&["critBorderColor", "todayLineColor"], "#b4544a");
    set(&["gridColor"], "#d3d8df");
    set(&["commitLabelBackground"], "#f3f5f8");
    set(&["pieStrokeColor", "pieOuterStrokeColor"], "#ffffff");
    set(&["pieStrokeWidth"], "1.5px");
    set(&["pieOuterStrokeWidth"], "0px");
    set(&["pieOpacity"], "1");
    set(&["quadrant1Fill"], &fill);
    set(&["quadrant2Fill", "quadrant4Fill"], "#f6f7f9");
    set(&["quadrant3Fill"], "#ffffff");
    set(&["quadrantPointFill"], &hex(color));
    let solid = |i| series(color, i);
    for i in 0..12 {
        set(&[&format!("cScale{i}")], &hex(tint(solid(i), 0.78)));
        set(
            &[&format!("cScalePeer{i}"), &format!("cScaleInv{i}")],
            &hex(tint(solid(i), 0.35)),
        );
        set(&[&format!("cScaleLabel{i}")], INK);
        set(&[&format!("pie{}", i + 1)], &hex(tint(solid(i), 0.45)));
    }
    for i in 0..8 {
        set(&[&format!("git{i}")], &hex(tint(solid(i), 0.1)));
        set(&[&format!("gitInv{i}")], &hex(tint(solid(i), 0.6)));
        set(&[&format!("gitBranchLabel{i}")], "#ffffff");
        set(&[&format!("actor{i}")], &hex(tint(solid(i), 0.1)));
        set(&[&format!("fillType{i}")], &hex(tint(solid(i), 0.8)));
    }
    let bars: Vec<String> = (0..8).map(|i| hex(tint(solid(i), 0.25))).collect();
    set(&["xyChart.plotColorPalette"], &bars.join(","));
    out
}

/// Mixes a color with white.
fn tint(color: [u8; 3], white: f64) -> [u8; 3] {
    color.map(|c| (f64::from(c) + (255.0 - f64::from(c)) * white).round() as u8)
}

fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Color of the settings, in the forms that Typst reads.
fn read_color(text: &str) -> Option<[u8; 3]> {
    let [r, g, b, _] = Color::from_str(text.trim()).ok()?.to_vec4_u8();
    Some([r, g, b])
}

/// Length or percentage, written again as Typst code. `None` for any other text,
/// and for `auto`.
fn read_length(text: &str) -> Option<String> {
    let text = text.trim();
    let end = text.find(|c: char| !c.is_ascii_digit() && c != '.')?;
    let (number, unit) = text.split_at(end);
    let number: f64 = number.parse().ok()?;
    let unit = unit.trim();
    let known = ["pt", "mm", "cm", "in", "em", "%"].contains(&unit);
    (known && number > 0.0 && number < 10_000.0).then(|| format!("{number}{unit}"))
}

/// Names of the fonts of some settings, with only the characters of a name.
fn read_fonts(meta: &Metadata) -> Vec<String> {
    let clean = |name: &str| -> String {
        let kept = |c: &char| c.is_alphanumeric() || " -_.".contains(*c);
        name.trim().chars().filter(kept).take(100).collect()
    };
    let names: Vec<String> = match meta.get("font") {
        Some(Value::Text(name)) => vec![clean(name)],
        Some(Value::List(names)) => names
            .iter()
            .filter_map(|name| match name {
                Value::Text(name) => Some(clean(name)),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    names.into_iter().filter(|name| !name.is_empty()).collect()
}

/// Theme that a diagram chooses, in its header or in a directive: the colors of
/// the document would be mixed with those of this theme.
fn chosen_theme(source: &str) -> Option<&str> {
    source.match_indices("theme").find_map(|(at, word)| {
        let line = source[..at].rfind('\n').map_or(0, |i| i + 1);
        let before = source[line..at].trim_start();
        let is_key = before.is_empty() || before.contains('{') || before.starts_with(['"', '\'']);
        let after = source[at + word.len()..].trim_start_matches(['"', '\'']);
        let value = after.trim_start().strip_prefix(':').filter(|_| is_key)?;
        // Past the first word of the diagram, only a directive has settings.
        if !before.starts_with("%%{") && !kind(&source[..line]).is_empty() {
            return None;
        }
        let value = value.trim_start_matches([' ', '"', '\'']);
        let end = value.find(|c: char| !c.is_ascii_alphanumeric());
        Some(&value[..end.unwrap_or(value.len())])
    })
}

/// Kind of diagram that asks for a layout which is not in the program.
const ELK: &str = "flowchart-elk";

/// Takes out of a diagram what has no use on paper, or that would be shown as
/// code: links, tags of the text style and names of icons. Lines stay the same,
/// for the messages.
fn simplify(source: &str) -> String {
    let kind = kind(source);
    let has_links = matches!(
        kind,
        "flowchart" | "graph" | ELK | "classDiagram" | "classDiagram-v2"
    );
    let lines: Vec<String> = source
        .lines()
        .map(|line| {
            if (has_links && is_link(line)) || (kind == "sequenceDiagram" && is_menu(line)) {
                return String::new();
            }
            let line = match line.trim_start().strip_prefix(ELK) {
                Some(rest) if kind == ELK => format!("flowchart{rest}"),
                _ => without_tags(line),
            };
            without_icons(&line)
        })
        .collect();
    lines.join("\n")
}

/// Kind of a diagram: its first word, after the header, the directives and the
/// comments.
fn kind(source: &str) -> &str {
    let mut lines = source.lines().map(str::trim).peekable();
    while lines.next_if(|line| line.is_empty()).is_some() {}
    if lines.next_if_eq(&"---").is_some() {
        lines.find(|line| *line == "---");
    }
    let mut directive = false;
    let first = lines.find(|line| {
        directive |= line.starts_with("%%{");
        let skipped = directive || line.is_empty() || line.starts_with("%%");
        if directive && line.contains("}%%") {
            directive = false;
        }
        !skipped
    });
    let word = first.unwrap_or_default();
    let end = word.find(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_');
    &word[..end.unwrap_or(word.len())]
}

/// `click A "address"`, `click A call f()`, `link A "address"`, `callback A "f"`.
fn is_link(line: &str) -> bool {
    let mut words = line.split_whitespace();
    let keyword = matches!(words.next(), Some("click" | "link" | "callback"));
    let is_name = |word: &str| word.starts_with(|c: char| c.is_alphanumeric() || c == '_');
    let is_action = |word: &str| word.starts_with('"') || is_name(word);
    keyword && words.next().is_some_and(is_name) && words.next().is_some_and(is_action)
}

/// `link A: text @ address` and `links A: {...}`: menu of a participant.
fn is_menu(line: &str) -> bool {
    let line = line.trim_start();
    ["link ", "links ", "properties ", "details "]
        .iter()
        .any(|word| line.starts_with(word))
        && line.contains(':')
        && !line.contains("->")
}

/// Removes the tags that only change the look of a text. `<br>` stays.
fn without_tags(line: &str) -> String {
    const TAGS: &[&str] = &[
        "b", "i", "u", "s", "em", "strong", "small", "big", "sub", "sup", "span", "font", "div",
        "p", "center", "code", "mark", "del", "a", "img",
    ];
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(start) = rest.find('<') {
        let (before, tag) = rest.split_at(start);
        out.push_str(before);
        let inner = tag[1..].strip_prefix('/').unwrap_or(&tag[1..]);
        let end = inner.find(|c: char| !c.is_ascii_alphanumeric());
        let known = end.is_some_and(|end| {
            TAGS.contains(&inner[..end].to_ascii_lowercase().as_str())
                && inner[end..].starts_with([' ', '>', '/'])
        });
        // A tag has no other `<`.
        let close = tag.find('>').filter(|at| !tag[1..*at].contains('<'));
        match close.filter(|_| known) {
            Some(close) => rest = &tag[close + 1..],
            None => {
                out.push('<');
                rest = &tag[1..];
            }
        }
    }
    out + rest
}

/// Removes `fa:fa-car`: the font of these icons is not there.
fn without_icons(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find(":fa-") {
        let before = &rest[..at];
        let name = &rest[at + 4..];
        let prefix = ["fa", "fab", "fas", "far", "fal", "fad", "fak"]
            .into_iter()
            .filter(|p| before.ends_with(p))
            .max_by_key(|p| p.len());
        let start = prefix.map_or(at, |p| at - p.len());
        let is_word = before[..start].ends_with(|c: char| c.is_alphanumeric());
        if prefix.is_none() || is_word {
            out.push_str(&rest[..at + 4]);
            rest = name;
            continue;
        }
        out.push_str(&before[..start]);
        let end = name.find(|c: char| !c.is_ascii_alphanumeric() && c != '-');
        rest = name[end.unwrap_or(name.len())..].trim_start_matches(' ');
    }
    out + rest
}

/// Checks an image and gives it the font of the document. Returns it with its
/// width and its height.
fn finish(svg: &str, fonts: &str) -> Result<(String, f64, f64), String> {
    /// Elements that show another file, or that Typst does not draw.
    const REFUSED: &[&str] = &["image", "feImage", "script", "foreignObject"];
    const UNREADABLE: &str = "the drawing cannot be read";

    // Typst source uses this character for the lines.
    let mut svg = svg.replace('\0', "");
    // Some texts with a `<` are escaped twice, and would show `&lt;`.
    for sign in ["lt;", "gt;", "amp;"] {
        svg = svg.replace(&format!("&amp;{sign}"), &format!("&{sign}"));
    }
    let xml = roxmltree::Document::parse(&svg).map_err(|_| UNREADABLE)?;
    let mut edits: Edits = Vec::new();
    for node in xml.descendants().filter(|n| n.is_element()) {
        if REFUSED.contains(&node.tag_name().name()) {
            return Err("the diagram holds an image or HTML code".to_string());
        }
        // Such a text would be cut in two by its vertical shift.
        let shift = node.text().is_some_and(is_right_to_left);
        if let Some(edit) = shift.then(|| without_shift(node)).flatten() {
            edits.extend(edit);
        }
        for attribute in node.attributes() {
            match attribute.name() {
                "font-family" => edits.push((attribute.range_value(), fonts.to_string())),
                "style" => {
                    let range = attribute.range_value();
                    let style = svg.get(range.clone()).unwrap_or_default();
                    edits.push((range, with_fonts(style, fonts)));
                }
                _ => {}
            }
        }
        if node.tag_name().name() == "style" {
            for text in node.children().filter(|n| n.is_text()) {
                let range = text.range();
                let style = svg.get(range.clone()).unwrap_or_default();
                edits.push((range, with_fonts(style, fonts)));
            }
        }
    }
    edits.sort_by_key(|(range, _)| range.start);
    // Several texts can have the same position.
    edits.dedup_by(|a, b| a.0 == b.0);
    let mut edited = String::with_capacity(svg.len());
    let mut done = 0;
    for (range, text) in edits {
        edited.push_str(svg.get(done..range.start).ok_or(UNREADABLE)?);
        edited.push_str(&text);
        done = range.end;
    }
    edited.push_str(svg.get(done..).ok_or(UNREADABLE)?);
    let image =
        SvgImage::new(Bytes::from_string(edited.clone())).map_err(|_| UNREADABLE.to_string())?;
    let (width, height) = (image.width(), image.height());
    let drawn = image.tree().root().abs_stroke_bounding_box();
    let blank = drawn.width() == 0.0 && drawn.height() == 0.0 && !edited.contains("<text");
    if blank || !(width >= 1.0 && height >= 1.0 && width.max(height) <= 1e6) {
        return Err("the diagram is empty".to_string());
    }
    Ok((edited, width, height))
}

/// Edits of an image: bytes, and what replaces them.
type Edits = Vec<(Range<usize>, String)>;

/// Whether a text has Hebrew or Arabic letters.
fn is_right_to_left(text: &str) -> bool {
    text.chars().any(
        |c| matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}'),
    )
}

/// Puts the vertical shift `dy` of a text in its position `y`.
fn without_shift(node: roxmltree::Node) -> Option<Edits> {
    let holder = node.ancestors().find(|n| n.has_attribute("dy"))?;
    let size = node
        .ancestors()
        .find_map(|n| {
            n.attribute("font-size")?
                .trim_end_matches("px")
                .parse()
                .ok()
        })
        .unwrap_or(TEXT);
    let pixels = |text: &str| -> Option<f64> {
        match text.strip_suffix("em") {
            Some(number) => Some(number.parse::<f64>().ok()? * size),
            None => text.trim_end_matches("px").parse().ok(),
        }
    };
    let dy = holder.attribute_node("dy")?;
    // The position can be the one of the parent, for a first line.
    let first = holder.prev_sibling_element().is_none();
    let y = match (holder.attribute_node("y"), first) {
        (Some(y), _) => y,
        (None, true) => holder.parent_element()?.attribute_node("y")?,
        (None, false) => return None,
    };
    let place = pixels(y.value())? + pixels(dy.value())?;
    Some(vec![
        (y.range_value(), place.to_string()),
        (dy.range_value(), "0".to_string()),
    ])
}

/// Style with other fonts.
fn with_fonts(style: &str, fonts: &str) -> String {
    const NAME: &str = "font-family:";
    let mut out = String::with_capacity(style.len());
    let mut rest = style;
    while let Some(at) = rest.find(NAME) {
        let (before, value) = rest.split_at(at + NAME.len());
        out.push_str(before);
        out.push_str(fonts);
        // `&quot;` holds a semicolon.
        let mut end = 0;
        while let Some(at) = value[end..].find([';', '}']) {
            end += at;
            let entity = value[..end].rfind('&').map(|at| &value[at + 1..end]);
            if value[end..].starts_with(';') && matches!(entity, Some("quot" | "apos" | "#39")) {
                end += 1;
                continue;
            }
            break;
        }
        if value[end..].find([';', '}']) != Some(0) {
            end = value.len();
        }
        rest = &value[end..];
    }
    out + rest
}

/// Texts written in a diagram, in the order of the drawing, once each.
fn labels(svg: &str) -> String {
    const MAX: usize = 600;
    let Ok(xml) = roxmltree::Document::parse(svg) else {
        return String::new();
    };
    let mut seen = HashSet::new();
    let mut out = String::new();
    for text in xml.descendants().filter(|n| n.has_tag_name((SVG, "text"))) {
        let mut words = Vec::new();
        for part in text.descendants().filter(|n| n.is_text()) {
            words.extend(part.text().unwrap_or_default().split_whitespace());
        }
        let label = words.join(" ");
        if !label.contains(char::is_alphanumeric) || !seen.insert(label.clone()) {
            continue;
        }
        if out.chars().count() + label.chars().count() > MAX {
            out.push_str(if out.is_empty() { "" } else { ", ..." });
            break;
        }
        out.push_str(if out.is_empty() { "" } else { ", " });
        out.push_str(&label);
    }
    out
}

/// Description of a diagram: the one it gives, its title, or else its kind and
/// the texts that it shows.
fn alt(source: &str, svg: &str) -> String {
    let lines: Vec<&str> = source.lines().map(str::trim).collect();
    let value = |key: &str| {
        lines.iter().find_map(|line| {
            let text = line.strip_prefix(key)?.trim_start().strip_prefix(':')?;
            let text = text.trim();
            let inside = |quote: char| text.strip_prefix(quote)?.strip_suffix(quote);
            let text = inside('"').or(inside('\'')).unwrap_or(text);
            (!text.is_empty()).then(|| text.to_string())
        })
    };
    // `accDescr { ... }` can have several lines.
    let block = || {
        let start = lines
            .iter()
            .position(|l| l.strip_prefix("accDescr").is_some_and(|l| l.trim() == "{"))?;
        let text: Vec<&str> = lines[start + 1..]
            .iter()
            .take_while(|line| !line.contains('}'))
            .copied()
            .collect();
        Some(text.join(" "))
    };
    let title = value("accTitle").or(value("title"));
    let texts: Vec<String> = title
        .into_iter()
        .chain(value("accDescr").or_else(block))
        .collect();
    if texts.is_empty() {
        return match labels(svg) {
            labels if labels.is_empty() => format!("Mermaid diagram: {}", kind(source)),
            labels => format!("Mermaid diagram: {}. Labels: {labels}", kind(source)),
        };
    }
    texts.join(". ")
}

/// Why a diagram cannot be drawn, in one short line.
fn describe(error: &RenderError) -> String {
    const MAX: usize = 200;
    let text = match error {
        RenderError::NoDiagram => "unknown kind of diagram".to_string(),
        RenderError::Cancelled(_) => TOO_LONG.to_string(),
        RenderError::ResourceLimitExceeded(_) => TOO_LARGE.to_string(),
        error => match error.to_string() {
            text if text.contains("maxEdges") => TOO_LARGE.to_string(),
            text if text.contains("capability `math`") => {
                "a diagram cannot hold LaTeX formulas".to_string()
            }
            text => text,
        },
    };
    let words: Vec<&str> = text.split_whitespace().collect();
    let line = words.join(" ");
    let short: String = line.chars().filter(|c| !c.is_control()).take(MAX).collect();
    if short.len() < line.len() {
        short + "..."
    } else {
        short
    }
}

/// Fonts that measure the text as Typst will show it.
struct Faces {
    /// Regular, bold, italic, and both.
    faces: [Option<Font>; 4],
}

impl Faces {
    /// First of the fonts that is known, or the default one.
    fn find(names: &[String]) -> Self {
        static OWN: OnceLock<FontStore> = OnceLock::new();
        static SYSTEM: OnceLock<FontStore> = OnceLock::new();
        let own = OWN.get_or_init(|| {
            let mut fonts = FontStore::new();
            let data = embedded_fonts().flat_map(|data| Font::iter(Bytes::new(data)));
            fonts.extend(data.map(|font| {
                let info = font.info().clone();
                (font, info)
            }));
            fonts.extend(embedded());
            fonts
        });
        // Searching the system takes time.
        let installed = || {
            SYSTEM.get_or_init(|| {
                let mut fonts = FontStore::new();
                fonts.extend(system());
                fonts
            })
        };
        let known =
            |fonts: &FontStore, name: &str| fonts.book().contains_family(&name.to_lowercase());
        for name in names {
            for name in [Some(name.as_str()), substitute(name)]
                .into_iter()
                .flatten()
            {
                if known(own, name) {
                    return Self::load(own, name);
                }
                if known(installed(), name) {
                    return Self::load(installed(), name);
                }
            }
        }
        Self::load(own, FONT)
    }

    fn load(fonts: &FontStore, name: &str) -> Self {
        let face = |style, weight| {
            let variant = FontVariant {
                style,
                weight,
                ..Default::default()
            };
            let index = fonts.book().select(&name.to_lowercase(), variant)?;
            fonts.font(index)
        };
        Self {
            faces: [
                face(FontStyle::Normal, FontWeight::REGULAR),
                face(FontStyle::Normal, FontWeight::BOLD),
                face(FontStyle::Italic, FontWeight::REGULAR),
                face(FontStyle::Italic, FontWeight::BOLD),
            ],
        }
    }

    /// Width of a line of text.
    fn width(&self, text: &str, style: &TextStyle) -> f64 {
        let bold = style.font_weight.as_deref().is_some_and(|weight| {
            weight.starts_with("bold") || weight.trim().parse().is_ok_and(|w: f64| w >= 600.0)
        });
        let italic = style
            .font_style
            .as_deref()
            .is_some_and(|style| style.starts_with("italic") || style.starts_with("oblique"));
        let font = self.faces[usize::from(bold) + 2 * usize::from(italic)].as_ref();
        let face = font.and_then(|font| ttf_parser::Face::parse(font.data(), font.index()).ok());
        let advance = |c: char| {
            let known = face.as_ref().and_then(|face| {
                let advance = face.glyph_hor_advance(face.glyph_index(c)?)?;
                Some(f64::from(advance) / f64::from(face.units_per_em()))
            });
            known.unwrap_or(match c {
                // Written by another font: the usual width of the characters.
                '\u{300}'..='\u{36f}' | '\u{200b}'..='\u{200f}' | '\u{fe00}'..='\u{fe0f}' => 0.0,
                '\u{1100}'..='\u{11ff}' | '\u{2e80}'.. => 1.0,
                _ => 0.6,
            })
        };
        text.chars().map(advance).sum::<f64>() * style.font_size.max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kind_comes_after_the_header() {
        assert_eq!(kind("flowchart LR\nA-->B"), "flowchart");
        assert_eq!(kind("\n---\ntitle: x\n---\n%% note\npie title x"), "pie");
        assert_eq!(kind("%%{init: {\n'a': 1}\n}%%\ngraph TD"), "graph");
        assert_eq!(kind(""), "");
    }

    #[test]
    fn tags_icons_and_links_are_removed() {
        assert_eq!(
            without_tags("a<b>c</b><br/>d <I class='x'>e</I>"),
            "ac<br/>d e"
        );
        assert_eq!(
            without_tags("A <|-- B : <<x>> a < b > c"),
            "A <|-- B : <<x>> a < b > c"
        );
        assert_eq!(without_tags("é<b"), "é<b");
        assert_eq!(without_icons("A[fa:fa-car Car] fab:fa-x"), "A[Car] ");
        assert_eq!(without_icons("sofa:fa-b x:fa-"), "sofa:fa-b x:fa-");
        assert!(is_link("  click A \"https://x\" \"tip\""));
        assert!(is_link("click A call f()"));
        assert!(!is_link("click --> B"));
        assert!(!is_link("click A"));
        assert!(!is_menu("link ->> B: x"));
    }

    #[test]
    fn a_diagram_can_choose_its_theme() {
        let init = "%%{init: {'theme': 'forest'}}%%
graph LR";
        assert_eq!(chosen_theme(init), Some("forest"));
        let header = "---
config:
  theme: dark
---
graph LR";
        assert_eq!(chosen_theme(header), Some("dark"));
        assert_eq!(
            chosen_theme(
                "%%{init: {'themeVariables': {}}}%%
graph LR"
            ),
            None
        );
        assert_eq!(
            chosen_theme(
                "graph LR
A[the theme: x]"
            ),
            None
        );
    }

    #[test]
    fn only_lengths_become_code() {
        assert_eq!(read_length(" 80 % ").as_deref(), Some("80%"));
        assert_eq!(read_length("9.5pt").as_deref(), Some("9.5pt"));
        for text in ["auto", "", "0pt", "-1pt", "1pt)", "1fr", "nan", "1.2.3pt"] {
            assert_eq!(read_length(text), None, "{text}");
        }
    }

    #[test]
    fn fonts_of_a_style_are_replaced() {
        assert_eq!(
            with_fonts("a{font-family:&quot;x&quot;,b;c:d}e{font-family:f}g", "F"),
            "a{font-family:F;c:d}e{font-family:F}g"
        );
        assert_eq!(
            with_fonts("font-family:&quot;x&quot;", "F"),
            "font-family:F"
        );
    }
}
