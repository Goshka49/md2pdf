---
template: report
author: Camille Example
organization: ACME
date: 2026-12-23
toc: true
pdf-standard: [a-3a, ua-1]
attachments:
  file: sales.csv
  description: Sales by region
  relationship: data
bibliography: sources.bib
citation-style: apa
lists:
  bullets: ["•", "–"]
  numbering: "1.a)"
  color: "#1f5fa8"
---

# Company document

## To archive

This document follows PDF/A-3, for archiving, and PDF/UA, for accessibility. Without a
standard, the same Markdown gives an ordinary PDF.

> [!NOTE]
> The data of the table is attached to the PDF: open the panel of the attached files.

Table: Sales by region

| Region | Sales |
|--------|------:|
| North  |    12 |
| South  |    14 |

## Sources

Long lines are harder to read [@okafor2019, p. 45], and @moreau2021 come to the same
conclusion. The style guide says so too [@acme-guide].

## Lists

- The sign and the color come from the `lists` setting:
  - this is the second level;
  - it has its own sign.
- Numbers too:
  1. first step;
     1. with a detail;
     2. and another one;
  2. second step.
