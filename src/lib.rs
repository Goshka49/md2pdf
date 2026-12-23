//! md2pdf: Markdown to PDF conversion through Typst.

pub mod access;
pub mod choices;
pub mod compile;
pub mod completion;
pub mod convert;
pub mod directives;
mod disk;
pub mod escape;
pub mod layout;
pub mod meta;
mod office;
pub mod pages;
mod storage;
pub mod template;

use access::Access;
use compile::{compile_doc, compile_pdf};
use convert::{convert, convert_with, ConvertOptions};
use escape::escape_string;
use meta::{Metadata, Value};
use pages::{Origin, Place};
use template::Template;

use anyhow::{bail, Context, Result};
use clap::Parser;
use clap_complete::engine::ArgValueCompleter;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Command line arguments.
#[derive(Debug, Parser)]
#[command(name = "md2pdf", about = "Convert a Markdown file to PDF", version)]
pub struct Args {
    /// Input Markdown file.
    #[arg(required_unless_present_any = ["new_template", "completions"])]
    pub input: Option<PathBuf>,
    /// Output PDF file (default: input name with a .pdf extension).
    #[arg(short, long)]
    pub output: Option<PathBuf>,
    /// Create a template to customize, then exit: in the storage folder for a
    /// name, or at the given path (./my-template).
    #[arg(long, value_name = "NAME|FOLDER", conflicts_with = "input")]
    pub new_template: Option<PathBuf>,
    /// Word or LibreOffice document (.docx, .dotx, .odt, .ott) whose look is
    /// copied to the new template.
    #[arg(long, value_name = "FILE", requires = "new_template")]
    pub from: Option<PathBuf>,
    /// Template: name of a stored or built-in template (default, report), or
    /// path of a folder holding a `template.yaml` (./my-template).
    #[arg(short, long, value_name = "NAME|FOLDER", add = ArgValueCompleter::new(completion::templates))]
    pub template: Option<String>,
    /// Typst style file: replaces the default style, or adjusts the template
    /// chosen with --template.
    #[arg(short, long)]
    pub style: Option<PathBuf>,
    /// Document language, such as `fr` or `pt-BR` (default: detected).
    #[arg(short, long)]
    pub lang: Option<String>,
    /// Add a table of contents.
    #[arg(long, overrides_with = "no_toc")]
    pub toc: bool,
    /// Remove the table of contents.
    #[arg(long)]
    pub no_toc: bool,
    /// Folder that the document can read, besides its own (repeatable).
    #[arg(long, value_name = "FOLDER")]
    pub allow: Vec<PathBuf>,
    /// Check the document without writing the PDF.
    #[arg(long)]
    pub dry_run: bool,
    /// Print the script that sets up completion in a shell, then exit.
    #[arg(long, value_name = "SHELL", exclusive = true)]
    pub completions: Option<clap_complete::Shell>,
}

