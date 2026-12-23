// Template « rapport » : page de garde, sommaire, bandeau latéral, tableau des
// destinataires et tableau d'évolution du document.
//
// Il s'utilise tel quel (`--template rapport`), en réglant dans les
// métadonnées : couleur, logo, organisation, coordonnees, mention.
//
// Il sert aussi de base à une charte graphique. Dans un dossier à part :
//
//   #import "/@templates/rapport/template.typ": rapport
//   #let template(meta, body) = rapport(
//     meta, body,
//     couleur: rgb("#c5000b"),
//     logo: image("logo.png"),
//     organisation: "Ma société",
//   )

#let bleu-nuit = rgb("#1a365d")

// Tableau de la page de garde et du suivi des évolutions.
#let tableau-cadre(couleur, entetes, lignes) = {
  set text(size: 10pt)
  table(
    columns: entetes.len(),
    align: center + horizon,
    stroke: 0.75pt + couleur,
    inset: (x: 5pt, y: 4pt),
    fill: (_, y) => if y == 0 { couleur },
    table.header(..entetes.map(e => text(fill: white, weight: "bold", e))),
    ..lignes.flatten(),
  )
}

#let liste(valeur) = {
  if valeur == none { () } else if type(valeur) == array { valeur } else { (valeur,) }
}

