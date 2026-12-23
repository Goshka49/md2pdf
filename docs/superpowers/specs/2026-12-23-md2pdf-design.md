# Design — md2pdf : convertisseur Markdown → PDF en Rust (via Typst)

Date : 2026-12-23
Statut : approuvé en conversation (approche A + design présenté).

> Révision : les templates, les métadonnées, le sommaire, les séparateurs, la
> mesure des blocs (qui remplace le seuil de 90 colonnes) et la coupure des tableaux entre deux pages suivent désormais le
> README, qui fait foi sur ces points.

## Intent et pourquoi

Un binaire Rust autonome qui convertit un fichier Markdown en PDF de qualité
professionnelle. L'utilisateur (développeur/technique) veut générer des
documents propres (rapports, doc technique) à partir de Markdown sans dépendre
d'un outil externe ni d'un navigateur. Trois exigences fortes :

1. **Style applicables aux pages** : l'utilisateur fournit un fichier de
   style qui contrôle polices, couleurs, marges, aspect des titres, etc.
2. **Pagination intelligente** : jamais de coupe au milieu d'un paragraphe ;
   les blocs larges ne débordent pas.
3. **Mode paysage automatique** : le passage en paysage quand le contenu le
   nécessite (tables larges, blocs de code longs), puis retour en portrait,
   dans le même PDF.

## Approches considérées

- **A. Typst embarqué (crates `typst` + `typst-pdf`)** — Markdown → Typst →
  PDF. Typst apporte nativement la pagination sans coupe de paragraphe, les
  géométries de page variables dans un même document, et un vrai moteur
  typographique. **Choisie** : seule option qui donne les trois exigences
  avec un binaire 100 % Rust autonome.
- **B. `genpdf`/`printpdf` en Rust pur** — tout le layout à écrire à la
  main (pagination, paysage, tables). Écartée : charge de travail majeure,
  résultat typographique inférieur, tables fragiles.
- **C. Outil externe (weasyprint/pandoc/LaTeX)** — simple à brancher mais
  ce n'est plus une app Rust autonome ; dépendance système fragile.
  Écartée.

## Non-goals

