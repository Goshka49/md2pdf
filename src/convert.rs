//! Conversion Markdown → markup Typst.

use crate::directives::{self, Directive, Zone};
use crate::escape::{escape_string, escape_text};
use crate::layout::BlockLayout;
use pulldown_cmark::{
    Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd, TextMergeStream,
};
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

type Iter<'e> = std::iter::Peekable<std::vec::IntoIter<Event<'e>>>;

/// Options de conversion.
#[derive(Clone)]
pub struct ConvertOptions {
    /// Bascule automatique des blocs larges (`<!-- paysage -->` fonctionne
    /// dans tous les cas).
    pub auto_landscape: bool,
    /// Le titre du document est affiché par le template : un titre de niveau 1
    /// placé en tête du Markdown n'est pas répété dans le corps.
    pub extract_title: bool,
    /// Titre donné par les métadonnées, s'il existe.
    pub title: Option<String>,
    /// Dossier du fichier Markdown d'entrée (résolution des images).
    pub base_dir: PathBuf,
    /// Écrit des chemins d'image absolus (fichier hors du dossier du document).
    pub absolute_images: bool,
}

impl Default for ConvertOptions {
    fn default() -> Self {
        Self {
            auto_landscape: true,
            extract_title: false,
            title: None,
            base_dir: PathBuf::new(),
            absolute_images: false,
        }
    }
}

/// Résultat de la conversion : markup Typst + avertissements.
pub struct ConvertResult {
    pub body: String,
    pub warnings: Vec<String>,
    /// Titre extrait du Markdown (voir `extract_title`).
    pub title: Option<String>,
    /// Sonde Typst de chaque bloc à mesurer, dans l'ordre du document.
    pub probes: Vec<String>,
}

/// Convertit du Markdown en markup Typst, sans mesure : tout est en portrait.
pub fn convert(markdown: &str, opts: &ConvertOptions) -> ConvertResult {
    convert_with(markdown, opts, &[])
}

/// Convertit du Markdown en plaçant chaque bloc selon sa mesure. `layouts`
/// suit l'ordre des sondes (`probes`) d'une première conversion.
pub fn convert_with(
    markdown: &str,
    opts: &ConvertOptions,
    layouts: &[BlockLayout],
) -> ConvertResult {
    let mut md_opts = Options::empty();
    md_opts.insert(Options::ENABLE_TABLES);
    md_opts.insert(Options::ENABLE_FOOTNOTES);
    md_opts.insert(Options::ENABLE_TASKLISTS);
    md_opts.insert(Options::ENABLE_STRIKETHROUGH);

    let mut events: Vec<Event> = TextMergeStream::new(Parser::new_ext(markdown, md_opts)).collect();
    let title = if opts.extract_title {
        extract_title(&mut events, opts.title.as_deref())
    } else {
        None
    };
    let anchors = Anchors::collect(&events);
    let mut warnings: Vec<String> = Vec::new();
    if markdown.lines().any(|l| l.starts_with(":::")) {
        warnings.push(
            "les blocs « ::: » ne sont pas pris en charge : utiliser <!-- paysage --> … \
             <!-- /paysage --> ou <!-- saut-de-page -->"
                .to_string(),
        );
    }
    let (footnotes, body_events) = split_footnotes(events, opts, &anchors, &mut warnings);

    let mut w = TypstWriter::new(opts, &anchors);
    w.layouts = layouts;
    w.footnotes = footnotes;
    w.warnings = warnings;
    let mut it = body_events.into_iter().peekable();
    w.blocks(&mut it);
    let mut result = w.finish();
    result.title = title;
    result
}

/// Retire du corps le titre du document et remonte les autres titres : la
/// première partie est au niveau 1, que le document commence à `#` ou à `##`.
///
/// Un titre de niveau 1 en tête de document est le titre s'il est le seul de
/// ce niveau, ou s'il répète celui des métadonnées.
fn extract_title(events: &mut Vec<Event>, known: Option<&str>) -> Option<String> {
    let is_h1 = |e: &Event| matches!(e, Event::Start(Tag::Heading { level, .. }) if *level == HeadingLevel::H1);
    let mut found = None;
    if events.first().is_some_and(is_h1) {
        let end = events
            .iter()
            .position(|e| matches!(e, Event::End(TagEnd::Heading(_))))?;
        let text = visible_text(&events[1..end]).trim().to_string();
        let alone = events.iter().filter(|e| is_h1(e)).count() == 1;
        let is_title = match known {
            Some(known) => known.trim() == text,
            None => alone && !text.is_empty(),
        };
        if is_title {
            events.drain(..=end);
            found = Some(text);
        }
    }
    if known.is_none() && found.is_none() {
        return None;
    }
    let top = events
        .iter()
        .filter_map(|e| match e {
            Event::Start(Tag::Heading { level, .. }) => Some(*level as usize),
            _ => None,
        })
        .min()
        .unwrap_or(1);
    for ev in events.iter_mut() {
        if let Event::Start(Tag::Heading { level, .. }) = ev {
            *level = HeadingLevel::try_from(*level as usize + 1 - top).unwrap_or(*level);
        }
    }
    found
}

/// Titres visés par des liens internes (`[texte](#titre)`).
#[derive(Default)]
struct Anchors {
    /// Étiquette Typst de chaque titre visé, par rang du titre.
    labels: HashMap<usize, String>,
    /// Ancre écrite dans le document -> étiquette Typst.
    targets: HashMap<String, String>,
}

impl Anchors {
    fn collect(events: &[Event]) -> Self {
        let mut wanted: HashSet<String> = HashSet::new();
        // Pour chaque titre : ses ancres possibles, de la plus à la moins sûre.
        let mut headings: Vec<Vec<String>> = Vec::new();
        let mut current: Option<String> = None;
        let mut seen: HashMap<String, usize> = HashMap::new();
        for ev in events {
            match ev {
                Event::Start(Tag::Link { dest_url, .. }) => {
                    if let Some(a) = dest_url.strip_prefix('#') {
                        wanted.insert(decode(a));
                    }
                }
                Event::Start(Tag::Heading { .. }) => current = Some(String::new()),
                Event::Text(t) | Event::Code(t) => {
                    if let Some(text) = &mut current {
                        text.push_str(t);
                    }
                }
                Event::End(TagEnd::Heading(_)) => {
                    let slug = slug(&current.take().unwrap_or_default());
                    let mut names: Vec<String> = Vec::new();
                    // GitHub garde le numéro en tête de titre, Pandoc le retire.
                    let short = slug.trim_start_matches(|c: char| !c.is_alphabetic());
                    for base in [slug.as_str(), short] {
                        if base.is_empty() || names.iter().any(|n| n == base) {
                            continue;
                        }
                        let n = seen.entry(base.to_string()).or_insert(0);
                        names.push(if *n == 0 {
                            base.to_string()
                        } else {
                            format!("{base}-{n}")
                        });
                        *n += 1;
                    }
                    headings.push(names);
                }
                _ => {}
            }
        }
        let mut anchors = Self::default();
        for (rank, names) in headings.into_iter().enumerate() {
            for name in names.into_iter().filter(|n| wanted.contains(n)) {
                if anchors.targets.contains_key(&name) {
                    continue;
                }
                let label = anchors
                    .labels
                    .entry(rank)
                    .or_insert_with(|| format!("titre-{}", rank + 1))
                    .clone();
                anchors.targets.insert(name, label);
            }
        }
        anchors
    }
}

/// Identifiant d'un titre, tel que le calculent GitHub et Pandoc.
fn slug(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            c if c.is_whitespace() => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .collect()
}

/// Décode les séquences `%20` d'une URL.
fn decode(url: &str) -> String {
    percent_encoding::percent_decode_str(url)
        .decode_utf8_lossy()
        .into_owned()
}

