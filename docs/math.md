# Formulas

Formulas are written in LaTeX, as on GitHub.

- [In the text and on their own line](#in-the-text-and-on-their-own-line)
- [What is a formula and what is a price](#what-is-a-formula-and-what-is-a-price)
- [What can be written](#what-can-be-written)
- [Settings](#settings)
- [Wrong formulas](#wrong-formulas)
- [Limits](#limits)

## In the text and on their own line

````markdown
Einstein wrote $E = mc^2$.

$$\int_0^\infty e^{-x^2}\,dx = \frac{\sqrt{\pi}}{2}$$

```math
\begin{align}
(a+b)^2 &= (a+b)(a+b) \\
        &= a^2 + 2ab + b^2
\end{align}
```
````

Formulas also work in headings, tables, lists, quotes, footnotes, definitions and links.
In a heading or a link, `$$...$$` stays on the line.

Markdown reads the text around `$$` first: a line of the formula that starts with `+ `,
`- ` or `> ` opens a list or a quote, and an empty line ends the formula. A
```` ```math ```` block has no such problem, and is the best choice for several lines.

In a table, a `|` is written `\|`, or `\vert`. Inside a block of HTML, a formula needs an
empty line before and after it, as the rest of Markdown.

## What is a formula and what is a price

The opening `$` has no space after it, and the closing one has no space before it and no
digit after it. `$5 and $10`, `$5-$10`, `$10, US$ 5` and `$HOME/$USER` are text.

When a text still becomes a formula, write `\$`. To turn all the formulas off:

```yaml
math: false
```

## What can be written

- Fractions, roots, binomials, powers and indices, sums, integrals, limits.
- Greek letters, operators, relations, arrows, sets, delimiters with `\left` and `\right`
  or `\big` to `\Bigg`.
- Letters: `\mathbb`, `\mathcal`, `\mathfrak`, `\mathbf`, `\mathrm`, `\boldsymbol`...
- Accents, `\overline`, `\underbrace`, `\overset`, `\xrightarrow`, `\cancel`, `\boxed`.
- Text: `\text{if } x > 0`, `\operatorname{rank}`.
- Colors: `\color{red}`, `\textcolor{#1f5fa8}{x}`, `\colorbox{yellow}{x}`.
- Environments: `matrix`, `pmatrix`, `bmatrix`, `vmatrix`, `cases`, `array`, `align`,
  `aligned`, `gather`, `split`, `equation` and the forms with `*`.
- `\tag{2a}`, in place of the number of a formula on its own line.

The full list of commands is in
[commands.txt](../templates/math/commands.txt).

## Settings

```yaml
math:
  numbering: "(1)"
  align: left
  size: 1.1em
  color: "#1f5fa8"
  font: STIX Two Math
```

| Setting | Default | |
|---|---|---|
| `numbering` | `false` | Numbers of the formulas on their own line: `true` for `(1)`, or a pattern such as `"[1]"`. A formula with a `\tag` is not counted. |
| `align` | `center` | Place of the formulas on their own line. |
| `size` | the one of the text | |
| `color` | the one of the text | |
| `font` | New Computer Modern Math | A font made for formulas, installed on the computer or in the fonts of the template. New Computer Modern Math is used for what it does not have. |

## Wrong formulas

A formula that cannot be read gives a warning with its line, and the PDF shows its source
as code:

```
line 12: formula shown as written: unknown command \foo
```

A formula keeps its LaTeX source as alternative text, for screen readers.

## Limits

- No `\newcommand` or other definition, no `\ref` or `\label` to a formula, no package.
- A formula that is wider than the page is not broken: use `aligned` or `split`.
- In an `array`, the lines at the outer edges are not drawn.
- A formula has at most 10,000 bytes and 24 levels, 3 boxes (`\boxed`, `\phantom`,
  `\colorbox`...) inside each other, and 6 braces or binomials inside each other. Braces
  and environments count as levels.
- A formula never runs code and never reads a file.
