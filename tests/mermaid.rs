//! Mermaid diagrams: what is drawn, the settings, and hostile sources.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use clap::Parser as _;
use md2pdf::compile::compile_doc;
use md2pdf::{prepare, Args};
use typst::layout::{Frame, FrameItem};
use typst::visualize::ImageKind;

/// Document once laid out.
struct Output {
    /// Width and height of the images, and of their pages, in points.
    images: Vec<([f64; 2], [f64; 2])>,
    /// SVG of the images.
    svg: Vec<String>,
    /// Text outside the images.
    text: String,
    warnings: Vec<String>,
    source: String,
}

fn render_in(dir: &Path, md: &str, options: &[&str]) -> Result<Output, String> {
    let input = dir.join("doc.md");
    fs::write(&input, md).unwrap();
    let args = ["md2pdf", input.to_str().unwrap()];
    let args = Args::parse_from(args.iter().chain(options));
    let doc = prepare(&args).map_err(|e| format!("{e:#}"))?;
    let pages = compile_doc(&doc.source, &doc.access, &doc.template)
        .unwrap_or_else(|e| panic!("{e:#}\n{}", doc.source));
    let mut output = Output {
        images: Vec::new(),
        svg: Vec::new(),
        text: String::new(),
        warnings: doc.warnings,
        source: doc.source,
    };
    for page in pages.pages() {
        let size = page.frame.size();
        walk(&page.frame, [size.x.to_pt(), size.y.to_pt()], &mut output);
    }
    Ok(output)
}

fn walk(frame: &Frame, page: [f64; 2], out: &mut Output) {
    for (_, item) in frame.items() {
        match item {
            FrameItem::Group(group) => walk(&group.frame, page, out),
            FrameItem::Text(text) => out.text.push_str(&text.text),
            FrameItem::Image(image, size, _) => {
                out.images.push(([size.x.to_pt(), size.y.to_pt()], page));
                if let ImageKind::Svg(svg) = image.kind() {
                    let svg = String::from_utf8(svg.data().to_vec()).unwrap();
                    out.svg.push(svg);
                }
            }
            _ => {}
        }
    }
}

fn render(md: &str) -> Output {
    let dir = tempfile::tempdir().unwrap();
    render_in(dir.path(), md, &[]).unwrap_or_else(|e| panic!("{md}: {e}"))
}

fn block(source: &str) -> String {
    format!("```mermaid\n{source}\n```\n")
}

/// Diagram alone in a document, drawn without any warning.
fn draw(source: &str) -> String {
    let mut output = render(&block(source));
    assert_eq!(output.warnings, [""; 0], "{source}");
    assert_eq!(output.images.len(), 1, "{source}");
    output.svg.remove(0)
}

/// Diagram shown as code. Returns the warning.
fn refused(source: &str) -> String {
    let mut output = render(&block(source));
    assert!(output.images.is_empty(), "{source}");
    assert_eq!(output.warnings.len(), 1, "{source}: {:?}", output.warnings);
    output.warnings.remove(0)
}