/// Extrait les définitions de footnotes du flux d'événements et les convertit.
/// Retourne (footnote -> markup, événements restants sans les définitions).
fn split_footnotes<'e>(
    events: Vec<Event<'e>>,
    opts: &ConvertOptions,
    anchors: &Anchors,
    warnings: &mut Vec<String>,
) -> (HashMap<String, String>, Vec<Event<'e>>) {
    let mut footnotes = HashMap::new();
    let mut rest = Vec::new();
    let mut i = 0;
    while i < events.len() {
        if let Event::Start(Tag::FootnoteDefinition(name)) = &events[i] {
            let name = name.to_string();
            i += 1;
            let mut inner: Vec<Event> = Vec::new();
            let mut depth = 1usize;
            while i < events.len() {
                match &events[i] {
                    Event::Start(Tag::FootnoteDefinition(_)) => {
                        depth += 1;
                        inner.push(events[i].clone());
                    }
                    Event::End(TagEnd::FootnoteDefinition) => {
                        depth -= 1;
                        if depth == 0 {
                            i += 1;
                            break;
                        }
                        inner.push(events[i].clone());
                    }
                    _ => inner.push(events[i].clone()),
                }
                i += 1;
            }
            let snippet = render_snippet(inner, opts, anchors, warnings);
            footnotes.insert(name, snippet);
        } else {
            rest.push(events[i].clone());
            i += 1;
        }
    }
    (footnotes, rest)
}

/// Rend un fragment d'événements blocs en markup Typst (sans \n final).
///
/// Les définitions de footnote sont rendues sans section paysage (un `#page`
/// serait illégal dans le conteneur `#footnote[...]`) et toujours terminées
/// proprement (`finish`).
fn render_snippet<'e>(
    events: Vec<Event<'e>>,
    opts: &ConvertOptions,
    anchors: &Anchors,
    warnings: &mut Vec<String>,
) -> String {
    let mut w = TypstWriter::new(opts, anchors);
    w.warnings = std::mem::take(warnings);
    w.nested = 1;
    w.nested_landscape_warned = true; // paysage impossible ici : rien à signaler
    let mut it = events.into_iter().peekable();
    w.blocks(&mut it);
    let result = w.finish();
    *warnings = result.warnings;
    result.body.trim_end().to_string()
}

/// Une image ne passe en paysage que si elle y gagne vraiment : au moins deux
/// fois plus large que haute, et trop détaillée pour être réduite en portrait.
/// Les captures d'écran ordinaires restent dans le fil du texte.
fn needs_landscape(width: usize, height: usize) -> bool {
    width >= 1400 && width >= 2 * height
}

struct TypstWriter<'a> {
    opts: &'a ConvertOptions,
    out: String,
    footnotes: HashMap<String, String>,
    /// Numéro attribué à chaque footnote à sa première émission (dans l'ordre
    /// des références), pour les renvois ultérieurs.
    footnote_index: HashMap<String, usize>,
    warnings: Vec<String>,
    pending_sep: bool,
    html_warned: bool,
    landscape_open: bool,
    /// Profondeur des citations et listes courantes : Typst y refuse les
    /// changements de page.
    nested: usize,
    nested_landscape_warned: bool,
    /// Orientation imposée par un repère `<!-- paysage -->`.
    zone: Option<Zone>,
    layouts: &'a [BlockLayout],
    probes: Vec<String>,
    /// Début des titres qui viennent d'être écrits : ils suivent le bloc large
    /// auquel ils se rapportent sur sa page paysage.
    headings_at: Option<usize>,
    heading_rank: usize,
    anchors: &'a Anchors,
    /// Légende du tableau qui suit.
    table_caption: Option<String>,
    /// Dans un lien : les adresses ne doivent pas être rendues cliquables.
    in_link: bool,
}

