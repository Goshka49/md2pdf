//! md2pdf : conversion Markdown → PDF via Typst.

pub mod compile;
pub mod convert;
pub mod directives;
pub mod escape;
pub mod meta;
pub mod template;

use compile::{compile_doc, compile_pdf};
use convert::{convert, ConvertOptions};
use meta::{Metadata, Value};
use template::Template;

use anyhow::{bail, Context, Result};
use clap::Parser;
use std::path::{Path, PathBuf};

/// Arguments de la ligne de commande.
#[derive(Debug, Parser)]
#[command(name = "md2pdf", about = "Convertit un fichier Markdown en PDF")]
pub struct Args {
    /// Fichier Markdown d'entrée.
    pub input: PathBuf,
    /// Fichier PDF de sortie (défaut : même nom que l'entrée, extension .pdf).
    #[arg(short, long)]
    pub output: Option<PathBuf>,
    /// Template : dossier contenant un `template.typ`, ou nom d'un template
    /// installé ou fourni (default, rapport).
    #[arg(short, long)]
    pub template: Option<String>,
    /// Fichier de style Typst : remplace le style par défaut, ou complète le
    /// template choisi avec --template.
    #[arg(short, long)]
    pub style: Option<PathBuf>,
    /// Largeur (en caractères) au-delà de laquelle un bloc passe en paysage.
    #[arg(long, default_value_t = 90)]
    pub landscape_threshold: usize,
    /// Désactive le passage automatique en paysage.
    #[arg(long)]
    pub no_auto_landscape: bool,
    /// Ajoute un sommaire.
    #[arg(long, overrides_with = "no_toc")]
    pub toc: bool,
    /// Retire le sommaire.
    #[arg(long)]
    pub no_toc: bool,
    /// Valide le document sans écrire le PDF.
    #[arg(long)]
    pub dry_run: bool,
}

/// Message français pour une erreur d'argument clap (clap est anglais par
/// défaut).
pub fn clap_error_fr(err: clap::Error) -> String {
    use clap::error::ErrorKind;
    match err.kind() {
        ErrorKind::UnknownArgument => "option ou argument inconnu".to_string(),
        ErrorKind::InvalidValue => "valeur invalide (voir `--help`)".to_string(),
        ErrorKind::MissingRequiredArgument => "argument requis manquant".to_string(),
        ErrorKind::TooManyValues => "trop d'arguments".to_string(),
        _ => "erreur de ligne de commande".to_string(),
    }
}

/// Calcule le chemin de sortie par défaut : même dossier, extension .pdf.
pub fn default_output(input: &Path) -> PathBuf {
    input.with_extension("pdf")
}

/// Style Typst par défaut (contrat `--style` : remplacement complet).
pub const DEFAULT_STYLE: &str = include_str!("../assets/style.typ");

/// Assemble le source Typst complet.
///
/// `style` remplace le style par défaut. Avec un autre template, qui apporte sa
/// propre mise en page, il s'applique après lui pour l'ajuster.
pub fn assemble(template: &Template, style: Option<&str>, meta: &str, body: &str) -> String {
    let apply = format!(
        "#import \"{}\": template\n#show: template.with({meta})",
        template.entry()
    );
    let head = if template.is_default() {
        format!("{}\n\n{apply}", style.unwrap_or(DEFAULT_STYLE))
    } else {
        format!("{apply}\n\n{}", style.unwrap_or(""))
    };
    // Le texte garde ses guillemets droits, comme dans le Markdown.
    format!("#set smartquote(enabled: false)\n{head}\n\n{body}\n")
}

/// Document prêt à compiler.
pub struct Document {
    pub source: String,
    pub base_dir: PathBuf,
    pub template: Template,
    pub warnings: Vec<String>,
}

