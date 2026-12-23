# md2pdf

Convertisseur **Markdown → PDF** en Rust, avec un moteur de rendu Typst
embarqué : aucune dépendance système (pas de LaTeX, pas de navigateur), un
binaire autonome.

Fonctionnalités principales :

- **Aucun en-tête obligatoire** : le titre est celui du document. Un en-tête
  YAML ajoute auteur, confidentialité, évolutions… et un fichier `md2pdf.yaml`
  porte les réglages communs à un dossier.
- **Templates** (`--template`) : page de garde, sommaire et charte graphique,
  dans un simple dossier.
- **Style par fichier** : un fichier Typst (`--style`) remplace entièrement
  le style par défaut (polices, couleurs, marges, titres, tableaux…).
- **Pagination intelligente** : gérée par Typst — les tableaux
  courts ne sont pas coupés, les longs continuent sur la page suivante en
  répétant leur en-tête.
- **Passage automatique en paysage** : chaque tableau et bloc de code est mesuré
  dans la vraie mise en page (police, marges, format). S'il ne tient pas en
  portrait, il passe en paysage avec le titre qui le précède, puis le document
  reprend en portrait. Il n'y a pas de seuil à régler.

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
```

Options :

| Option | Description |
| --- | --- |
| `INPUT.md` | Fichier Markdown à convertir (positionnel). |
| `-o, --output <FICHIER>` | PDF de sortie (défaut : `<input>.pdf`). |
| `--nouveau-template <DOSSIER>` | Crée une charte à personnaliser. |
| `-t, --template <NOM\|DOSSIER>` | Template à utiliser (fournis : `default`, `rapport`). |
| `-s, --style <FICHIER>` | Fichier Typst : remplace le style par défaut, ou ajuste le template choisi. |
| `--toc`, `--no-toc` | Ajoute ou retire le sommaire. |
| `--dry-run` | Valide le document sans écrire le PDF. |

Codes de sortie : `0` succès, `1` erreur (fichier manquant, échec de
compilation, écriture impossible) avec message sur stderr. Un image
introuvable produit un avertissement et un encadré « image introuvable »,
sans échouer.

## Titre et métadonnées

Le titre est le seul titre de niveau 1 placé en tête du document (`# Mon titre`).
Il passe sur la page de garde et les parties `##` deviennent le premier niveau
du sommaire. Le reste se règle dans un en-tête YAML facultatif :

```yaml
---
template: rapport          # équivaut à --template rapport
toc: true                  # sommaire
paysage: false             # désactive la bascule automatique
title: Autre titre         # remplace celui du document
author: Camille Exemple    # ou une liste
date: 23/12/2026
reference: REF-0012
confidential: |            # un texte de plusieurs lignes est du Markdown
    Niveau de confidentialité C2 - Diffusion Restreinte

    La diffusion externe de ce document est restreinte.
destinataires:             # role : rédacteur, validation, destinataire
    - { nom: Alex Exemple, entreprise: Société Exemple, role: [validation, destinataire] }
evolutions:                # référence et nombre de pages remplis tout seuls
    - { version: 1.10, nature: Création, redacteur: C. Exemple, date: 23/12/2026, visa: OK }
---
```

Toutes les clés, y compris celles que md2pdf ne connaît pas, sont transmises au
template. Les valeurs gardent leur écriture d'origine (`1.10` reste `1.10`).
Exemple complet : [`examples/rapport.md`](examples/rapport.md).

### Réglages communs : `md2pdf.yaml`

Les mêmes clés, sans les `---`, peuvent être écrites une seule fois dans un
fichier `md2pdf.yaml`, placé dans le dossier des documents ou un dossier parent
(le plus proche est utilisé) :

```yaml
template: ./charte
author: Camille Exemple
organisation: Société Exemple
```

Priorité : ligne de commande, en-tête du document, puis `md2pdf.yaml`. Un chemin
est relatif au fichier qui le contient.

## Templates

`--template` accepte un chemin (contenant `/` ou commençant par `.`) ou un nom,
cherché dans `~/.config/md2pdf/templates/`, puis parmi les templates fournis :
`default` (simple, mise en page donnée par le style) et `rapport` (page de garde,
sommaire, en-tête, pied, dernière page).

### Créer la charte de son entreprise

```bash
md2pdf --nouveau-template ma-charte
md2pdf document.md --template ./ma-charte
```

Le dossier créé contient un `template.yaml` commenté, une page de garde
(`garde.md`) et une dernière page (`fin.md`). Aucun code n'est nécessaire :