impl<'a, 'e> TypstWriter<'a> {
    fn new(opts: &'a ConvertOptions, anchors: &'a Anchors) -> Self {
        Self {
            opts,
            out: String::new(),
            footnotes: HashMap::new(),
            footnote_index: HashMap::new(),
            warnings: Vec::new(),
            pending_sep: false,
            html_warned: false,
            landscape_open: false,
            nested: 0,
            nested_landscape_warned: false,
            zone: None,
            layouts: &[],
            probes: Vec::new(),
            headings_at: None,
            heading_rank: 0,
            anchors,
            in_link: false,
            table_caption: None,
        }
    }

    fn finish(mut self) -> ConvertResult {
        if let Some(zone) = self.zone {
            let name = zone.name();
            self.warn(format!(
                "<!-- {name} --> n'est pas fermé par <!-- /{name} -->"
            ));
            self.close_zone();
        }
        if self.landscape_open {
            if !self.out.is_empty() && !self.out.ends_with('\n') {
                self.out.push('\n');
            }
            self.out.push(']');
        }
        let mut body = self.out.trim_end().to_string();
        if !body.is_empty() {
            body.push('\n');
        }
        ConvertResult {
            body,
            warnings: self.warnings,
            title: None,
            probes: self.probes,
        }
    }

    fn warn(&mut self, msg: String) {
        self.warnings.push(msg);
    }

    fn warn_html(&mut self) {
        if !self.html_warned {
            self.html_warned = true;
            self.warnings
                .push("HTML rencontré : rendu en texte brut (non supporté)".to_string());
        }
    }

    /// Sépare deux blocs (double saut de ligne) si nécessaire.
    fn sep(&mut self) {
        if self.pending_sep && !self.out.is_empty() {
            self.out.push_str("\n\n");
        }
        self.pending_sep = false;
    }

    /// Ouvre une section paysage (une seule pour des blocs larges adjacents).
    /// Interdit dans une citation ou une liste : le bloc y reste en portrait,
    /// avec un avertissement.
    fn open_landscape(&mut self) {
        if self.landscape_open || self.zone.is_some() {
            return;
        }
        if self.nested > 0 {
            if !self.nested_landscape_warned {
                self.nested_landscape_warned = true;
                self.warnings.push(
                    "bloc large dans une citation ou une liste : rendu en portrait".to_string(),
                );
            }
            return;
        }
        const OPEN: &str = "#page(flipped: true)[\n";
        match self.headings_at.take() {
            Some(at) => self.out.insert_str(at, OPEN),
            None => {
                self.sep();
                self.out.push_str(OPEN);
            }
        }
        self.landscape_open = true;
    }

    /// Place le prochain bloc en paysage ou en portrait selon sa largeur.
    fn orient(&mut self, wide: bool) {
        if wide && self.opts.auto_landscape {
            self.open_landscape();
        } else {
            self.close_landscape();
        }
        self.headings_at = None;
    }

    /// Enregistre la sonde d'un bloc et retourne sa mesure, si elle est connue.
    fn measure(&mut self, probe: String) -> BlockLayout {
        let layout = self.layouts.get(self.probes.len()).copied();
        self.probes.push(probe);
        layout.unwrap_or_default()
    }

    /// Repère de mise en page.
    fn directive(&mut self, directive: Directive) {
        if self.nested > 0 {
            self.warn("repère de mise en page ignoré dans une citation ou une liste".to_string());
            return;
        }
        match directive {
            Directive::PageBreak if self.zone == Some(Zone::Paysage) => {
                // Dans une section paysage, Typst n'accepte que `colbreak`.
                self.sep();
                self.out.push_str("#colbreak(weak: true)");
                self.pending_sep = true;
            }
            Directive::PageBreak => self.page_break(),
            Directive::Open(zone) => {
                self.close_zone();
                self.zone = Some(zone);
                if zone == Zone::Paysage {
                    self.sep();
                    self.out.push_str("#page(flipped: true)[\n");
                }
            }
            Directive::Close(zone) if self.zone == Some(zone) => self.close_zone(),
            Directive::Close(zone) => {
                let name = zone.name();
                self.warn(format!("<!-- /{name} --> sans <!-- {name} --> : ignoré"));
            }
        }
    }

    fn close_zone(&mut self) {
        if self.zone.take() == Some(Zone::Paysage) {
            if !self.out.ends_with('\n') {
                self.out.push('\n');
            }
            self.out.push(']');
            self.pending_sep = true;
        }
    }

    fn page_break(&mut self) {
        self.sep();
        self.out.push_str("#pagebreak(weak: true)");
        self.pending_sep = true;
    }

    /// Ferme la section paysage courante (Typst restaure le portrait).
    fn close_landscape(&mut self) {
        if self.landscape_open {
            if !self.out.is_empty() && !self.out.ends_with('\n') {
                self.out.push('\n');
            }
            self.out.push(']');
            self.landscape_open = false;
            self.pending_sep = true;
        }
    }

    /// Boucle blocs de premier niveau (et dans les citations).
    fn blocks(&mut self, it: &mut Iter<'e>) {
        while let Some(ev) = it.next() {
            self.block(ev, it);
        }
    }

    /// Traite un événement de niveau bloc.
    fn block(&mut self, ev: Event<'e>, it: &mut Iter<'e>) {
        // Les blocs non larges referment une éventuelle section paysage.
        // (code et table décident eux-mêmes selon leur largeur)
        match &ev {
            Event::Start(Tag::CodeBlock(_))
            | Event::Start(Tag::Table(_))
            | Event::Start(Tag::Paragraph) => {}
            Event::Start(Tag::Heading { .. }) => self.close_landscape(),
            _ => self.orient(false),
        }
        match ev {
            Event::Start(Tag::Heading { level, .. }) => {
                self.sep();
                if self.nested == 0 {
                    self.headings_at.get_or_insert(self.out.len());
                }
                let n = level as usize;
                self.out.push_str(&"=".repeat(n));
                self.out.push(' ');
                self.inline(it);
                it.next(); // End(Heading)
                if let Some(label) = self.anchors.labels.get(&self.heading_rank) {
                    self.out.push_str(&format!(" <{label}>"));
                }
                self.heading_rank += 1;
                self.pending_sep = true;
            }
            Event::Start(Tag::Paragraph) => {
                let mut events: Vec<Event<'e>> = Vec::new();
                for ev in it.by_ref() {
                    if matches!(ev, Event::End(TagEnd::Paragraph)) {
                        break;
                    }
                    events.push(ev);
                }
                if let Some(caption) = table_caption(&events) {
                    if matches!(it.peek(), Some(Event::Start(Tag::Table(_)))) {
                        let saved = std::mem::take(&mut self.out);
                        self.inline(&mut caption.into_iter().peekable());
                        self.table_caption = Some(std::mem::replace(&mut self.out, saved));
                        return;
                    }
                }
                self.paragraph(events);
            }
            Event::Start(Tag::List(start)) => {
                self.sep();
                self.list(it, start);
                self.pending_sep = true;
            }
            Event::Start(Tag::BlockQuote(_)) => {
                self.sep();
                self.nested += 1;
                self.out.push_str("#quote(block: true)[");
                loop {
                    match it.next() {
                        Some(Event::End(TagEnd::BlockQuote(_))) => break,
                        Some(inner) => self.block(inner, it),
                        None => break,
                    }
                }
                self.out.push(']');
                self.nested -= 1;
                self.pending_sep = true;
            }
            Event::Start(Tag::CodeBlock(kind)) => self.code_block(it, &kind),
            Event::Start(Tag::Table(alignments)) => self.table(it, &alignments),
            Event::Start(Tag::HtmlBlock) => {
                let mut html = String::new();
                loop {
                    match it.next() {
                        Some(Event::Html(h)) => html.push_str(&h),
                        Some(Event::End(TagEnd::HtmlBlock)) | None => break,
                        Some(_) => {}
                    }
                }
                self.html_block(&html);
            }
            Event::Rule => {
                self.sep();
                self.out
                    .push_str("#line(length: 100%, stroke: 0.5pt + luma(160))");
                self.pending_sep = true;
            }
            Event::Html(h) => self.html_block(&h),
            Event::Text(t) => {
                // Texte hors bloc (défensif) : rendu comme paragraphe simple.
                self.sep();
                self.text(&t);
                self.pending_sep = true;
            }
            Event::FootnoteReference(name) => {
                self.footnote_at(&name);
            }
            _ => {}
        }
    }

    /// Paragraphe. Les images seules dans leur paragraphe sont centrées, et
    /// placées en paysage si elles sont larges.
    fn paragraph(&mut self, events: Vec<Event<'e>>) {
        let Some(images) = standalone_images(&events) else {
            self.orient(false);
            self.sep();
            self.inline(&mut events.into_iter().peekable());
            self.pending_sep = true;
            return;
        };
        self.images(images);
    }

    fn images(&mut self, images: Vec<Image>) {
        for mut image in images {
            let found = self.image_path(&image.dest);
            let wide = image.width.is_none()
                && found
                    .as_ref()
                    .and_then(|(_, path)| imagesize::size(path).ok())
                    .is_some_and(|s| needs_landscape(s.width, s.height));
            if wide {
                // Une page par image : elle en occupe toute la hauteur libre.
                self.close_landscape();
            }
            self.orient(wide);
            self.sep();
            let Some((source, _)) = found else {
                self.missing_image(&image.dest);
                self.pending_sep = true;
                continue;
            };
            image.dest = source;
            let caption = std::mem::take(&mut image.caption);
            if wide && self.landscape_open {
                let markup = image_call(&image, "width: 100%, height: 100%, fit: \"contain\"");
                self.out
                    .push_str(&format!("#block(width: 100%, height: 1fr, {markup})"));
                if !caption.is_empty() {
                    // Le bloc souple ne peut pas être dans une figure : la
                    // figure ne porte ici que la légende.
                    self.out.push_str(&format!(
                        "\n#figure([], kind: image, supplement: [Figure], caption: [{}])",
                        escape_text(&caption)
                    ));
                }
            } else {
                let markup = match image.width.as_deref() {
                    None => image_call(&image, ""),
                    Some(w) if w.ends_with('%') => image_call(&image, &format!("width: {w}")),
                    // Une largeur fixe ne doit pas dépasser celle de la page.
                    Some(w) => {
                        let width = format!("width: calc.min({w}, zone.width)");
                        format!("layout(zone => {})", image_call(&image, &width))
                    }
                };
                self.out.push_str(&if caption.is_empty() {
                    format!("#align(center, {markup})")
                } else {
                    format!(
                        "#figure({markup}, kind: image, supplement: [Figure], caption: [{}])",
                        escape_text(&caption)
                    )
                });
            }
            self.pending_sep = true;
        }
    }

    /// Bloc HTML : repère, images, commentaire (ignoré) ou texte brut.
    fn html_block(&mut self, html: &str) {
        if let Some(directive) = directives::parse(html) {
            self.directive(directive);
            return;
        }
        let text = strip_comments(html);
        if text.trim().is_empty() {
            return;
        }
        let images: Option<Vec<Image>> = text
            .trim()
            .split_inclusive('>')
            .map(|tag| parse_img(tag.trim()))
            .collect();
        if let Some(images) = images {
            self.images(images);
            return;
        }
        self.sep();
        self.out.push_str(&escape_text(&text));
        self.warn_html();
        self.pending_sep = true;
    }

    /// Texte courant : échappé, adresses web rendues cliquables.
    fn text(&mut self, text: &str) {
        let mut rest = text;
        while let Some((before, url, after)) = split_url(rest).filter(|_| !self.in_link) {
            self.push_text(before);
            self.out.push_str(&format!(
                "#link(\"{}\")[{}]",
                escape_string(url),
                escape_text(url)
            ));
            rest = after;
        }
        self.push_text(rest);
    }

    fn push_text(&mut self, text: &str) {
        // Après un appel `#f[...]`, Typst lirait `(`, `.nom` ou `;` comme la
        // suite du code : un point-virgule marque la fin de l'appel.
        let after_call = self.out.ends_with(']') && !self.out.ends_with("\\]");
        if after_call && text.starts_with(['(', '.', ';']) {
            let mut next = text.chars().skip(1);
            if !text.starts_with('.') || next.next().is_some_and(char::is_alphabetic) {
                self.out.push(';');
            }
        }
        self.out.push_str(&escape_text(text));
    }

    /// Gras ou italique. Les délimiteurs courts (`*`, `_`) ne marchent ni au
    /// milieu d'un mot ni imbriqués : la forme longue prend alors le relais.
    fn styled(&mut self, it: &mut Iter<'e>, mark: char, func: &str) {
        let before = self.out.chars().last().is_some_and(char::is_alphanumeric);
        let saved = std::mem::take(&mut self.out);
        self.inline(it);
        it.next(); // End
        let inner = std::mem::replace(&mut self.out, saved);
        let after = match it.peek() {
            Some(Event::Text(t)) => t.starts_with(char::is_alphanumeric),
            _ => false,
        };
        if before || after || inner.contains(mark) || inner.trim().is_empty() {
            self.out.push_str(&format!("#{func}[{inner}]"));
        } else {
            self.out.push_str(&format!("{mark}{inner}{mark}"));
        }
    }

    /// Rend un item dans un tampon séparé.
    fn item_markup(&mut self, it: &mut Iter<'e>) -> String {
        let saved = std::mem::take(&mut self.out);
        let saved_sep = std::mem::take(&mut self.pending_sep);
        self.nested += 1;
        self.item(it);
        self.nested -= 1;
        self.pending_sep = saved_sep;
        std::mem::replace(&mut self.out, saved).trim().to_string()
    }

    /// Liste (à puces ou numérotée). Consomme jusqu'à End(List) inclus.
    /// Pour une numérotation de départ ≠ 1, émet `#enum(start: N)[ ... ][ ... ]`
    /// (un bloc par item) : la syntaxe de liste Typst ne permet pas de choisir
    /// le départ ; les autres listes restent rendues en flux.
    fn list(&mut self, it: &mut Iter<'e>, start: Option<u64>) {
        let mut items: Vec<String> = Vec::new();
        loop {
            match it.next() {
                Some(Event::Start(Tag::Item)) => items.push(self.item_markup(it)),
                Some(Event::End(TagEnd::List(_))) | None => break,
                Some(_) => {}
            }
        }
        if let Some(n) = start.filter(|n| *n != 1) {
            self.out
                .push_str(&format!("#enum(start: {n})[{}]", items.join("][")));
            return;
        }
        let marker = if start.is_some() { '+' } else { '-' };
        for (i, item) in items.iter().enumerate() {
            if i > 0 {
                self.out.push('\n');
            }
            self.out.push(marker);
            // La suite de l'item est indentée pour lui rester rattachée.
            for (j, line) in item.split('\n').enumerate() {
                if j > 0 {
                    self.out.push('\n');
                }
                if !line.is_empty() {
                    self.out.push_str(if j == 0 { " " } else { "  " });
                    self.out.push_str(line);
                }
            }
        }
    }

    /// Contenu d'un item de liste. Consomme jusqu'à End(Item) inclus.
    ///
    /// Les événements de bloc (titre, code, citation, table, HTML, règle) sont
    /// dispatcheés vers `block()` ; les paragraphes sont séparés ; tout autre
    /// événement est consommé par `inline()`. Aucun chemin ne rend le flux
    /// immobile (boucle infinie).
    fn item(&mut self, it: &mut Iter<'e>) {
        loop {
            let peeked = it.peek().cloned();
            match peeked {
                None | Some(Event::End(TagEnd::Item)) => {
                    it.next();
                    break;
                }
                Some(Event::Start(Tag::List(start))) => {
                    it.next();
                    if !self.out.is_empty() && !self.out.ends_with('\n') {
                        self.out.push('\n');
                    }
                    self.pending_sep = false;
                    self.list(it, start);
                    self.pending_sep = true;
                }
                Some(Event::Start(Tag::Paragraph)) => {
                    let ev = it.next().expect("événement déjà vu");
                    self.block(ev, it);
                }
                Some(Event::Start(Tag::Heading { .. }))
                | Some(Event::Start(Tag::CodeBlock(_)))
                | Some(Event::Start(Tag::BlockQuote(_)))
                | Some(Event::Start(Tag::Table(_)))
                | Some(Event::Start(Tag::HtmlBlock))
                | Some(Event::Rule) => {
                    let ev = it.next().expect("événement déjà vu");
                    self.block(ev, it);
                }
                Some(Event::TaskListMarker(checked)) => {
                    it.next();
                    self.out.push_str(if checked { "☑ " } else { "☐ " });
                }
                Some(Event::FootnoteReference(name)) => {
                    let name = name.to_string();
                    it.next();
                    self.footnote_at(&name);
                }
                Some(Event::End(_)) => {
                    // Fin inattendue : on avance plutôt que de boucler.
                    it.next();
                    break;
                }
                _ => {
                    // Événement inline : consomme jusqu'au prochain End/bloc.
                    self.sep();
                    self.inline(it);
                    self.pending_sep = true;
                }
            }
        }
    }

    /// Rend les événements inline jusqu'au prochain End ou bloc imbriqué.
    fn inline(&mut self, it: &mut Iter<'e>) {
        while let Some(p) = it.peek() {
            match p {
                Event::End(_)
                | Event::Start(Tag::List(_))
                | Event::Start(Tag::Paragraph)
                | Event::Start(Tag::Heading { .. })
                | Event::Start(Tag::CodeBlock(_))
                | Event::Start(Tag::BlockQuote(_))
                | Event::Start(Tag::HtmlBlock)
                | Event::Rule
                | Event::Start(Tag::Table(_)) => break,
                _ => {}
            }
            self.inline_step(it);
        }
    }

    /// Consomme et rend un élément inline.
    fn inline_step(&mut self, it: &mut Iter<'e>) {
        match it.next() {
            Some(Event::Text(t)) => self.text(&t),
            Some(Event::Code(c)) => self.raw_inline(&c),
            Some(Event::SoftBreak) => self.out.push(' '),
            Some(Event::HardBreak) => self.out.push_str("\\\n"),
            Some(Event::InlineHtml(h)) | Some(Event::Html(h)) => {
                if is_br(&h) {
                    self.out.push_str("\\\n");
                    return;
                }
                if directives::parse(&h).is_some() {
                    self.warn(format!(
                        "repère {h} ignoré : il doit être seul sur sa ligne"
                    ));
                    return;
                }
                if let Some(image) = parse_img(&h) {
                    self.inline_image(image);
                    return;
                }
                let h = strip_comments(&h);
                if h.is_empty() {
                    return;
                }
                self.out.push_str(&escape_text(&h));
                self.warn_html();
            }
            Some(Event::InlineMath(t)) | Some(Event::DisplayMath(t)) => {
                self.out.push_str(&escape_text(&t));
            }
            Some(Event::Start(Tag::Strong)) => self.styled(it, '*', "strong"),
            Some(Event::Start(Tag::Emphasis)) => self.styled(it, '_', "emph"),
            Some(Event::Start(Tag::Strikethrough)) => {
                self.out.push_str("#strike[");
                self.inline(it);
                it.next(); // End(Strikethrough)
                self.out.push(']');
            }
            Some(Event::Start(Tag::Link { dest_url, .. })) => {
                let target = match dest_url.strip_prefix('#') {
                    None => Some(format!("\"{}\"", escape_string(&dest_url))),
                    Some(anchor) => {
                        let label = self.anchors.targets.get(&decode(anchor));
                        if label.is_none() {
                            self.warnings
                                .push(format!("lien interne sans titre correspondant : #{anchor}"));
                        }
                        label.map(|l| format!("<{l}>"))
                    }
                };
                if let Some(target) = &target {
                    self.out.push_str(&format!("#link({target})["));
                }
                let outer = std::mem::replace(&mut self.in_link, true);
                self.inline(it);
                self.in_link = outer;
                it.next(); // End(Link)
                if target.is_some() {
                    self.out.push(']');
                }
            }
            Some(Event::Start(Tag::Image { dest_url, .. })) => {
                let mut alt = String::new();
                loop {
                    match it.next() {
                        Some(Event::End(TagEnd::Image)) | None => break,
                        Some(Event::Text(t)) | Some(Event::Code(t)) => alt.push_str(&t),
                        Some(_) => {}
                    }
                }
                self.inline_image(Image {
                    caption: String::new(),
                    dest: dest_url.to_string(),
                    alt,
                    width: None,
                });
            }
            Some(Event::FootnoteReference(name)) => self.footnote_at(&name),
            Some(Event::TaskListMarker(checked)) => {
                self.out.push_str(if checked { "☑ " } else { "☐ " });
            }
            Some(_) => {}
            None => {}
        }
    }

    /// Raw inline avec délimiteur adapté au contenu.
    fn raw_inline(&mut self, code: &str) {
        let delim = fence_for(code, 1);
        let pad = code.starts_with('`') || code.ends_with('`');
        self.out.push_str(&delim);
        if pad {
            self.out.push(' ');
        }
        self.out.push_str(code);
        if pad {
            self.out.push(' ');
        }
        self.out.push_str(&delim);
    }

    /// Bloc de code raw avec langue éventuelle.
    fn code_block(&mut self, it: &mut Iter<'e>, kind: &CodeBlockKind) {
        let mut code = String::new();
        loop {
            match it.next() {
                Some(Event::Text(t)) => code.push_str(&t),
                Some(Event::Html(h)) => code.push_str(&h),
                Some(Event::End(TagEnd::CodeBlock)) | None => break,
                Some(_) => {}
            }
        }
        let lang = match kind {
            CodeBlockKind::Fenced(info) => sanitize_lang(info),
            CodeBlockKind::Indented => String::new(),
        };
        let fence = fence_for(&code, 3);
        let newline = if code.ends_with('\n') { "" } else { "\n" };
        let markup = format!("{fence}{lang}\n{code}{newline}{fence}");
        // Sonde : mêmes longueurs de lignes, mais avec des espaces partout pour
        // que toute ligne trop longue soit repliée.
        let pattern: Vec<String> = code
            .lines()
            .map(|line| {
                let n = line.chars().count();
                let mut text = "x ".repeat(n / 2);
                text.push_str(if n % 2 == 0 { "" } else { "x" });
                text.trim_end().to_string()
            })
            .collect();
        let layout = self.measure(format!(
            "code(raw(block: true, \"{}\"))",
            pattern.join("\\n")
        ));
        self.orient(layout.wide);
        self.sep();
        self.out.push_str(&markup);
        self.pending_sep = true;
    }

    /// Image au fil du texte.
    fn inline_image(&mut self, mut image: Image) {
        let Some((source, _)) = self.image_path(&image.dest) else {
            self.missing_image(&image.dest);
            return;
        };
        image.dest = source;
        let size = image.width.as_deref().map(|w| format!("width: {w}"));
        let markup = image_call(&image, size.as_deref().unwrap_or(""));
        self.out.push_str(&format!("#box({markup});"));
    }

    /// Image du document : chemin pour Typst et chemin sur le disque.
    fn image_path(&self, dest: &str) -> Option<(String, PathBuf)> {
        for candidate in [dest.to_string(), decode(dest)] {
            // `join` garde tel quel un chemin absolu.
            let path = self.opts.base_dir.join(&candidate);
            if !path.is_file() {
                continue;
            }
            // Typst refuse de remonter au-dessus du dossier du document :
            // `../img.png` lui est donné sous forme absolue.
            let climbs = Path::new(&candidate)
                .components()
                .any(|c| c == Component::ParentDir);
            let source = match path.canonicalize() {
                Ok(full) if climbs || self.opts.absolute_images => {
                    full.to_string_lossy().into_owned()
                }
                _ => candidate,
            };
            return Some((source, path));
        }
        None
    }

    fn missing_image(&mut self, dest: &str) {
        self.out
            .push_str("#block(stroke: 0.5pt, inset: 8pt)[⚠ image introuvable : ");
        self.out.push_str(&escape_text(dest));
        self.out.push(']');
        self.warn(format!("image introuvable : {dest}"));
    }

    /// Footnote inline à l'endroit de la référence. Le corps n'est émis qu'à
    /// la première référence ; les suivantes rendent le numéro en exposant
    /// (Typst numérote les notes par ordre de première référence).
    fn footnote_at(&mut self, name: &str) {
        let Some(def) = self.footnotes.get(name).cloned() else {
            self.warn(format!("référence de footnote sans définition : {name}"));
            return;
        };
        match self.footnote_index.get(name) {
            Some(&n) => {
                self.out.push_str("#super[(");
                self.out.push_str(&n.to_string());
                self.out.push_str(")]");
            }
            None => {
                let n = self.footnote_index.len() + 1;
                self.footnote_index.insert(name.to_string(), n);
                self.out.push_str("#footnote[");
                self.out.push_str(&def);
                self.out.push(']');
            }
        }
    }

    /// Table GFM → table Typst. Consomme jusqu'à End(Table).
    fn table(&mut self, it: &mut Iter<'e>, alignments: &[Alignment]) {
        let mut rows: Vec<Vec<Cell>> = Vec::new();
        loop {
            match it.next() {
                Some(Event::Start(Tag::TableHead | Tag::TableRow)) => rows.push(Vec::new()),
                Some(Event::Start(Tag::TableCell)) => {
                    let cell = self.cell(it);
                    if let Some(row) = rows.last_mut() {
                        row.push(cell);
                    }
                }
                Some(Event::End(TagEnd::Table)) | None => break,
                Some(_) => {}
            }
        }
        let ncols = rows.iter().map(Vec::len).max().unwrap_or(0);
        if ncols == 0 {
            return;
        }
        // Les cellules reviennent à la ligne entre les mots : la largeur
        // minimale est celle d'un tableau réduit au mot le plus long de chaque
        // colonne, dans l'en-tête (en gras) et dans le corps.
        let longest = |rows: &[Vec<Cell>]| -> String {
            (0..ncols)
                .map(|c| {
                    let words = rows.iter().filter_map(|r| r.get(c));
                    words
                        .map(|cell| &cell.longest_word)
                        .max_by_key(|w| w.chars().count())
                        .map_or(String::new(), |w| format!("[{}], ", escape_text(w)))
                })
                .collect()
        };
        let words = format!(
            "table(columns: {ncols}, {}{})",
            longest(&rows[..1]),
            longest(&rows[1..])
        );
        let table = table_call(&rows, ncols, alignments);
        let layout = self.measure(format!("tableau({words}, {table})"));
        self.orient(layout.wide);

        let landscape = self.landscape_open || self.zone == Some(Zone::Paysage);
        let breakable = if landscape {
            layout.tall_landscape
        } else {
            layout.tall
        };
        self.sep();
        self.out.push_str(&match self.table_caption.take() {
            None => format!("#block(breakable: {breakable})[#{table}]"),
            Some(caption) => format!(
                "#[\n#show figure: set block(breakable: {breakable})\n#figure(block({table}), \
                 kind: table, supplement: [Tableau], caption: [{caption}])\n]"
            ),
        });
        self.pending_sep = true;
    }

    /// Contenu d'une cellule (inline). Consomme End(TableCell).
    fn cell(&mut self, it: &mut Iter<'e>) -> Cell {
        let mut events: Vec<Event<'e>> = Vec::new();
        for ev in it.by_ref() {
            if matches!(ev, Event::End(TagEnd::TableCell)) {
                break;
            }
            events.push(ev);
        }
        let text = visible_text(&events);
        let saved = std::mem::take(&mut self.out);
        self.inline(&mut events.into_iter().peekable());
        Cell {
            markup: std::mem::replace(&mut self.out, saved),
            longest_word: text
                .split_inclusive(|c: char| c.is_whitespace() || c == '-' || c == '/')
                .map(str::trim)
                .max_by_key(|w| w.chars().count())
                .unwrap_or("")
                .to_string(),
        }
    }
}

