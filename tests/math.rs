//! LaTeX formulas, from the Markdown to the pages.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use clap::Parser as _;
use md2pdf::compile::compile_doc;
use md2pdf::{prepare, run, Args};
use typst::layout::{Frame, FrameItem};

struct Output {
    text: String,
    warnings: Vec<String>,
    source: String,
}

impl Output {
    fn formulas(&self) -> usize {
        self.source.matches("#md2pdf-math(").count()
    }

    fn displayed(&self) -> usize {
        self.source.matches("#md2pdf-math(block: true").count()
    }
}

/// The document as laid out, with the options of a command line. A warning of
/// Typst is one of the result.
fn render_with(md: &str, options: &[&str]) -> Output {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("doc.md");
    fs::write(&input, md).unwrap();
    let options = options.iter().map(Path::new);
    let args = Args::parse_from([Path::new("md2pdf"), &input].into_iter().chain(options));
    let doc = prepare(&args).unwrap_or_else(|e| panic!("{md}: {e:#}"));
    let pages = compile_doc(&doc.source, &doc.access, &doc.template)
        .unwrap_or_else(|e| panic!("{md}: {e:#}"));
    let mut text = String::new();
    for page in pages.pages() {
        frame_text(&page.frame, &mut text);
    }
    Output {
        text,
        warnings: doc.warnings,
        source: doc.source,
    }
}

fn render(md: &str) -> Output {
    render_with(md, &[])
}

fn frame_text(frame: &Frame, out: &mut String) {
    for (_, item) in frame.items() {
        match item {
            FrameItem::Group(group) => frame_text(&group.frame, out),
            FrameItem::Text(text) => out.push_str(&text.text),
            _ => {}
        }
    }
}

/// Every one of these is a formula, without a warning.
fn assert_formulas(formulas: &[&str]) {
    for template in ["default", "report"] {
        let mut md = String::new();
        for latex in formulas {
            write!(md, "a ${latex}$ b\n\n$$\n{latex}\n$$\n\n").unwrap();
        }
        let out = render_with(&md, &["--template", template]);
        assert_eq!(out.warnings, [""; 0]);
        assert_eq!(out.formulas(), 2 * formulas.len());
        assert_eq!(out.displayed(), formulas.len());
    }
}

#[test]
fn usual_formulas() {
    assert_formulas(&[
        r"E = mc^2",
        r"\frac{a}{b} + \dfrac12 - \tfrac{1}{2} \cdot \cfrac{1}{1+\cfrac{1}{x}}",
        r"\sum_{i=1}^{n} i = \frac{n(n+1)}{2}, \prod\limits_{k} a_k",
        r"\int_0^\infty e^{-x^2}\,dx, \iint, \oint_C \mathbf{F}\cdot d\mathbf{r}",
        r"\begin{pmatrix} 1 & 2 \\ 3 & 4 \end{pmatrix} \begin{bmatrix} a \\ b \end{bmatrix}",
        r"\begin{vmatrix} a & b \\ c & d \end{vmatrix}, \begin{Bmatrix} a & \cdots \\ \vdots & \ddots \end{Bmatrix}",
        r"\left[\begin{array}{cc|c} 1 & 0 & 5 \\ \hline 0 & 1 & 6 \end{array}\right]",
        r"|x| = \begin{cases} x & \text{if } x \ge 0 \\ -x & \text{otherwise} \end{cases}",
        r"\alpha \beta \gamma \Gamma \Delta \Omega \varepsilon \varphi",
        r"\hat{x} \bar y \vec v \dot{x} \ddot x \tilde{n} \overline{AB} \widehat{ABC}",
        r"\mathbb{R} \mathcal{L} \mathfrak{g} \mathrm{d}x \mathsf{A} \mathtt{x} \mathbf x \boldsymbol\beta",
        r"\left( \frac{a}{b} \right)^2 \left\{ x \mid y \right\} \left. \frac{dy}{dx} \right|_{x=0}",
        r"\underbrace{a + b}_{n} \overbrace{c + d}^{m} \underset{x}{y} \overset{x}{y} \stackrel{?}{=}",
        r"A \xrightarrow{f} B \to C \Rightarrow D \iff E \mapsto F \hookrightarrow G \xleftarrow[a]{b}",
        r"A \cup B \cap C \setminus D \subseteq E \in \emptyset \forall x \exists y \notin Z",
        r"\sin x \cos^2 y \ln z \lim_{x \to 0} f \max_i a_i \operatorname{rank}(A) \operatorname*{arg\,max}_x",
        r"9.81\ \mathrm{m}\,\mathrm{s}^{-2} \approx 10~\text{m/s}^2, 25\,^\circ\mathrm{C}, 50\,\%, \$3",
        r"\binom{n}{k} = {n \choose k}, a \bmod b, a \pmod{n}",
        r"\color{red} x + \textcolor{#00aa00}{y} \colorbox{yellow}{z} \boxed{E}",
        r"f'(x) + g''(x)^2 + \sqrt{x} + \sqrt[3]{x} + n!",
        r"a \neq b \not= c \leq d \geq e \ll f \equiv g \sim h \propto i",
        r"\langle \psi | \phi \rangle \quad \lVert x \rVert \lfloor x \rfloor \lceil y \rceil",
        r"\Bigl( \bigl[ x \bigr] \Bigr) \Big| \big/",
        r"x % a note",
        r"\text{été, naïve, 漢} + é",
        r"\mathbb{E}[X] = \sum_x x\,P(X = x) \qquad \cancel{x} \phantom{x}",
        r"\substack{i < n \\ j < m} \sum_{\substack{i < n \\ j < m}}",
    ]);
}

