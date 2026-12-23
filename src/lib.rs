//! md2pdf : conversion Markdown → PDF via Typst.

pub mod compile;
pub mod convert;
pub mod directives;
pub mod escape;
pub mod layout;
pub mod meta;
pub mod pages;
pub mod template;

use compile::{compile_doc, compile_pdf};
use convert::{convert, convert_with, ConvertOptions};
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
    #[arg(required_unless_present = "nouveau_template")]
    pub input: Option<PathBuf>,
    /// Fichier PDF de sortie (défaut : même nom que l'entrée, extension .pdf).
    #[arg(short, long)]
    pub output: Option<PathBuf>,
    /// Crée un dossier de template à personnaliser, puis s'arrête.
    #[arg(long, value_name = "DOSSIER", conflicts_with = "input")]
    pub nouveau_template: Option<PathBuf>,
    /// Template : dossier contenant un `template.yaml`, ou nom d'un template
    /// installé ou fourni (default, rapport).
    #[arg(short, long)]
    pub template: Option<String>,
    /// Fichier de style Typst : remplace le style par défaut, ou complète le
    /// template choisi avec --template.
    #[arg(short, long)]
    pub style: Option<PathBuf>,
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

/// Réglages communs à tous les documents : les guillemets restent droits, comme
/// dans le Markdown, et un très long mot de code (empreinte, jeton) peut être
/// coupé au lieu de sortir de la page. Un tableau centré (avec légende) garde ses
/// cellules alignées à gauche.
const PRELUDE: &str = r#"#set smartquote(enabled: false)
#show table: set align(start)
#show raw: it => {
  show regex("[^\s\u{200b}]{50,}"): mot => mot.text.clusters().join("\u{200b}")
  it
}
"#;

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
    format!("{PRELUDE}{head}\n\n{body}\n")
}

/// Nom du fichier de réglages communs à un dossier de documents.
pub const CONFIG_FILE: &str = "md2pdf.yaml";

/// Document prêt à compiler.
pub struct Document {
    pub source: String,
    pub base_dir: PathBuf,
    pub template: Template,
    pub warnings: Vec<String>,
}

/// Réglages communs : le `md2pdf.yaml` le plus proche, dans le dossier du
/// document ou un dossier parent.
fn load_config(base_dir: &Path) -> Result<(Metadata, PathBuf)> {
    let Some(path) = base_dir
        .ancestors()
        .map(|dir| dir.join(CONFIG_FILE))
        .find(|p| p.is_file())
    else {
        return Ok((Metadata::default(), base_dir.to_path_buf()));
    };
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("impossible de lire {}", path.display()))?;
    let config = meta::parse_file(&text).with_context(|| path.display().to_string())?;
    let dir = path.parent().unwrap_or(base_dir).to_path_buf();
    Ok((config, dir))
}

/// Lit le Markdown, ses réglages et son template, mesure ses blocs et produit
/// le source Typst.
pub fn prepare(args: &Args) -> Result<Document> {
    let input = args.input.as_deref().context("fichier d'entrée manquant")?;
    if !input.exists() {
        bail!("le fichier d'entrée n'existe pas : {}", input.display());
    }
    let text = std::fs::read_to_string(input)
        .with_context(|| format!("impossible de lire {}", input.display()))?;
    let (mut meta, markdown) = meta::split(&text)?;
    let base_dir = input
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .canonicalize()
        .with_context(|| format!("dossier inaccessible : {}", input.display()))?;
    let (mut config, config_dir) = load_config(&base_dir)?;

    // Priorité : ligne de commande, document, puis réglages communs. Un chemin
    // est relatif à l'endroit où il est écrit.
    let template = match (
        &args.template,
        meta.text("template"),
        config.text("template"),
    ) {
        (Some(spec), _, _) => Template::find(spec, Path::new("."))?,
        (None, Some(spec), _) => Template::find(spec, &base_dir)?,
        (None, None, Some(spec)) => Template::find(spec, &config_dir)?,
        (None, None, None) => Template::default(),
    };
    pages::resolve_paths(&mut meta, &base_dir)?;
    pages::resolve_paths(&mut config, &config_dir).context(CONFIG_FILE)?;
    meta.add_defaults(config);
    let (mut settings, template_dir) = template.settings()?;
    pages::resolve_paths(&mut settings, &template_dir).context(template::SETTINGS)?;
    meta.add_defaults(settings);
    if args.toc || args.no_toc {
        meta.set("toc", Value::Bool(args.toc));
    }
    let style = match &args.style {
        Some(path) => Some(
            std::fs::read_to_string(path)
                .with_context(|| format!("impossible de lire le style {}", path.display()))?,
        ),
        None => None,
    };

    let title = meta.text("title").map(str::to_string);
    let opts = ConvertOptions {
        auto_landscape: meta.get("paysage") != Some(&Value::Bool(false)),
        // Sans métadonnées, le template par défaut laisse le titre à sa place.
        extract_title: title.is_some() || !template.is_default(),
        title,
        base_dir: base_dir.clone(),
        absolute_images: false,
    };
    let mut result = convert(markdown, &opts);
    if let (Some(title), None) = (&result.title, meta.get("title")) {
        meta.set("title", Value::Text(title.clone()));
    }
    let mut meta_warnings = Vec::new();
    pages::render(&mut meta, &mut meta_warnings)?;
    let meta = meta_to_typst(&meta, &opts, &mut meta_warnings);
    let build = |body: &str| assemble(&template, style.as_deref(), &meta, body);

    if !result.probes.is_empty() {
        let probed = format!("{}{}", result.body, layout::probe_markup(&result.probes));
        let doc = compile::compile_quiet(&build(&probed), &base_dir, &template)?;
        result = convert_with(markdown, &opts, &layout::read(&doc));
    }
    let mut warnings = result.warnings;
    warnings.extend(meta_warnings);
    Ok(Document {
        source: build(&result.body),
        base_dir,
        template,
        warnings,
    })
}

/// Les textes de plusieurs lignes des métadonnées sont du Markdown.
fn meta_to_typst(meta: &Metadata, opts: &ConvertOptions, warnings: &mut Vec<String>) -> String {
    let opts = ConvertOptions {
        base_dir: opts.base_dir.clone(),
        ..Default::default()
    };
    meta.to_typst(&mut |markdown| {
        let result = convert(markdown, &opts);
        warnings.extend(result.warnings);
        result.body.trim_end().to_string()
    })
}

/// Point d'entrée fonctionnel (séparé de `main` pour les tests).
pub fn run(args: Args) -> Result<()> {
    if let Some(dir) = &args.nouveau_template {
        Template::create(dir)?;
        println!(
            "template créé dans {} : modifier template.yaml, garde.md et fin.md",
            dir.display()
        );
        return Ok(());
    }
    let document = prepare(&args)?;
    let input = args.input.as_deref().unwrap_or_else(|| Path::new(""));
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
            .with_context(|| format!("échec de la validation de {}", input.display()))?;
        println!(
            "dry-run : document valide ({} page(s)), aucun fichier écrit",
            doc.pages().len()
        );
        return Ok(());
    }
    let output = args.output.clone().unwrap_or_else(|| default_output(input));
    let bytes = compile_pdf(source, base_dir, template)
        .with_context(|| format!("échec de la génération du PDF depuis {}", input.display()))?;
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
