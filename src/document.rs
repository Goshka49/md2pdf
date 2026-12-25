//! Document: settings, template and Markdown, assembled in one Typst source.

use crate::access::{Access, Refusal};
use crate::convert::{self, convert, convert_chapters, Chapter, ConvertOptions, ConvertResult};
use crate::escape::{escape_string, escape_text};
use crate::layout::BlockLayout;
use crate::meta::{self, Metadata, Value};
use crate::pages::{self, Origin, Place};
use crate::settings::{self, Source};
use crate::source::Use;
use crate::standards::Standards;
use crate::template::{self, Template};
use crate::{
    attachments, bibliography, choices, compile, layout, lists, math, mermaid, refs, remote, shown,
    storage, Args,
};

use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};

/// Default Typst style, entirely replaced by `--style`.
pub const DEFAULT_STYLE: &str = include_str!("../assets/style.typ");

/// Settings shared by all documents: quotes stay straight, as in the Markdown,
/// and a very long word of code (hash, token) can be split instead of leaving
/// the page. A centered table (with a caption) keeps its cells aligned, and cells
/// are never justified: in a narrow column, that only spreads the words out.
///
/// `md2pdf-table` lays out the tables of the document. Typst gives the same width
/// to all the columns that have to wrap, even when a word does not fit and runs
/// over the next column. Here, no column is narrower than its longest word, as
/// long as the page allows it. Otherwise, the words that are too long are split.
const PRELUDE: &str = r#"#set smartquote(enabled: false)
#show table: set align(start)
#show table: set par(justify: false)
#let md2pdf-column-width(cells) = measure(table(columns: 1, ..cells)).width
#let md2pdf-min-widths(words) = words.map(md2pdf-column-width)
#let md2pdf-table(words, it) = layout(size => {
  let room = size.width
  if measure(it).width <= room + 0.01pt { return it }
  let (children, ..options) = it.fields()
  let count = words.len()
  let cells = children.map(c => if c.func() == table.header { c.children } else { (c,) }).join()
  let min = md2pdf-min-widths(words)
  let max = range(count).map(i => {
    let column = cells.enumerate().filter(((n, _)) => calc.rem(n, count) == i)
    calc.max(min.at(i), md2pdf-column-width(column.map(((_, c)) => c)))
  })
  // Same width for all, within the limits of each column.
  let share(low, high) = {
    let at(level) = low.zip(high).map(((l, h)) => calc.clamp(level.pt(), l.pt(), h.pt()) * 1pt)
    let (a, b) = (0pt, room)
    for _ in range(40) {
      let level = (a + b) / 2
      if at(level).sum() > room { b = level } else { a = level }
    }
    at(a)
  }
  let split = min.sum() > room
  let widths = if split { share(min.map(_ => 0pt), min) } else { share(min, max) }
  let inset = md2pdf-column-width(([],))
  show table.cell: cell => {
    if not split or widths.at(cell.x) > min.at(cell.x) - 0.01pt { return cell }
    let inner = widths.at(cell.x) - inset - 1em.to-absolute()
    show regex("[^\s\u{200b}]{2,}"): word => context {
      if measure(word).width <= inner { return word }
      // One break per line, so that a copied word stays as clean as possible.
      let (lines, line) = ((), "")
      for cluster in word.text.clusters() {
        if line != "" and measure(line + cluster).width > inner {
          lines.push(line)
          line = ""
        }
        line += cluster
      }
      (..lines, line).join("\u{200b}")
    }
    cell
  }
  table(..options, columns: widths, ..children)
})
#show raw: it => {
  show regex("[^\s\u{200b}]{50,}"): word => word.text.clusters().join("\u{200b}")
  it
}
"#;

/// Assembles the full Typst source.
///
/// `head` holds the Typst code that comes before the template: the properties
/// of the PDF, and what the converted Markdown calls. `style` replaces the
/// default style. With another template, which brings its
/// own layout, it is applied afterwards to adjust it. `rules` come between the
/// template and `style`.
pub fn assemble(
    template: &Template,
    style: Option<&str>,
    lang: &str,
    head: &str,
    meta: &str,
    rules: &str,
    body: &str,
) -> String {
    let apply = format!(
        "#import \"{}\": template\n#show: template.with({meta})\n{rules}",
        template.entry()
    );
    let layout = if template.is_default() {
        format!("{}\n\n{apply}", style.unwrap_or(DEFAULT_STYLE))
    } else {
        format!("{apply}\n\n{}", style.unwrap_or(""))
    };
    // `pt-BR`: language, then region.
    let set_lang = match lang.split_once('-') {
        Some((lang, region)) => format!(
            "#set text(lang: \"{}\", region: \"{}\")\n",
            escape_string(lang),
            escape_string(region)
        ),
        None => format!("#set text(lang: \"{}\")\n", escape_string(lang)),
    };
    format!("{PRELUDE}{set_lang}{head}{layout}\n\n{body}\n")
}

