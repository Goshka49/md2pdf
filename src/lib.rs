//! md2pdf: Markdown to PDF conversion through Typst.

pub mod access;
mod attachments;
mod bibliography;
pub mod choices;
pub mod compile;
pub mod completion;
pub mod convert;
pub mod directives;
mod disk;
mod document;
pub mod escape;
mod html;
pub mod layout;
mod lists;
mod math;
mod mermaid;
pub mod meta;
mod office;
mod output;
pub mod pages;
mod refs;
pub mod remote;
mod settings;
mod source;
mod standards;
mod storage;
pub mod template;
mod watch;

pub use document::{assemble, Document, Input, CONFIG_FILE, DEFAULT_STYLE};

use access::{Access, Refusal};
use compile::Compiler;
use template::Template;

use anyhow::{bail, Context, Result};
use clap::Parser;
use clap_complete::engine::ArgValueCompleter;
use std::collections::{HashMap, HashSet};
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};

/// Command line arguments.
#[derive(Debug, Parser)]
#[command(name = "md2pdf", about = "Convert Markdown files to PDF", version)]
pub struct Args {
    /// Markdown files, or `-` for the standard input.
    #[arg(value_name = "INPUT", required_unless_present_any = ["new_template", "completions"])]
    pub inputs: Vec<PathBuf>,
    /// Output PDF file, or folder of the PDFs: an existing one, or a new one if
    /// the name ends with `/`. `-` is the standard output (default: next to the
    /// input, with a .pdf extension).
    #[arg(short, long)]
    pub output: Option<PathBuf>,
    /// Create a template to customize, then exit: in the storage folder for a
    /// name, or at the given path (./my-template).
    #[arg(long, value_name = "NAME|FOLDER", conflicts_with = "inputs")]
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
    /// Make a single PDF from all the inputs, in their order.
    #[arg(long)]
    pub merge: bool,
    /// Convert again each time a file of the document changes, until Ctrl+C.
    #[arg(long, conflicts_with = "dry_run")]
    pub watch: bool,
    /// Download the images whose address starts with `https://`.
    #[arg(long)]
    pub remote_images: bool,
    /// PDF standard to follow, such as `a-2b` to archive the document or `ua-1`
    /// for accessibility (repeatable).
    #[arg(long, value_name = "STANDARD", value_delimiter = ',')]
    pub pdf_standard: Vec<String>,
    /// Check the document without writing the PDF.
    #[arg(long)]
    pub dry_run: bool,
    /// Fail on any warning, without writing the PDF.
    #[arg(long)]
    pub strict: bool,
    /// Print the script that sets up completion in a shell, then exit.
    #[arg(long, value_name = "SHELL", exclusive = true)]
    pub completions: Option<clap_complete::Shell>,
}

/// Default output path: same folder, .pdf extension.
pub fn default_output(input: &Path) -> PathBuf {
    input.with_extension("pdf")
}

/// Reads the first input of the command line, or all with `--merge`, and
/// produces the Typst source.
pub fn prepare(args: &Args) -> Result<Document> {
    let count = if args.merge { args.inputs.len() } else { 1 };
    let inputs = args
        .inputs
        .iter()
        .take(count)
        .map(|input| Input::read(input));
    document::build(args, &inputs.collect::<Result<Vec<_>>>()?)
}

/// Creates a template, empty or from an office document.
fn new_template(spec: &Path, from: Option<&Path>) -> Result<()> {
    let dir = template::new_folder(spec)?;
    let place = dir.display();
    match from {
        Some(file) => {
            for note in office::import(file, &dir)? {
                say(&format!("note: {note}"));
            }
            tell(&format!(
                "template created in {place} from {}: settings are in template.yaml",
                file.display()
            ));
        }
        None => {
            Template::create(&dir)?;
            tell(&format!(
                "template created in {place}: edit template.yaml, cover.md and last-page.md"
            ));
        }
    }
    if dir != spec {
        tell(&format!("use it with: --template {}", spec.display()));
    }
    Ok(())
}

/// Text for the terminal. Control characters, which a document can hold, could
/// change its title or hide other lines. The marks of the direction of the text
/// could show a name in another order: `a\u{202e}fdp.exe` looks like `aexe.pdf`.
pub fn printable(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\n' | '\t' => c,
            '\u{61c}' | '\u{200e}' | '\u{200f}' => '\u{fffd}',
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => '\u{fffd}',
            c if c.is_control() => '\u{fffd}',
            c => c,
        })
        .collect()
}

/// Prints a message. That nobody reads it any more is not an error.
pub fn say(text: &str) {
    let _ = writeln!(std::io::stderr(), "{}", printable(text));
}

/// The same on the standard output, for what the user asked for.
fn tell(text: &str) {
    let _ = writeln!(std::io::stdout(), "{}", printable(text));
}

/// Name of a file in the messages, always on one line.
fn shown(path: &Path) -> String {
    one_line(&path.display().to_string())
}

