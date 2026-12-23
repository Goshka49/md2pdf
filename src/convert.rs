//! Conversion Markdown → markup Typst.

use crate::directives::{self, Directive};
use crate::escape::{escape_string, escape_text};
use pulldown_cmark::{
    Alignment, CodeBlockKind, Event, Options, Parser, Tag, TagEnd, TextMergeStream,
};
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

type Iter<'e> = std::iter::Peekable<std::vec::IntoIter<Event<'e>>>;

/// Options de conversion.
#[derive(Clone)]
pub struct ConvertOptions {
    /// Largeur (caractères) au-delà de laquelle un bloc passe en paysage.
    pub landscape_threshold: usize,
    /// Bascule automatique des blocs larges (les blocs `::: landscape`
    /// fonctionnent dans tous les cas).
    pub auto_landscape: bool,
    /// Dossier du fichier Markdown d'entrée (résolution des images).
    pub base_dir: PathBuf,
}

impl Default for ConvertOptions {
    fn default() -> Self {
        Self {
            landscape_threshold: 90,
            auto_landscape: true,
            base_dir: PathBuf::new(),
        }
    }
}

/// Résultat de la conversion : markup Typst + avertissements.
pub struct ConvertResult {
    pub body: String,
    pub warnings: Vec<String>,
}