/// Title and author of the PDF. They are set here, and not only by the template,
/// so that they are there with any of them and for a title that stays in the
/// text (`heading`).
fn properties(meta: &Metadata, heading: Option<&str>) -> String {
    let line = |text: &str| {
        // A text over several lines is Markdown.
        let text = match text.trim() {
            text if text.contains('\n') => convert::plain_text(text),
            text => text.to_string(),
        };
        let words: Vec<&str> = text.split_whitespace().collect();
        escape_string(&words.join(" "))
    };
    let mut out = String::new();
    if let Some(title) = meta.text("title").or(heading) {
        out.push_str(&format!("#set document(title: \"{}\")\n", line(title)));
    }
    let authors = match meta.get("author") {
        Some(Value::List(authors)) => authors.as_slice(),
        Some(author) => std::slice::from_ref(author),
        None => &[],
    };
    let authors: String = authors
        .iter()
        .filter_map(|author| match author {
            Value::Text(name) => Some(format!("\"{}\", ", line(name))),
            _ => None,
        })
        .collect();
    if !authors.is_empty() {
        out.push_str(&format!("#set document(author: ({authors}))\n"));
    }
    out
}

/// Functions that draw the parts of the Markdown that Typst has no element for,
/// with their settings. They come before the template, whose settings can hold
/// Markdown too.
fn elements(meta: &Metadata) -> String {
    let look = settings::elements(meta).to_typst(&mut |text| escape_text(text));
    format!(
        "#import \"/@templates/report/elements.typ\": elements\n\
         #let (alert: md2pdf-alert, details: md2pdf-details, kbd: md2pdf-kbd) = elements({look})\n"
    )
}

/// Name of the settings file shared by a folder of documents.
pub const CONFIG_FILE: &str = "md2pdf.yaml";

/// Markdown to convert, from a file or from another source.
pub struct Input {
    /// File, unless it is the standard input.
    pub path: Option<PathBuf>,
    pub text: String,
    /// Canonical folder that its relative paths start from.
    pub base_dir: PathBuf,
}

impl Input {
    /// Name in the messages.
    fn name(&self) -> String {
        match &self.path {
            Some(path) => shown(path),
            None => "<stdin>".to_string(),
        }
    }

    /// Its place, without following a link: the one that other files name.
    fn place(&self) -> Option<PathBuf> {
        Some(self.base_dir.join(self.path.as_ref()?.file_name()?))
    }

    /// Reads a file, or the standard input for `-`.
    pub fn read(path: &Path) -> Result<Self> {
        if path.as_os_str() == "-" {
            return Self::read_from(std::io::stdin().lock());
        }
        if !path.exists() {
            bail!("input file does not exist: {}", path.display());
        }
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("cannot read {}", path.display()))?;
        let base_dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .canonicalize()
            .with_context(|| format!("cannot access folder: {}", path.display()))?;
        Ok(Self {
            path: Some(path.to_path_buf()),
            text,
            base_dir,
        })
    }

    /// Markdown of the standard input: its paths start from the current folder.
    fn read_from(mut stdin: impl std::io::Read) -> Result<Self> {
        let mut data = Vec::new();
        stdin
            .read_to_end(&mut data)
            .context("cannot read the standard input")?;
        let Ok(text) = String::from_utf8(data) else {
            bail!("the standard input is not UTF-8 text");
        };
        let base_dir = Path::new(".")
            .canonicalize()
            .context("cannot access the current folder")?;
        Ok(Self {
            path: None,
            text,
            base_dir,
        })
    }
}