#[test]
fn all_the_kinds_are_drawn() {
    let kinds = [
        ("flowchart LR\nA[One] --> B{Two}\nsubgraph S\nB --> C((Three))\nend\nclassDef x fill:#f00\nclass C x", "Three"),
        ("sequenceDiagram\nactor A\nparticipant B\nA->>+B: Hi\nloop Often\nB-->>-A: Yes\nend\nNote over A,B: Memo", "Memo"),
        ("sequenceDiagram\nbox Group\nparticipant A\nend\nA->>B: Hi", "Group"),
        ("classDiagram\nclass Animal {\n+String name\n+run() void\n}\nAnimal <|-- Dog : is", "Animal"),
        ("stateDiagram-v2\n[*] --> Idle\nstate Busy {\nHot --> Cold\n}\nIdle --> Busy : go", "Idle"),
        ("erDiagram\nCLIENT ||--o{ ORDER : places\nCLIENT {\nstring name PK\n}", "CLIENT"),
        ("gantt\ntitle Plan\ndateFormat YYYY-MM-DD\nsection Work\nStudy :a, 2026-01-05, 10d", "Study"),
        ("pie title Budget\n\"Tests\" : 25\n\"Code\" : 75", "Budget"),
        ("gitGraph\ncommit id: \"feat\"\nbranch dev\ncommit\ncheckout main\nmerge dev", "feat"),
        ("mindmap\nroot((Root))\n  Leaf<br/>two", "Leaf"),
        ("timeline\ntitle Story\n2024 : Idea\n2025 : Release", "Idea"),
        ("journey\ntitle Day\nsection Morning\nTea: 5: Me", "Tea"),
        ("quadrantChart\nx-axis Low --> High\nPoint: [0.3, 0.6]", "Point"),
        ("C4Context\nPerson(a, \"Buyer\")\nSystem(b, \"Shop\")\nRel(a, b, \"Uses\")", "Buyer"),
        ("architecture-beta\ngroup g(cloud)[Api]\nservice d(database)[Data] in g", "Data"),
        ("xychart-beta\nx-axis [jan, feb]\nbar [20, 45]", "jan"),
        ("block-beta\ncolumns 2\na[\"Front\"] b", "Front"),
    ];
    for (source, text) in kinds {
        assert!(draw(source).contains(text), "{source}");
    }
    for direction in ["TB", "TD", "BT", "LR", "RL"] {
        draw(&format!("graph {direction}\nA --> B"));
    }
}

#[test]
fn labels_with_html_stay_readable() {
    let svg = draw("flowchart TD\nA[\"One<br/>two <b>bold</b> <span style='x'>x</span>\"] --> B[fa:fa-car Car]");
    for text in [">One<", ">Car<"] {
        assert!(svg.contains(text), "{text}: {svg}");
    }
    for text in ["&lt;b", "span style", "fa:fa"] {
        assert!(!svg.contains(text), "{text}: {svg}");
    }
}

/// Some titles and labels with a `<` come out of the drawing escaped twice.
#[test]
fn signs_of_the_texts_are_not_shown_as_entities() {
    for source in [
        "pie title R&D < 5 > 3\n\"a\" : 1",
        "gantt\ntitle R&D < 5 > 3\ndateFormat YYYY-MM-DD\nsection S\nA : 2026-01-05, 10d",
        "quadrantChart\ntitle R&D < 5 > 3\nx-axis Low --> High\nP: [0.3, 0.6]",
        "xychart-beta\ntitle \"R&D < 5 > 3\"\nx-axis [a, b]\nbar [1, 2]",
        "sankey-beta\nR&D < 5 > 3,b,10",
        "sequenceDiagram\nA->>B: R&D < 5 > 3",
    ] {
        let svg = draw(source);
        assert!(!svg.contains("&amp;amp;"), "{source}: {svg}");
        assert!(!svg.contains("&amp;lt;"), "{source}: {svg}");
        assert!(svg.contains("R&amp;D &lt; 5"), "{source}: {svg}");
    }
}

/// Only the header and the directives choose a theme.
#[test]
fn a_label_does_not_choose_the_theme() {
    let label = render(&block("flowchart LR\nA{theme: dark}"));
    let dark = "rgb(\"#1f2020\")";
    assert!(!label.source.contains(dark), "{}", label.source);
    for source in [
        "%%{init: {'theme': 'dark'}}%%\nflowchart LR\nA",
        "%%{init: {\n'theme': 'dark'\n}}%%\nflowchart LR\nA",
        "flowchart LR\n%%{init: {'theme': 'dark'}}%%\nA",
        "---\nconfig:\n  theme: dark\n---\nflowchart LR\nA",
    ] {
        assert!(render(&block(source)).source.contains(dark), "{source}");
    }
}

