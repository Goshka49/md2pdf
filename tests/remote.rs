//! Images of the web. No test uses the network: the answers of the servers are
//! given by a `FakeWeb`.

use std::collections::BTreeMap;
use std::io::{Cursor, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use md2pdf::access::Access;
use md2pdf::compile::compile_doc;
use md2pdf::convert::{convert, ConvertOptions, ConvertResult};
use md2pdf::remote::{Options, Reply, Web, MAX_SIZE};
use md2pdf::template::Template;
use url::Url;

const PNG: &[u8] = include_bytes!("fixtures/1x1.png");
const SVG: &str = "<svg xmlns='http://www.w3.org/2000/svg' width='90' height='20'>\
                   <a href='https://example.org/'><rect width='90' height='20'/></a></svg>";

type Page = (u16, Option<String>, Vec<u8>);

/// Pages by address, and the addresses that were asked for. The images are kept
/// for the whole run: each test has its own host.
#[derive(Default)]
struct FakeWeb {
    pages: BTreeMap<String, Page>,
    asked: Mutex<Vec<String>>,
}

impl FakeWeb {
    fn with(mut self, address: &str, body: impl AsRef<[u8]>) -> Self {
        let page = (200, None, body.as_ref().to_vec());
        self.pages.insert(address.to_string(), page);
        self
    }

    fn redirect(mut self, address: &str, to: &str) -> Self {
        let page = (302, Some(to.to_string()), Vec::new());
        self.pages.insert(address.to_string(), page);
        self
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl Web for FakeWeb {
    fn get(&self, url: &Url, _: Duration) -> Result<Reply, String> {
        self.asked.lock().unwrap().push(url.to_string());
        let missing = (404, None, Vec::new());
        let (status, location, body) = self.pages.get(url.as_str()).cloned().unwrap_or(missing);
        Ok(Reply {
            status,
            location,
            body: Box::new(Cursor::new(body)),
        })
    }
}

fn options(web: Arc<dyn Web>) -> ConvertOptions {
    ConvertOptions {
        remote: Options::with_web(web),
        first_line: Some(1),
        ..ConvertOptions::default()
    }
}

/// Converts, and checks that Typst accepts the result with nothing to read.
fn render(web: &Arc<FakeWeb>, markdown: &str) -> ConvertResult {
    let result = convert(markdown, &options(web.clone()));
    compile_doc(&result.body, &Access::default(), &Template::default())
        .unwrap_or_else(|e| panic!("{e:#}\n{}", result.body));
    result
}

/// The only warning of a document with one image.
fn problem(web: FakeWeb, address: &str) -> String {
    let result = render(&Arc::new(web), &format!("![The badge]({address})\n"));
    assert_eq!(result.warnings.len(), 1, "{:?}", result.warnings);
    assert!(result.body.contains("⚠ The badge"), "{}", result.body);
    assert!(!result.body.contains("image("), "{}", result.body);
    result.warnings[0].clone()
}

#[test]
fn an_image_is_downloaded_once() {
    let web = FakeWeb::default()
        .with("https://once.org/a.svg", SVG)
        .with("https://once.org/b?x=1", PNG);
    let web = Arc::new(web);
    let markdown = "![A](https://once.org/a.svg)\n\nText ![B](https://once.org/b?x=1#part) and \
                    ![A](HTTPS://once.org:443/a.svg)\n";
    let result = render(&web, markdown);
    assert!(result.warnings.is_empty(), "{:?}", result.warnings);
    assert_eq!(result.body.matches("image(\"/@remote/").count(), 3);
    // Another conversion, as with --watch.
    render(&web, markdown);
    let expected = ["https://once.org/a.svg", "https://once.org/b?x=1"];
    assert_eq!(web.asked(), expected);
}

#[test]
fn a_failure_is_not_tried_again_at_once() {
    let web = Arc::new(FakeWeb::default());
    let result = render(&web, "![](https://fail.org/a)\n\n![](https://fail.org/a)\n");
    let warning = "remote image not downloaded: https://fail.org/a (the server answers 404)";
    let expected = [1, 3].map(|line| format!("line {line}: {warning}"));
    assert_eq!(result.warnings, expected);
    assert!(result.body.contains("fail.org"), "{}", result.body);
    render(&web, "![](https://fail.org/a)\n");
    assert_eq!(web.asked().len(), 1);
}

#[test]
fn redirects_follow_the_same_rules() {
    let web = FakeWeb::default()
        .redirect("https://move.org/a", "/b")
        .redirect("https://move.org/b", "//other.org/c")
        .with("https://other.org/c", PNG);
    let web = Arc::new(web);
    assert!(render(&web, "![](https://move.org/a)\n")
        .warnings
        .is_empty());
    assert_eq!(web.asked().len(), 3);

    for (to, message) in [
        ("http://move.org/c", "only addresses in https://"),
        ("file:///etc/passwd", "only addresses in https://"),
        ("data:image/png,x", "only addresses in https://"),
        ("https://me:secret@move.org/", "password"),
        ("https://[", "invalid address"),
    ] {
        let from = format!("https://move.org/{}", to.len());
        let web = FakeWeb::default().redirect(&from, to);
        let warning = problem(web, &from);
        assert!(warning.contains(message), "{to}: {warning}");
    }
    let web = FakeWeb::default().redirect("https://move.org/loop", "/loop");
    assert!(problem(web, "https://move.org/loop").contains("too many redirects"));
}

#[test]
fn only_secure_addresses_are_asked_for() {
    for address in ["http://plain.org/a.png", "https://a:b@plain.org/a.png"] {
        let web = Arc::new(FakeWeb::default().with(address, PNG));
        let result = render(&web, &format!("![x]({address})\n"));
        assert_eq!(result.warnings.len(), 1, "{address}");
        assert!(web.asked().is_empty(), "{address}");
    }
}

#[test]
fn the_content_is_checked() {
    let outside = "<image href='https://evil.org/x.png' width='9' height='9'/>";
    let local = "<image xlink:href='/etc/passwd' width='9' height='9'/>";
    let hidden = "<image href='&#47;x.png' width='9' height='9'/>";
    let used = "<use href='other.svg#a'/>";
    let svg = |inside: &str| {
        format!(
            "<svg xmlns='http://www.w3.org/2000/svg' xmlns:xlink='http://www.w3.org/1999/xlink' \
             width='9' height='9'>{inside}</svg>"
        )
    };
    let entity = format!(
        "<!DOCTYPE svg [<!ENTITY x \"<image href='/x.png'/>\">]>{}",
        svg("&x;")
    );
    let deep = svg(&("<g>".repeat(100_000) + &"</g>".repeat(100_000)));
    let cases: [(&str, Vec<u8>, &str); 11] = [
        ("outside", svg(outside).into(), "unreadable"),
        ("local", svg(local).into(), "unreadable"),
        ("hidden", svg(hidden).into(), "unreadable"),
        ("used", svg(used).into(), "unreadable"),
        ("entity", entity.into(), "unreadable"),
        ("deep", deep.into(), "unreadable"),
        ("cut", PNG[..40].into(), "unreadable"),
        ("page", "<html>Not found</html>".into(), "unsupported"),
        ("pdf", "%PDF-1.7\n".into(), "unsupported"),
        ("empty", Vec::new(), "unsupported"),
        ("large", vec![0; MAX_SIZE + 1], "too large"),
    ];
    for (name, body, message) in cases {
        let address = format!("https://content.org/{name}.png");
        let warning = problem(FakeWeb::default().with(&address, body), &address);
        assert!(warning.contains(message), "{name}: {warning}");
    }
}

/// Never ends.
struct Endless;

impl Read for Endless {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        Ok(buffer.len())
    }
}

/// Server whose answers never end.
struct EndlessWeb;

impl Web for EndlessWeb {
    fn get(&self, _: &Url, _: Duration) -> Result<Reply, String> {
        Ok(Reply {
            status: 200,
            location: None,
            body: Box::new(Endless),
        })
    }
}

#[test]
fn an_answer_without_end_is_stopped() {
    let result = convert(
        "![](https://endless.org/)\n",
        &options(Arc::new(EndlessWeb)),
    );
    assert!(
        result.warnings[0].contains("too large"),
        "{:?}",
        result.warnings
    );
}

#[test]
fn a_document_has_a_limited_number_of_images() {
    let web = Arc::new(FakeWeb::default());
    let markdown: String = (0..150)
        .map(|n| format!("![](https://many.org/{n}) "))
        .collect();
    let opts = options(web.clone());
    // A document is converted twice.
    for _ in 0..2 {
        let result = convert(&markdown, &opts);
        assert_eq!(result.warnings.len(), 150);
        assert!(result.warnings[149].contains("more than 100 remote images"));
    }
    assert_eq!(web.asked().len(), 100);
}

/// A repeated image must not make the source grow with it.
#[test]
fn a_repeated_image_stays_small() {
    let big = SVG.replace("</svg>", &format!("<!--{}--></svg>", "x".repeat(1_000_000)));
    let web = Arc::new(FakeWeb::default().with("https://repeat.org/a", big));
    let result = render(&web, &"![](https://repeat.org/a) x ".repeat(300));
    assert!(result.warnings.is_empty());
    assert!(result.body.len() < 100_000, "{}", result.body.len());
}

#[test]
fn hostile_addresses_and_texts() {
    let web = Arc::new(FakeWeb::default());
    let markdown = [
        "![\\\"\\](#sys.version) \\] #panic()](https://hostile.org/\"#panic()\\)",
        "![a](https://)",
        "![a](https://hostile.org:99999/)",
        "![a](https://\u{202e}/)",
        "<img src=\"https://hostile.org/&quot;#panic()\" alt=\"] #panic() [\">",
        &format!("![a](https://hostile.org/{})", "a".repeat(50_000)),
    ]
    .join("\n\n");
    let result = render(&web, &markdown);
    assert!(result.warnings.len() >= 5, "{:?}", result.warnings);
}

/// Runs the program on a document of a new folder, and gives its messages.
fn run(files: &[(&str, &str)], args: &[&str]) -> (bool, String) {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in files {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let home = dir.path().join("home");
    let out = Command::new(env!("CARGO_BIN_EXE_md2pdf"))
        .current_dir(dir.path())
        .env("HOME", &home)
        .env("APPDATA", &home)
        .env_remove("XDG_CONFIG_HOME")
        // The proxy of the machine that runs the tests is not used.
        .env("NO_PROXY", "*")
        .env_remove("no_proxy")
        .arg("a.md")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let pdf = std::fs::read(dir.path().join("a.pdf")).unwrap_or_default();
    let messages = String::from_utf8(out.stderr).unwrap();
    (out.status.success() && pdf.starts_with(b"%PDF-"), messages)
}

/// Storage folder of the program in `home`.
fn storage() -> &'static Path {
    Path::new(if cfg!(windows) {
        "home/md2pdf/md2pdf.yaml"
    } else {
        "home/.config/md2pdf/md2pdf.yaml"
    })
}

#[test]
fn nothing_is_downloaded_by_default() {
    let image = "![Build](https://127.0.0.1:9/a.png)\n";
    let header = format!("---\nremote-images: true\n---\n{image}");
    let config = "remote-images: true\n";
    let off = "to accept it, add --remote-images";
    for files in [
        vec![("a.md", image)],
        vec![("a.md", &*header)],
        vec![("a.md", image), ("md2pdf.yaml", config)],
    ] {
        let (done, messages) = run(&files, &[]);
        assert!(done && messages.contains(off), "{messages}");
        let ignored = messages.contains("`remote-images` is ignored here");
        assert_eq!(ignored, messages.lines().count() > 1, "{messages}");
    }
}

#[test]
fn the_user_can_accept_all_or_some_hosts() {
    let image = "![Build](https://127.0.0.1:9/a.png)\n";
    let private = "not on the public Internet";
    let (done, messages) = run(&[("a.md", image)], &["--remote-images"]);
    assert!(done && messages.contains(private), "{messages}");
    let storage = storage().to_str().unwrap();
    for (config, expected) in [
        ("remote-images: true\n", private),
        ("remote-images: [127.0.0.1]\n", private),
        (
            "remote-images: [example.org]\n",
            "is not in the `remote-images` setting",
        ),
        ("remote-images: false\n", "add --remote-images"),
    ] {
        let (done, messages) = run(&[("a.md", image), (storage, config)], &[]);
        assert!(done && messages.contains(expected), "{config}: {messages}");
    }
}