/// Document ready to compile.
pub struct Document {
    pub source: String,
    /// Lines of the Markdown file: byte offset in `source` and 1-based line,
    /// in ascending order.
    pub lines: Vec<(usize, usize)>,
    /// With several inputs, where each one starts in `source`, and its name in
    /// the messages. In ascending order.
    pub chapters: Vec<(usize, String)>,
    /// Files that the document can read.
    pub access: Access,
    pub template: Template,
    pub standards: Standards,
    /// Files that the PDF will hold.
    pub attached: Vec<String>,
    /// Settings file of a parent folder, if one is used.
    pub config: Option<PathBuf>,
    pub warnings: Vec<String>,
}

impl Document {
    /// Document made of one input, or of several ones as `--merge` does.
    pub fn new(args: &Args, inputs: &[Input]) -> Result<Self> {
        build(args, inputs)
    }
}

/// Shared settings: the nearest `md2pdf.yaml`, in the document folder or a
/// parent folder.
fn load_config(base_dir: &Path, open: impl Fn(&Path) -> Access) -> Result<(Metadata, PathBuf)> {
    let Some(path) = base_dir
        .ancestors()
        .map(|dir| dir.join(CONFIG_FILE))
        .find(|p| p.is_file())
    else {
        return Ok((Metadata::default(), base_dir.to_path_buf()));
    };
    // The document can show all the values of this file: a link would let it read
    // any YAML file of the user.
    let folder = path.parent().unwrap_or(base_dir);
    if open(folder).resolve(&path) == Err(Refusal::Outside) {
        bail!("{}", template::outside(&path));
    }
    read_config(&path)
}

/// Settings for all the documents of the user, in the storage folder.
fn load_user_config() -> Result<(Metadata, PathBuf)> {
    match storage::places(CONFIG_FILE).find(|p| p.is_file()) {
        Some(path) => read_config(&path),
        None => Ok(Default::default()),
    }
}

/// Settings of a file, and the folder their paths are relative to.
fn read_config(path: &Path) -> Result<(Metadata, PathBuf)> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    let config = meta::parse_file(&text).with_context(|| path.display().to_string())?;
    let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
    Ok((config, dir))
}

/// Settings key with the folders that all documents can read. Only the user can
/// set it, in the storage folder.
const ALLOW: &str = "allow";

/// Folders allowed by the command line, then by the settings of the user.
fn allowed_folders(
    args: &Args,
    user_config: &mut Metadata,
    user_dir: &Path,
    warnings: &mut Vec<String>,
) -> Result<Vec<PathBuf>> {
    let mut folders = Vec::new();
    for folder in &args.allow {
        if !folder.is_dir() {
            bail!("--allow: folder not found: {}", folder.display());
        }
        folders.push(folder.clone());
    }
    let values = match user_config.remove(ALLOW) {
        Some(Value::List(values)) => values,
        Some(value) => vec![value],
        None => Vec::new(),
    };
    for value in values {
        let Value::Text(folder) = value else { continue };
        let folder = user_dir.join(folder);
        if folder.is_dir() {
            folders.push(folder);
        } else {
            warnings.push(format!("{ALLOW}: folder not found: {}", folder.display()));
        }
    }
    Ok(folders)
}

/// Text of an input after the first one, without its header.
struct Following<'a> {
    input: &'a Input,
    markdown: &'a str,
    first_line: usize,
    title: Option<String>,
}

impl<'a> Following<'a> {
    /// The header of the first input counts for the whole PDF: only the title is
    /// read in the others.
    fn read(input: &'a Input, warnings: &mut Vec<String>) -> Result<Self> {
        let (mut meta, markdown) = meta::split(&input.text).with_context(|| input.name())?;
        let title = match meta.remove("title") {
            Some(Value::Text(title)) if !title.trim().is_empty() => Some(title),
            _ => None,
        };
        if !meta.0.is_empty() {
            let keys: Vec<&str> = meta.0.iter().map(|(key, _)| key.as_str()).collect();
            warnings.push(format!(
                "{}: only the header of the first file counts, ignored here: {}",
                input.name(),
                keys.join(", ")
            ));
        }
        Ok(Self {
            input,
            markdown,
            first_line: first_line(input, markdown),
            title,
        })
    }
}

/// Line where the Markdown starts: lines are counted in the file, header
/// included.
fn first_line(input: &Input, markdown: &str) -> usize {
    let header = &input.text[..input.text.len() - markdown.len()];
    header.matches('\n').count() + 1
}

