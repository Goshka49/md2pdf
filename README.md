# md2pdf

Convertisseur **Markdown → PDF** en Rust, avec un moteur de rendu Typst
embarqué : aucune dépendance système (pas de LaTeX, pas de navigateur), un
binaire autonome.

Fonctionnalités principales :

- **Métadonnées YAML** en tête du document : titre, auteur, confidentialité,
  destinataires, évolutions…
- **Templates** (`--template`) : page de garde, sommaire et charte graphique,
  dans un simple dossier.
- **Style par fichier** : un fichier Typst (`--style`) remplace entièrement
  le style par défaut (polices, couleurs, marges, titres, tableaux…).
- **Pagination intelligente** : gérée par Typst — les tableaux
  courts ne sont pas coupés, les longs continuent sur la page suivante en
  répétant leur en-tête.
- **Passage automatique en paysage** : un tableau, une image ou un bloc
  de code trop large pour la page est placé en paysage avec le titre qui le
  précède, puis le document reprend en portrait. La géométrie paysage dérive des dimensions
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
md2pdf input.md --template rapport  # page de garde, sommaire, évolutions
md2pdf input.md --template ./charte # template personnel (dossier)
md2pdf input.md --style style.typ   # style Typst personnel
md2pdf input.md --landscape-threshold 60
```

Options :

| Option | Description |
| --- | --- |
| `INPUT.md` | Fichier Markdown à convertir (positionnel). |
| `-o, --output <FICHIER>` | PDF de sortie (défaut : `<input>.pdf`). |
| `-t, --template <NOM\|DOSSIER>` | Template à utiliser (fournis : `default`, `rapport`). |
| `-s, --style <FICHIER>` | Fichier Typst : remplace le style par défaut, ou ajuste le template choisi. |
| `--toc`, `--no-toc` | Ajoute ou retire le sommaire. |
| `--landscape-threshold <N>` | Largeur max (en caractères) d'un bloc avant bascule en paysage (défaut : 90). |
| `--no-auto-landscape` | Désactive la bascule automatique (les blocs `::: landscape` restent actifs). |
| `--dry-run` | Valide le document sans écrire le PDF. |

Codes de sortie : `0` succès, `1` erreur (fichier manquant, échec de
compilation, écriture impossible) avec message sur stderr. Un image
introuvable produit un avertissement et un encadré « image introuvable »,
sans échouer.

## Métadonnées

Un en-tête YAML facultatif, à la première ligne du fichier :

```yaml
---
title: Audit de la plateforme
template: rapport          # équivaut à --template rapport
toc: true                  # sommaire
author: Camille Exemple    # ou une liste
date: 23/12/2026
reference: REF-0012
confidential: |            # un texte de plusieurs lignes est du Markdown
    Niveau de confidentialité C2 - Diffusion Restreinte

    La diffusion externe de ce document est restreinte.
destinataires:
    - nom: Alex Exemple
      entreprise: Société Exemple
      redacteur: ""
      validation: X
      destinataire: X
evolutions:
    - reference: REF-0012
      version: 1.10
      nature: Création
      pages:               # vide ou absent : calculé automatiquement
      redacteur: C. Exemple
      date: 23/12/2026
      visa: OK
---
```

La ligne de commande passe avant les métadonnées. Toutes les clés, y compris
celles que md2pdf ne connaît pas, sont transmises au template. Les valeurs
gardent leur écriture d'origine (`1.10` reste `1.10`). Exemple complet :
[`examples/rapport.md`](examples/rapport.md).

## Templates

Un template est un dossier contenant un fichier `template.typ` et ses
ressources (images, `fonts/`…). Il définit une fonction
`template(meta, body)`, où `meta` est le dictionnaire des métadonnées :

```typst
#let template(meta, body) = {
  set page(paper: "a4", margin: 2cm)
  text(size: 24pt, meta.at("title", default: ""))
  body
}
```

`--template` accepte un chemin (contenant `/` ou commençant par `.`) ou un nom,
cherché dans `~/.config/md2pdf/templates/`, puis parmi les templates fournis :

- `default` : titre et sommaire facultatifs, mise en page donnée par le style.
- `rapport` : page de garde, sommaire, bandeau latéral, destinataires et
  évolutions. Réglages par métadonnées : `couleur: "#c5000b"`, `logo` (chemin
  relatif au document), `organisation`, `coordonnees`, `mention`.

Pour une charte graphique complète, partir de `rapport` évite de tout réécrire :

```typst
#import "/@templates/rapport/template.typ": rapport
#let template(meta, body) = rapport(
  meta,
  body,
  couleur: rgb("#c5000b"),
  logo: image("logo.png"),
  organisation: "Ma société",
)
```

## Contrat de style (`--style`)

Avec un autre template que `default`, le style s'applique après lui et ne sert
qu'à l'ajuster. Sans template, le fichier de style, écrit en
[Typst](https://typst.app/), **remplace intégralement** le style par défaut (pas de fusion) : il doit redéfinir ce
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

## Sauts de page et paysage

```markdown
::: pb
:::

## Titre sur une nouvelle page {.pb}

::: landscape
Contenu en paysage, même du simple texte.
:::
```

La bascule automatique concerne les blocs de code dont une ligne dépasse le
seuil, les tableaux dont les colonnes ne peuvent pas se réduire assez (une
longue phrase dans une cellule revient à la ligne) et les images seules dans
leur paragraphe, plus larges que hautes et de plus de 718 pixels. Donner une
largeur à l'image, avec `![](capture.png){width=60%}`, la garde en portrait.
Rien ne bascule dans une liste ou une citation.

## Markdown supporté (v1)

Titres ATX/setext, paragraphes, gras/italique/barré/code inline, listes à puces
et ordonnées imbriquées (y compris cases à cocher), citations, blocs de code
avec coloration syntaxique, liens (web et internes, `[texte](#titre)`), images
locales, tableaux GFM avec alignement, notes de bas de page, séparateurs
(`---`, rendus par un filet), échappements. `<br>` et les commentaires HTML
sont reconnus ; le reste du HTML est rendu en texte brut avec un avertissement.

Limites v1 : pas de téléchargement des images distantes, pas de formules
mathématiques, pas de stdin ni de conversion multi-fichiers.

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

- `src/meta.rs` : métadonnées YAML.
- `src/template.rs` : recherche et lecture des templates.
- `src/directives.rs` : blocs `::: nom`.
- `src/convert.rs` — Markdown → markup Typst (échappement, tables
  insécables, sections `#page(flipped: true)` pour le paysage).
- `src/compile.rs` — monde Typst minimal (fichiers, polices système +
  embarquées) et génération PDF.
- `src/escape.rs` — échappement du markup Typst.
- `assets/style.typ` — style par défaut embarqué.
- `templates/` : templates embarqués. `rapport` utilise la police IBM Plex Sans
  (licence OFL, voir `templates/rapport/fonts/LICENSE.txt`).
