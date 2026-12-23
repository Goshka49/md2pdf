//! Conversion Markdown → markup Typst.

use crate::escape::{escape_string, escape_text};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::{collections::HashMap, path::PathBuf};

type Iter<'e> = std::iter::Peekable<std::vec::IntoIter<Event<'e>>>;

/// Options de conversion.
#[derive(Clone)]
pub struct ConvertOptions {
    /// Largeur (caractères) au-delà de laquelle un bloc passe en paysage.
    pub landscape_threshold: usize,
    /// Dossier du fichier Markdown d'entrée (résolution des images).
    pub base_dir: PathBuf,
}

impl Default for ConvertOptions {
    fn default() -> Self {
        Self {
            landscape_threshold: 90,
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

    let events: Vec<Event> = Parser::new_ext(markdown, md_opts).collect();
    let mut warnings: Vec<String> = Vec::new();
    let (footnotes, body_events) = split_footnotes(events, opts, &mut warnings);

    let mut w = TypstWriter {
        opts,
        out: String::new(),
        footnotes,
        footnote_index: HashMap::new(),
        warnings,
        pending_sep: false,
        html_warned: false,
        landscape_open: false,
        in_quote: 0,
        quote_landscape_warned: false,
    };
    let mut it = body_events.into_iter().peekable();
    w.blocks(&mut it);
    w.finish()
}

/// Extrait les définitions de footnotes du flux d'événements et les convertit.
/// Retourne (footnote -> markup, événements restants sans les définitions).
fn split_footnotes<'e>(
    events: Vec<Event<'e>>,
    opts: &ConvertOptions,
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
            let snippet = render_snippet(inner, opts, warnings);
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
    warnings: &mut Vec<String>,
) -> String {
    let mut opts_snip = (*opts).clone();
    opts_snip.landscape_threshold = usize::MAX;
    let mut w = TypstWriter {
        opts: &opts_snip,
        out: String::new(),
        footnotes: HashMap::new(),
        footnote_index: HashMap::new(),
        warnings: std::mem::take(warnings),
        pending_sep: false,
        html_warned: false,
        landscape_open: false,
        in_quote: 0,
        quote_landscape_warned: false,
    };
    let mut it = events.into_iter().peekable();
    w.blocks(&mut it);
    *warnings = std::mem::take(&mut w.warnings);
    w.finish().body.trim_end().to_string()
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
    /// Profondeur des citations courantes : pas de paysage dedans.
    in_quote: usize,
    quote_landscape_warned: bool,
}

impl<'a, 'e> TypstWriter<'a> {
    fn finish(mut self) -> ConvertResult {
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
    /// Interdit à l'intérieur d'une citation (Typst refuse un `#page` dans
    /// `#quote[...]`) : le bloc reste en portrait, avec un avertissement.
    fn open_landscape(&mut self) {
        if self.in_quote > 0 {
            if !self.quote_landscape_warned {
                self.quote_landscape_warned = true;
                self.warnings.push(
                    "bloc large dans une citation : rendu en portrait (pas de paysage dans une citation)"
                        .to_string(),
                );
            }
            return;
        }
        if !self.landscape_open {
            self.sep();
            self.out.push_str("#page(flipped: true)[\n");
            self.landscape_open = true;
        }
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
            Event::Start(Tag::CodeBlock(_)) | Event::Start(Tag::Table(_)) => {}
            _ => self.close_landscape(),
        }
        match ev {
            Event::Start(Tag::Heading { level, .. }) => {
                self.sep();
                let n = level as usize;
                self.out.push_str(&"=".repeat(n));
                self.out.push(' ');
                self.inline(it);
                it.next(); // End(Heading)
                self.pending_sep = true;
            }
            Event::Start(Tag::Paragraph) => {
                self.sep();
                self.inline(it);
                it.next(); // End(Paragraph)
                self.pending_sep = true;
            }
            Event::Start(Tag::List(start)) => {
                self.sep();
                self.list(it, start, 0);
                self.pending_sep = true;
            }
            Event::Start(Tag::BlockQuote(_)) => {
                self.sep();
                self.in_quote += 1;
                self.out.push_str("#quote[");
                loop {
                    match it.next() {
                        Some(Event::End(TagEnd::BlockQuote(_))) => break,
                        Some(inner) => self.block(inner, it),
                        None => break,
                    }
                }
                self.out.push(']');
                self.in_quote -= 1;
                self.pending_sep = true;
            }
            Event::Start(Tag::CodeBlock(kind)) => self.code_block(it, &kind),
            Event::Start(Tag::Table(_)) => {
                self.table(it);
            }
            Event::Start(Tag::HtmlBlock) => {
                let mut html = String::new();
                loop {
                    match it.next() {
                        Some(Event::Html(h)) => html.push_str(&h),
                        Some(Event::End(TagEnd::HtmlBlock)) | None => break,
                        Some(_) => {}
                    }
                }
                self.sep();
                self.out.push_str(&escape_text(&html));
                self.warn_html();
                self.pending_sep = true;
            }
            Event::Rule => {
                self.sep();
                self.out.push_str("#pagebreak(weak: true)");
                self.pending_sep = true;
            }
            Event::Html(h) => {
                self.sep();
                self.out.push_str(&escape_text(&h));
                self.warn_html();
                self.pending_sep = true;
            }
            Event::Text(t) => {
                // Texte hors bloc (défensif) : rendu comme paragraphe simple.
                self.sep();
                self.out.push_str(&escape_text(&t));
                self.pending_sep = true;
            }
            Event::FootnoteReference(name) => {
                self.footnote_at(&name);
            }
            _ => {}
        }
    }