/// Whether each merged file starts on a new page.
fn breaks_pages(meta: &Metadata) -> bool {
    let Some(Value::Map(merge)) = meta.get("merge") else {
        return true;
    };
    let value = merge.iter().find(|(key, _)| key == "page-break");
    !settings::is_false(value.map(|(_, value)| value))
}

/// Text of the document, from the ones of its chapters.
#[derive(Default)]
struct Body {
    text: String,
    /// See `Document`: the offsets are the ones in `text`.
    lines: Vec<(usize, usize)>,
    chapters: Vec<(usize, String)>,
}

impl Body {
    fn new(results: &[ConvertResult], inputs: &[Input], new_page: bool) -> Self {
        let mut body = Self::default();
        for (result, input) in results.iter().zip(inputs) {
            if !body.chapters.is_empty() {
                let page = if new_page {
                    "#pagebreak(weak: true)\n\n"
                } else {
                    ""
                };
                body.text.push_str(&format!("\n{page}"));
            }
            let start = body.text.len();
            body.chapters.push((start, input.name()));
            body.lines
                .extend(result.lines.iter().map(|(at, line)| (start + at, *line)));
            body.text.push_str(&result.body);
        }
        body
    }
}

/// Warnings of the chapters. With several ones, each has the name of its file.
fn chapter_warnings(results: Vec<ConvertResult>, inputs: &[Input]) -> Vec<String> {
    let mut warnings = Vec::new();
    for (result, input) in results.into_iter().zip(inputs) {
        warnings.extend(result.warnings.into_iter().map(|warning| {
            match warning
                .strip_prefix("line ")
                .and_then(|w| w.split_once(": "))
            {
                _ if inputs.len() == 1 => warning,
                Some((line, message)) => format!("{}:{line}: {message}", input.name()),
                None => format!("{}: {warning}", input.name()),
            }
        }));
    }
    warnings
}

