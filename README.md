# md2pdf

Convertisseur **Markdown → PDF** en Rust, avec un moteur de rendu Typst
embarqué : aucune dépendance système (pas de LaTeX, pas de navigateur), un
binaire autonome.

Fonctionnalités principales :

- **Style par fichier** : un fichier Typst (`--style`) remplace entièrement
  le style par défaut (polices, couleurs, marges, titres, tableaux…).
- **Pagination intelligente** : gérée par Typst — aucun paragraphe n'est
  coupé au milieu ; les tableaux sont insécables entre deux pages.
- **Passage automatique en paysage** : un tableau ou un bloc de code trop
  large pour la page place automatiquement son contenu en paysage, puis le
  document reprend en portrait. La géométrie paysage dérive des dimensions
  de la page du style (inversion largeur/hauteur).

## Installation

Rust 1.100+ requis (toolchain existante dans l'environnement de build).

```bash
cargo build --release
# binaire : target/release/md2pdf
```

## Utilisation

```bash
md2pdf input.md -o output.pdf
md2pdf input.md                     # sortie par défaut : input.pdf
md2pdf input.md --style style.typ   # style Typst personnel
md2pdf input.md --landscape-threshold 60
```

Options :

| Option | Description |
| --- | --- |
| `INPUT.md` | Fichier Markdown à convertir (positionnel). |
| `-o, --output <FICHIER>` | PDF de sortie (défaut : `<input>.pdf`). |
| `--style <FICHIER>` | Fichier de style Typst remplaçant le style par défaut. |
| `--landscape-threshold <N>` | Largeur max (en colonnes/caractères) d'un bloc avant bascule en paysage (défaut : 90). |

Codes de sortie : `0` succès, `1` erreur (fichier manquant, échec de
compilation, écriture impossible) avec message sur stderr. Un image
introuvable produit un avertissement et un encadré « image introuvable »,
sans échouer.

## Contrat de style (`--style`)

Le fichier de style est du [Typst](https://typst.app/) et **remplace
intégralement** le style par défaut (pas de fusion) : il doit redéfinir ce
qu'il souhaite (`#set page(...)`, `#set text(...)`, règles `#show ...`).
Le style par défaut est fourni à la fois comme `assets/style.typ` et comme
`examples/style.typ` (identiques) : copiez-le, modifiez-le, passez-le via
`--style`.

Exemple minimal (page A5 paysage, sans marge) :

```typst
#set page(width: 148mm, height: 210mm, margin: 1cm)
#set text(size: 10pt)
```

Le seuil de paysage n'est pas une variable Typst : la détection est faite
par le programme Rust avant compilation (`--landscape-threshold`).

## Markdown supporté (v1)

Titres ATX/setext, paragraphes, gras/italique/code inline, listes à puces
et ordonnées imbriquées (y compris cases à cocher), citations, blocs de
code (langage conservé), liens, images locales (relatives au `.md`), tableaux
GFM, notes de bas de page, séparateurs, échappements. Le HTML est rendu en
texte brut avec un avertissement.

Limites v1 : pas de page de garde ni de sommaire, pas de fetch HTTP des
images, pas de stdin/multi-fichiers, pas de coloration syntaxique avancée
(des bloc de code sont rendus sur fond gris via le style).

## Développement

```bash
cargo test                      # suite (unitaire + E2E, PDF réels vérifiés)
cargo fmt
cargo clippy --all-targets -- -D warnings
```

Les tests E2E génèrent de vrais PDFs et vérifient la géométrie des pages
(portrait/paysage), l'image manquante, le style personnalisé et le sample
`examples/sample.md`.

## Structure

- `src/convert.rs` — Markdown → markup Typst (échappement, tables
  insécables, sections `#page(flipped: true)` pour le paysage).
- `src/compile.rs` — monde Typst minimal (fichiers, polices système +
  embarquées) et génération PDF.
- `src/escape.rs` — échappement du markup Typst.
- `assets/style.typ` — style par défaut embarqué.
