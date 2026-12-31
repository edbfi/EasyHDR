#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Keeps one pinned issue with this title and text: opens it the first time, and later updates it,
# reopens it and pins it again if needed. Needs GH_TOKEN with `issues: write` and GH_REPO.
#
#   pinned-issue.sh <title> <body.md>
set -euo pipefail
[[ $# -eq 2 ]] || { echo "usage: $0 <title> <body.md>" >&2; exit 2; }
export TITLE="$1"
body="$2"

# Anyone can open an issue with this title, so only one that a workflow opened counts. The API
# lists pull requests as well.
number="$(gh api --paginate --jq '.[] | select(.title == env.TITLE and .pull_request == null) | .number' \
  "repos/$GH_REPO/issues?creator=github-actions%5Bbot%5D&state=all&sort=created&direction=asc&per_page=100" | sed -n 1p)"
if [[ -n "$number" ]]; then
  gh api -X PATCH "repos/$GH_REPO/issues/$number" -f state=open -F body=@"$body" --jq .html_url
else
  number="$(gh api "repos/$GH_REPO/issues" -f title="$TITLE" -F body=@"$body" --jq .number)"
  echo "Opened #$number"
fi
gh issue pin "$number"