/// Reads the Markdown, its settings and its template, measures its blocks and
/// produces the Typst source. Several inputs become the chapters of one document.
pub fn build(args: &Args, inputs: &[Input]) -> Result<Document> {
    let [input, others @ ..] = inputs else {
        bail!("missing input file");
    };
    let split = meta::split(&input.text);
    let (mut meta, markdown) = if others.is_empty() {
        split?
    } else {
        split.with_context(|| input.name())?
    };
    let base_dir = input.base_dir.clone();
    let (mut user_config, user_dir) = load_user_config()?;

    // The document only reads its folder and those that the user allows. The
    // settings and the template read theirs.
    let mut warnings = Vec::new();
    let others = others
        .iter()
        .map(|input| Following::read(input, &mut warnings))
        .collect::<Result<Vec<_>>>()?;
    let allowed = allowed_folders(args, &mut user_config, &user_dir, &mut warnings)?;
    let open = |folder: &Path| {
        let mut access = Access::new(folder);
        allowed.iter().for_each(|f| access.allow_folder(f));
        access
    };
    let (mut config, config_dir) = load_config(&base_dir, open)?;
    // Only the user can let the documents use the network.
    let remote = remote::Options::read(args, &mut user_config, &mut warnings);
    for source in [&mut meta, &mut config] {
        if source.remove(remote::KEY).is_some() {
            warnings.push(format!(
                "`{}` is ignored here: use --remote-images, or the {CONFIG_FILE} of the \
                 storage folder",
                remote::KEY
            ));
        }
        if source.remove(ALLOW).is_some() {
            warnings.push(format!(
                "`{ALLOW}` is ignored here: use --allow, or the {CONFIG_FILE} of the storage folder"
            ));
        }
    }
    // Kept as written, to tell where a wrong value is.
    let has_template = |settings: &Metadata| settings.text("template").is_some();
    let mut sources = vec![
        Source {
            place: "the header of the document".to_string(),
            own: true,
            settings: meta.clone(),
        },
        Source {
            place: config_dir.join(CONFIG_FILE).display().to_string(),
            // Shared settings can be meant for another template.
            own: args.template.is_none() && !has_template(&meta),
            settings: config.clone(),
        },
        Source {
            place: user_dir.join(CONFIG_FILE).display().to_string(),
            own: false,
            settings: user_config.clone(),
        },
    ];
    let doc_access = open(&base_dir);
    let config_access = open(&config_dir);

    // Precedence: command line, document, settings of the folder, settings of
    // the user, template. A path is relative to the place where it is written.
    let mut template = match (
        &args.template,
        meta.text("template"),
        config.text("template"),
        user_config.text("template"),
    ) {
        (Some(spec), ..) => Template::find(spec, Path::new("."), None)?,
        (None, Some(spec), ..) => Template::find(spec, &base_dir, Some(&doc_access))?,
        (None, None, Some(spec), _) => Template::find(spec, &config_dir, Some(&config_access))?,
        (None, None, None, Some(spec)) => Template::find(spec, &user_dir, None)?,
        (None, None, None, None) => Template::default(),
    };
    template.allow(&allowed);
    // All that is read in the end: Typst code has no access to anything else.
    let mut access = doc_access.clone();
    // The converter only lets each chapter read its own folder.
    others
        .iter()
        .for_each(|other| access.allow_folder(&other.input.base_dir));
    let mut page_access = Access::default();
    allowed.iter().for_each(|f| page_access.allow_folder(f));
    if let Some(dir) = template.dir() {
        access.allow_folder(dir);
        page_access.allow_folder(dir);
    }
    let place = Place {
        dir: base_dir.clone(),
        origin: Origin::Limited(doc_access.clone()),
    };
    pages::resolve_paths(&mut meta, &place, &mut access)?;
    let place = Place {
        dir: config_dir.clone(),
        origin: Origin::Limited(config_access),
    };
    pages::resolve_paths(&mut config, &place, &mut access).context(CONFIG_FILE)?;
    let place = Place {
        dir: user_dir.clone(),
        origin: Origin::Trusted,
    };
    pages::resolve_paths(&mut user_config, &place, &mut access)
        .with_context(|| user_dir.join(CONFIG_FILE).display().to_string())?;
    meta.add_defaults(config);
    meta.add_defaults(user_config);
    let (mut settings, template_dir) = template.settings()?;
    sources.push(Source {
        place: template_dir.join(template::SETTINGS).display().to_string(),
        own: false,
        settings: settings.clone(),
    });
    let origin = open(&template_dir);
    let place = Place {
        dir: template_dir,
        origin: if template.is_stored() {
            Origin::Stored(origin)
        } else {
            Origin::Limited(origin)
        },
    };
    pages::resolve_paths(&mut settings, &place, &mut access).context(template::SETTINGS)?;
    let mut meta_warnings = warnings;
    let optional = choices::apply(&mut meta, settings, &mut meta_warnings);
    if args.toc || args.no_toc {
        meta.set("toc", Value::Bool(args.toc));
    }
    // The language drives hyphenation and every text generated in the PDF.
    if let Some(lang) = &args.lang {
        let lang = ("lang".to_string(), Value::Text(lang.clone()));
        meta.set("lang", lang.1.clone());
        sources.push(Source {
            place: "the command line".to_string(),
            settings: Metadata(vec![lang]),
            own: false,
        });
    }
    let lang = match meta.text("lang") {
        Some(lang) => lang.trim().to_string(),
        None => {
            let texts = std::iter::once(markdown).chain(others.iter().map(|o| o.markdown));
            detect_language(&texts.collect::<Vec<_>>().join("\n\n")).to_string()
        }
    };
    meta.set("lang", Value::Text(lang.clone()));
    settings::check(&sources, &meta, &template, &access, &mut meta_warnings)?;
    let style = match &args.style {
        Some(path) => Some(
            std::fs::read_to_string(path)
                .with_context(|| format!("cannot read style {}", path.display()))?,
        ),
        None => None,
    };

    let title = meta.text("title").map(str::to_string);
    // The default template leaves the title in the text, unless something is
    // asked about it: a title is not numbered as the sections are.
    let is_set = |key| match meta.get(key) {
        None | Some(Value::Null) => false,
        value => !settings::is_false(value),
    };
    let takes_title = title.is_some() || is_set("numbering") || is_set("title-style");
    let opts = ConvertOptions {
        auto_landscape: !settings::is_false(meta.get("auto-landscape")),
        extract_title: takes_title || !template.is_default(),
        keep_heading: !others.is_empty(),
        title,
        base_dir: base_dir.clone(),
        absolute_images: false,
        access: doc_access,
        first_line: Some(first_line(input, markdown)),
        math: math::is_enabled(&meta),
        mermaid: mermaid::Options::read(&meta),
        remote,
        bibliography: bibliography::Options::read(&meta, &access, &mut meta_warnings)?,
        prefix: String::new(),
    };
    let mut chapters = vec![Chapter {
        markdown,
        opts: opts.clone(),
        file: input.place(),
        title: None,
    }];
    chapters.extend(others.iter().enumerate().map(|(i, other)| Chapter {
        markdown: other.markdown,
        opts: ConvertOptions {
            extract_title: false,
            base_dir: other.input.base_dir.clone(),
            // Typst starts from the folder of the first chapter.
            absolute_images: true,
            access: open(&other.input.base_dir),
            first_line: Some(other.first_line),
            prefix: format!("c{}-", i + 2),
            ..opts.clone()
        },
        file: other.input.place(),
        title: other.title.clone(),
    }));
    let mut results = convert_chapters(&chapters, &[]);
    let opening = &results[0];
    // Without a title in the settings, or with `false`, which removes it, the one
    // taken from the text must not be lost.
    if let (Some(title), None) = (&opening.title, meta.text("title")) {
        meta.set("title", Value::Text(title.clone()));
    }
    let title = opening.heading.as_deref();
    let standards = Standards::read(&args.pdf_standard, &meta, title, &mut meta_warnings)?;
    let attached = attachments::list(&meta);
    let head = properties(&meta, title)
        + &attachments::head(&meta)
        + &bibliography::head(&meta)
        + &elements(&meta)
        + &math::head(&meta)
        + &mermaid::head(&meta)
        + &refs::head(&meta);
    let texts = ConvertOptions {
        base_dir: opts.base_dir.clone(),
        access: opts.access.clone(),
        // `$name$` is a field there, not a formula.
        math: false,
        mermaid: opts.mermaid.clone(),
        remote: opts.remote.clone(),
        ..Default::default()
    };
    pages::render(
        &mut meta,
        &optional,
        &texts,
        &page_access,
        &mut meta_warnings,
    )?;
    let rules = lists::rules(&meta);
    // Lists that the template shows.
    let lists = refs::lists(&meta);
    let new_page = breaks_pages(&meta);
    let meta = meta_to_typst(&meta, &texts, &mut meta_warnings);
    let build = |body: &str| {
        assemble(
            &template,
            style.as_deref(),
            &lang,
            &head,
            &meta,
            &rules,
            body,
        )
    };

    let mut probes: Vec<String> = results.iter().flat_map(|r| r.probes.clone()).collect();
    let count = probes.len();
    probes.extend(
        lists
            .iter()
            .map(|(_, list)| format!("missing-probe(md2pdf-is-empty(\"{}\"))", list.name())),
    );
    let mut layouts = vec![BlockLayout::default(); probes.len()];
    // A failure is left to the final compilation, which knows its line.
    let mut measure = |which: &[usize], before: &str, goal| {
        let asked = which.iter().map(|&i| probes[i].as_str());
        let source = build(&format!("{before}{}", layout::probe_markup(asked)));
        let doc = compile::compile_step(&source, goal, &access, &template);
        let found = doc.map(|doc| layout::read(&doc)).unwrap_or_default();
        for (&i, found) in which.iter().zip(found) {
            layouts[i] = found;
        }
        convert_chapters(&chapters, &layouts[..count])
    };
    // The blocks first, without the document: this is faster, and the document is
    // then laid out in its final form. The Typst code of the user could make them
    // depend on the document.
    let has_code = style.is_some() || template.has_code();
    let (alone, linked): (Vec<usize>, Vec<usize>) =
        (0..probes.len()).partition(|&i| !has_code && layout::is_alone(&probes[i]));
    if !alone.is_empty() {
        results = measure(&alone, "", Use::Blocks);
        if !args.watch {
            compile::free_memory();
        }
    }
    if !linked.is_empty() {
        let body = Body::new(&results, inputs, new_page).text;
        results = measure(&linked, &body, Use::Probes);
    }
    for ((key, list), _) in lists
        .iter()
        .zip(&layouts[count..])
        .filter(|(_, e)| e.missing)
    {
        let what = list.name();
        meta_warnings.push(format!(
            "figures.{key}: the document has no {what} with a caption, the list is not shown"
        ));
    }
    let body = Body::new(&results, inputs, new_page);
    let mut warnings = chapter_warnings(results, inputs);
    warnings.extend(meta_warnings);
    let source = build(&body.text);
    // The body ends the source, followed by a line break.
    let start = source.len() - 1 - body.text.len();
    let lines = body.lines.into_iter().map(|(at, line)| (start + at, line));
    let mut places = body.chapters;
    places.iter_mut().for_each(|(at, _)| *at += start);
    if others.is_empty() {
        places.clear();
    }
    Ok(Document {
        lines: lines.collect(),
        source,
        chapters: places,
        access,
        template,
        standards,
        attached,
        config: (config_dir != base_dir).then(|| config_dir.join(CONFIG_FILE)),
        warnings,
    })
}