/// Cellule de tableau.
struct Cell {
    markup: String,
    longest_word: String,
}

/// Appel `table(...)` complet.
fn table_call(rows: &[Vec<Cell>], ncols: usize, alignments: &[Alignment]) -> String {
    let mut out = format!("table(\n  columns: {ncols},\n");
    if alignments.iter().any(|a| *a != Alignment::None) {
        let names: Vec<&str> = alignments
            .iter()
            .map(|a| match a {
                Alignment::None => "auto",
                Alignment::Left => "left",
                Alignment::Center => "center",
                Alignment::Right => "right",
            })
            .collect();
        out.push_str(&format!("  align: ({},),\n", names.join(", ")));
    }
    for (i, row) in rows.iter().enumerate() {
        let cells: Vec<String> = row.iter().map(|c| format!("[{}]", c.markup)).collect();
        let cells = cells.join(", ");
        out.push_str(&if i == 0 {
            format!("  table.header({cells}),\n")
        } else {
            format!("  {cells},\n")
        });
    }
    out.push(')');
    out
}

/// Image et ses attributs.
struct Image {
    dest: String,
    alt: String,
    /// Légende : le titre Markdown, `![](x.png "Légende")`.
    caption: String,
    /// Largeur Typst demandée par `<img width="…">`.
    width: Option<String>,
}