/// Text of a document in a message. A second line could be taken for another
/// message.
fn one_line(text: &str) -> String {
    printable(text).replace(['\n', '\t'], "\u{fffd}")
}

/// `-`, for the standard input or output.
fn is_standard(path: &Path) -> bool {
    path.as_os_str() == "-"
}

/// Where a PDF goes.
#[derive(Debug, PartialEq)]
enum Output {
    File(PathBuf),
    Standard,
}

/// One document to convert.
#[derive(Debug)]
struct Job {
    /// Several ones with `--merge`.
    inputs: Vec<PathBuf>,
    /// Name of the input in the messages.
    name: String,
    output: Output,
}

/// Folder given by `--output`, which may not exist yet.
fn output_folder(args: &Args) -> Option<&Path> {
    let output = args.output.as_deref().filter(|o| !is_standard(o))?;
    let ends = output.to_string_lossy().ends_with(std::path::is_separator);
    (ends || output.is_dir()).then_some(output)
}

fn create_output_folder(args: &Args) -> Result<()> {
    let Some(folder) = output_folder(args) else {
        return Ok(());
    };
    std::fs::create_dir_all(folder).with_context(|| format!("cannot create {}", shown(folder)))
}

/// Documents of the command line. All that can be refused before the first
/// conversion is refused here.
fn plan(args: &Args) -> Result<Vec<Job>> {
    let mut inputs = Vec::new();
    for input in &args.inputs {
        if cfg!(windows) && disk::is_pattern(input) {
            inputs.extend(disk::expand(input)?);
        } else {
            inputs.push(input.clone());
        }
    }
    if inputs.iter().filter(|i| is_standard(i)).count() > 1 {
        bail!("`-`, the standard input, can only be given once");
    }
    let folder = output_folder(args);
    if let (Some(output), None, true) = (&args.output, folder, inputs.len() > 1 && !args.merge) {
        if is_standard(output) {
            bail!("the standard output can only receive one PDF: give one input, or a folder");
        }
        bail!(
            "with several inputs, --output must be a folder: {} is not one \
             (to create it, end its name with /)",
            shown(output)
        );
    }
    let documents: Vec<Vec<PathBuf>> = if args.merge {
        vec![inputs]
    } else {
        inputs.into_iter().map(|input| vec![input]).collect()
    };
    let mut jobs = Vec::new();
    for inputs in documents {
        // The first one names the PDF.
        let Some(input) = inputs.first().cloned() else {
            continue;
        };
        let standard = is_standard(&input);
        let output = match (folder, &args.output) {
            (Some(_), _) if standard => {
                bail!("the standard input has no file name: give the one of the PDF with --output")
            }
            (Some(folder), _) => match input.file_name() {
                Some(name) => Output::File(folder.join(default_output(Path::new(name)))),
                None => bail!("not a file: {}", shown(&input)),
            },
            (None, Some(output)) if is_standard(output) => Output::Standard,
            (None, Some(output)) => Output::File(output.clone()),
            (None, None) if standard => Output::Standard,
            (None, None) => Output::File(default_output(&input)),
        };
        jobs.push(Job {
            name: if standard {
                "<stdin>".to_string()
            } else {
                shown(&input)
            },
            inputs,
            output,
        });
    }
    if !args.dry_run {
        check_links(args, &jobs)?;
        check_outputs(&jobs)?;
    }
    Ok(jobs)
}

/// Refuses a PDF whose place is chosen by a link, unless the user named it. The
/// folder of a document received from someone can hold a `report.pdf` that leads
/// to any file of the user, which would be replaced.
fn check_links(args: &Args, jobs: &[Job]) -> Result<()> {
    for job in jobs {
        let Output::File(output) = &job.output else {
            continue;
        };
        if args.output.as_ref() == Some(output) || !output.is_symlink() {
            continue;
        }
        let folder = match output.parent() {
            Some(folder) if !folder.as_os_str().is_empty() => folder,
            _ => Path::new("."),
        };
        let place = folder.join(output.file_name().unwrap_or_default());
        if Access::new(folder).resolve(&place) == Err(Refusal::Outside) {
            bail!(
                "{} is a link that leads out of its folder: to write there, give the \
                 file with --output",
                shown(output)
            );
        }
    }
    Ok(())
}

