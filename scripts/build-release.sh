#!/usr/bin/env bash
# Builds the release archives of md2pdf for every platform, from Linux x86_64.
#
#   scripts/build-release.sh                      all targets
#   scripts/build-release.sh <target> [...]       only these Rust targets
#
# Result: dist/md2pdf-<version>-<platform>.tar.gz (.zip for Windows) and
# dist/SHA256SUMS. Needs rustup, a C compiler for the host (cc), curl, unzip,
# and zip for Windows. Zig and cargo-zigbuild are downloaded to
# target/release-tools, at a fixed version with a fixed checksum.
set -euo pipefail

ALL_TARGETS=(
  x86_64-unknown-linux-musl
  aarch64-unknown-linux-musl
  x86_64-apple-darwin
  aarch64-apple-darwin
  x86_64-pc-windows-gnu
)

# Python wheels are zip files: they are unpacked directly, without Python. To
# update, copy the URL and SHA-256 of the manylinux x86_64 wheel from
# https://pypi.org/project/ziglang/#files and
# https://pypi.org/project/cargo-zigbuild/#files.
ZIG_VERSION=0.17.1
ZIG_URL=https://files.pythonhosted.org/packages/59/e3/2a34676370a11c36b7cd04ffb2439c1089c0530cf4b01408c77cf7f8d9c3/ziglang-0.17.1-py3-none-manylinux_2_12_x86_64.manylinux2010_x86_64.musllinux_1_1_x86_64.whl
ZIG_SHA256=ea6cc5d87b033cf0aedfbc8f9549a908cae6c50ac31f1698188fa48a74524b54
ZIGBUILD_VERSION=0.25.1
ZIGBUILD_URL=https://files.pythonhosted.org/packages/42/67/e710130e2dee4b73f6016585025eb41aa6076cd68cd20a5bc6ea3ce97a92/cargo_zigbuild-0.25.1-py3-none-manylinux1_x86_64.manylinux_2_5_x86_64.whl
ZIGBUILD_SHA256=629980ec64a07528b21e0493efe88780fe7faec40a473e25fcbfcff65261b76d

die() {
  echo "error: $*" >&2
  exit 1
}

platform_of() {
  case "$1" in
    x86_64-unknown-linux-musl) echo linux-x86_64 ;;
    aarch64-unknown-linux-musl) echo linux-arm64 ;;
    x86_64-apple-darwin) echo macos-x86_64 ;;
    aarch64-apple-darwin) echo macos-arm64 ;;
    x86_64-pc-windows-gnu) echo windows-x86_64 ;;
    *) die "unknown target '$1' (known: ${ALL_TARGETS[*]})" ;;
  esac
}

# fetch_wheel <directory> <url> <sha256>: downloads, checks and unpacks once.
fetch_wheel() {
  local dir=$1 url=$2 sha256=$3
  [ -e "$dir/.complete" ] && return
  echo "==> Downloading ${url##*/}"
  rm -rf "$dir"
  mkdir -p "$dir"
  curl -fsSL --retry 3 -o "$dir/wheel.zip" "$url"
  echo "$sha256  $dir/wheel.zip" | sha256sum --check --quiet ||
    die "wrong checksum for $url"
  unzip -q "$dir/wheel.zip" -d "$dir"
  rm "$dir/wheel.zip"
  touch "$dir/.complete"
}

case "${1:-}" in
  -h | --help)
    sed -n '2,/^set /{/^#/s/^# \{0,1\}//p}' "$0"
    exit
    ;;
esac

[ "$(uname -s)-$(uname -m)" = Linux-x86_64 ] || die "this script runs on Linux x86_64 only"
targets=("$@")
[ $# -gt 0 ] || targets=("${ALL_TARGETS[@]}")
needed=(cargo rustup cc curl unzip sha256sum tar gzip)
for target in "${targets[@]}"; do
  platform_of "$target" >/dev/null
  case "$target" in *windows*) needed+=(zip) ;; esac
done
for tool in "${needed[@]}"; do
  command -v "$tool" >/dev/null || die "'$tool' is not installed"
