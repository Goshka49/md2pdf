// md2pdf — style par défaut.
//
// CONTRAT --style : le fichier passé via --style REMPLACE INTÉGRALEMENT ce
// préambule. Copiez ce fichier, modifiez-le, passez-le via --style.
//
// Le seuil de passage en paysage n'est PAS une variable typst : la détection
// est faite par le programme Rust avant compilation. Réglez-la via
// --landscape-threshold (défaut : 90 colonnes).

// --- Page : A4 portrait, marges 2 cm, numérotation en pied de page ---
#set page(
  width: 210mm,
  height: 297mm,
  margin: 2cm,
  numbering: "1 / 1",
)

// --- Texte : français, 11 pt ---
#set text(lang: "fr", size: 11pt)

// --- Titres : bleu nuit, filet sous les titres de niveau 1 ---
#show heading: set text(fill: rgb("#1a365d"))
#show heading.where(level: 1): it => {
  block(above: 1.6em, below: 0.9em, width: 100%)[
    #it
    #v(-0.6em)
    #line(length: 100%, stroke: 0.6pt + rgb("#1a365d"))
  ]
}

// --- Code : DejaVu Sans Mono sur fond gris clair ---
#show raw.where(block: true): it => block(
  fill: luma(247),
  inset: 8pt,
  radius: 3pt,
  width: 100%,
  text(font: "DejaVu Sans Mono", size: 9pt, it),
)
#show raw.where(block: false): it => box(
  fill: luma(240),
  inset: (x: 3pt, y: 0pt),
  outset: (y: 3pt),
  radius: 2pt,
  text(font: "DejaVu Sans Mono", it),
)

// --- Liens : bleu souligné ---
#show link: set text(fill: rgb("#2563eb"))
#show link: underline

// --- Tables : traits fins, en-tête en gras ---
#set table(stroke: 0.5pt + luma(160), inset: 6pt)
#show table.cell.where(y: 0): set text(weight: "bold")

// --- Citations : bloc gris avec filet gauche ---
#show quote: it => block(
  fill: luma(248),
  inset: 8pt,
  radius: 2pt,
  width: 100%,
  it,
)