/// Refuses to lose an input or a PDF.
fn check_outputs(jobs: &[Job]) -> Result<()> {
    let sources: HashSet<PathBuf> = jobs
        .iter()
        .flat_map(|job| &job.inputs)
        .filter(|input| !is_standard(input) && input.exists())
        .map(|input| disk::identity(input))
        .collect();
    let mut taken = HashMap::new();
    for job in jobs {
        let Output::File(output) = &job.output else {
            if std::io::stdout().is_terminal() {
                bail!(
                    "a PDF cannot be shown in a terminal: write it to a file with \
                     `--output file.pdf`, or send it to another program"
                );
            }
            continue;
        };
        let place = disk::identity(output);
        if sources.contains(&place) {
            bail!(
                "the PDF of {} would replace an input file: {}",
                job.name,
                shown(output)
            );
        }
        if let Some(other) = taken.insert(place, &job.name) {
            bail!(
                "{other} and {} would be written to the same PDF: {}",
                job.name,
                shown(output)
            );
        }
    }
    Ok(())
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
    if args.watch {
        return watch::run(&args);
    }
    let jobs = plan(&args)?;
    if !args.dry_run {
        create_output_folder(&args)?;
    }
    let mut run = Run::new(&args, &jobs);
    if let [job] = &jobs[..] {
        return run.convert(job);
    }
    let mut failed = 0;
    for job in &jobs {
        if let Err(err) = run.convert(job) {
            say(&format!("error: {err:#}"));
            failed += 1;
        }
        // Nothing of a document is kept for the next one.
        compile::clear_cache();
        remote::trim();
    }
    if failed > 0 {
        bail!("{failed} of {} files failed", jobs.len());
    }
    Ok(())
}

/// Conversion of the documents of the command line.
struct Run<'a> {
    args: &'a Args,
    several: bool,
    /// The standard output is a PDF: no text can go there.
    pdf_on_stdout: bool,
    /// Settings files already announced.
    configs: HashSet<PathBuf>,
}

impl<'a> Run<'a> {
    fn new(args: &'a Args, jobs: &[Job]) -> Self {
        Self {
            args,
            several: jobs.len() > 1,
            pdf_on_stdout: jobs.iter().any(|job| job.output == Output::Standard),
            configs: HashSet::new(),
        }
    }

    /// Warning with its place, written as in the errors: `report.md:12: ...`.
    fn place(&self, name: &str, warning: &str) -> String {
        let at_line = warning
            .strip_prefix("line ")
            .and_then(|rest| rest.split_once(": "))
            .filter(|(line, _)| line.parse::<usize>().is_ok());
        match at_line {
            Some((line, message)) => format!("{name}:{line}: {message}"),
            None if self.several => format!("{name}: {warning}"),
            None => warning.to_string(),
        }
    }

    /// Converts one document. The error names it if there are several.
    fn convert(&mut self, job: &Job) -> Result<()> {
        let name = &job.name;
        let inputs = job.inputs.iter().map(|input| Input::read(input));
        let inputs = inputs.collect::<Result<Vec<_>>>()?;
        let document = document::build(self.args, &inputs).map_err(|err| {
            if self.several {
                err.context(name.clone())
            } else {
                err
            }
        })?;
        for warning in &document.warnings {
            say(&format!(
                "warning: {}",
                self.place(name, &one_line(warning))
            ));
        }
        if let Some(config) = &document.config {
            if self.configs.insert(config.clone()) {
                say(&format!("note: settings read from {}", shown(config)));
            }
        }
        if !document.attached.is_empty() {
            let files: Vec<String> = document.attached.iter().map(|f| one_line(f)).collect();
            let files = files.join(", ");
            say(&format!(
                "note: {}",
                self.place(name, &format!("attached files: {files}"))
            ));
        }
        let compiler = Compiler::new(&document, name);
        let (doc, warnings) = compiler.compile();
        for warning in &warnings {
            say(&format!("warning: {warning}"));
        }
        let failure = if self.args.dry_run {
            format!("could not validate {name}")
        } else {
            format!("could not generate the PDF from {name}")
        };
        let doc = doc.with_context(|| failure.clone())?;
        let count = document.warnings.len() + warnings.len();
        if self.args.strict && count > 0 {
            bail!("{failure}: {count} warning(s), which --strict refuses");
        }
        if self.args.dry_run {
            // A standard is only checked when the PDF is made.
            if document.standards.is_set() {
                compiler.pdf(&doc).context(failure)?;
            }
            let name = if self.several {
                format!("{name}: ")
            } else {
                String::new()
            };
            let text = format!(
                "dry run: {name}valid document ({} page(s)), no file written",
                doc.pages().len()
            );
            if self.pdf_on_stdout {
                say(&text);
            } else {
                tell(&text);
            }
            return Ok(());
        }
        if let Output::File(path) = &job.output {
            if compiler.uses(path) {
                bail!(
                    "the PDF of {name} would replace a file that the document uses: {}",
                    shown(path)
                );
            }
        }
        let bytes = compiler.pdf(&doc).context(failure)?;
        match &job.output {
            // With --watch, the PDF can be open in a reader, and the last good one
            // is kept.
            Output::File(path) if self.args.watch => {
                output::replace(path, &bytes).with_context(|| {
                    format!("cannot write {} (next try at the next change)", shown(path))
                })
            }
            Output::File(path) => std::fs::write(path, &bytes)
                .with_context(|| format!("cannot write {}", shown(path))),
            Output::Standard => {
                let mut stdout = std::io::stdout().lock();
                stdout
                    .write_all(&bytes)
                    .and_then(|()| stdout.flush())
                    .context("cannot write the PDF to the standard output")
            }
        }
    }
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