fn image_call(image: &Image, size: &str) -> String {
    let mut args = format!("\"{}\"", escape_string(&image.dest));
    if !image.alt.is_empty() {
        args.push_str(&format!(", alt: \"{}\"", escape_string(&image.alt)));
    }
    if !size.is_empty() {
        args.push_str(&format!(", {size}"));
    }
    format!("image({args})")
}

/// Images d'un paragraphe qui ne contient rien d'autre.
fn standalone_images(events: &[Event]) -> Option<Vec<Image>> {
    let mut images: Vec<Image> = Vec::new();
    let mut inside = false;
    for ev in events {
        match ev {
            Event::Start(Tag::Image {
                dest_url, title, ..
            }) => {
                inside = true;
                images.push(Image {
                    caption: title.to_string(),
                    dest: dest_url.to_string(),
                    alt: String::new(),
                    width: None,
                });
            }
            Event::End(TagEnd::Image) => inside = false,
            Event::Text(t) | Event::Code(t) if inside => images.last_mut()?.alt.push_str(t),
            Event::Text(t) if t.trim().is_empty() => {}
            Event::InlineHtml(h) if !inside => images.push(parse_img(h)?),
            Event::SoftBreak | Event::HardBreak => {}
            _ if inside => {}
            _ => return None,
        }
    }
    (!images.is_empty()).then_some(images)
}

