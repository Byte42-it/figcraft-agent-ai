#!/usr/bin/env bash
# Read-only report: what would merging storytold/figcraft (upstream/main) do to our integration?
# Changes nothing in the working tree or branches; only fetches upstream.
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"

if ! git remote get-url upstream >/dev/null 2>&1; then
  git remote add upstream https://github.com/storytold/figcraft.git
  git remote set-url --push upstream DISABLED
fi
git fetch -q upstream

UP=upstream/main
BASE=$(git merge-base HEAD "$UP")
NEW=$(git rev-list --count "HEAD..$UP")

echo "== Upstream"
echo "Common base:          $(git log -1 --format='%h %ad %s' --date=short "$BASE")"
echo "New upstream commits: $NEW"
echo "Our commits:          $(git rev-list --count "$UP..HEAD")"
[ "$NEW" -eq 0 ] && { echo "Already up to date."; exit 0; }

# "Our integration" = every file we changed since the common base (computed, no list to maintain).
OURS=$(git diff --name-only "$BASE" HEAD)
THEIRS=$(git diff --name-only "$BASE" "$UP")
OVERLAP=$(comm -12 <(echo "$OURS" | sort) <(echo "$THEIRS" | sort))

echo
echo "== Our integration ($(echo "$OURS" | grep -c . || true) files)"
echo "$OURS" | sed 's/^/  /'

echo
echo "== Files changed by BOTH sides"
if [ -z "$OVERLAP" ]; then
  echo "  none"
else
  while read -r f; do
    n=$(git rev-list --count "$BASE..$UP" -- "$f")
    echo "  $f  ($n upstream commits)"
  done <<< "$OVERLAP"
fi

echo
echo "== Simulated merge (in memory)"
if TREE=$(git merge-tree --write-tree --name-only HEAD "$UP" 2>/dev/null); then
  echo "  clean: no conflicts"
else
  echo "  CONFLICTS in:"
  echo "$TREE" | sed -n '2,/^$/p' | sed '/^$/d; s/^/    /'
fi

echo
echo "== Upstream commits touching our files (latest 40)"
if [ -n "$OVERLAP" ]; then
  # shellcheck disable=SC2086
  git log --no-merges --format='  %h %ad %s' --date=short -40 "$BASE..$UP" -- $OVERLAP
else
  echo "  none"
fi

echo
echo "== Upstream changes to the MCP attach mode our setup uses (crates/mcp, figcraft-cli, control channel)"
git log --no-merges --format='  %h %ad %s' --date=short -15 "$BASE..$UP" -- crates/mcp apps/figcraft-cli apps/figcraft/src/control_server.rs docs/mcp.md
git diff --stat "$BASE" "$UP" -- crates/mcp apps/figcraft-cli apps/figcraft/src/control_server.rs | tail -1 | sed 's/^/  /'
