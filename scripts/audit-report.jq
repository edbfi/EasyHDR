# SPDX-License-Identifier: AGPL-3.0-or-later
# Writes the text of the audit issue as Markdown.
#
#   jq -nr --slurpfile findings <findings.json> --slurpfile updates <updates.json> \
#     --arg workflow <url> --arg run <url> --arg checked <when> -f audit-report.jq
#
#   findings  the list from audit-findings.jq, or null if the audit didn't finish
#   updates   Dependabot's open pull requests: number, title, createdAt

# Titles and reasons are free text: keep them in their table cell, show `<T>` outside of code, and
# don't notify anyone.
def text:
  gsub("\\s+"; " ") | gsub("\\|"; "\\|") | split("`") | to_entries
  | map(if .key % 2 == 0 then .value | gsub("<"; "&lt;") | gsub("@"; "@\u200b") else .value end) | join("`");
def code: "`\(.)`";
def advisory: "[\(.)](https://rustsec.org/advisories/\(.))";
def via:
  (.crate | split(" ")[0]) as $name
  | .via | map(if . == $name then "direct dependency" else code end) | join(", ");

def problem:
  { vulnerability: "Vulnerability", unsound: "Unsound code", unmaintained: "Abandoned",
    yanked: "Yanked version", notice: "Notice" }[.kind] // .kind;
def details: if .id then "\(problem): \(.title | text) (\(.id | advisory))" else problem end;

def stale:
  { "patched": "An update fixes this: \(.fix)",
    "advisory-not-detected": "No crate is affected any more",
    "yanked-not-detected": "No yanked crate matches it any more",
    "advisory-withdrawn": "The advisory was withdrawn",
    "unknown-advisory": "There is no such advisory",
    "advisory-ignore-expired": "It has expired, so the finding counts again" }[.kind];

def table(header; row):
  if length == 0 then empty
  else (header | "| \(join(" | ")) |", "|\(map(" --- |") | add)"), (.[] | "| \(row | join(" | ")) |") end;
def section(title; body): [body] | if length == 0 then empty else "", "## \(title)", "", .[] end;

$findings[0] as $all
| $updates[0] as $prs
| ($all // [] | group_by(.status) | map({(.[0].status): .}) | add // {}) as $by
| "What to take care of in EasyHDR's dependencies. The [Audit workflow](\($workflow)) rewrites this text every night and after every push to `main`, so edits here are lost.",
  "",
  "Last check: \($checked) ([run](\($run)))",
  (if $all == null then
    "", "> [!WARNING]", "> The last audit didn't finish, so its findings are missing here. The run shows why."
  elif [$by.open, $by.stale, $by.other, $prs | values[]] == [] then
    "", "Nothing to do right now."
  else empty end),
  section("To fix"; $by.open // [] | sort_by(.kind != "vulnerability")
    | table(["Crate", "Problem", "Fix", "Comes with"]; [(.crate | code), details, .fix, via])),
  section("Exceptions to remove from `deny.toml`"; $by.stale // []
    # An entry without an advisory is also one without a crate: keep the more exact kind.
    | group_by(.entry) | map(max_by(.kind))
    | table(["Entry", "Why"]; [(.entry | code), stale])),
  section("Other warnings"; $by.other // [] | .[] | "- \(.title | text)\(if .count > 1 then ", and \(.count - 1) more like it" else "" end)"),
  section("Updates that are still open"; $prs
    | if length == 0 then empty else
        "Dependabot's pull requests merge by themselves once CI passes. One that stays open needs a look.", "",
        (sort_by(.number)[] | "- #\(.number) \(.title | text), open since \(.createdAt[:10])") end),
  section("Accepted for now"; $by.accepted // []
    | table(["Crate", "Problem", "Why it's accepted", "Comes with"];
        [(.crate | code), details, (.reason // "See `deny.toml`" | text), via]))