/// Default output path: same folder, .pdf extension.
pub fn default_output(input: &Path) -> PathBuf {
    input.with_extension("pdf")
}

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
/// `style` replaces the default style. With another template, which brings its
/// own layout, it is applied afterwards to adjust it.
pub fn assemble(
    template: &Template,
    style: Option<&str>,
    lang: &str,
    meta: &str,
    body: &str,
) -> String {
    let apply = format!(
        "#import \"{}\": template\n#show: template.with({meta})",
        template.entry()
    );
    let head = if template.is_default() {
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
    format!("{PRELUDE}{set_lang}{head}\n\n{body}\n")
}

/// Name of the settings file shared by a folder of documents.
pub const CONFIG_FILE: &str = "md2pdf.yaml";

/// Document ready to compile.
pub struct Document {
    pub source: String,
    /// Files that the document can read.
    pub access: Access,
    pub template: Template,
    /// Settings file of a parent folder, if one is used.
    pub config: Option<PathBuf>,
    pub warnings: Vec<String>,
}

/// Shared settings: the nearest `md2pdf.yaml`, in the document folder or a
/// parent folder.
fn load_config(base_dir: &Path) -> Result<(Metadata, PathBuf)> {
    let Some(path) = base_dir
        .ancestors()
        .map(|dir| dir.join(CONFIG_FILE))
        .find(|p| p.is_file())
    else {
        return Ok((Metadata::default(), base_dir.to_path_buf()));
    };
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

/// Reads the Markdown, its settings and its template, measures its blocks and
/// produces the Typst source.
pub fn prepare(args: &Args) -> Result<Document> {
    let input = args.input.as_deref().context("missing input file")?;
    if !input.exists() {
        bail!("input file does not exist: {}", input.display());
    }
    let text = std::fs::read_to_string(input)
        .with_context(|| format!("cannot read {}", input.display()))?;
    let (mut meta, markdown) = meta::split(&text)?;
    let base_dir = input
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .canonicalize()
        .with_context(|| format!("cannot access folder: {}", input.display()))?;
    let (mut config, config_dir) = load_config(&base_dir)?;
    let (mut user_config, user_dir) = load_user_config()?;

    // The document only reads its folder and those that the user allows. The
    // settings and the template read theirs.
    let mut warnings = Vec::new();
    let allowed = allowed_folders(args, &mut user_config, &user_dir, &mut warnings)?;
    for source in [&mut meta, &mut config] {
        if source.remove(ALLOW).is_some() {
            warnings.push(format!(
                "`{ALLOW}` is ignored here: use --allow, or the {CONFIG_FILE} of the storage folder"
            ));
        }
    }
    let open = |folder: &Path| {
        let mut access = Access::new(folder);
        allowed.iter().for_each(|f| access.allow_folder(f));
        access
    };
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
        meta.set("lang", Value::Text(lang.clone()));
    }
    let lang = match meta.text("lang") {
        Some(lang) => lang.trim().to_string(),
        None => detect_language(markdown).to_string(),
    };
    meta.set("lang", Value::Text(lang.clone()));
    let style = match &args.style {
        Some(path) => Some(
            std::fs::read_to_string(path)
                .with_context(|| format!("cannot read style {}", path.display()))?,
        ),
        None => None,
    };

    let title = meta.text("title").map(str::to_string);
    let opts = ConvertOptions {
        auto_landscape: meta.get("auto-landscape") != Some(&Value::Bool(false)),
        // Without metadata, the default template leaves the title in place.
        extract_title: title.is_some() || !template.is_default(),
        title,
        base_dir: base_dir.clone(),
        absolute_images: false,
        access: doc_access,
    };
    let mut result = convert(markdown, &opts);
    if let (Some(title), None) = (&result.title, meta.get("title")) {
        meta.set("title", Value::Text(title.clone()));
    }
    let texts = ConvertOptions {
        base_dir: opts.base_dir.clone(),
        access: opts.access.clone(),
        ..Default::default()
    };
    pages::render(
        &mut meta,
        &optional,
        &texts,
        &page_access,
        &mut meta_warnings,
    )?;
    let meta = meta_to_typst(&meta, &texts, &mut meta_warnings);
    let build = |body: &str| assemble(&template, style.as_deref(), &lang, &meta, body);

    if !result.probes.is_empty() {
        let probed = format!("{}{}", result.body, layout::probe_markup(&result.probes));
        let doc = compile::compile_quiet(&build(&probed), &access, &template)?;
        result = convert_with(markdown, &opts, &layout::read(&doc));
    }
    let mut warnings = result.warnings;
    warnings.extend(meta_warnings);
    Ok(Document {
        source: build(&result.body),
        access,
        template,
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
    meta.to_typst(&mut |markdown| {
        let result = convert(markdown, opts);
        warnings.extend(result.warnings);
        result.body.trim_end().to_string()
    })
}

/// Creates a template, empty or from an office document.
fn new_template(spec: &Path, from: Option<&Path>) -> Result<()> {
    let dir = template::new_folder(spec)?;
    let place = dir.display();
    match from {
        Some(file) => {
            for note in office::import(file, &dir)? {
                eprintln!("note: {}", printable(&note));
            }
            println!(
                "template created in {place} from {}: settings are in template.yaml",
                file.display()
            );
        }
        None => {
            Template::create(&dir)?;
            println!("template created in {place}: edit template.yaml, cover.md and last-page.md");
        }
    }
    if dir != spec {
        println!("use it with: --template {}", spec.display());
    }
    Ok(())
}

/// Text for the terminal. Control characters, which a document can hold, could
/// change its title or hide other lines.
pub fn printable(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\n' | '\t' => c,
            c if c.is_control() => '\u{fffd}',
            c => c,
        })
        .collect()
}

/// Tells whether two paths lead to the same existing file.
fn same_file(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// Entry point, separate from `main` for tests.
pub fn run(args: Args) -> Result<()> {
    if let Some(shell) = args.completions {
        std::io::stdout().write_all(&completion::script(shell)?)?;
        return Ok(());
    }
    if let Some(spec) = &args.new_template {
        return new_template(spec, args.from.as_deref());
    }
    let input = args.input.as_deref().unwrap_or_else(|| Path::new(""));
    let output = args.output.clone().unwrap_or_else(|| default_output(input));
    if !args.dry_run && same_file(input, &output) {
        bail!(
            "the output is the input file, which would be lost: {}",
            output.display()
        );
    }
    let document = prepare(&args)?;
    for warning in &document.warnings {
        eprintln!("warning: {}", printable(warning));
    }
    if let Some(config) = &document.config {
        eprintln!("note: settings read from {}", config.display());
    }
    let Document {
        source,
        access,
        template,
        ..
    } = &document;
    if args.dry_run {
        // Compile only, without writing a PDF.
        let doc = compile_doc(source, access, template)
            .with_context(|| format!("could not validate {}", input.display()))?;
        println!(
            "dry run: valid document ({} page(s)), no file written",
            doc.pages().len()
        );
        return Ok(());
    }
    let bytes = compile_pdf(source, access, template)
        .with_context(|| format!("could not generate the PDF from {}", input.display()))?;
    std::fs::write(&output, &bytes)
        .with_context(|| format!("cannot write {}", output.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_replaces_the_default_one_but_follows_a_template() {
        let default = assemble(&Template::default(), Some("STYLE"), "en", "(:)", "BODY");
        assert!(default.find("STYLE") < default.find("#import"));
        let report = Template::find("report", Path::new("."), None).unwrap();
        let layered = assemble(&report, Some("STYLE"), "en", "(:)", "BODY");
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
        let source = assemble(&Template::default(), None, "pt-BR", "(:)", "");
        assert!(source.contains("lang: \"pt\", region: \"BR\""));
    }

    #[test]
    fn dry_run_does_not_write_pdf() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.md");
        let out = dir.path().join("out.pdf");
        std::fs::write(&input, "# T\n\ntexte\n").unwrap();
        let args = Args {
            output: Some(out.clone()),
            dry_run: true,
            ..Args::parse_from([std::ffi::OsStr::new("md2pdf"), input.as_os_str()])
        };
        run(args).unwrap();
        assert!(!out.exists(), "dry run wrote a PDF");
    }
}
