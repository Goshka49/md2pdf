---
author: Camille Example
numbering: "1.1"
toc: true
math: { numbering: "(1)" }
figures: { list: true, tables-list: true }
---

# Technical document

## Formulas

The formula $E = mc^2$ stands in the text, and a price such as $5 or $10 stays a price.

<a id="gauss"></a>

$$
\int_{-\infty}^{+\infty} e^{-x^2}\,dx = \sqrt{\pi}
$$

## Diagrams

<a id="order"></a>

Figure: The path of an order

```mermaid
flowchart LR
  A[Order] --> B{In stock?}
  B -->|yes| C[Delivery]
  B -->|no| D[(Supplier)]
  D --> C
```

## References

[](#gauss), [](#order), [](#sales) and [](#diagrams) are numbered automatically. A link
can also have its own words, as in [see table #](#sales).

<a id="sales"></a>

Table: Sales by region

| Region | Sales | Growth        |
|--------|------:|:-------------:|
| North  |    12 | $\frac{1}{4}$ |
| South  |    14 | $-2\,\%$      |
