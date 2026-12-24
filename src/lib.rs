//! md2pdf: Markdown to PDF conversion through Typst.

pub mod access;
pub mod choices;
pub mod compile;
pub mod completion;
pub mod convert;
pub mod directives;
mod disk;
mod document;
pub mod escape;
pub mod layout;
pub mod meta;
mod office;
pub mod pages;
mod settings;
mod storage;
pub mod template;

pub use document::{assemble, Document, Input, CONFIG_FILE, DEFAULT_STYLE};

use compile::{compile_doc, compile_pdf};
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

/// Reads the first input of the command line and produces its Typst source.
pub fn prepare(args: &Args) -> Result<Document> {
    let input = args.input.as_deref().context("missing input file")?;
    document::build(args, &Input::read(input)?)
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
