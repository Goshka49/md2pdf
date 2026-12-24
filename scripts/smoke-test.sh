#!/usr/bin/env bash
# Checks that the program of a release archive runs on this machine: version,
# conversion of the examples, creation and use of a template.
#
#   scripts/smoke-test.sh dist/md2pdf-<version>-<platform>.tar.gz    (or .zip)
#
# Runs on Linux, macOS (bash 3.2) and Windows (Git Bash).
set -euo pipefail

die() {
  echo "error: $*" >&2
  exit 1
}

[ $# -eq 1 ] || die "usage: $0 <archive>"
[ -f "$1" ] || die "no such file: $1"
archive=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
version=$(sed -n '/^version = "/{s/^version = "\(.*\)"$/\1/p;q;}' "$root/Cargo.toml")

work=$(mktemp -d)
# Windows cannot delete the current folder.
trap 'cd / && rm -rf "$work" || true' EXIT
cd "$work"

case "$archive" in
  *.zip)
    if command -v unzip >/dev/null; then
      unzip -q "$archive"
    else
      # Git Bash has no unzip on the runners, but the tar of Windows reads zip.
      "$(cygpath -u "$SYSTEMROOT")/System32/tar.exe" -xf "$(cygpath -w "$archive")"
    fi
    ;;
  *) tar -xzf "$archive" ;;
esac
program=$(echo "$work"/md2pdf-*/md2pdf*)
[ -x "$program" ] || die "no program in $archive"

check_pdf() {
  [ "$(head -c 4 "$1")" = "%PDF" ] || die "$1 is not a PDF"
  echo "ok: $1"
}

found=$("$program" --version | tr -d '\r')
[ "$found" = "md2pdf $version" ] || die "version is '$found', not 'md2pdf $version'"
echo "ok: $found"

for example in sample report technical; do
  "$program" "$root/examples/$example.md" -o "$example.pdf"
  check_pdf "$example.pdf"
done

"$program" --new-template ./t
"$program" "$root/examples/sample.md" -t ./t -o template.pdf
check_pdf template.pdf

# Several files. The shell of Windows leaves the pattern to the program.
mkdir several
cp "$root/examples/sample.md" several/a.md
cp "$root/examples/sample.md" several/b.md
case "$archive" in
  *.zip) "$program" 'several/*.md' -o pdfs/ ;;
  *) "$program" several/*.md -o pdfs/ ;;
esac
check_pdf pdfs/a.pdf
check_pdf pdfs/b.pdf

"$program" --merge several/a.md several/b.md -o merged.pdf
check_pdf merged.pdf

# Standard input and output: the bytes of the PDF must not change on the way.
"$program" - --strict <several/a.md >stdout.pdf
check_pdf stdout.pdf
"$program" - --strict -o file.pdf <several/a.md
cmp stdout.pdf file.pdf || die "the standard output changes the PDF"