/// Lit le Markdown, ses métadonnées et son template, et produit le source Typst.
pub fn prepare(args: &Args) -> Result<Document> {
    if !args.input.exists() {
        bail!(
            "le fichier d'entrée n'existe pas : {}",
            args.input.display()
        );
    }
    let text = std::fs::read_to_string(&args.input)
        .with_context(|| format!("impossible de lire {}", args.input.display()))?;
    let (mut meta, markdown) = meta::split(&text)?;
    let base_dir = args
        .input
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .canonicalize()
        .with_context(|| format!("dossier inaccessible : {}", args.input.display()))?;

    // La ligne de commande passe avant les métadonnées. Un chemin y est relatif
    // au dossier courant, et au dossier du document dans les métadonnées.
    let template = match (&args.template, meta.text("template")) {
        (Some(spec), _) => Template::find(spec, Path::new("."))?,
        (None, Some(spec)) => Template::find(spec, &base_dir)?,
        (None, None) => Template::default(),
    };
    if args.toc || args.no_toc {
        meta.set("toc", Value::Bool(args.toc));
    }

    let opts = ConvertOptions {
        landscape_threshold: args.landscape_threshold,
        auto_landscape: !args.no_auto_landscape,
        base_dir: base_dir.clone(),
    };
    let result = convert(markdown, &opts);
    let mut warnings = result.warnings;
    let meta = meta_to_typst(&meta, &opts, &mut warnings);
    let style = match &args.style {
        Some(path) => Some(
            std::fs::read_to_string(path)
                .with_context(|| format!("impossible de lire le style {}", path.display()))?,
        ),
        None => None,
    };
    Ok(Document {
        source: assemble(&template, style.as_deref(), &meta, &result.body),
        base_dir,
        template,
        warnings,
    })
}

/// Les textes de plusieurs lignes des métadonnées sont du Markdown.
fn meta_to_typst(meta: &Metadata, opts: &ConvertOptions, warnings: &mut Vec<String>) -> String {
    let opts = ConvertOptions {
        auto_landscape: false,
        ..opts.clone()
    };
    meta.to_typst(&mut |markdown| {
        let result = convert(markdown, &opts);
        warnings.extend(result.warnings);
        result.body.trim_end().to_string()
    })
}

/// Point d'entrée fonctionnel (séparé de `main` pour les tests).
pub fn run(args: Args) -> Result<()> {
    let document = prepare(&args)?;
    for warning in &document.warnings {
        eprintln!("avertissement : {warning}");
    }
    let Document {
        source,
        base_dir,
        template,
        ..
    } = &document;
    if args.dry_run {
        // Valide sans écrire : compilation seule, pas de PDF.
        let doc = compile_doc(source, base_dir, template)
            .with_context(|| format!("échec de la validation de {}", args.input.display()))?;
        println!(
            "dry-run : document valide ({} page(s)), aucun fichier écrit",
            doc.pages().len()
        );
        return Ok(());
    }
    let output = args
        .output
        .clone()
        .unwrap_or_else(|| default_output(&args.input));
    let bytes = compile_pdf(source, base_dir, template).with_context(|| {
        format!(
            "échec de la génération du PDF depuis {}",
            args.input.display()
        )
    })?;
    std::fs::write(&output, &bytes)
        .with_context(|| format!("impossible d'écrire {}", output.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_replaces_the_default_one_but_follows_a_template() {
        let default = assemble(&Template::default(), Some("STYLE"), "(:)", "CORPS");
        assert!(default.find("STYLE") < default.find("#import"));
        let rapport = Template::find("rapport", Path::new(".")).unwrap();
        let layered = assemble(&rapport, Some("STYLE"), "(:)", "CORPS");
        assert!(layered.find("#import") < layered.find("STYLE"));
        assert!(layered.ends_with("CORPS\n"));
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
    fn clap_error_fr_maps_unknown_argument() {
        let err = clap::Error::raw(clap::error::ErrorKind::UnknownArgument, "boom");
        assert!(clap_error_fr(err).contains("inconnu"));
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
        assert!(!out.exists(), "dry-run a écrit un PDF");
    }
}