/// Convertit du Markdown en markup Typst.
pub fn convert(markdown: &str, opts: &ConvertOptions) -> ConvertResult {
    let mut md_opts = Options::empty();
    md_opts.insert(Options::ENABLE_TABLES);
    md_opts.insert(Options::ENABLE_FOOTNOTES);
    md_opts.insert(Options::ENABLE_TASKLISTS);
    md_opts.insert(Options::ENABLE_STRIKETHROUGH);
    md_opts.insert(Options::ENABLE_HEADING_ATTRIBUTES);

    let marked = directives::mark(markdown);
    let events: Vec<Event> = TextMergeStream::new(Parser::new_ext(&marked, md_opts)).collect();
    let anchors = Anchors::collect(&events);
    let mut warnings: Vec<String> = Vec::new();
    let (footnotes, body_events) = split_footnotes(events, opts, &anchors, &mut warnings);

    let mut w = TypstWriter::new(opts, &anchors);
    w.footnotes = footnotes;
    w.warnings = warnings;
    let mut it = body_events.into_iter().peekable();
    w.blocks(&mut it);
    w.finish()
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
        let mut current: Option<(String, Option<String>)> = None;
        let mut seen: HashMap<String, usize> = HashMap::new();
        for ev in events {
            match ev {
                Event::Start(Tag::Link { dest_url, .. }) => {
                    if let Some(a) = dest_url.strip_prefix('#') {
                        wanted.insert(decode(a));
                    }
                }
                Event::Start(Tag::Heading { id, .. }) => {
                    current = Some((String::new(), id.as_ref().map(|i| i.to_string())));
                }
                Event::Text(t) | Event::Code(t) => {
                    if let Some((text, _)) = &mut current {
                        text.push_str(t);
                    }
                }
                Event::End(TagEnd::Heading(_)) => {
                    let (text, id) = current.take().unwrap_or_default();
                    let slug = slug(&text);
                    let mut names: Vec<String> = id.into_iter().collect();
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

/// Largeur utile d'une page portrait, en pixels CSS (19 cm à 96 ppp) : une
/// image plus large est placée en paysage.
const PORTRAIT_PX: usize = 718;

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
    /// Blocs `:::` ouverts, et position du début de leur contenu.
    directives: Vec<(Vec<String>, usize)>,
    /// Début des titres qui viennent d'être écrits : ils suivent le bloc large
    /// auquel ils se rapportent sur sa page paysage.
    headings_at: Option<usize>,
    heading_rank: usize,
    anchors: &'a Anchors,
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
            directives: Vec::new(),
            headings_at: None,
            heading_rank: 0,
            anchors,
            in_link: false,
        }
    }

    fn finish(mut self) -> ConvertResult {
        while let Some((classes, _)) = self.directives.last() {
            let msg = format!("bloc « ::: {} » non fermé", classes.join(" "));
            self.warn(msg);
            self.directive(Directive::Close);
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
        if self.landscape_open || self.in_manual_landscape() {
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

    fn in_manual_landscape(&self) -> bool {
        self.directives.iter().any(|(c, _)| is_landscape(c))
    }

    /// Bloc `::: landscape`, `::: pb`…
    fn directive(&mut self, directive: Directive) {
        match directive {
            Directive::Open(classes) => {
                let known = is_landscape(&classes) || is_page_break(&classes);
                if !known {
                    self.warn(format!(
                        "bloc « ::: {} » inconnu : contenu rendu normalement",
                        classes.join(" ")
                    ));
                } else if self.nested > 0 {
                    self.warn(format!(
                        "bloc « ::: {} » ignoré dans une citation ou une liste",
                        classes.join(" ")
                    ));
                    // Conservé sans classe, pour apparier sa fermeture.
                    self.directives.push((Vec::new(), self.out.len()));
                    return;
                }
                if is_page_break(&classes) {
                    self.page_break();
                }
                if is_landscape(&classes) && !self.in_manual_landscape() {
                    self.sep();
                    self.out.push_str("#page(flipped: true)[\n");
                    self.directives.push((classes, self.out.len()));
                } else {
                    // Déjà en paysage : seule la première section compte.
                    let rest = classes.into_iter().filter(|c| !is_landscape_name(c));
                    self.directives.push((rest.collect(), self.out.len()));
                }
            }
            Directive::Close => {
                let Some((classes, start)) = self.directives.pop() else {
                    self.warn("« ::: » sans bloc ouvert : ignoré".to_string());
                    return;
                };
                let has_content = !self.out[start.min(self.out.len())..].trim().is_empty();
                if is_landscape(&classes) {
                    if !self.out.ends_with('\n') {
                        self.out.push('\n');
                    }
                    self.out.push(']');
                    self.pending_sep = true;
                } else if is_page_break(&classes) && has_content {
                    self.page_break();
                }
            }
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
            Event::Start(Tag::Heading { level, classes, .. }) => {
                if classes.iter().any(|c| is_page_break_name(c)) && self.nested == 0 {
                    self.headings_at = None;
                    self.page_break();
                }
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
        for mut image in images {
            let found = self.image_path(&image.dest);
            let wide = image.width.is_none()
                && found
                    .as_ref()
                    .and_then(|(_, path)| imagesize::size(path).ok())
                    .is_some_and(|s| s.width > PORTRAIT_PX && s.width > s.height);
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
            if wide && self.landscape_open {
                let markup = image_call(&image, "width: 100%, height: 100%, fit: \"contain\"");
                self.out
                    .push_str(&format!("#block(width: 100%, height: 1fr, {markup})"));
            } else {
                let size = image.width.as_deref().map(|w| format!("width: {w}"));
                let markup = image_call(&image, size.as_deref().unwrap_or(""));
                self.out.push_str(&format!("#align(center, {markup})"));
            }
            self.pending_sep = true;
        }
    }

    /// Bloc HTML : directive `:::`, commentaire (ignoré) ou texte brut.
    fn html_block(&mut self, html: &str) {
        if let Some(directive) = directives::from_html(html) {
            self.directive(directive);
            return;
        }
        let text = strip_comments(html);
        if text.trim().is_empty() {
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
                let attributes = match it.peek() {
                    Some(Event::Text(t)) => {
                        image_attributes(t).map(|(w, rest)| (w, rest.to_string()))
                    }
                    _ => None,
                };
                match attributes {
                    Some((width, rest)) => {
                        it.next();
                        self.inline_image(&dest_url, alt, width);
                        self.text(&rest);
                    }
                    None => self.inline_image(&dest_url, alt, None),
                }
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
        let max_line = code.lines().map(|l| l.chars().count()).max().unwrap_or(0);
        self.orient(max_line > self.opts.landscape_threshold);
        let fence = fence_for(&code, 3);
        self.sep();
        self.out.push_str(&fence);
        if !lang.is_empty() {
            self.out.push_str(&lang);
        }
        self.out.push('\n');
        self.out.push_str(&code);
        if !code.ends_with('\n') {
            self.out.push('\n');
        }
        self.out.push_str(&fence);
        self.pending_sep = true;
    }

    /// Image au fil du texte.
    fn inline_image(&mut self, dest: &str, alt: String, width: Option<String>) {
        let Some((source, _)) = self.image_path(dest) else {
            self.missing_image(dest);
            return;
        };
        let size = width.as_deref().map(|w| format!("width: {w}"));
        let image = Image {
            dest: source,
            alt,
            width,
        };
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
                Ok(full) if climbs => full.to_string_lossy().into_owned(),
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
        let column = |f: fn(&Cell) -> usize| -> Vec<usize> {
            (0..ncols)
                .map(|c| rows.iter().filter_map(|r| r.get(c)).map(f).max())
                .map(|w| w.unwrap_or(0))
                .collect()
        };
        // Largeur minimale : les cellules reviennent à la ligne entre les mots,
        // seul le mot le plus long de chaque colonne est incompressible. Deux
        // caractères séparent les colonnes.
        let gaps = 2 * (ncols - 1);
        let min_width = column(|c| c.longest_word).iter().sum::<usize>() + gaps;
        self.orient(min_width > self.opts.landscape_threshold);

        let landscape = self.landscape_open || self.in_manual_landscape();
        let widths = column(|c| c.width);
        let breakable = is_tall(&rows, &widths, landscape);
        self.emit_table(&rows, ncols, alignments, breakable);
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
        let has_image = events
            .iter()
            .any(|e| matches!(e, Event::Start(Tag::Image { .. })));
        let saved = std::mem::take(&mut self.out);
        self.inline(&mut events.into_iter().peekable());
        Cell {
            markup: std::mem::replace(&mut self.out, saved),
            width: text.lines().map(|l| l.chars().count()).max().unwrap_or(0),
            lines: text.lines().count().max(1),
            longest_word: text
                .split(|c: char| c.is_whitespace() || c == '-' || c == '/')
                .map(|w| w.chars().count())
                .max()
                .unwrap_or(0),
            has_image,
        }
    }

    fn emit_table(
        &mut self,
        rows: &[Vec<Cell>],
        ncols: usize,
        alignments: &[Alignment],
        breakable: bool,
    ) {
        self.sep();
        self.out
            .push_str(&format!("#block(breakable: {breakable})[#table(\n"));
        self.out.push_str(&format!("  columns: {ncols},\n"));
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
            self.out
                .push_str(&format!("  align: ({},),\n", names.join(", ")));
        }
        for (i, row) in rows.iter().enumerate() {
            let cells: Vec<String> = row.iter().map(|c| format!("[{}]", c.markup)).collect();
            let cells = cells.join(", ");
            self.out.push_str(&if i == 0 {
                format!("  table.header({cells}),\n")
            } else {
                format!("  {cells},\n")
            });
        }
        self.out.push_str(")]");
        self.pending_sep = true;
    }
}

/// Cellule de tableau et ses mesures, en caractères.
struct Cell {
    markup: String,
    /// Largeur sans retour à la ligne automatique.
    width: usize,
    /// Nombre de lignes écrites (`<br>` compris).
    lines: usize,
    longest_word: usize,
    has_image: bool,
}

/// Estime si un tableau risque de dépasser une page. Un tableau insécable
/// serait alors rogné : il doit pouvoir continuer sur la page suivante.
fn is_tall(rows: &[Vec<Cell>], widths: &[usize], landscape: bool) -> bool {
    // Capacités prudentes : lignes de texte de la page, caractères par ligne.
    let (max_lines, page_width) = if landscape { (18, 120) } else { (30, 80) };
    let total: usize = widths.iter().sum::<usize>().max(1);
    let lines: usize = rows
        .iter()
        .map(|row| {
            row.iter()
                .zip(widths)
                .map(|(cell, w)| {
                    let available = if total <= page_width {
                        (*w).max(1)
                    } else {
                        (page_width * w / total).max(1)
                    };
                    cell.lines.max(cell.width.div_ceil(available))
                })
                .max()
                .unwrap_or(1)
        })
        .sum();
    lines > max_lines || rows.iter().flatten().any(|c| c.has_image)
}

/// Image et ses attributs.
struct Image {
    dest: String,
    alt: String,
    /// Largeur Typst demandée par `{width=…}`.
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
            Event::Start(Tag::Image { dest_url, .. }) => {
                inside = true;
                images.push(Image {
                    dest: dest_url.to_string(),
                    alt: String::new(),
                    width: None,
                });
            }
            Event::End(TagEnd::Image) => inside = false,
            Event::Text(t) | Event::Code(t) if inside => images.last_mut()?.alt.push_str(t),
            Event::Text(t) if t.trim().is_empty() => {}
            Event::Text(t) => match image_attributes(t) {
                Some((width, rest)) if rest.trim().is_empty() => images.last_mut()?.width = width,
                _ => return None,
            },
            Event::SoftBreak | Event::HardBreak => {}
            _ if inside => {}
            _ => return None,
        }
    }
    (!images.is_empty()).then_some(images)
}

/// Attributs Pandoc `{width=50%}` placés juste après une image. Retourne la
/// largeur en notation Typst et le texte restant.
fn image_attributes(text: &str) -> Option<(Option<String>, &str)> {
    let (attrs, rest) = text.strip_prefix('{')?.split_once('}')?;
    if !attrs.contains('=') && !attrs.trim_start().starts_with(['.', '#']) {
        return None;
    }
    let width = attrs
        .split_whitespace()
        .find_map(|a| a.strip_prefix("width="))
        .and_then(|w| {
            let w = w.trim_matches('"');
            let unit_at = w.find(|c: char| !c.is_ascii_digit() && c != '.');
            let (number, unit) = w.split_at(unit_at.unwrap_or(w.len()));
            let number: f64 = number.parse().ok()?;
            match unit {
                "%" | "cm" | "mm" | "in" | "pt" => Some(format!("{number}{unit}")),
                "px" | "" => Some(format!("{}pt", number * 0.75)),
                _ => None,
            }
        });
    Some((width, rest))
}

fn is_landscape_name(class: &str) -> bool {
    matches!(class, "landscape" | "paysage")
}

fn is_page_break_name(class: &str) -> bool {
    class == "pb"
}

fn is_landscape(classes: &[String]) -> bool {
    classes.iter().any(|c| is_landscape_name(c))
}

fn is_page_break(classes: &[String]) -> bool {
    classes.iter().any(|c| is_page_break_name(c))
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
                landscape_threshold: 90,
                base_dir: base,
                ..Default::default()
            },
        )
    }

    fn conv_in(md: &str, base: &std::path::Path) -> ConvertResult {
        convert(
            md,
            &ConvertOptions {
                landscape_threshold: 90,
                base_dir: base.to_path_buf(),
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
    fn narrow_code_stays_portrait() {
        let r = conv(&format!("```x\n{}\n```", "x".repeat(60)));
        assert!(!r.body.contains("#page("));
    }

    #[test]
    fn wide_code_wraps_in_landscape() {
        let long = "x".repeat(100);
        let md = format!("intro\n\n```x\n{long}\n```\n\noutro");
        let expected = format!("intro\n\n#page(flipped: true)[\n```x\n{long}\n```\n]\n\noutro\n");
        assert_eq!(conv(&md).body, expected);
    }

    #[test]
    fn wide_table_wraps_in_landscape() {
        let long = "c".repeat(100);
        let md = format!("| {long} |\n|---|\n| y |");
        let expected = format!(
            "#page(flipped: true)[\n#block(breakable: false)[#table(\n  columns: 1,\n  table.header([{long}]),\n  [y],\n)]\n]\n"
        );
        assert_eq!(conv(&md).body, expected);
    }

    #[test]
    fn adjacent_wide_blocks_share_one_landscape_section() {
        let long = "c".repeat(100);
        let md = format!("| {long} |\n|---|\n| y |\n\n```x\n{long}\n```");
        let expected = format!(
            "#page(flipped: true)[\n#block(breakable: false)[#table(\n  columns: 1,\n  table.header([{long}]),\n  [y],\n)]\n\n```x\n{long}\n```\n]\n"
        );
        assert_eq!(conv(&md).body, expected);
    }

    #[test]
    fn exactly_threshold_is_not_landscape() {
        let r = conv(&format!("```x\n{}\n```", "x".repeat(90)));
        assert!(!r.body.contains("#page("));
    }

    #[test]
    fn landscape_threshold_option_is_applied() {
        let long = "x".repeat(60);
        let base = std::env::temp_dir().join("md2pdf-conv-tests");
        std::fs::create_dir_all(&base).unwrap();
        let r = convert(
            &format!("```x\n{long}\n```"),
            &ConvertOptions {
                landscape_threshold: 40,
                base_dir: base,
                ..Default::default()
            },
        );
        assert!(r.body.contains("#page(flipped: true)["));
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
    fn table_with_long_url_stays_portrait() {
        let md = "| Doc | Lien |\n|---|---|\n| voir | [exemple](https://example.com/a/very/long/path/to/a/resource/page.html) |\n";
        let r = conv(md);
        assert!(
            !r.body.contains("#page(flipped: true)"),
            "paysage inutile (URL longue, texte court) : {}",
            r.body
        );
        assert!(r.body.contains("[exemple]"), "corps : {}", r.body);
    }

    #[test]
    fn wide_table_still_landscape() {
        let md = format!("| A |\n|---|\n| {} |\n", "x".repeat(120));
        let r = conv(&md);
        assert!(
            r.body.contains("#page(flipped: true)"),
            "corps : {}",
            r.body
        );
    }

    #[test]
    fn wide_narrow_wide_switches_twice() {
        let md = format!(
            "```\n{}\n```\n\ntexte\n\n```\n{}\n```\n",
            "y".repeat(100),
            "z".repeat(100)
        );
        let r = conv(&md);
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
        let r = conv(&md);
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
            landscape_threshold: 90,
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
    fn long_table_can_continue_on_the_next_page() {
        let r = conv(&format!("| a |\n|---|\n{}", "| 1 |\n".repeat(60)));
        assert!(r.body.contains("#block(breakable: true)"));
    }

    #[test]
    fn prose_cell_stays_portrait_but_many_columns_do_not() {
        let prose = conv(&format!("| a |\n|---|\n| {} |", "mot ".repeat(60)));
        assert!(!prose.body.contains("#page("));
        let row = "| abcdefghij ".repeat(10);
        let wide = conv(&format!("{row}|\n{}|\n{row}|", "|---".repeat(10)));
        assert!(wide.body.contains("#page("));
    }

    #[test]
    fn heading_follows_its_wide_block() {
        let long = "x".repeat(100);
        let r = conv(&format!("intro\n\n## T\n\n```\n{long}\n```"));
        assert!(
            r.body
                .starts_with("intro\n\n#page(flipped: true)[\n== T\n\n```"),
            "{}",
            r.body
        );
    }

    #[test]
    fn manual_landscape_and_page_break() {
        assert_eq!(
            conv("a\n\n::: landscape\nb\n:::\n\nc\n\n::: pb\n:::\n\nd").body,
            "a\n\n#page(flipped: true)[\nb\n]\n\nc\n\n#pagebreak(weak: true)\n\nd\n"
        );
        assert_eq!(
            conv("a\n\n## T {.pb}").body,
            "a\n\n#pagebreak(weak: true)\n\n== T\n"
        );
    }

    #[test]
    fn wide_block_in_manual_landscape_opens_nothing_more() {
        let long = "x".repeat(100);
        let r = conv(&format!("::: landscape\n```\n{long}\n```\n:::"));
        assert_eq!(r.body.matches("#page(").count(), 1);
    }

    #[test]
    fn auto_landscape_can_be_disabled() {
        let r = convert(
            &format!("```\n{}\n```", "x".repeat(100)),
            &ConvertOptions {
                auto_landscape: false,
                ..Default::default()
            },
        );
        assert!(!r.body.contains("#page("));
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
    fn image_width_attribute() {
        let base = tempfile::tempdir().unwrap();
        fs::write(base.path().join("i.png"), b"x").unwrap();
        let r = conv_in("![](i.png){width=50%}", base.path());
        assert_eq!(r.body, "#align(center, image(\"i.png\", width: 50%))\n");
    }

    #[test]
    fn html_comments_are_dropped() {
        let r = conv("a\n\n<!-- note -->\n\nb");
        assert_eq!(r.body, "a\n\nb\n");
        assert!(r.warnings.is_empty());
    }
}