#[test]
fn common_configurations_are_accepted() {
    for source in [
        "%%{init: {'theme': 'forest', 'flowchart': {'htmlLabels': true, 'curve': 'step'}}}%%\ngraph LR\nA[\"x<br/>y\"] --> B",
        "---\ntitle: Title\nconfig:\n  look: handDrawn\n  layout: elk\n---\nflowchart LR\nA --> B",
        "%%{init: {'themeCSS': '.node {fill: red}', 'fontFamily': 'Comic'}}%%\nflowchart LR\nA --> B",
        "flowchart-elk LR\nA --> B",
        "\n%% comment\nflowchart LR\r\nA --> B",
    ] {
        draw(source);
    }
    // The colors of a theme replace those of the document.
    let forest = draw("%%{init: {'theme': 'forest'}}%%\ngraph LR\nA --> B").to_lowercase();
    assert!(forest.contains("#cde498"), "{forest}");
}

#[test]
fn a_diagram_has_a_caption_and_a_description() {
    let output = render(&format!(
        "Figure: The *whole* flow\n\n{}",
        block("graph LR\nA --> B")
    ));
    assert!(output.text.contains("Figure\u{a0}1"), "{}", output.text);
    assert!(output.text.contains("whole"), "{}", output.text);
    assert!(output.source.contains("Mermaid diagram: graph"));
    let source = "graph LR\naccTitle: Say \"hi\"\naccDescr: From A to B\nA --> B";
    let output = render(&block(source));
    let alt = "\"Say \\\"hi\\\". From A to B\"";
    assert!(output.source.contains(alt), "{}", output.source);
}

#[test]
fn a_wrong_diagram_is_shown_as_code_with_its_line() {
    let md = format!(
        "Text\n\nFigure: Plan\n\n{}\nEnd",
        block("graph LR\nA[[[ --")
    );
    let output = render(&md);
    assert!(output.images.is_empty());
    assert!(output.text.contains("graph LR"), "{}", output.text);
    assert!(output.text.contains("Plan"), "{}", output.text);
    assert!(output.text.contains("End"), "{}", output.text);
    let [warning] = &output.warnings[..] else {
        panic!("{:?}", output.warnings);
    };
    assert!(
        warning.contains("5: Mermaid diagram shown as code: "),
        "{warning}"
    );
    assert!(refused("nonsense\nA --> B").contains("No Mermaid diagram"));
    assert!(refused("").contains("shown as code"));
    assert!(refused("flowchart LR").contains("empty"));
}

#[test]
fn settings_change_the_look() {
    let with = |settings: &str| {
        render(&format!(
            "---\n{settings}\n---\n\n{}",
            block("graph LR\nA[One] --> B")
        ))
    };
    let base = with("lang: en");
    let width = base.images[0].0[0];
    assert!(base.svg[0].contains("IBM Plex Sans"));

    let off = with("mermaid: false");
    assert!(off.images.is_empty() && off.warnings.is_empty());
    assert!(off.text.contains("graph LR"));

    // The text of the diagrams follows the one of the document.
    let small = with("font-size: 5.5pt").images[0].0[0];
    assert!((width / small - 2.0).abs() < 0.01, "{small} {width}");
    let fixed = with("mermaid: { font-size: 4.95pt }").images[0].0[0];
    assert!((width / fixed - 2.0).abs() < 0.01, "{fixed} {width}");
    assert!((with("mermaid: { width: 5cm }").images[0].0[0] - 141.73).abs() < 0.1);
    let half = with("mermaid: { width: 50% }").images[0].0[0];
    assert!((half - 240.9).abs() < 1.0, "{half}");
    // Never wider than the page.
    let page = with("mermaid: { width: 90cm }").images[0].0[0];
    assert!((page - 481.9).abs() < 1.0, "{page}");

    let red = with("color: \"#ff0000\"");
    assert!(
        red.svg[0].to_lowercase().contains("#ffe6e6"),
        "{}",
        red.svg[0]
    );
    let green = with("color: \"#ff0000\"\nmermaid: { color: \"#00ff00\" }");
    assert!(green.svg[0].to_lowercase().contains("#e6ffe6"));
    let font = with("font: Libertinus Serif");
    assert!(font.svg[0].contains("'Libertinus Serif'"));
    let theme = with("color: \"#ff0000\"\nmermaid: { theme: neutral, background: \"#123456\" }");
    assert!(!theme.svg[0].to_lowercase().contains("#ffe6e6"));
    assert!(theme.source.contains("rgb(\"#123456\")"));
    assert_eq!(theme.warnings, [""; 0]);
    let wrong = with("mermaid: { theme: nice }");
    assert_eq!(wrong.images.len(), 1);
    assert_eq!(wrong.warnings.len(), 1, "{:?}", wrong.warnings);
    assert!(wrong.warnings[0].contains("unknown mermaid theme: nice"));
}

