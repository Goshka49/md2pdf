---
title: Audit de la plateforme de démonstration
template: rapport
organisation: Société Exemple
coordonnees: Société Exemple | 1 rue de la Paix, 75000 Paris | contact@example.com
confidential: |
    Niveau de confidentialité C2 - Diffusion Restreinte

    La diffusion externe de ce document est restreinte.
author: Camille Exemple
date: 23/12/2026
reference: REF-0012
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
      redacteur: C. Exemple
      date: 23/12/2026
      visa: OK
---

## Introduction

Le titre, la confidentialité et les destinataires viennent des métadonnées
placées en tête du fichier. Voir aussi les [constats](#constats).

1. Relever la configuration :

   ```bash
   systemctl list-units --state=failed   # services en échec
   ```

2. Comparer avec la référence.

## Constats {.pb}

| Contrôle        | État | Remarque                        |
|:----------------|:----:|:--------------------------------|
| **Pare-feu**    | OK   | Règles à jour                   |
| **Sauvegardes** | KO   | Dernier test<br>il y a six mois |

::: landscape

## Page forcée en paysage

Tout le contenu du bloc est en paysage, même du texte simple.

:::

## Conclusion

> Le document reprend en portrait.