| Clé | Rôle |
| --- | --- |
| `organisation`, `coordonnees`, `mention` | Textes de l'entreprise. |
| `logo`, `couleur`, `bandeau` | Identité visuelle (`bandeau: false` retire la bande latérale). |
| `police`, `taille`, `justifie` | Texte. Les polices du sous-dossier `fonts/` sont utilisées. |
| `titres: { couleur, souligne }`, `numerotation` | Titres. |
| `page: { format, marges, fond, fond-paysage }` | Page. `fond` accepte un papier à en-tête en PDF ou en image. |
| `entete`, `pied` | Zones `gauche`, `centre`, `droite`, ou `false`. |
| `garde`, `fin` | Page de garde et dernière page (voir ci-dessous). |
| `filigrane` | Texte en travers des pages, par exemple `BROUILLON`. |

Ces clés sont celles du template `rapport`. Elles s'écrivent aussi dans
`md2pdf.yaml` ou dans l'en-tête d'un document, qui passe avant la charte.

### Page de garde et dernière page

```yaml
garde: false                 # aucune
garde: true                  # page standard
garde: couverture.pdf        # page entière, exportée de Word ou d'un autre outil
garde: garde.md              # texte Markdown
garde: garde.typ             # Typst : #let page(meta) = …
fin: { fond: dos.pdf, contenu: fin.md, alignement: bas gauche }
```

La dernière forme pose un texte sur un fond ; `alignement` combine `haut`, `bas`,
`gauche`, `droite` et `centre`.

Les textes Markdown, l'en-tête et le pied peuvent contenir des champs : `$title$`,
`$author$`, `$date$`, `$logo$`, `$page$`, `$pages$`, `$destinataires$`,
`$evolutions$`, ou toute autre clé (`$client$` si le document définit `client`).
Un champ non renseigné est signalé.

### Aller plus loin en Typst

Un dossier peut contenir un `template.typ` qui définit `template(meta, body)`,
où `meta` est le dictionnaire des réglages :

```typst
#import "/@templates/rapport/template.typ": rapport
#let template(meta, body) = rapport(meta, body, couleur: rgb("#c5000b"))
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

Le passage en paysage suit le style : les blocs sont mesurés avec sa police, ses
marges et son format de page.

## Repères de mise en page

Quand la bascule automatique ne suffit pas, des commentaires HTML, seuls sur leur
ligne, donnent la main. Ils sont invisibles sur une forge Git ou dans un éditeur.

```markdown
<!-- saut-de-page -->

<!-- paysage -->
Contenu en paysage, même du simple texte.
<!-- /paysage -->

<!-- portrait -->
Contenu gardé en portrait, même trop large.
<!-- /portrait -->
```

Les images restent en portrait, réduites à la largeur de la page. Seules
basculent celles d'au moins 1400 pixels de large et deux fois plus larges que
hautes. Pour choisir une taille : `<img src="capture.png" width="300">` (ou
`width="50%"`). Rien ne bascule dans une liste ou une citation.

## Markdown supporté (v1)

Titres ATX/setext, paragraphes, gras/italique/barré/code inline, listes à puces
et ordonnées imbriquées (y compris cases à cocher), citations, blocs de code
avec coloration syntaxique, liens (web et internes, `[texte](#titre)`), images
locales, tableaux GFM avec alignement, notes de bas de page, séparateurs
(`---`, rendus par un filet), échappements. Une image avec un titre,
`![](vue.png "Vue d'ensemble")`, et un tableau précédé d'un paragraphe
`Tableau : Répartition des lots` reçoivent une légende numérotée. `<br>`, `<img>` et les
commentaires HTML sont reconnus ; le reste du HTML est rendu en texte brut avec un avertissement.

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
- `src/pages.rs` : page de garde, dernière page, en-tête et pied.
- `src/directives.rs` : repères de mise en page.
- `src/layout.rs` : mesure des blocs dans la vraie mise en page.
- `src/convert.rs` — Markdown → markup Typst (échappement, tables
  insécables, sections `#page(flipped: true)` pour le paysage).
- `src/compile.rs` — monde Typst minimal (fichiers, polices système +
  embarquées) et génération PDF.
- `src/escape.rs` — échappement du markup Typst.
- `assets/style.typ` — style par défaut embarqué.
- `templates/` : templates embarqués. `rapport` utilise la police IBM Plex Sans
  (licence OFL, voir `templates/rapport/fonts/LICENSE.txt`).
