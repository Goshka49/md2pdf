#!/usr/bin/env bash
# Prepares a Debian or Ubuntu job container: installs what is missing among the
# system tools and Rust, and does nothing for what is already there. Meant for
# the workflows in .github/workflows/, not for a personal machine.
set -euo pipefail

# The only place that sets the Rust version of the CI and of the releases.
RUST_VERSION=1.97.0
RUSTUP_VERSION=1.29.4

packages=()
need() { command -v "$1" >/dev/null || packages+=("$2"); }
need cc build-essential
need curl curl
need git git
need jq jq
need unzip unzip
need zip zip
[ -e /etc/ssl/certs/ca-certificates.crt ] || packages+=(ca-certificates)
if [ ${#packages[@]} -gt 0 ]; then
  sudo=()
  [ "$(id -u)" = 0 ] || sudo=(sudo)
  "${sudo[@]}" apt-get update -q
  "${sudo[@]}" env DEBIAN_FRONTEND=noninteractive \
    apt-get install -qy --no-install-recommends "${packages[@]}"
fi

cargo_bin=${CARGO_HOME:-$HOME/.cargo}/bin
export PATH="$cargo_bin:$PATH"
if ! command -v rustup >/dev/null; then
  arch=$(uname -m)
  case "$arch" in
    x86_64) sha256=dd881cd289f588cae10e098b675fe77e2dc66cba7246a2ef2381f33a0f363c13 ;;
    aarch64) sha256=62688ed6e38d7331725d3d7d6029811188350be85d74f07f6edf22929a8a9125 ;;
    *) echo "error: no rustup checksum for $arch" >&2 && exit 1 ;;
  esac
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  curl -fsSL --retry 3 -o "$tmp/rustup-init" \
    "https://static.rust-lang.org/rustup/archive/$RUSTUP_VERSION/$arch-unknown-linux-gnu/rustup-init"
  echo "$sha256  $tmp/rustup-init" | sha256sum --check --quiet
  chmod +x "$tmp/rustup-init"
  "$tmp/rustup-init" -y --no-modify-path --default-toolchain none
fi
rustup toolchain install "$RUST_VERSION" --profile minimal --component clippy,rustfmt

# Makes them available to the next steps of the job.
echo "$cargo_bin" >>"${GITHUB_PATH:-/dev/null}"
echo "RUSTUP_TOOLCHAIN=$RUST_VERSION" >>"${GITHUB_ENV:-/dev/null}"