    /// Liste (à puces ou numérotée). Consomme jusqu'à End(List) inclus.
    /// Pour une numérotation de départ ≠ 1, émet `#enum(start: N)[ ... ][ ... ]`
    /// (un bloc par item) : la syntaxe de liste Typst ne permet pas de choisir
    /// le départ ; les autres listes restent rendues en flux.
    fn list(&mut self, it: &mut Iter<'e>, start: Option<u64>, indent: usize) {
        match start {
            Some(n) if n != 1 => {
                let mut items: Vec<String> = Vec::new();
                loop {
                    match it.next() {
                        Some(Event::Start(Tag::Item)) => {
                            // Rend l'item dans un tampon, puis le remet dans
                            // `items` : permet de regrouper les items pour
                            // `#enum` (un bloc de contenu par item).
                            let mut buf = String::new();
                            std::mem::swap(&mut buf, &mut self.out);
                            self.out.push_str(&" ".repeat(indent));
                            self.out.push_str("+ ");
                            self.item(it, indent);
                            let markup = std::mem::take(&mut self.out);
                            self.out = buf;
                            items.push(markup);
                        }
                        Some(Event::End(TagEnd::List(_))) | None => break,
                        Some(_) => {}
                    }
                }
                let mut rendered = format!("#enum(start: {n})[");
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        rendered.push_str("][");
                    }
                    let clean = item
                        .trim_start_matches(' ')
                        .strip_prefix("+ ")
                        .unwrap_or(item.trim());
                    rendered.push_str(clean.trim());
                }
                rendered.push(']');
                self.out.push_str(&rendered);
            }
            _ => {
                let ordered = start.is_some();
                let mut first = true;
                loop {
                    match it.next() {
                        Some(Event::Start(Tag::Item)) => {
                            let need_nl = if first {
                                !self.out.is_empty() && !self.out.ends_with('\n')
                            } else {
                                true
                            };
                            if need_nl {
                                self.out.push('\n');
                            }
                            first = false;
                            self.out.push_str(&" ".repeat(indent));
                            self.out.push(if ordered { '+' } else { '-' });
                            self.out.push(' ');
                            self.item(it, indent);
                        }
                        Some(Event::End(TagEnd::List(_))) | None => break,
                        Some(_) => {}
                    }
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
    fn item(&mut self, it: &mut Iter<'e>, indent: usize) {
        let mut saw_para = false;
        loop {
            let peeked = it.peek().cloned();
            match peeked {
                None | Some(Event::End(TagEnd::Item)) => {
                    it.next();
                    break;
                }
                Some(Event::Start(Tag::List(start))) => {
                    it.next();
                    self.list(it, start, indent + 2);
                }
                Some(Event::Start(Tag::Paragraph)) => {
                    it.next();
                    if saw_para {
                        // Deux paragraphes dans un même item : saut de ligne
                        // vide explicite (Typst n'en inserts pas tout seul).
                        self.out.push_str("\n\n");
                    }
                    self.inline(it);
                    it.next(); // End(Paragraph)
                    saw_para = true;
                    self.pending_sep = true;
                }
                Some(Event::Start(Tag::Heading { .. }))
                | Some(Event::Start(Tag::CodeBlock(_)))
                | Some(Event::Start(Tag::BlockQuote(_)))
                | Some(Event::Start(Tag::Table(_)))
                | Some(Event::Start(Tag::HtmlBlock))
                | Some(Event::Rule) => {
                    let ev = it.next().expect("événement juste consommé");
                    self.block(ev, it);
                    saw_para = false;
                }
                Some(Event::TaskListMarker(checked)) => {
                    it.next();
                    self.out.push_str(if checked { "☑ " } else { "☐ " });
                    saw_para = false;
                }
                Some(Event::FootnoteReference(name)) => {
                    let name = name.to_string();
                    it.next();
                    self.footnote_at(&name);
                    saw_para = false;
                }
                Some(Event::End(_)) => {
                    // Fin inattendue : on avance plutôt que de boucler.
                    it.next();
                    break;
                }
                _ => {
                    // Événement inline : consomme jusqu'au prochain End/bloc.
                    self.inline(it);
                    saw_para = false;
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
                | Event::Start(Tag::Table(_)) => break,
                _ => {}
            }
            self.inline_step(it);
        }
    }

    /// Consomme et rend un élément inline.
    fn inline_step(&mut self, it: &mut Iter<'e>) {
        match it.next() {
            Some(Event::Text(t)) => self.out.push_str(&escape_text(&t)),
            Some(Event::Code(c)) => self.raw_inline(&c),
            Some(Event::SoftBreak) => self.out.push(' '),
            Some(Event::HardBreak) => self.out.push_str("\\\n"),
            Some(Event::InlineHtml(h)) | Some(Event::Html(h)) => {
                self.out.push_str(&escape_text(&h));
                self.warn_html();
            }
            Some(Event::InlineMath(t)) | Some(Event::DisplayMath(t)) => {
                self.out.push_str(&escape_text(&t));
            }
            Some(Event::Start(Tag::Strong)) => {
                self.out.push('*');
                self.inline(it);
                it.next(); // End(Strong)
                self.out.push('*');
            }
            Some(Event::Start(Tag::Emphasis)) => {
                self.out.push('_');
                self.inline(it);
                it.next(); // End(Emphasis)
                self.out.push('_');
            }
            Some(Event::Start(Tag::Strikethrough)) => {
                self.out.push_str("#strike[");
                self.inline(it);
                it.next(); // End(Strikethrough)
                self.out.push(']');
            }
            Some(Event::Start(Tag::Link { dest_url, .. })) => {
                self.out.push_str("#link(\"");
                self.out.push_str(&escape_string(&dest_url));
                self.out.push_str("\")[");
                self.inline(it);
                it.next(); // End(Link)
                self.out.push(']');
            }
            Some(Event::Start(Tag::Image { dest_url, .. })) => {
                self.image_markup(&dest_url);
                // consomme le texte alternatif
                loop {
                    match it.next() {
                        Some(Event::End(TagEnd::Image)) | None => break,
                        Some(_) => {}
                    }
                }
            }
            Some(Event::FootnoteReference(name)) => self.footnote_at(&name),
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
        if max_line > self.opts.landscape_threshold {
            self.open_landscape();
        } else {
            self.close_landscape();
        }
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

    /// Image locale ou placeholder si introuvable.
    fn image_markup(&mut self, dest: &str) {
        let p = std::path::Path::new(dest);
        let candidate = if p.is_absolute() {
            p.to_path_buf()
        } else {
            self.opts.base_dir.join(p)
        };
        if candidate.exists() {
            self.out.push_str("#image(\"");
            self.out.push_str(&escape_string(dest));
            self.out.push_str("\")");
        } else {
            self.out
                .push_str("#block(stroke: 0.5pt, inset: 8pt)[⚠ image introuvable : ");
            self.out.push_str(&escape_text(dest));
            self.out.push(']');
            self.warn(format!("image introuvable : {dest}"));
        }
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

    /// Table GFM → table Typst insécable. Consomme jusqu'à End(Table).
    fn table(&mut self, it: &mut Iter<'e>) {
        let mut rows: Vec<Vec<(String, usize)>> = Vec::new();
        loop {
            match it.next() {
                Some(Event::Start(Tag::TableHead)) | Some(Event::Start(Tag::TableRow)) => {
                    let mut cells: Vec<(String, usize)> = Vec::new();
                    loop {
                        match it.next() {
                            Some(Event::Start(Tag::TableCell)) => {
                                let (cell, width) = self.cell(it);
                                cells.push((cell, width));
                            }
                            Some(Event::End(TagEnd::TableHead))
                            | Some(Event::End(TagEnd::TableRow)) => break,
                            Some(Event::End(TagEnd::Table)) => {
                                rows.push(cells);
                                // table refermée directement : fin
                                self.emit_table(&rows);
                                return;
                            }
                            None => {
                                self.emit_table(&rows);
                                return;
                            }
                            Some(_) => {}
                        }
                    }
                    rows.push(cells);
                }
                Some(Event::End(TagEnd::Table)) | None => break,
                Some(_) => {}
            }
        }
        // Décision paysage : largeur visible max (URL de lien et images
        // exclus : un lien court avec une longue URL ne force pas le paysage).
        let max_cell = rows
            .iter()
            .flat_map(|r| r.iter())
            .map(|(_, width)| *width)
            .max()
            .unwrap_or(0);
        if max_cell > self.opts.landscape_threshold {
            self.open_landscape();
        } else {
            self.close_landscape();
        }
        self.emit_table(&rows);
    }

    /// Contenu d'une cellule (inline). Consomme End(TableCell).
    /// Retourne le markup Typst et sa largeur visible (en caractères).
    fn cell(&mut self, it: &mut Iter<'e>) -> (String, usize) {
        let mut events: Vec<Event<'e>> = Vec::new();
        loop {
            match it.peek() {
                None | Some(Event::End(TagEnd::TableCell)) | Some(Event::End(_)) => {
                    it.next();
                    break;
                }
                Some(_ev) => events.push(it.next().expect("événement juste consommé")),
            }
        }
        let width = visible_len(&events);
        let saved = std::mem::take(&mut self.out);
        let mut sub: Iter<'e> = events.into_iter().peekable();
        loop {
            match sub.peek() {
                None => break,
                Some(Event::End(_)) => {
                    sub.next();
                    break;
                }
                Some(_) => self.inline_step(&mut sub),
            }
        }
        let markup = std::mem::replace(&mut self.out, saved);
        (markup, width)
    }

    /// Émet la table Typst (ou rien si vide).
    fn emit_table(&mut self, rows: &[Vec<(String, usize)>]) {
        if rows.is_empty() || rows[0].is_empty() {
            return;
        }
        let ncols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
        if ncols == 0 {
            return;
        }
        self.sep();
        self.out.push_str("#block(breakable: false)[#table(\n");
        self.out.push_str(&format!("  columns: {ncols},\n"));
        for (i, row) in rows.iter().enumerate() {
            let rendered: Vec<String> = row.iter().map(|(cell, _)| format!("[{cell}]")).collect();
            if i == 0 {
                self.out
                    .push_str(&format!("  table.header({}),\n", rendered.join(", ")));
            } else {
                self.out.push_str(&format!("  {},\n", rendered.join(", ")));
            }
        }
        self.out.push_str(")]");
        self.pending_sep = true;
    }
}

/// Longueur visible (caractères) d'un fragment inline, sans les URL des liens
/// ni le contenu des images (ce ne sont pas de la largeur de texte utile).
fn visible_len(events: &[Event]) -> usize {
    fn walk(events: &[Event], i: &mut usize, depth: usize) -> usize {
        let mut n = 0;
        while *i < events.len() {
            match &events[*i] {
                Event::Start(Tag::Strong)
                | Event::Start(Tag::Emphasis)
                | Event::Start(Tag::Strikethrough)
                | Event::Start(Tag::Link { .. }) => {
                    *i += 1;
                    n += walk(events, i, depth + 1);
                }
                Event::Start(Tag::Image { .. }) => {
                    // Image : ni l'URL ni l'alternative ne comptent.
                    let mut d = 1usize;
                    *i += 1;
                    while *i < events.len() && d > 0 {
                        match &events[*i] {
                            Event::Start(Tag::Image { .. }) => d += 1,
                            Event::End(TagEnd::Image) => d -= 1,
                            _ => {}
                        }
                        *i += 1;
                    }
                }
                Event::Text(t) => {
                    n += t.chars().count();
                    *i += 1;
                }
                Event::Code(c) => {
                    n += c.chars().count();
                    *i += 1;
                }
                Event::InlineMath(t) | Event::DisplayMath(t) => {
                    n += t.chars().count();
                    *i += 1;
                }
                Event::End(_) => {
                    if depth > 0 {
                        *i += 1;
                        return n;
                    }
                    *i += 1;
                }
                _ => *i += 1,
            }
        }
        n
    }
    let mut i = 0;
    walk(events, &mut i, 0)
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
            },
        )
    }

    fn conv_in(md: &str, base: &std::path::Path) -> ConvertResult {
        convert(
            md,
            &ConvertOptions {
                landscape_threshold: 90,
                base_dir: base.to_path_buf(),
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
        assert_eq!(conv("> Une citation").body, "#quote[Une citation]\n");
    }

    #[test]
    fn rule_becomes_pagebreak() {
        assert_eq!(conv("---").body, "#pagebreak(weak: true)\n");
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
        assert_eq!(r.body, "#image(\"img.png\")\n");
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
        };
        let r = convert(&format!("![alt]({})", abs.display()), &opts);
        assert!(r.body.contains("#image("), "corps : {}", r.body);
        assert!(!r.body.contains("image introuvable"), "corps : {}", r.body);
        assert!(r.warnings.is_empty(), "warnings : {:?}", r.warnings);
    }
}
