---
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
    - { nom: Alex Exemple, entreprise: Société Exemple, role: [validation, destinataire] }
evolutions:
    - { version: 1.10, nature: Création, redacteur: C. Exemple, date: 23/12/2026, visa: OK }
---

# Audit de la plateforme de démonstration

## Introduction

Le titre de la page de garde est celui du document ; la confidentialité et les
destinataires viennent de l'en-tête. Voir aussi les [constats](#constats).

1. Relever la configuration :

   ```bash
   systemctl list-units --state=failed   # services en échec
   ```

2. Comparer avec la référence.

<!-- saut-de-page -->

## Constats

| Contrôle        | État | Remarque                        |
|:----------------|:----:|:--------------------------------|
| **Pare-feu**    | OK   | Règles à jour                   |
| **Sauvegardes** | KO   | Dernier test<br>il y a six mois |

<!-- paysage -->

## Page forcée en paysage

Tout le contenu entre les deux repères est en paysage, même du texte simple.

<!-- /paysage -->

## Conclusion

> Le document reprend en portrait.