/// A delimiter can be alone in the argument of a command.
#[test]
fn delimiters_of_any_size() {
    let mut formulas = Vec::new();
    for (left, right) in [
        ("lceil", "rceil"),
        ("lfloor", "rfloor"),
        ("lgroup", "rgroup"),
        ("lBrace", "rBrace"),
        ("llcorner", "lrcorner"),
        ("ulcorner", "urcorner"),
        ("langle", "rangle"),
        ("lbrace", "rbrace"),
    ] {
        formulas.push(format!(r"\bigl\{left} x \bigr\{right}"));
        formulas.push(format!(r"\left\{left} x \right."));
        formulas.push(format!(r"\left\{left} \frac{{a}}{{b}} \right\{right}"));
        formulas.push(format!(r"[\{left} x) \frac{{\{left}}}{{2}}"));
    }
    let formulas: Vec<&str> = formulas.iter().map(String::as_str).collect();
    assert_formulas(&formulas);
}

#[test]
fn symbols_are_those_of_latex() {
    for (latex, shown) in [
        (r"\bigstar", "★"),
        (r"\star", "⋆"),
        (r"\amalg", "⨿"),
        (r"\coprod", "∐"),
        (r"\preceq", "⪯"),
        (r"\preccurlyeq", "≼"),
        (r"\succeq", "⪰"),
        (r"\succcurlyeq", "≽"),
        (r"\operatorname{lim\,sup}", "limsup"),
        (r"\operatorname*{lim\,sup}", "limsup"),
    ] {
        let out = render(&format!("${latex}$"));
        assert_eq!(out.warnings, [""; 0], "{latex}");
        assert!(out.text.contains(shown), "{latex}: {}", out.text);
    }
}

/// `[t]` is the place of the lines beside the text, which has no use here.
#[test]
fn the_position_of_an_environment_is_not_shown() {
    for start in [
        "{aligned}[t]",
        "{gathered}[b]",
        "{alignedat}[c]{2}",
        "{array}[t]{l}",
    ] {
        let name = &start[..=start.find('}').unwrap()];
        for around in ["", "x = "] {
            let out = render(&format!(r"$${around}\begin{start}a\\b\end{name}$$"));
            assert_eq!(out.warnings, [""; 0], "{start}");
            assert!(!out.text.contains('['), "{start}: {}", out.text);
        }
    }
    let out = render(r"$$\begin{aligned}[a, b]\end{aligned}$$");
    assert!(out.text.contains('['), "{}", out.text);
}

#[test]
fn environments_of_lines() {
    for (environment, columns) in [
        ("align", ""),
        ("align*", ""),
        ("aligned", ""),
        ("gather", ""),
        ("equation", ""),
        ("split", ""),
        ("alignat", "{2}"),
    ] {
        let md = format!(
            "```math\n\\begin{{{environment}}}{columns}\na &= b \\\\[4pt]\n &= c\n\\end{{{environment}}}\n```\n"
        );
        let out = render(&md);
        assert_eq!(out.warnings, [""; 0], "{environment}");
        assert_eq!(out.displayed(), 1, "{environment}");
    }
}