- Rendu fidèle du **CSS** (le style est du Typst, pas du CSS — décision
  validée avec l'utilisateur).
- Équivalence parfaite avec pandoc : seule une sous-ensemble riche de
  Markdown est visé (voir « Éléments supportés »).
- HTML embarqué dans le Markdown (ignoré / rendu en texte).
- Mode serveur / GUI : CLI uniquement.

## Architecture

```
main (clap)
  └─ lire input.md (+ style par défaut embarqué ou --style style.typ)
  └─ parse : pulldown-cmark → flux d'événements Markdown
  └─ convert : Writer Typst (md → code Typst)
       · détection paysage : largeur estimée des tables / code
       · insertion de #page(...) paysage autour des blocs larges
  └─ assemble : préambule (style + variables) + corps converti
  └─ compile : typst + typst-pdf + typst-kit (fonts) → bytes PDF
  └─ écrire output.pdf
```

### Pipeline de conversion

1. **Parse** : `pulldown-cmark` (tables + footnotes activées) produit un flux
   d'événements.
2. **Convert** : un `TypstWriter` traduit les événements en markup Typst :
   - titres `#` → `= `, `##` → `== `, etc.
   - gras/italique/code → `*bold*`, `_italic_`, `` `raw` ``
   - listes → `- ` / `+ ` (imbriquées via indentation), tâches → cases Typst
   - citations → `#quote[...]`
   - images → `#image(...)` (chemins relatifs au fichier .md d'entrée)
   - liens → `#link("url")[texte]`
   - tables → `#table(...)`
   - séparateurs → saut de page (`#pagebreak()`) — décision ci-dessous
3. **Landscape** : en sortie du parseur, chaque table / bloc de code est
   mesuré (largeur en colonnes = max de cellules / longueur de ligne).
   Si largeur > seuil (défaut ~90 colonnes, configurable dans le style),
   le bloc est enveloppé dans un bloc `#page(flipped: true)` typst… en
   fait `#page(width: 297mm, height: 210mm)[...]` : Typst insère un saut de
   page implicite au changement de géométrie et **revient automatiquement**
   en portrait après le bloc.
   - Cas limite : un bloc qui ne rentre pas même en paysage → Typst le
     rogne/scrolle de son mieux ; on log un avertissement.
4. **Assemble** : `prélude typst (style) + corps + réglages de page par
   défaut du style`. Le style utilisateur peut redéfinir les variables
   (couleurs, police, marges, seuil paysage) via `#let`.
5. **Compile** : crates `typst`, `typst-pdf`, `typst-kit` (fonts système via
   fontdb + polices embarquées). Les erreurs/diagnostics Typst sont
   rapportés avec fichier + ligne.

### Pagination intelligente

- Typst ne coupe jamais un paragraphe au milieu par défaut… plus exactement
  : Typst évite de couper entre les lignes d'un paragraphe sauf si le
  paragraphe ne tient pas sur une page ; il insère au moins une ligne par
  page (widow/orphan control intégré). La coupe « au milieu d'un
  paragraphe » au sens strict existe quand un long paragraphe dépasse une
  page — c'est inévitable et le comportement standard d'un moteur de
  layout ; on ne coupe en revanche **jamais une ligne**.
- On ajoute `#block(breakable: false)` autour des tables et figures pour
  qu'elles ne soient pas scindées entre deux pages : elles passent
  entières sur la page suivante si elles ne rentrent pas.
- Paragraphe seul sur page presque pleine : Typst gère (orphan/widow).

### Style

- Fichier Typst contenant : `#set page(...)`, `#set text(...)`, `#show`
  rules (titres, liens, tables…), et `#let` variables.
- **Un style par défaut est embarqué** (`include_str!`), propre et lisible :
  A4 portrait, marges 2 cm, police système, titres bleu nuit + filets,
  code sur fond gris clair, tables avec en-tête grisé, pieds de page
  numérotés.
- `--style mon_style.typ` remplace le style par défaut. Le fichier de
  l'utilisateur peut `#import` rien — il est injecté tel quel **avant** le
  corps, qui reste sous son contrôle via les `#show` rules.
- Variables documentées dans le style par défaut (commentées) :
  `landscape-threshold` (largeur de colonnes déclenchant le paysage),
  police, taille, couleurs, marges.

## Éléments Markdown supportés

Titres ATX et setext, paragraphes, gras, italique, gras+italique,
`code inline`, blocs de code clôturés (avec info-string conservée pour
coloration future), listes imbriquées (ordonnées/non/tâches), citations,
blocs HTML ignorés avec avertissement, liens, images, séparateurs,
tables GFM, footnotes, escapes `\*`.

## CLI

```
md2pdf <INPUT.md> [-o <OUTPUT.pdf>] [--style <STYLE.typst>]
```

- `-o` défaut : `<input>.pdf` à côté du fichier d'entrée.
- `--style` défaut : style embarqué.
- Code de sortie 0 succès ; 1 erreur (I/O, parse, compile) avec message
  sur stderr. Verbeux si `RUST_LOG=debug`.

## Tests

- Tests unitaires `TypstWriter` : chaque construction Markdown → typst
  attendu (golden strings) ; cas limites : gras dans titres, table avec
  cellule contenant `|`, échappements, bloc de code avec backticks.
- Tests détection paysage : tables étroites vs larges, code long/large.
- Test intégration : Markdown d'exemple → compilation Typst réelle → PDF
  valide (signature `%PDF-` + pages attendues) ; scénario document mixte
  (texte, table large, texte) produisant pages portrait + paysage
  (vérifié via typst : recompilation introspective, ou au minimum taille
  des pages dans le PDF avec un parseur minimal ou `pdf` crate).
- `cargo clippy -D warnings` et `cargo fmt` verts.

## Dépendances

`clap` (derive), `pulldown-cmark`, `typst`, `typst-pdf`, `typst-kit`,
`anyhow`, `env_logger`/`log`. Rust 1.100 disponible dans la sandbox.

## Décisions tranchées (builder check + défauts, user injoignable)

- **Pas de page de garde ni de sommaire en v1** ; le PDF commence au premier
  élément du Markdown. Un `--toc` pourra s'ajouter ensuite.
- **Image introuvable** : avertissement stderr + placeholder encadré
  « image introuvable », exit 0. Chemins locaux uniquement (PNG/JPEG/GIF/
  SVG), pas de fetch HTTP.
- **Blocs larges** : blocs de code sécables en paysage (multi-pages OK),
  tables insécables (`#block(breakable: false)`), blocs paysage adjacents
  fusionnés en une seule section paysage continue.
- **Contrat `--style` : remplacement complet.** Le fichier utilisateur
  remplace intégralement le préambule par défaut ; le défaut est fourni en
  exemple documenté à copier/modifier (`examples/style.typ`). La géométrie
  paysage est **dérivée des dimensions de page du style** (inversion
  hauteur/largeur), jamais 297×210 mm en dur.
- **Seuil paysage = flag CLI** `--landscape-threshold` (défaut 90 colonnes,
  mesure = longueur max de cellule/de ligne en caractères) : le Rust
  détecte avant compilation, il ne peut pas lire une variable Typst.
- HTML inline rendu en texte brut, warning unique par document.
- Pas de stdin/multi-fichiers en v1.

## Décisions laissées au builder

- Version exacte des crates typst (dernière stable compatible MSRV).
- Structure des modules (`convert/`, `landscape.rs`, `style.rs`…).
- Gestion fine des polices embarquées vs système (dépend de ce que
  typst-kit embarque par défaut).
