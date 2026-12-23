//! md2pdf : conversion Markdown → PDF via Typst.

pub mod convert;
pub mod escape;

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
}

/// Calcule le chemin de sortie par défaut : même dossier, extension .pdf.
pub fn default_output(input: &Path) -> PathBuf {
    input.with_extension("pdf")
}

/// Point d'entrée fonctionnel (séparé de `main` pour les tests).
pub fn run(args: Args) -> Result<()> {
    if !args.input.exists() {
        bail!(
            "le fichier d'entrée n'existe pas : {}",
            args.input.display()
        );
    }
    std::fs::read_to_string(&args.input)
        .with_context(|| format!("impossible de lire {}", args.input.display()))?;
    Ok(())
}
