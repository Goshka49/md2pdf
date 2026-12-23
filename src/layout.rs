//! Mesure des blocs dans la vraie mise en page.
//!
//! La largeur d'un tableau ou d'un bloc de code dépend du style (police,
//! marges, format de page). Le document est donc compilé une première fois
//! avec une sonde par bloc, puis converti à nouveau selon les mesures lues.

use typst::foundations::{Label, Value};
use typst::introspection::{Introspector, MetadataElem};
use typst::utils::PicoStr;
use typst_layout::PagedDocument;

/// Place qu'occupe un bloc.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BlockLayout {
    /// Trop large pour une page portrait.
    pub wide: bool,
    /// Trop haut, en portrait, pour être gardé d'un seul tenant.
    pub tall: bool,
    /// Trop haut, en paysage, pour être gardé d'un seul tenant.
    pub tall_landscape: bool,
}

const LABEL: &str = "md2pdf-mesures";

/// Fonctions Typst des sondes. Au-delà de la moitié d'une page, un tableau
/// peut être coupé : le garder entier laisserait un grand blanc.
const HELPERS: &str = r#"
  let marge(cote) = {
    let m = page.margin
    if type(m) == dictionary {
      let autre = if cote == "left" { "inside" } else { "outside" }
      m = m.at(cote, default: m.at(autre, default: m.at("rest", default: auto)))
    }
    if m == auto { return 2.5 / 21 * calc.min(page.width, page.height) }
    let total = if cote in ("left", "right") { page.width } else { page.height }
    let m = m + 0%
    m.length.to-absolute() + m.ratio * total
  }
  let cotes = marge("left") + marge("right")
  let bouts = marge("top") + marge("bottom")
  let (l, h) = (page.width - cotes, page.height - bouts)
  let (lp, hp) = (page.height - cotes, page.width - bouts)
  let haut(contenu, l, h) = measure(contenu, width: l).height > h / 2
  // Un bloc de code est trop large si ses lignes sont repliées.
  let code(contenu) = {
    let replie = measure(contenu, width: l).height
    (replie > measure(contenu, width: 100 * l).height + 0.1pt, false, false)
  }
  // Un tableau est trop large si ses mots les plus longs ne tiennent pas.
  let tableau(mots, contenu) = {
    (measure(mots).width > l, haut(contenu, l, h), haut(contenu, lp, hp))
  }
"#;

/// Markup à ajouter en fin de document pour mesurer les blocs.
pub fn probe_markup(probes: &[String]) -> String {
    format!(
        "\n\n#context {{{HELPERS}  [#metadata((\n{}))<{LABEL}>]\n}}\n",
        probes.iter().map(|p| format!("{p},\n")).collect::<String>()
    )
}

/// Relit les mesures d'un document compilé avec ses sondes.
pub fn read(doc: &PagedDocument) -> Vec<BlockLayout> {
    let Some(label) = Label::new(PicoStr::intern(LABEL)) else {
        return Vec::new();
    };
    let Ok(content) = doc.introspector().query_label(label).cloned() else {
        return Vec::new();
    };
    let Some(Value::Array(blocks)) = content.to_packed::<MetadataElem>().map(|m| m.value.clone())
    else {
        return Vec::new();
    };
    let flag = |v: Option<&Value>| matches!(v, Some(Value::Bool(true)));
    blocks
        .iter()
        .map(|block| match block {
            Value::Array(b) => BlockLayout {
                wide: flag(b.as_slice().first()),
                tall: flag(b.as_slice().get(1)),
                tall_landscape: flag(b.as_slice().get(2)),
            },
            _ => BlockLayout::default(),
        })
        .collect()
}
