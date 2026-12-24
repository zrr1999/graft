#!/usr/bin/env bash
set -euo pipefail

BIN="${GRAFT_BIN:-./target/debug/graft}"
if [[ ! -x "$BIN" ]]; then
  echo "ERROR: binary $BIN not found; run 'cargo build --locked -p graft-cli' first" >&2
  exit 1
fi
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

git -C "$TMP" init --bare -b main remote.git >/dev/null
git -C "$TMP" init -b main repo >/dev/null
git -C "$TMP/repo" config user.email "smoke@example.com"
git -C "$TMP/repo" config user.name "Smoke"
git -C "$TMP/repo" remote add origin "$TMP/remote.git"

printf "line1\nline2\nline3\nline4\nline5\n" > "$TMP/repo/shared.txt"
git -C "$TMP/repo" add shared.txt
git -C "$TMP/repo" commit -m "init" >/dev/null
git -C "$TMP/repo" push -u origin main >/dev/null

git -C "$TMP/repo" worktree add -b feat/alpha "$TMP/wt-alpha" main >/dev/null
git -C "$TMP/repo" worktree add -b feat/beta "$TMP/wt-beta" main >/dev/null

sed -i 's/line3/line3-alpha/' "$TMP/wt-alpha/shared.txt"
git -C "$TMP/wt-alpha" add shared.txt
git -C "$TMP/wt-alpha" commit -m "alpha" >/dev/null

sed -i 's/line3/line3-beta/' "$TMP/wt-beta/shared.txt"
git -C "$TMP/wt-beta" add shared.txt
git -C "$TMP/wt-beta" commit -m "beta" >/dev/null

"$BIN" plan init --repo "$TMP/repo" --base origin/main --json >/dev/null
"$BIN" plan push --repo "$TMP/repo" -m "smoke plan" --json >/dev/null

git -C "$TMP" clone "$TMP/remote.git" clone2 >/dev/null
"$BIN" plan pull --repo "$TMP/clone2" --json >/dev/null
if git -C "$TMP/clone2" branch -a | grep -q graft; then
  echo "ERROR: hidden refs/graft/plan leaked into branch list" >&2
  exit 1
fi

"$BIN" sync --repo "$TMP/repo" --no-provider --out "$TMP/graph.json" --json >/dev/null
"$BIN" next --graph "$TMP/graph.json" --json | grep -q '"conflict_pairs"'
"$BIN" next --graph "$TMP/graph.json" --json | grep -q 'shared.txt'

"$BIN" build --graph "$TMP/graph.json" --out "$TMP/index.html"
grep -q 'data-graft-ui="svelte"' "$TMP/index.html"
grep -q 'graft-graph-data' "$TMP/index.html"

echo "CLI smoke OK"
