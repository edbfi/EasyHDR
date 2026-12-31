# SPDX-License-Identifier: AGPL-3.0-or-later
# Turns the JSON log of `cargo deny check advisories` into a short list of findings. Only this
# file knows cargo-deny's format; audit-report.jq turns the list into text.
#
#   jq -cnR --argjson members '["<workspace crate> <version>", ...]' -f audit-findings.jq deny.jsonl
#
# Needs `--log-level info`, because accepted advisories are only notes. Every finding has a status:
#   open      needs a fix or a decision
#   accepted  is on the ignore list in deny.toml
#   stale     is an entry of that list that has done its job
#   other     is any other warning, so that a new kind of warning still shows up

def span(message): first(.labels[]? | select(.message | test(message)) | .span) // null;
def reason: span("^(ignore )?reason$");
def locked_crate: .graphs[0].Krate | "\(.name) \(.version)";

# Our own dependencies that bring this crate in. Members need their version, because compat/ has
# crates with the name of the one they replace.
def ours: "\(.name) \(.version)" | IN($members[]);
def via:
  [.graphs[]? | .. | objects
    | select(.Krate and (.Krate | ours | not))
    | select(any(.parents[]?.Krate; ours))
    | .Krate.name] | unique;

# How to update the crate, or else what keeps it from being updated.
def fix:
  [.notes[]?] as $notes
  | first($notes[] | select(startswith("Solution: ")) | ltrimstr("Solution: "))
    // ($notes | .[(map(test("preclude updating:$")) | index(true)) // length:] | map(ltrimstr("  - ")) | join(" "));

[inputs | fromjson? | objects] as $log
| [$log[] | select(.type == "diagnostic") | .fields] as $diagnostics
| (first($log[] | select(.type == "summary") | .fields.advisories) // error("cargo-deny did not finish")) as $summary
# The summary leaves out warnings about deny.toml itself, so there can be more than it counts.
| if [$diagnostics[] | select(.severity | IN("error", "warning"))] | length < $summary.errors + $summary.warnings
  then error("cargo-deny counted more findings than it listed") else . end
| ($diagnostics | map(select(.code == "advisory-ignored") | {(span("^advisory ignored")): reason}) | add // {}) as $reasons
| [$diagnostics[]
    | if .advisory then {
        status: (if .severity | IN("error", "warning") then "open" else "accepted" end),
        kind: .code, crate: locked_crate, id: .advisory.id, title: .advisory.title,
        fix: fix, reason: $reasons[.advisory.id], via: via }
      elif .code == "yanked" then {
        status: "open", kind: .code, crate: locked_crate,
        fix: ([(.message | capture("\\((?<fix>.*)\\)$").fix // empty), fix | select(. != "")] | join(". ")), via: via }
      elif .code == "yanked-ignored" then {
        status: "accepted", kind: "yanked", crate: locked_crate, reason: reason, via: via }
      elif .code | IN("patched", "advisory-not-detected", "yanked-not-detected", "advisory-withdrawn", "unknown-advisory", "advisory-ignore-expired") then {
        status: "stale", kind: .code, entry: .labels[0].span, fix: fix }
      elif .severity | IN("error", "warning") then {
        status: "other", message: .message, notes: [.labels[0].span // empty, .notes[]?] }
      else empty end]
  # The same warning can come once per crate, which is more than an issue can hold.
  + ([$log[] | select(.type == "log" and (.fields.level | IN("WARN", "ERROR"))) | {status: "other", message: .fields.message, notes: []}])
# An exception stays needed while one of the versions it covers has no update.
| [.[] | select(.status == "accepted" and .id and (.fix | startswith("Upgrade to ") | not)) | .id] as $needed
| map(select(.kind != "patched" or (.entry | IN($needed[]) | not)))
| map(select(.status != "other"))
  + (map(select(.status == "other")) | group_by(.message)
    | map({status: "other", title: ([.[0].message, .[0].notes[]] | join(": ")), count: length}))
