#!/usr/bin/env bash
# Prepare a Windows runner of GitHub for cargo. Run after the checkout and before the cache is
# restored.
set -euo pipefail

# Cargo compares the timestamps of path crates, and a checkout makes them all new. That would
# rebuild chrono and spin_on in every run, and all of Slint with them. So would clippy, which
# compares the timestamp of the root manifest. Constant ones can't hide a change: the cache is keyed
# on the content of compat/, and cargo reads the manifest itself.
find compat Cargo.toml -type f -exec touch -d 2000-01-01T00:00:00Z {} +

# Files unpack about three times as fast on the drive of the workspace as in the user profile.
{
  echo "CARGO_HOME=$RUNNER_TEMP\\cargo"
  echo "RUSTUP_HOME=$RUNNER_TEMP\\rustup"
} >> "$GITHUB_ENV"
