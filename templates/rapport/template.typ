// Template « rapport » : page de garde, sommaire, bandeau latéral, tableau des
// destinataires et tableau d'évolution du document.
//
// Tout se règle par métadonnées, dans un dossier de template (template.yaml),
// dans md2pdf.yaml ou dans le document. La liste des clés est dans le README et
// dans le modèle créé par `md2pdf --nouveau-template`.
//
// Pour aller plus loin, un template.typ peut partir de celui-ci :
//
//   #import "/@templates/rapport/template.typ": rapport
//   #let template(meta, body) = rapport(meta, body, couleur: rgb("#c5000b"))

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

// « bas gauche », « centre », « haut »… en alignement Typst.
#let lire-alignement(texte) = {
  let mots = texte.split()
  let x = if "gauche" in mots { left } else if "droite" in mots { right } else { center }
  let y = if "haut" in mots { top } else if "bas" in mots { bottom } else { horizon }
  x + y
}

#let longueur(valeur) = if type(valeur) == str { eval(valeur) } else { valeur }

#let lire-marges(marges, defaut) = {
  if type(marges) != dictionary { return if marges == none { defaut } else { longueur(marges) } }
  let noms = (haut: "top", bas: "bottom", gauche: "left", droite: "right")
  let resultat = defaut
  for (cle, valeur) in marges { resultat.insert(noms.at(cle), longueur(valeur)) }
  resultat
}

#let pleine-page(chemin) = if chemin != none {
  image(chemin, width: 100%, height: 100%, fit: "stretch")
}

#let tableau-destinataires(couleur, destinataires) = tableau-cadre(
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

