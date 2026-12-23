//! md2pdf : conversion Markdown → PDF via Typst.

pub mod compile;
pub mod convert;
pub mod escape;

use compile::{compile_doc, compile_pdf};
use convert::{convert, ConvertOptions};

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
    /// Fichier de style Typst remplaçant entièrement le style par défaut.
    #[arg(short, long)]
    pub style: Option<PathBuf>,
    /// Largeur (en caractères) au-delà de laquelle un bloc passe en paysage.
    #[arg(long, default_value_t = 90)]
    pub landscape_threshold: usize,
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

/// Assemble le préambule de style et le corps converti.
pub fn assemble(style: &str, body: &str) -> String {
    format!("{style}\n\n{body}\n")
}

/// Point d'entrée fonctionnel (séparé de `main` pour les tests).
pub fn run(args: Args) -> Result<()> {
    if !args.input.exists() {
        bail!(
            "le fichier d'entrée n'existe pas : {}",
            args.input.display()
        );
    }
    let markdown = std::fs::read_to_string(&args.input)
        .with_context(|| format!("impossible de lire {}", args.input.display()))?;
    let base_dir = args
        .input
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();
    let opts = ConvertOptions {
        landscape_threshold: args.landscape_threshold,
        base_dir: base_dir.clone(),
    };
    let result = convert(&markdown, &opts);
    for warning in &result.warnings {
        eprintln!("avertissement : {warning}");
    }
    let style = match &args.style {
        Some(path) => std::fs::read_to_string(path)
            .with_context(|| format!("impossible de lire le style {}", path.display()))?,
        None => DEFAULT_STYLE.to_string(),
    };
    let source = assemble(&style, &result.body);
    if args.dry_run {
        // Valide sans écrire : compilation seule, pas de PDF.
        let doc = compile_doc(&source, &base_dir)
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
    let bytes = compile_pdf(&source, &base_dir).with_context(|| {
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
    fn assemble_style_and_body() {
        assert_eq!(assemble("A", "B"), "A\n\nB\n");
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
            input,
            output: Some(out.clone()),
            style: None,
            landscape_threshold: 90,
            dry_run: true,
        };
        run(args).unwrap();
        assert!(!out.exists(), "dry-run a écrit un PDF");
    }
}