#let rapport(
  meta,
  body,
  couleur: bleu-nuit,
  logo: none,
  organisation: none,
  coordonnees: none,
  mention: "Tous droits réservés",
  police: "IBM Plex Sans",
) = {
  // --- Réglages : les métadonnées passent avant ceux de la charte ---
  let lire(cle, defaut) = {
    let v = meta.at(cle, default: none)
    if v == none { defaut } else { v }
  }
  let couleur = if "couleur" in meta { rgb(meta.couleur) } else { couleur }
  let logo = if "logo" in meta { image(meta.logo) } else { logo }
  let organisation = lire("organisation", organisation)
  let coordonnees = lire("coordonnees", coordonnees)
  let mention = lire("mention", mention)
  let titre = lire("title", none)
  let auteurs = liste(lire("author", none))
  let evolutions = liste(lire("evolutions", none))
  let destinataires = liste(lire("destinataires", none))
  let garde = titre != none

  if type(titre) == str {
    set document(title: titre)
  }
  if auteurs.len() > 0 and auteurs.all(a => type(a) == str) {
    set document(author: auteurs)
  }

  // --- Page ---
  let bandeau = {
    place(top + left, rect(width: 1.5cm, height: 100% - 3cm, fill: couleur))
    place(bottom + left, rect(width: 1.5cm, height: 2.5cm, fill: luma(204)))
  }
  set page(
    paper: "a4",
    margin: (left: 2.2cm, right: 1.3cm, top: 2.4cm, bottom: 2.4cm),
    background: {
      bandeau
      if logo != none {
        place(top + left, dx: 2cm, dy: 0.5cm, {
          set image(height: 1.1cm)
          logo
        })
      }
    },
    footer: context {
      set text(size: 8pt)
      let parties = (titre, mention, organisation).filter(x => x != none)
      grid(
        columns: (1cm, 1fr, 1cm),
        align: (left, center, right),
        [], parties.join([ | ]), text(size: 10pt, counter(page).display()),
      )
    },
  )

  // --- Texte ---
  set text(font: police, lang: "fr", size: 10pt)
  set par(leading: 0.65em, spacing: 1.1em)
  set list(indent: 0.5em, spacing: 0.8em)
  set enum(indent: 0.5em, spacing: 0.8em)

  show heading: set block(above: 1.6em, below: 1em)
  show heading.where(level: 1): set text(size: 1.7em)
  show heading.where(level: 1): it => underline(offset: 3pt, it)
  show heading.where(level: 2): set text(size: 1.4em)
  show heading.where(level: 2): it => underline(offset: 3pt, it)
  show heading.where(level: 3): set text(size: 1.25em)
  show heading.where(level: 4): set text(size: 1.1em)

  // Les entrées du sommaire, dont la cible est un titre, restent en noir.
  show link: it => if type(it.dest) in (str, label) {
    text(fill: rgb("#1d4ed8"), weight: "bold", underline(it))
  } else { it }

  // --- Code ---
  set raw(theme: "one-dark.tmTheme")
  show raw: set text(font: "DejaVu Sans Mono", size: 8.5pt)
  show raw.where(block: true): it => block(
    width: 100%,
    fill: rgb("#282c34"),
    inset: 9pt,
    radius: 3pt,
    text(fill: rgb("#abb2bf"), it),
  )
  show raw.where(block: false): it => highlight(
    fill: luma(226),
    extent: 1.5pt,
    radius: 1.5pt,
    it,
  )
  show heading: it => {
    show raw.where(block: false): r => text(size: 1em / 0.85, r)
    it
  }

  // --- Tableaux et citations ---
  set table(stroke: 0.75pt + black, inset: (x: 6pt, y: 5pt))
  show table.cell.where(y: 0): set text(weight: "bold")
  show quote.where(block: true): it => block(
    width: 100%,
    fill: rgb("#e8f1f8"),
    stroke: (left: 4pt + rgb("#94b7d5")),
    inset: (x: 12pt, y: 9pt),
    radius: (right: 3pt),
    {
      set text(fill: rgb("#3a3a3a"), style: "italic")
      it.body
    },
  )

  // --- Page de garde ---
  if garde {
    page(
      margin: (left: 2.5cm, right: 1.3cm, top: 3cm, bottom: 1.8cm),
      background: bandeau,
      footer: if coordonnees != none { align(center, text(size: 8pt, coordonnees)) },
      {
        set align(center)
        block(height: 5cm, width: 100%, if logo != none {
          set image(width: 85%)
          logo
        })
        v(1fr)
        {
          let longueur = if type(titre) == str { titre.clusters().len() } else { 0 }
          let taille = if longueur > 60 { 26pt } else if longueur > 40 { 30pt } else { 36pt }
          set par(leading: 0.4em)
          text(size: taille, weight: "bold", fill: couleur, hyphenate: false, titre)
        }
        v(1cm)
        if "confidential" in meta and meta.confidential != none {
          block(width: 100%, stroke: 1.5pt + couleur, inset: 9pt, {
            set text(weight: "bold", fill: couleur)
            meta.confidential
          })
          v(1cm)
        }
        set text(weight: "bold")
        for auteur in auteurs { block(auteur) }
        if lire("date", none) != none { block(meta.date) }
        if lire("reference", none) != none { block[Référence : #meta.reference] }
        if destinataires.len() > 0 {
          v(1cm)
          block(text(size: 13pt, fill: couleur)[Destinataires])
          set text(weight: "regular")
          tableau-cadre(
            couleur,
            ([Nom], [Entreprise], [Rédacteur], [Validation], [Destinataire]),
            destinataires.map(d => {
              let roles = liste(d.at("role", default: none)).map(lower)
              let coche(role) = if role in roles { [X] } else { [] }
              (
                [#d.at("nom", default: none)],
                [#d.at("entreprise", default: none)],
                coche("rédacteur"),
                coche("validation"),
                coche("destinataire"),
              )
            }),
          )
        }
        v(2fr)
      },
    )
  }

  // --- Sommaire (sauf `toc: false` ou --no-toc) ---
  if lire("toc", true) != false {
    show outline.entry.where(level: 1): set text(weight: "bold")
    show outline.entry: set block(above: 0.8em)
    block(below: 1.5cm, {
      text(size: 25pt, fill: couleur)[Sommaire]
      v(-0.4cm)
      line(length: 4cm, stroke: 0.75pt + luma(170))
    })
    outline(title: none, indent: 1.2em)
    pagebreak(weak: true)
  }

  body

  // --- Évolution du document ---
  if evolutions.len() > 0 {
    pagebreak(weak: true)
    block(below: 1em, text(size: 13pt, weight: "bold", fill: couleur)[Évolution de la documentation])
    align(center, tableau-cadre(
      couleur,
      ([Réf.], [Ver.], [Nature], [Pages], [Rédacteur], [Date], [Visa]),
      evolutions.map(e => {
        let champ(c) = [#e.at(c, default: none)]
        (
          [#e.at("reference", default: lire("reference", none))],
          champ("version"),
          champ("nature"),
          context counter(page).final().first(),
          champ("redacteur"),
          champ("date"),
          champ("visa"),
        )
      }),
    ))
  }
}

#let template(meta, body) = rapport(meta, body)
