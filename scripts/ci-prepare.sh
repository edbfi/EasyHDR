#!/usr/bin/env bash
# Prepare a Windows runner of GitHub for cargo. Run after the checkout and before rust-cache.
set -euo pipefail

# Cargo compares the timestamps of path crates, and a checkout makes them all new. That would
# rebuild chrono and spin_on in every run, and all of Slint with them. The caches are keyed on
# the content of compat/, so a constant timestamp can't hide a change.
find compat -type f -exec touch -d 2000-01-01T00:00:00Z {} +

# Crates unpack about three times as fast on the drive of the workspace as in the user profile.
echo "CARGO_HOME=$RUNNER_TEMP\\cargo" >> "$GITHUB_ENV"

# The toolchain and components of rust-toolchain.toml.
rustup toolchain install