/// Légende d'un tableau : un paragraphe `Tableau : …` placé juste avant.
fn table_caption<'e>(events: &[Event<'e>]) -> Option<Vec<Event<'e>>> {
    let Some(Event::Text(first)) = events.first() else {
        return None;
    };
    let rest = first
        .strip_prefix("Tableau")?
        .trim_start()
        .strip_prefix(':')?;
    let mut caption = vec![Event::Text(rest.trim_start().to_string().into())];
    caption.extend_from_slice(&events[1..]);
    Some(caption)
}

/// Balise `<img src="…" alt="…" width="…">` : la façon standard de donner une
/// taille à une image, comprise par les forges Git et les éditeurs.
fn parse_img(html: &str) -> Option<Image> {
    let html = html.trim();
    let is_img =
        html.get(..4)?.eq_ignore_ascii_case("<img") && html[4..].starts_with(char::is_whitespace);
    let mut rest = html[4..].strip_suffix('>').filter(|_| is_img)?.trim();
    let mut image = Image {
        dest: String::new(),
        caption: String::new(),
        alt: String::new(),
        width: None,
    };
    while let Some((name, after)) = rest.split_once('=') {
        let name = name.split_whitespace().last().unwrap_or("");
        let after = after.trim_start();
        let (value, next) = match after.chars().next().filter(|c| matches!(c, '"' | '\'')) {
            Some(quote) => after[1..].split_once(quote)?,
            None => after.split_once(char::is_whitespace).unwrap_or((after, "")),
        };
        match name.to_ascii_lowercase().as_str() {
            "src" => image.dest = value.to_string(),
            "alt" => image.alt = value.to_string(),
            "title" => image.caption = value.to_string(),
            "width" => image.width = image_width(value),
            _ => {}
        }
        rest = next;
    }
    (!image.dest.is_empty()).then_some(image)
}

/// Largeur HTML (`300`, `300px`, `50%`) en notation Typst.
fn image_width(value: &str) -> Option<String> {
    let value = value.trim();
    if let Some(percent) = value.strip_suffix('%') {
        let percent: f64 = percent.trim().parse().ok()?;
        return Some(format!("{percent}%"));
    }
    let pixels: f64 = value.trim_end_matches("px").trim().parse().ok()?;
    Some(format!("{}pt", pixels * 0.75))
}

fn is_br(html: &str) -> bool {
    let tag = html.trim().to_ascii_lowercase();
    matches!(
        tag.trim_start_matches('<')
            .trim_end_matches('>')
            .trim_end_matches('/')
            .trim(),
        "br"
    )
}

/// Retire les commentaires HTML.
fn strip_comments(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        rest = match rest[start..].find("-->") {
            Some(end) => &rest[start + end + 3..],
            None => "",
        };
    }
    out.push_str(rest);
    out
}

/// Cherche une adresse web : (texte avant, adresse, texte après).
fn split_url(text: &str) -> Option<(&str, &str, &str)> {
    let start = [text.find("https://"), text.find("http://")]
        .into_iter()
        .flatten()
        .min()?;
    let tail = &text[start..];
    let end = tail
        .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '«' | '»'))
        .unwrap_or(tail.len());
    let mut url = tail[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', '\'']);
    // Une parenthèse fermante sans ouvrante appartient à la phrase.
    while url.ends_with(')') && url.matches(')').count() > url.matches('(').count() {
        url = url[..url.len() - 1].trim_end_matches(['.', ',', ';', ':', '!', '?']);
    }
    if url.ends_with("//") {
        return None;
    }
    Some((&text[..start], url, &tail[url.len()..]))
}

/// Texte visible d'un fragment inline, sans les adresses des liens ni les
/// images (ce n'est pas de la largeur de texte utile).
fn visible_text(events: &[Event]) -> String {
    let mut text = String::new();
    let mut images = 0usize;
    for ev in events {
        match ev {
            Event::Start(Tag::Image { .. }) => images += 1,
            Event::End(TagEnd::Image) => images = images.saturating_sub(1),
            Event::Text(t) | Event::Code(t) if images == 0 => text.push_str(t),
            Event::InlineHtml(h) if is_br(h) => text.push('\n'),
            Event::SoftBreak => text.push(' '),
            _ => {}
        }
    }
    text
}

/// Délimiteur raw (backticks) plus long que toute séquence du contenu.
fn fence_for(content: &str, min: usize) -> String {
    let mut max_run = 0;
    let mut run = 0;
    for ch in content.chars() {
        if ch == '`' {
            run += 1;
            max_run = max_run.max(run);
        } else {
            run = 0;
        }
    }
    let n = (max_run + 1).max(min).max(1); // au moins `min` backticks
    "`".repeat(n)
}