done

cd "$(dirname "${BASH_SOURCE[0]}")/.."
root=$PWD
version=$(sed -n '/^version = "/{s/^version = "\(.*\)"$/\1/p;q}' Cargo.toml)
[ -n "$version" ] || die "no version in Cargo.toml"
target_dir=${CARGO_TARGET_DIR:-$root/target}

zig_dir=$target_dir/release-tools/zig-$ZIG_VERSION
zigbuild_dir=$target_dir/release-tools/cargo-zigbuild-$ZIGBUILD_VERSION
fetch_wheel "$zig_dir" "$ZIG_URL" "$ZIG_SHA256"
fetch_wheel "$zigbuild_dir" "$ZIGBUILD_URL" "$ZIGBUILD_SHA256"
zigbuild=$zigbuild_dir/cargo_zigbuild-$ZIGBUILD_VERSION.data/scripts/cargo-zigbuild
export CARGO_ZIGBUILD_ZIG_PATH=$zig_dir/ziglang/zig
chmod +x "$zigbuild" "$CARGO_ZIGBUILD_ZIG_PATH"

rustup target add "${targets[@]}"
cargo fetch --locked

# The binary embeds the fonts of typst-assets: their licences go with it.
assets_version=$(sed -n '/^name = "typst-assets"$/{n;s/^version = "\(.*\)"$/\1/p;q}' Cargo.lock)
assets_notice=$(find "${CARGO_HOME:-$HOME/.cargo}/registry/src" -mindepth 3 -maxdepth 3 \
  -path "*/typst-assets-$assets_version/NOTICE" -print -quit)
[ -n "$assets_notice" ] || die "NOTICE of typst-assets $assets_version not found"

# Files get the date of the commit, so that the same source gives the same archive.
epoch=${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct 2>/dev/null || date +%s)}
export SOURCE_DATE_EPOCH=$epoch

# Without this, Zig makes binaries that require macOS 15 or later.
export MACOSX_DEPLOYMENT_TARGET=11.0

mkdir -p dist
[ $# -gt 0 ] || rm -f dist/md2pdf-* dist/SHA256SUMS
staging=$(mktemp -d)
trap 'rm -rf "$staging"' EXIT

for target in "${targets[@]}"; do
  name=md2pdf-$version-$(platform_of "$target")
  echo "==> Building $name"
  "$zigbuild" zigbuild --release --locked --target "$target"

  mkdir "$staging/$name"
  binary=md2pdf
  case "$target" in *windows*) binary=md2pdf.exe ;; esac
  install -m 755 "$target_dir/$target/release/$binary" "$staging/$name/"
  # The archive holds no other page: the links go to the files of this version.
  sed -E "s#\]\(([^):\#][^):]*)\)#](https://github.com/Goshka49/md2pdf/blob/v$version/\1)#g" \
    README.md >"$staging/$name/README.md"
  chmod 644 "$staging/$name/README.md"
  install -m 644 LICENSE "$staging/$name/"
  install -m 644 templates/report/fonts/LICENSE.txt "$staging/$name/LICENSE-IBM-Plex.txt"
  install -m 644 templates/math/LICENSE "$staging/$name/LICENSE-MiTeX.txt"
  install -m 644 "$assets_notice" "$staging/$name/LICENSE-typst-assets.txt"
  find "$staging/$name" -exec touch -d "@$epoch" {} +

  case "$target" in
    *windows*)
      rm -f "dist/$name.zip"
      (cd "$staging" && TZ=UTC zip -qrX9 "$root/dist/$name.zip" "$name")
      ;;
    *)
      tar -C "$staging" --sort=name --owner=0 --group=0 --numeric-owner -cf - "$name" |
        gzip -9n >"dist/$name.tar.gz"
      ;;
  esac

  # The machines of the CI do not have room for the builds of all the targets.
  if [ -n "${CI:-}" ]; then
    rm -rf "${target_dir:?}/$target"
  fi
done

(cd dist && sha256sum "md2pdf-$version-"* >SHA256SUMS)
echo "==> Done"
ls -lh dist
