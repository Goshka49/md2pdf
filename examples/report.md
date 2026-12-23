---
template: report
organization: Example Ltd
contact: Example Ltd | 1 Example Street, London | contact@example.com
confidential: |
    Confidentiality level C2 - Restricted

    Do not share this document outside the company.
author: Camille Example
date: 2026-12-23
reference: REF-0012
recipients:
    - { name: Alex Example, company: Example Ltd, role: [approver, recipient] }
revisions:
    - { version: 1.10, description: Creation, author: C. Example, date: 2026-12-23, approval: OK }
---

# Demonstration platform audit

## Introduction

The title on the cover is the one of the document. Confidentiality and
recipients come from the header. See also the [findings](#findings).

1. Collect the configuration:

   ```bash
   systemctl list-units --state=failed   # failed services
   ```

2. Compare it with the reference.

<!-- page-break -->

## Findings

Table: Result of the checks

| Check        | Status | Comment                        |
|:-------------|:------:|:-------------------------------|
| **Firewall** | OK     | Rules are up to date           |
| **Backups**  | KO     | Last test<br>was six months ago |

<!-- landscape -->

## Forced landscape page

Everything between the two markers is in landscape, even plain text.

<!-- /landscape -->

## Conclusion

> The document returns to portrait.