/// The list of the commands agrees with Typst.
#[test]
fn every_command_is_laid_out() {
    let list = include_str!("../templates/math/commands.txt");
    let mut md = String::new();
    let mut count = 0;
    for line in list.lines() {
        let mut words = line.split(' ');
        let (Some(kind), Some(name)) = (words.next(), words.next()) else {
            continue;
        };
        let latex = match kind {
            "//" => continue,
            "sym" | "space" | "skip" => format!("a \\{name} b"),
            "2" => format!("\\{name}{{a}}{{b}}"),
            "arrow" => format!("\\{name}[a]{{b}}"),
            "infix" => format!("{{a \\{name} b}}"),
            "rest" | "size" => format!("{{\\{name} a}}"),
            "before" => format!("\\sum\\{name}_a"),
            "1" | "text" => format!("\\{name}{{a}}"),
            _ => panic!("{line}"),
        };
        write!(md, "${latex}$\n\n").unwrap();
        count += 1;
    }
    let out = render(&md);
    assert_eq!(out.warnings, [""; 0]);
    assert_eq!(out.formulas(), count);
    assert!(count > 800, "{count}");
}

#[test]
fn formulas_everywhere() {
    let out = render(
        "---\ntoc: true\n---\n\
         # The $x_1$ law\n\n**bold $x_2$** and *$x_3$* [link $x_4$](https://a.example)\n\n\
         | a $x_5$ | b |\n|---|---|\n| $x_6$ | $\\|x\\|$ |\n\n\
         > quote $x_7$\n>\n> $$x_8$$\n\n- item\n\n  $$\n  x_9\n  $$\n\n\
         Term $y_1$\n: Definition $y_2$\n\nnote[^1]\n\n[^1]: Note $y_3$\n\n\
         <div>\n\nhtml $y_4$\n\n</div>\n\n1. $$y_5$$ end",
    );
    assert_eq!(out.warnings, [""; 0]);
    assert_eq!(out.formulas(), 15, "{}", out.source);
    assert_eq!(out.displayed(), 3, "{}", out.source);
    assert!(!out.text.contains('$'), "{}", out.text);
}

/// Text that has `$` and no formula.
#[test]
fn prices_stay_text() {
    for text in [
        "costs $5 and $10",
        "costs $5-$10 a day",
        "from $5 to $10, or US$ 5",
        "$10, US$ 5",
        "5$/day and 10$/week",
        "$5",
        "$ 5 and 6 $",
        "$HOME/$USER",
        "a $5/$10 b $x",
    ] {
        for md in [
            text.to_string(),
            format!("# {text}"),
            format!("| {text} |\n|---|\n| {text} |"),
            format!("[{text}](https://a.example)"),
            format!("a[^1]\n\n[^1]: {text}"),
            format!("{text}\n: {text}"),
        ] {
            let out = render(&md);
            assert_eq!(out.formulas(), 0, "{md}\n{}", out.source);
            assert_eq!(out.warnings, [""; 0], "{md}");
            let shown = |s: &str| s.replace([' ', '\u{a0}', '\n'], "");
            assert!(
                shown(&out.text).contains(&shown(text)),
                "{md}: {}",
                out.text
            );
        }
    }
    let out = render(r"\$x\$ and `$x$` and $5$ and $n$-th, $2x$ of $10$.");
    assert_eq!(out.formulas(), 4, "{}", out.source);
    assert!(out.text.contains("$x$"), "{}", out.text);
}

#[test]
fn a_wrong_formula_is_shown_with_a_warning() {
    let out = render(
        "first\n\na $\\foo{x}$ b\n\n$$\n\\begin{cases}\na\n$$\n\n```math\n\\frac{1}\n```\n\nend",
    );
    assert_eq!(out.formulas(), 0);
    assert_eq!(out.warnings.len(), 3, "{:?}", out.warnings);
    for (warning, (line, why)) in out.warnings.iter().zip([
        (3, r"unknown command \foo"),
        (5, r"\begin{cases} without its \end{cases}"),
        (10, r"\frac without its argument"),
    ]) {
        assert!(warning.starts_with(&format!("line {line}: ")), "{warning}");
        assert!(warning.ends_with(why), "{warning}");
    }
    for shown in [r"\foo{x}", r"\begin{cases}", r"\frac{1}", "end"] {
        assert!(out.text.contains(shown), "{shown}: {}", out.text);
    }
}

#[test]
fn an_empty_formula_is_text() {
    let out = render("a $$ $$ b\n\n```math\n```\n\nc");
    assert_eq!(out.formulas(), 0, "{}", out.source);
    assert_eq!(out.warnings, [""; 0]);
}