/// Languages that can be detected. A short list makes detection reliable on
/// short documents; any other language is set with `lang`.
const LANGUAGES: &[(whatlang::Lang, &str)] = {
    use whatlang::Lang::*;
    &[
        (Eng, "en"),
        (Fra, "fr"),
        (Deu, "de"),
        (Spa, "es"),
        (Ita, "it"),
        (Por, "pt"),
        (Nld, "nl"),
        (Pol, "pl"),
        (Ces, "cs"),
        (Swe, "sv"),
        (Dan, "da"),
        (Nob, "nb"),
        (Fin, "fi"),
        (Hun, "hu"),
        (Ron, "ro"),
        (Tur, "tr"),
        (Ell, "el"),
        (Rus, "ru"),
        (Ukr, "uk"),
        (Ara, "ar"),
        (Heb, "he"),
        (Cmn, "zh"),
        (Jpn, "ja"),
        (Kor, "ko"),
        (Vie, "vi"),
    ]
};

/// Language of the text, as a two-letter code. English when unsure.
fn detect_language(markdown: &str) -> &'static str {
    let allowed = LANGUAGES.iter().map(|(lang, _)| *lang).collect();
    whatlang::Detector::with_allowlist(allowed)
        .detect(&convert::plain_text(markdown))
        .filter(|info| info.is_reliable())
        .and_then(|info| LANGUAGES.iter().find(|(lang, _)| *lang == info.lang()))
        .map_or("en", |(_, code)| code)
}

