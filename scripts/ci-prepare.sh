#!/usr/bin/env bash
# Prepare a GitHub runner for cargo. Run after the checkout and before rust-cache.
set -euo pipefail

# Cargo compares the timestamps of path crates, and a checkout makes them all new. That would
# rebuild chrono and spin_on in every run, and all of Slint with them. The caches are keyed on
# the content of compat/, so a constant timestamp can't hide a change.
find compat -type f -exec touch -d 2000-01-01T00:00:00Z {} +

# Windows runners unpack crates about three times as fast next to the workspace as in the profile.
if [[ "${RUNNER_OS:-}" == Windows ]]; then
  echo "CARGO_HOME=$RUNNER_TEMP\\cargo" >> "$GITHUB_ENV"
fi

# The toolchain and components of rust-toolchain.toml.
rustup toolchain install