#[test]
fn formulas_can_be_turned_off() {
    let md = "a $x^2$ b\n\n$$y$$\n\n```math\nz^2\n```";
    let out = render(&format!("---\nmath: false\n---\n\n{md}"));
    assert_eq!(out.formulas(), 0);
    for shown in ["$x^2$", "$$y$$", "z^2"] {
        assert!(out.text.contains(shown), "{shown}: {}", out.text);
    }
}

#[test]
fn display_formulas_have_numbers_on_demand() {
    let md = "a $w$\n\n$$x$$\n\n$$y \\tag{A7}$$\n\n$$z$$";
    let out = render(md);
    assert!(out.text.contains("(A7)"), "{}", out.text);
    assert!(!out.text.contains("(1)"), "{}", out.text);
    let out = render(&format!("---\nmath:\n  numbering: (1)\n---\n\n{md}"));
    // A tag is not counted.
    for number in ["(1)", "(A7)", "(2)"] {
        assert_eq!(out.text.matches(number).count(), 1, "{}", out.text);
    }
    assert!(!out.text.contains("(3)"), "{}", out.text);
}

#[test]
fn look_of_the_formulas() {
    let md = "---\nmath:\n  font: Libertinus Math\n  size: 1.2em\n  color: \"#1f5fa8\"\n  \
              align: left\n  numbering: \"[1]\"\n---\n\n$$\\boxed{x}$$";
    let out = render(md);
    assert_eq!(out.displayed(), 1);
    assert!(out.text.contains("[1]"), "{}", out.text);
}

/// Screen readers read the source.
#[test]
fn a_formula_keeps_its_source() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("doc.md");
    fs::write(&input, "$$\\frac{a}{b} +\n\"c\"$$").unwrap();
    let args = Args::parse_from([Path::new("md2pdf"), &input]);
    let doc = prepare(&args).unwrap();
    assert!(
        doc.source.contains(r#", "\\frac{a}{b} + \"c\"");"#),
        "{}",
        doc.source
    );
    run(args).unwrap();
    assert!(dir.path().join("doc.pdf").exists());
}

/// Nested and long formulas neither stop Typst nor take a long time.
#[test]
fn deep_and_long_formulas() {
    let nested =
        |open: &str, close: &str, n: usize| format!("${}x{}$", open.repeat(n), close.repeat(n));
    let mut formulas = Vec::new();
    for (open, close) in [
        ("{", "}"),
        ("x^{", "}"),
        ("\\sqrt{", "}"),
        ("\\frac{1}{", "}"),
        ("\\binom{1}{", "}"),
        ("\\underbrace{", "}"),
        ("\\boxed{", "}"),
        ("\\phantom{", "}"),
        ("\\colorbox{red}{", "}"),
        ("\\text{$", "$}"),
        ("\\left(", "\\right)"),
        ("\\begin{pmatrix}", "\\end{pmatrix}"),
        ("\\begin{aligned}", "\\end{aligned}"),
        ("\\hat ", ""),
    ] {
        for n in [3, 6, 11, 23, 1000] {
            formulas.push(nested(open, close, n));
        }
    }
    formulas.push(format!("${}$", "x+".repeat(100_000)));
    formulas.push(format!("${}$", "\\begin{array}{c}".repeat(500)));
    let start = Instant::now();
    for before in ["", "> > > > > > ", "- - - - - - - - - - "] {
        let md: Vec<String> = formulas.iter().map(|f| format!("{before}{f}")).collect();
        let out = render(&md.join("\n\nx\n\n"));
        assert!(out.formulas() > 20, "{}", out.formulas());
        assert!(!out.warnings.is_empty());
    }
    let limit = Duration::from_secs(60);
    assert!(start.elapsed() < limit, "{:?}", start.elapsed());
}

#[test]
fn a_formula_runs_no_code() {
    for latex in [
        r"\iftypst #panic() \fi",
        r"\text{\iftypst #panic() \fi}",
        r##"#panic()"##,
        r##"\text{"#panic()}"##,
        r##"\operatorname{"); #panic("}"##,
        r##"\color{"#panic()} x"##,
        r##"\tag{"#panic()} x"##,
        r"\begin{array}{#panic()} x \end{array}",
        r"\newcommand{\a}{\a\a}\a",
        r"*/ #panic() /*",
        r"\input{doc.md}",
        r"\includegraphics{doc.md}",
        r##"\hspace{1em") #panic("}"##,
    ] {
        // Compiles: nothing of it is code.
        render(&format!("a ${latex}$ b\n\n$${latex}$$"));
    }
}
