# Rapport d'installation

Document de démonstration de la conversion **Markdown → PDF** avec `md2pdf`.

## Contexte

Ce montage montre les fonctionnalités principales : titres, listes, citation,
tableaux, blocs de code, notes de bas de page et séparateurs.

- Listes à puces avec **gras** et *italique*.
- Liste ordonnée :
  1. Premier élément
  2. Second élément

> Une citation de démonstration, avec du *italique* et du **gras**.

## Tableau large

Le tableau ci-dessous a trop de colonnes pour une page portrait : il déclenche
le passage en **paysage** automatique, puis le retour au portrait.

| Identifiant | Responsable | Vulnérabilité | Classification | Remédiation | Disponibilité | Confidentialité | Commentaires |
| --- | --- | --- | --- | --- | --- | --- | --- |
| SRV-001 | Exploitation | Critique | Interne | Planifiée | Élevée | Moyenne | Aucun |

Une cellule contenant une longue phrase revient simplement à la ligne.

## Code

Le bloc ci-dessous contient une ligne très longue pour démontrer le même
comportement en paysage pour les blocs de code.

```bash
# Ligne volontairement très longue : elle dépasse la largeur de la page et
# place le bloc de code en paysage.
printf '%s\n' "une ligne de sortie encore plus longue pour montrer le comportement du bloc de code en paysage"
```

## Note de bas de page

Un paragraphe avec une note de bas de page.[^demo]

[^demo]: La note de bas de page de démonstration.

---

## Conclusion

Le document se termine ici. La pagination est gérée par Typst : aucun
paragraphe n'est coupé au milieu, et les blocs larges passent en paysage.