/// Multi-line metadata texts are Markdown.
fn meta_to_typst(meta: &Metadata, opts: &ConvertOptions, warnings: &mut Vec<String>) -> String {
    let mut count = 0;
    meta.to_typst(&mut |markdown| {
        count += 1;
        let opts = ConvertOptions {
            prefix: format!("text{count}-"),
            ..opts.clone()
        };
        let result = convert(markdown, &opts);
        warnings.extend(result.warnings);
        result.body.trim_end().to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_replaces_the_default_one_but_follows_a_template() {
        let default = assemble(
            &Template::default(),
            Some("STYLE"),
            "en",
            "",
            "(:)",
            "",
            "BODY",
        );
        assert!(default.find("STYLE") < default.find("#import"));
        let report = Template::find("report", Path::new("."), None).unwrap();
        let layered = assemble(&report, Some("STYLE"), "en", "", "(:)", "", "BODY");
        assert!(layered.find("#import") < layered.find("STYLE"));
        assert!(layered.ends_with("BODY\n"));
    }

    #[test]
    fn default_style_has_required_rules() {
        assert!(DEFAULT_STYLE.contains("#set page("));
        assert!(DEFAULT_STYLE.contains("#set text("));
        assert!(DEFAULT_STYLE.contains("#show heading"));
    }

    #[test]
    fn example_style_matches_default() {
        let example = std::fs::read_to_string("examples/style.typ").unwrap();
        let asset = std::fs::read_to_string("assets/style.typ").unwrap();
        assert_eq!(example, asset);
    }

    #[test]
    fn language_is_detected_from_the_prose() {
        let fr = "# Audit\n\nCe document présente les résultats de la vérification annuelle.\n";
        assert_eq!(detect_language(fr), "fr");
        let en = "This document describes the results of the yearly review.\n";
        assert_eq!(detect_language(en), "en");
        assert_eq!(detect_language(""), "en");
    }

    #[test]
    fn language_and_region_reach_typst() {
        let source = assemble(&Template::default(), None, "pt-BR", "", "(:)", "", "");
        assert!(source.contains("lang: \"pt\", region: \"BR\""));
    }
}