#[test]
fn a_diagram_never_leaves_the_page() {
    let chain = |direction: &str, count: usize| {
        let links: String = (0..count)
            .map(|i| format!("n{i} --> n{}\n", i + 1))
            .collect();
        block(&format!("graph {direction}\n{links}"))
    };
    for template in ["default", "report"] {
        let dir = tempfile::tempdir().unwrap();
        let options = ["--template", template];
        let show = |md: &str| render_in(dir.path(), md, &options).unwrap();
        for md in [
            chain("TD", 40),
            chain("LR", 40),
            format!("Figure: x\n\n{}", chain("TD", 40)),
            format!("- item\n\n  {}", chain("LR", 9).replace('\n', "\n  ")),
        ] {
            let output = show(&md);
            let ([width, height], page) = output.images[0];
            assert!(width < page[0] - 70.0, "{width} {page:?}");
            assert!(height < page[1] - 70.0, "{height} {page:?}");
        }
        // Only a wide diagram needs a landscape page.
        let turned = |md: &str| {
            let (_, page) = show(md).images[0];
            page[0] > page[1]
        };
        assert!(turned(&chain("LR", 9)));
        assert!(!turned(&chain("LR", 2)));
        assert!(!turned(&chain("TD", 9)));
        let off = format!("---\nauto-landscape: false\n---\n\n{}", chain("LR", 9));
        assert!(!turned(&off));
    }
}

#[test]
fn the_same_document_gives_the_same_source() {
    let md = [
        "gantt\ndateFormat YYYY-MM-DD\nsection A\nOne : 2020-01-01, 9999d\nTwo : 3d",
        "gitGraph\ncommit\ncommit\nbranch b\ncommit",
        "graph LR\nA --> B",
        "graph LR\nA --> B",
    ]
    .map(block)
    .join("\n");
    assert_eq!(render(&md).source, render(&md).source);
}

