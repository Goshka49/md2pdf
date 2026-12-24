# Contributing

- [Propose a change](#propose-a-change)
- [Report a security problem](#report-a-security-problem)
- [Development](#development)
- [Code map](#code-map)
- [Publish a release](#publish-a-release)

## Propose a change

For a bug or an idea, open an [issue](https://github.com/Goshka49/md2pdf/issues).
For a bug, give the version (`md2pdf --version`), the system, the message and the
smallest Markdown file that shows the problem, without private content.

To change the code or the documentation, open a pull request to `main`:

1. For a large change, describe it in an issue first.
2. Add a test that fails without the change, when the behavior changes.
3. Run the [checks](#development).
4. Update the documentation: the [README](README.md) or the guides in `docs/`.

## Report a security problem

Do not open a public issue. Use the private form of GitHub: on the
[Security page](https://github.com/Goshka49/md2pdf/security) of the repository,
choose "Report a vulnerability". Only the maintainers see the report.

A document that reads a file outside the [allowed
folders](docs/settings.md#files-that-a-document-can-read), that runs Typst code
from its text, or that uses the network without `--remote-images`, is a security problem.

## Development

```bash
cargo test
cargo fmt
cargo clippy --all-targets -- -D warnings
```

End-to-end tests build real PDFs and check their pages and texts.

`nix develop` opens a shell with the Rust tools. Every push runs these checks
on Linux; pull requests to `main` and `main` itself also run the tests on Windows
and macOS (`.github/workflows/ci.yml`). `.github/workflows/audit.yml` looks for
known vulnerabilities and unexpected licenses in the dependencies (`deny.toml`).

## Code map

- `src/lib.rs`: command line.
- `src/document.rs`: settings, template and Markdown in one Typst source.
- `src/settings.rs`: checks of the settings.
- `src/access.rs`: files that a document can read.
- `src/meta.rs`: YAML metadata.
- `src/storage.rs`: storage folder of each OS.
- `src/template.rs`: template lookup and reading.
- `src/completion.rs`: shell completion.
- `src/pages.rs`: cover, last page, header and footer.
- `src/office/`: templates created from Word and LibreOffice documents.
- `src/directives.rs`: layout markers.
- `src/layout.rs`: block measurement in the real layout.
- `src/convert/`: Markdown to Typst markup (`mod.rs`), with its images, tables, code,
  anchors, formulas, diagrams and merged chapters.
- `src/math.rs`, `src/math/latex.rs`: LaTeX to Typst formulas, with the commands of
  `templates/math/`.
- `src/mermaid.rs`: diagrams.
- `src/refs.rs`: references and lists of figures.
- `src/remote.rs`: download of remote images.
- `src/watch.rs`, `src/output.rs`: `--watch`, and replacement of the PDF in one step.
- `src/html.rs`: HTML and Markdown in one stream of events.
- `src/escape.rs`: Typst escaping.
- `src/compile.rs`: Typst world (files, fonts) and PDF output.
- `assets/style.typ`: default style, identical to `examples/style.typ`.
- `templates/`: built-in templates. `report` uses the IBM Plex Sans font (OFL
  license, see `templates/report/fonts/LICENSE.txt`).

## Publish a release

Set `version` in `Cargo.toml`, run `cargo build` to update `Cargo.lock`, commit,
then push the matching tag:

```bash
git tag v0.1.0
git push origin v0.1.0
```

`.github/workflows/release.yml` then builds the archives, runs each one on its own
system and publishes them, with the notes of that version in `CHANGELOG.md`. To
build them by hand on Linux x86_64: `scripts/build-release.sh`.
