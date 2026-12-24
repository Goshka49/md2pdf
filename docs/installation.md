# Installation

The [README](../README.md#installation) lists the ready-to-use binaries, which is
the simplest way to install md2pdf. This page covers the first run, the other ways
to install and the shell completion.

- [If the system blocks the first run](#if-the-system-blocks-the-first-run)
- [Check the download](#check-the-download)
- [Nix](#nix)
- [From source](#from-source)
- [Shell completion](#shell-completion)

## If the system blocks the first run

The binaries are not signed by a registered publisher, so the system may block
the first run:

- **macOS**: run `xattr -d com.apple.quarantine md2pdf` in the extracted folder.
- **Windows**: choose "More info", then "Run anyway".

## Check the download

`SHA256SUMS`, on the [releases page](https://github.com/Goshka49/md2pdf/releases),
lets you check the download.

## Nix

On Linux and on Macs with an Apple chip, with flakes enabled:

```bash
# try it without installing
nix run github:Goshka49/md2pdf -- input.md
# install it
nix profile install github:Goshka49/md2pdf
```

In a NixOS or Home Manager flake, add the input
`md2pdf.url = "github:Goshka49/md2pdf"` and the package
`md2pdf.packages.${system}.default`. The first installation compiles the program.

## From source

With a recent stable Rust toolchain:

```bash
cargo build --release
# binary: target/release/md2pdf
```

## Shell completion

With completion installed, Tab after `-t` lists the built-in templates and those
of your [storage folder](settings.md#storage-folder). The list is read as you
type, so a new template appears at once. With `./` or another path, Tab completes
folders. Options and files are completed too.

`md2pdf` must be in your `PATH`. The Nix package installs the bash, zsh and fish
completions by itself. Otherwise, run the lines for your shell once, then open a
new terminal:

```bash
# bash
echo 'eval "$(md2pdf --completions bash)"' >> ~/.bashrc

# zsh
echo 'eval "$(md2pdf --completions zsh)"' >> ~/.zshrc

# fish
mkdir -p ~/.config/fish/completions
echo 'md2pdf --completions fish | source' > ~/.config/fish/completions/md2pdf.fish
```

In zsh, the line must come after `compinit`. If your `~/.zshrc` does not set up
completion yet, add `autoload -Uz compinit && compinit` before it.

In PowerShell, the first line creates the profile file if it is missing:

```powershell
if (!(Test-Path $PROFILE)) { New-Item -ItemType File -Path $PROFILE -Force }
Add-Content $PROFILE 'md2pdf --completions powershell | Out-String | Invoke-Expression'
```

`md2pdf --completions elvish` prints the script for Elvish.