#[test]
fn a_diagram_reads_no_file_and_runs_no_code() {
    let dir = tempfile::tempdir().unwrap();
    let png = include_bytes!("fixtures/1x1.png");
    fs::write(dir.path().join("secret.png"), png).unwrap();
    for source in [
        "flowchart LR\nA@{ img: \"secret.png\", label: \"x\", w: 60, h: 60 } --> B",
        "flowchart LR\nA[\"<img src='secret.png'/> x\"] --> B",
        "flowchart LR\nA[\"#lt;image href='secret.png'/#gt;\"] --> B",
        "flowchart LR\nA --> B\nstyle A fill:url(secret.png)",
        "flowchart LR\nA --> B\nstyle A fill:red;font-family:x}</style><image href='secret.png'/>",
        "%%{init: {'themeCSS': '@import url(secret.png);'}}%%\nflowchart LR\nA --> B",
        "%%{init: {'themeVariables': {'primaryColor': 'url(secret.png)'}}}%%\ngraph LR\nA --> B",
        "%%{init: {'themeVariables': {'primaryColor': '\\\"/><image href=\\\"secret.png'}}}%%\ngraph LR\nA --> B",
        "%%{init: {'securityLevel': 'loose', 'secure': []}}%%\ngraph LR\nA[\"<script>x</script>\"] --> B",
        "flowchart LR\nA[\"#panic(1) $x$ `y` @a \\\\\"] --> B[\"\\\")\"]",
        "flowchart LR\nA --> B\nclick A \"javascript:alert(1)\"\nclick B href \"file:///etc/passwd\"",
        "sequenceDiagram\nA->>B: \");#panic(1)\nlink A: x @ javascript:alert(1)",
        "graph LR\naccTitle: \");#panic(1)\nA --> B",
        "graph LR\nA[\"\u{1}\u{202e}\u{ffff}\u{0}\"] --> B",
    ] {
        let md = format!("{}\nEnd", block(source));
        let output = render_in(dir.path(), &md, &[]).unwrap();
        assert!(output.text.contains("End"), "{source}");
        for svg in &output.svg {
            for element in ["<image", "<script", "<foreignObject", "javascript:", "file:"] {
                assert!(!svg.contains(element), "{source}: {svg}");
            }
        }
    }
    // The settings of a document can be hostile too.
    let md = format!(
        "---\nmermaid:\n  font: \"x'}}</style><image href='secret.png'/>\\\");#panic(1)\"\n---\n\n{}",
        block("mindmap\nroot\n  A<br/>b")
    );
    let output = render_in(dir.path(), &md, &[]).unwrap();
    assert_eq!(output.images.len(), 1);
    assert!(!output.svg[0].contains("<image"));
    for setting in [
        "width: \"1pt)#panic(1)\"",
        "font-size: \"1pt+1pt\"",
        "color: \"x\"",
    ] {
        let md = format!(
            "---\nmermaid:\n  {setting}\n---\n\n{}",
            block("graph LR\nA")
        );
        assert!(render_in(dir.path(), &md, &[]).is_err(), "{setting}");
    }
}

#[test]
fn huge_or_deep_diagrams_are_refused() {
    // Each level has its own number.
    let nested = |open: &str, inside: &str, close: &str, count: usize| {
        let opened: String = (0..count)
            .map(|i| open.replace('?', &i.to_string()))
            .collect();
        opened + inside + &close.repeat(count)
    };
    let links = |count: usize| -> String {
        (0..count)
            .map(|i| format!("A{i} --> A{}\n", (i * 7) % 300))
            .collect()
    };
    let group: Vec<String> = (0..3000).map(|i| format!("a{i}")).collect();
    let group = group.join(" & ");
    for source in [
        format!(
            "graph LR\n{}",
            nested("subgraph s?\n", "A --> B\n", "end\n", 900)
        ),
        format!(
            "stateDiagram-v2\n{}",
            nested("state s? {\n", "a --> b\n", "}\n", 900)
        ),
        format!(
            "sequenceDiagram\n{}",
            nested("loop x\n", "A->>B: x\n", "end\n", 900)
        ),
        format!(
            "%%{{init: {}}}%%\ngraph LR\nA --> B",
            nested("{\"a\":", "1", "}", 9000)
        ),
        format!(
            "---\nconfig: {}\n---\ngraph LR\nA --> B",
            nested("[", "", "]", 9000)
        ),
        format!("graph LR\n{}", links(900)),
        format!("graph LR\n{group} --> {group}"),
        format!("graph LR\nA[\"{}\"]", "w".repeat(200_000)),
        "packet-beta\n0-999999999: \"x\"".to_string(),
        "block-beta\ncolumns 100000000\na:99999999 b".to_string(),
    ] {
        let start = Instant::now();
        let warning = refused(&source);
        let name: String = source.chars().take(40).collect();
        assert!(start.elapsed() < Duration::from_secs(60), "{name}");
        assert!(warning.len() < 400, "{name}: {warning}");
    }
}
