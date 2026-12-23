#!/usr/bin/env bash
# Installs the Rust version of the project on a GitHub-hosted runner (Linux,
# macOS, or Windows with Git Bash), which already has rustup and the system tools.
# Meant for the workflows in .github/workflows/, not for a personal machine.
set -euo pipefail

# The only place that sets the Rust version of the CI and of the releases.
RUST_VERSION=1.97.0

rustup toolchain install "$RUST_VERSION" --no-self-update \
  --profile minimal --component clippy,rustfmt

# Selects it for the next steps of the job.
echo "RUSTUP_TOOLCHAIN=$RUST_VERSION" >>"${GITHUB_ENV:-/dev/null}"