/// Garde uniquement une langue simple [A-Za-z0-9-]+ du info-string.
fn sanitize_lang(info: &str) -> String {
    let first = info.split_whitespace().next().unwrap_or("");
    first
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn conv(md: &str) -> ConvertResult {
        let base = std::env::temp_dir().join("md2pdf-conv-tests");
        fs::create_dir_all(&base).unwrap();
        convert(
            md,
            &ConvertOptions {
                base_dir: base,
                ..Default::default()
            },
        )
    }

    fn conv_in(md: &str, base: &std::path::Path) -> ConvertResult {
        convert(
            md,
            &ConvertOptions {
                base_dir: base.to_path_buf(),
                ..Default::default()
            },
        )
    }

    /// Conversion où chaque bloc mesuré est trop large, ou non.
    fn conv_wide(md: &str, wide: &[bool]) -> ConvertResult {
        let layouts: Vec<BlockLayout> = wide
            .iter()
            .map(|w| BlockLayout {
                wide: *w,
                ..Default::default()
            })
            .collect();
        convert_with(md, &ConvertOptions::default(), &layouts)
    }

    fn titled(md: &str, known: Option<&str>) -> ConvertResult {
        convert(
            md,
            &ConvertOptions {
                extract_title: true,
                title: known.map(str::to_string),
                ..Default::default()
            },
        )
    }

    #[test]
    fn heading_and_paragraph() {
        assert_eq!(
            conv("# Titre\n\nUn paragraphe.").body,
            "= Titre\n\nUn paragraphe.\n"
        );
    }

    #[test]
    fn heading_level2() {
        assert_eq!(conv("## Sous-titre").body, "== Sous-titre\n");
    }

    #[test]
    fn inline_marks() {
        assert_eq!(
            conv("Voici **du gras**, _de l'italique_ et `du code`.").body,
            "Voici *du gras*, _de l'italique_ et `du code`.\n"
        );
    }

    #[test]
    fn softbreak_becomes_space() {
        assert_eq!(conv("ligne a\nligne b").body, "ligne a ligne b\n");
    }

    #[test]
    fn hostile_text_is_escaped() {
        // Caractères NON appariés : ils restent du texte littéral en
        // CommonMark (pas du markup markdown) et doivent ressortir
        // échappés en Typst.
        let r = conv("Symboles : # a*b 2_3 < et > @ ~ $ \\ `seul");
        assert_eq!(
            r.body,
            "Symboles : \\# a\\*b 2\\_3 \\< et \\> \\@ \\~ \\$ \\\\ \\`seul\n"
        );
    }

    #[test]
    fn nested_and_ordered_lists() {
        assert_eq!(
            conv("- a\n- b\n  - b1\n\n1. premier\n2. deuxième").body,
            "- a\n- b\n  - b1\n\n+ premier\n+ deuxième\n"
        );
    }

    #[test]
    fn task_lists() {
        assert_eq!(
            conv("- [x] fait\n- [ ] à faire").body,
            "- ☑ fait\n- ☐ à faire\n"
        );
    }

    #[test]
    fn code_block_with_language() {
        assert_eq!(
            conv("```rust\nfn main() {}\n```").body,
            "```rust\nfn main() {}\n```\n"
        );
    }

    #[test]
    fn code_block_with_backticks_gets_longer_fence() {
        assert_eq!(
            conv("````\ncontenu ``` triple\n````").body,
            "````\ncontenu ``` triple\n````\n"
        );
    }

    #[test]
    fn indented_code_block_has_no_language() {
        assert_eq!(conv("    code simple").body, "```\ncode simple\n```\n");
    }

    #[test]
    fn blockquote() {
        assert_eq!(
            conv("> Une citation").body,
            "#quote(block: true)[Une citation]\n"
        );
    }

    #[test]
    fn rule_becomes_line() {
        assert!(conv("a\n\n---").body.starts_with("a\n\n#line("));
    }

    #[test]
    fn link() {
        assert_eq!(
            conv("[Un lien](https://ex.fr)").body,
            "#link(\"https://ex.fr\")[Un lien]\n"
        );
    }

    #[test]
    fn link_with_markup_label() {
        assert_eq!(
            conv("[**gras** en lien](https://ex.fr)").body,
            "#link(\"https://ex.fr\")[*gras* en lien]\n"
        );
    }

    #[test]
    fn inline_footnote_is_inlined_at_reference() {
        assert_eq!(
            conv("Un mot[^1].\n\n[^1]: la définition").body,
            "Un mot#footnote[la définition].\n"
        );
    }

    #[test]
    fn missing_image_gives_placeholder_and_warning() {
        let r = conv("![alt](inconnu.png)");
        assert_eq!(
            r.body,
            "#block(stroke: 0.5pt, inset: 8pt)[⚠ image introuvable : inconnu.png]\n"
        );
        assert_eq!(r.warnings.len(), 1);
        assert!(r.warnings[0].contains("inconnu.png"));
    }

    #[test]
    fn existing_image_is_referenced() {
        let base = std::env::temp_dir().join("md2pdf-conv-img-ok");
        fs::create_dir_all(&base).unwrap();
        fs::write(base.join("img.png"), b"dummy").unwrap();
        let r = conv_in("![alt](img.png)", &base);
        assert_eq!(r.body, "#align(center, image(\"img.png\", alt: \"alt\"))\n");
        assert!(r.warnings.is_empty());
    }

    #[test]
    fn empty_markdown() {
        let r = conv("");
        assert_eq!(r.body, "");
        assert!(r.warnings.is_empty());
    }

    #[test]
    fn html_is_rendered_as_text_with_single_warning() {
        let r = conv("<div>x</div>\n\na <b>gras</b>");
        // Le `/` en milieu de texte n'est pas échappé (règle : début de
        // ligne uniquement).
        assert!(r.body.contains("\\<div\\>x\\</div\\>"));
        assert!(r.body.contains("\\<b\\>gras\\</b\\>"));
        assert_eq!(r.warnings.len(), 1);
    }

    #[test]
    fn simple_table() {
        assert_eq!(
            conv("| A | B |\n|---|---|\n| 1 | 2 |").body,
            "#block(breakable: false)[#table(\n  columns: 2,\n  table.header([A], [B]),\n  [1], [2],\n)]\n"
        );
    }

    #[test]
    fn table_cell_with_markup_chars() {
        // `\|` et `\*` sont du markdown échappé : littéraux, puis
        // ré-échappés pour Typst.
        let r = conv("| a\\|b \\*x\\* | ok |\n|---|---|\n| y | z |");
        assert_eq!(
            r.body,
            "#block(breakable: false)[#table(\n  columns: 2,\n  table.header([a|b \\*x\\*], [ok]),\n  [y], [z],\n)]\n"
        );
    }

    #[test]
    fn table_empty_cell() {
        assert_eq!(
            conv("|  |  |\n|---|---|\n| y | z |").body,
            "#block(breakable: false)[#table(\n  columns: 2,\n  table.header([], []),\n  [y], [z],\n)]\n"
        );
    }

    #[test]
    fn table_cell_with_inline_markup() {
        let r = conv("| **gras** | [lien](u) |\n|---|---|\n| y | z |");
        assert_eq!(
            r.body,
            "#block(breakable: false)[#table(\n  columns: 2,\n  table.header([*gras*], [#link(\"u\")[lien]]),\n  [y], [z],\n)]\n"
        );
    }

    #[test]
    fn table_column_count_variants() {
        let one = conv("| x |\n|---|\n| y |");
        assert!(one.body.contains("columns: 1,"));
        let eight = conv("| a | b | c | d | e | f | g | h |\n|---|---|---|---|---|---|---|---|\n| 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 |");
        assert!(eight.body.contains("columns: 8,"));
    }

    #[test]
    fn wide_code_wraps_in_landscape() {
        let long = "x".repeat(100);
        let md = format!("intro\n\n```x\n{long}\n```\n\noutro");
        let expected = format!("intro\n\n#page(flipped: true)[\n```x\n{long}\n```\n]\n\noutro\n");
        assert_eq!(conv_wide(&md, &[true, true]).body, expected);
    }

    #[test]
    fn wide_table_wraps_in_landscape() {
        let long = "c".repeat(100);
        let md = format!("| {long} |\n|---|\n| y |");
        let expected = format!(
            "#page(flipped: true)[\n#block(breakable: false)[#table(\n  columns: 1,\n  table.header([{long}]),\n  [y],\n)]\n]\n"
        );
        assert_eq!(conv_wide(&md, &[true, true]).body, expected);
    }

    #[test]
    fn adjacent_wide_blocks_share_one_landscape_section() {
        let long = "c".repeat(100);
        let md = format!("| {long} |\n|---|\n| y |\n\n```x\n{long}\n```");
        let expected = format!(
            "#page(flipped: true)[\n#block(breakable: false)[#table(\n  columns: 1,\n  table.header([{long}]),\n  [y],\n)]\n\n```x\n{long}\n```\n]\n"
        );
        assert_eq!(conv_wide(&md, &[true, true]).body, expected);
    }

    #[test]
    fn hostile_text_survives_block_and_inline() {
        // `]` doit être échappé : il fermerait un bloc de contenu [#quote[...]]/lien.
        let r = conv("crochet ] fermé");
        assert_eq!(r.body, "crochet \\] fermé\n");
    }

    #[test]
    fn strikethrough_renders_strike() {
        let r = conv("un ~barré~ et **gras**");
        assert!(r.body.contains("#strike[barré]"), "corps : {}", r.body);
    }

    #[test]
    fn ordered_list_with_start_uses_enum() {
        let r = conv("3. un\n4. deux\n");
        assert!(r.body.contains("#enum(start: 3)"), "corps : {}", r.body);
        assert!(
            r.body.contains("un") && r.body.contains("deux"),
            "corps : {}",
            r.body
        );
        let r1 = conv("1. un\n2. deux\n");
        assert!(!r1.body.contains("#enum"), "liste 1..2 : {}", r1.body);
        assert!(r1.body.contains("+ "), "corps : {}", r1.body);
    }

    #[test]
    fn wide_narrow_wide_switches_twice() {
        let md = format!(
            "```\n{}\n```\n\ntexte\n\n```\n{}\n```\n",
            "y".repeat(100),
            "z".repeat(100)
        );
        let r = conv_wide(&md, &[true, true]);
        assert_eq!(
            r.body.matches("#page(flipped: true)[").count(),
            2,
            "corps : {}",
            r.body
        );
        assert!(r.body.trim_end().ends_with(']'), "corps : {}", r.body);
    }

    #[test]
    fn trailing_wide_block_is_closed() {
        let md = format!("texte\n\n```\n{}\n```\n", "q".repeat(120));
        let r = conv_wide(&md, &[true, true]);
        assert_eq!(
            r.body.matches("#page(flipped: true)[").count(),
            1,
            "corps : {}",
            r.body
        );
        assert!(r.body.trim_end().ends_with(']'), "corps : {}", r.body);
    }

    #[test]
    fn table_cell_with_backticks_renders_raw_inline() {
        let r = conv("| `code` | x |\n|---|---|\n| 1 | 2 |\n");
        assert!(r.body.contains("`code`"), "corps : {}", r.body);
        assert!(r.body.contains("columns: 2"), "corps : {}", r.body);
    }

    #[test]
    fn absolute_image_path_is_referenced() {
        let base = std::env::temp_dir().join("md2pdf-conv-abs-img");
        fs::create_dir_all(&base).unwrap();
        let abs = base.join("abs.png");
        fs::write(&abs, b"dummy").unwrap();
        let opts = ConvertOptions {
            base_dir: PathBuf::from("/nonexistent"),
            ..Default::default()
        };
        let r = convert(&format!("![alt]({})", abs.display()), &opts);
        assert!(r.body.contains("image(\""), "corps : {}", r.body);
        assert!(!r.body.contains("image introuvable"), "corps : {}", r.body);
        assert!(r.warnings.is_empty(), "warnings : {:?}", r.warnings);
    }

    #[test]
    fn task_list_with_paragraphs_keeps_its_boxes() {
        assert_eq!(conv("- [x] a\n\n- [ ] b").body, "- ☑ a\n- ☐ b\n");
    }

    #[test]
    fn numbered_list_continues_after_a_code_block() {
        assert_eq!(
            conv("1. un\n\n   ```sh\n   a\n     b\n   ```\n2. deux").body,
            "+ un\n\n  ```sh\n  a\n    b\n  ```\n+ deux\n"
        );
    }

    #[test]
    fn cell_text_after_markup_is_kept() {
        let r = conv("| a |\n|---|\n| **b** c<br>d |");
        assert!(r.body.contains("[*b* c\\\nd]"), "{}", r.body);
        assert!(r.warnings.is_empty());
    }

    #[test]
    fn column_alignment_is_kept() {
        let r = conv("| a | b |\n|:-:|---|\n| 1 | 2 |");
        assert!(r.body.contains("align: (center, auto,)"), "{}", r.body);
    }

    #[test]
    fn heading_follows_its_wide_block() {
        let long = "x".repeat(100);
        let r = conv_wide(&format!("intro\n\n## T\n\n```\n{long}\n```"), &[true]);
        assert!(
            r.body
                .starts_with("intro\n\n#page(flipped: true)[\n== T\n\n```"),
            "{}",
            r.body
        );
    }

    #[test]
    fn landscape_and_page_break_markers() {
        assert_eq!(
            conv("a\n\n<!-- paysage -->\nb\n<!-- /paysage -->\n\nc\n<!-- saut-de-page -->\nd").body,
            "a\n\n#page(flipped: true)[\nb\n]\n\nc\n\n#pagebreak(weak: true)\n\nd\n"
        );
    }

    #[test]
    fn portrait_marker_keeps_a_wide_block_in_portrait() {
        let md = "<!-- portrait -->\n```\nx\n```\n<!-- /portrait -->\n\n```\ny\n```";
        let r = conv_wide(md, &[true, true]);
        assert!(r.body.starts_with("```\nx\n```"), "{}", r.body);
        assert_eq!(r.body.matches("#page(").count(), 1);
    }

    #[test]
    fn unbalanced_markers_warn() {
        assert_eq!(conv("<!-- paysage -->\na").warnings.len(), 1);
        assert_eq!(conv("a\n\n<!-- /paysage -->").warnings.len(), 1);
        assert_eq!(conv("- a\n\n  <!-- paysage -->\n").warnings.len(), 1);
        assert_eq!(conv("::: landscape\na\n:::").warnings.len(), 1);
    }

    #[test]
    fn title_is_taken_from_the_document() {
        let r = titled("# Mon *titre*\n\n## A\n\n### B", None);
        assert_eq!(r.title.as_deref(), Some("Mon titre"));
        assert_eq!(r.body, "= A\n\n== B\n");
    }

    #[test]
    fn several_top_headings_are_not_a_title() {
        let r = titled("# A\n\n# B", None);
        assert_eq!(r.title, None);
        assert_eq!(r.body, "= A\n\n= B\n");
    }

    #[test]
    fn known_title_is_not_repeated() {
        assert_eq!(titled("# T\n\n## A", Some("T")).body, "= A\n");
        assert_eq!(titled("# X\n\n## A", Some("T")).body, "= X\n\n== A\n");
    }

    #[test]
    fn html_images_carry_a_width() {
        let base = tempfile::tempdir().unwrap();
        fs::write(base.path().join("i.png"), b"x").unwrap();
        let r = conv_in("<img src=\"i.png\" alt=\"A b\" width=\"50%\">", base.path());
        assert_eq!(
            r.body,
            "#align(center, image(\"i.png\", alt: \"A b\", width: 50%))\n"
        );
        let r = conv_in("un <img src='i.png' width=20 /> icône", base.path());
        assert_eq!(r.body, "un #box(image(\"i.png\", width: 15pt)); icône\n");
        assert!(r.warnings.is_empty());
    }

    #[test]
    fn wide_block_in_manual_landscape_opens_nothing_more() {
        let r = conv_wide("<!-- paysage -->\n```\nx\n```\n<!-- /paysage -->", &[true]);
        assert_eq!(r.body.matches("#page(").count(), 1);
    }

    #[test]
    fn auto_landscape_can_be_disabled() {
        let opts = ConvertOptions {
            auto_landscape: false,
            ..Default::default()
        };
        let wide = BlockLayout {
            wide: true,
            ..Default::default()
        };
        assert!(!convert_with("```\nx\n```", &opts, &[wide])
            .body
            .contains("#page("));
    }

    #[test]
    fn internal_links_reach_headings() {
        let r =
            conv("[a](#détails) [b](#1-intro) [c](#intro) [d](#rien)\n\n# 1. Intro\n\n# Détails");
        assert_eq!(
            r.body,
            "#link(<titre-2>)[a] #link(<titre-1>)[b] #link(<titre-1>)[c] d\n\n\
             = 1\\. Intro <titre-1>\n\n= Détails <titre-2>\n"
        );
        assert_eq!(r.warnings.len(), 1);
    }

    #[test]
    fn emphasis_inside_a_word() {
        assert_eq!(conv("**gras**partiel").body, "#strong[gras]partiel\n");
    }

    #[test]
    fn text_after_a_call_is_not_code() {
        assert_eq!(conv("[a](u)(b)").body, "#link(\"u\")[a];(b)\n");
    }

    #[test]
    fn bare_url_is_a_link() {
        assert_eq!(
            conv("Voir (https://a.fr/b_c).").body,
            "Voir (#link(\"https://a.fr/b_c\")[https:\\//a.fr/b\\_c]).\n"
        );
    }

    #[test]
    fn html_comments_are_dropped() {
        let r = conv("a\n\n<!-- note -->\n\nb");
        assert_eq!(r.body, "a\n\nb\n");
        assert!(r.warnings.is_empty());
    }
}