#let tableau-evolutions(couleur, reference, evolutions) = tableau-cadre(
  couleur,
  ([Réf.], [Ver.], [Nature], [Pages], [Rédacteur], [Date], [Visa]),
  evolutions.map(e => {
    let champ(c, defaut: none) = [#e.at(c, default: defaut)]
    (
      champ("reference", defaut: reference),
      champ("version"),
      champ("nature"),
      context counter(page).final().first(),
      champ("redacteur"),
      champ("date"),
      champ("visa"),
    )
  }),
)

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
  let reglages-page = lire("page", (:))
  let avec-bandeau = lire("bandeau", true)
  let garde = lire("garde", (:))
  let fin = lire("fin", false)
  if garde == true { garde = (:) }

  set document(title: titre) if type(titre) == str
  set document(author: auteurs) if auteurs.len() > 0 and auteurs.all(a => type(a) == str)

  // --- Champs `$nom$` des pages, de l'en-tête et du pied ---
  let valeur(nom) = {
    if nom == "page" { context counter(page).display() } else if nom == "pages" {
      context counter(page).final().first()
    } else if nom == "logo" { box(logo) } else if nom == "destinataires" {
      if destinataires.len() > 0 { tableau-destinataires(couleur, destinataires) }
    } else if nom == "evolutions" {
      if evolutions.len() > 0 { tableau-evolutions(couleur, lire("reference", none), evolutions) }
    } else if nom == "author" { auteurs.join([, ]) } else if nom == "organisation" {
      organisation
    } else {
      let v = meta.at(nom, default: none)
      if type(v) in (str, content) { v } else if type(v) == array { v.map(x => [#x]).join([, ]) }
    }
  }
  let avec-champs(contenu) = {
    show regex("\\$[\\p{L}\\d_-]+\\$"): champ => valeur(champ.text.trim("$"))
    contenu
  }

  // --- Page ---
  let bandeau = if avec-bandeau {
    place(top + left, rect(width: 1.5cm, height: 100% - 3cm, fill: couleur))
    place(bottom + left, rect(width: 1.5cm, height: 2.5cm, fill: luma(204)))
  }
  let bande(zones) = {
    set text(size: 8pt)
    set image(height: 1.1cm)
    let zone(nom) = avec-champs(zones.at(nom, default: []))
    grid(
      columns: (1fr, auto, 1fr),
      column-gutter: 0.5cm,
      align: (left + horizon, center + horizon, right + horizon),
      zone("gauche"), zone("centre"), zone("droite"),
    )
  }
  let entete = lire("entete", if logo != none { (gauche: box(logo)) } else { false })
  let pied = lire("pied", (
    centre: (titre, mention, organisation).filter(x => x != none).join([ | ]),
    droite: text(size: 10pt, valeur("page")),
  ))
  set page(
    paper: lire("page", (:)).at("format", default: "a4"),
    margin: lire-marges(
      reglages-page.at("marges", default: none),
      (
        left: if avec-bandeau { 2.2cm } else { 2cm },
        right: if avec-bandeau { 1.3cm } else { 2cm },
        top: 2.4cm,
        bottom: 2.4cm,
      ),
    ),
    background: {
      context pleine-page(
        reglages-page.at(if page.flipped { "fond-paysage" } else { "fond" }, default: none),
      )
      bandeau
    },
    foreground: if lire("filigrane", none) != none {
      rotate(-45deg, text(size: 80pt, weight: "bold", fill: luma(120, 25%), meta.filigrane))
    },
    header: if entete != false { bande(entete) },
    footer: if pied != false { bande(pied) },
  )

  // --- Texte ---
  set text(font: lire("police", police), lang: "fr", size: longueur(lire("taille", 10pt)))
  set par(leading: 0.65em, spacing: 1.1em, justify: lire("justifie", false) == true)
  set heading(numbering: if lire("numerotation", false) == true { "1.1" })
  show figure.where(kind: table): set figure.caption(position: top)
  show figure.caption: set text(size: 0.9em, style: "italic")
  set list(indent: 0.5em, spacing: 0.8em)
  set enum(indent: 0.5em, spacing: 0.8em)

  show heading: set block(above: 1.6em, below: 1em)
  let titres = lire("titres", (:))
  let souligne = titres.at("souligne", default: true) == true
  show heading: set text(fill: rgb(titres.couleur)) if "couleur" in titres
  show heading: it => if souligne and it.level <= 2 { underline(offset: 3pt, it) } else { it }
  show heading.where(level: 1): set text(size: 1.7em)
  show heading.where(level: 2): set text(size: 1.4em)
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

  // --- Page de garde et dernière page ---
  // `standard` est le contenu utilisé quand aucun fichier n'est fourni.
  let page-libre(reglages, standard, pied-standard: none) = {
    let contenu = reglages.at("contenu", default: true)
    let fond = reglages.at("fond", default: none)
    let marges = lire-marges(
      reglages.at("marges", default: none),
      (
        left: if avec-bandeau { 2.5cm } else { 2cm },
        right: if avec-bandeau { 1.3cm } else { 2cm },
        top: 3cm,
        bottom: 1.8cm,
      ),
    )
    page(
      margin: marges,
      background: if fond != none { pleine-page(fond) } else { bandeau },
      header: none,
      footer: if contenu == true { pied-standard },
      if contenu == true { standard } else if contenu == false { [] } else {
        set align(lire-alignement(reglages.at("alignement", default: "centre")))
        // Les titres y sont décoratifs : ni soulignés, ni numérotés, ni repris
        // dans le sommaire.
        show heading: it => block(above: 1.2em, below: 1em, text(
          fill: couleur,
          size: (36pt, 24pt, 16pt).at(it.level - 1, default: 12pt),
          hyphenate: false,
          it.body,
        ))
        set heading(numbering: none, outlined: false, bookmarked: false)
        set text(size: 1.1em)
        if type(contenu) == function { contenu(meta) } else { avec-champs(contenu) }
      },
    )
  }

  if garde != false and (titre != none or garde != (:)) {
    page-libre(
      garde,
      pied-standard: if coordonnees != none { align(center, text(size: 8pt, coordonnees)) },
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
        if lire("confidential", none) != none {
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
          tableau-destinataires(couleur, destinataires)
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
    align(center, tableau-evolutions(couleur, lire("reference", none), evolutions))
  }

  if fin != false {
    page-libre(if fin == true { (:) } else { fin }, align(center + horizon, {
      set image(width: 60%)
      logo
      v(1cm)
      text(size: 1.2em, weight: "bold", organisation)
      parbreak()
      coordonnees
    }))
  }
}

#let template(meta, body) = rapport(meta, body)
