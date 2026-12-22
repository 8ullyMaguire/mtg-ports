#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
RULES="crates/port-p07-forge/src/rules.rs"
MODES="crates/port-p07-forge/src/modes.rs"
STORE="crates/port-p07-forge/src/store.rs"
BAK_DIR="$(mktemp -d)"
cp "$RULES" "$BAK_DIR/rules.rs"
cp "$MODES" "$BAK_DIR/modes.rs"
cp "$STORE" "$BAK_DIR/store.rs"
restore() {
  cp "$BAK_DIR/rules.rs" "$RULES"
  cp "$BAK_DIR/modes.rs" "$MODES"
  cp "$BAK_DIR/store.rs" "$STORE"
}
trap 'restore; rm -rf "$BAK_DIR"' EXIT

kills=0
total=0
run_mutation() {
  local name="$1" file="$2" old="$3" new="$4"
  total=$((total+1))
  python3 - "$file" "$old" "$new" <<'PY'
import sys
path, old, new = sys.argv[1], sys.argv[2], sys.argv[3]
s = open(path).read()
if old not in s:
    raise SystemExit(f"mutation anchor missing: {old!r}")
open(path, "w").write(s.replace(old, new, 1))
PY
  if cargo test -p port-p07-forge --quiet >/dev/null 2>&1; then
    echo "MUTATION SURVIVED: $name" >&2
  else
    kills=$((kills+1))
    echo "mutation killed: $name"
  fi
  restore
}

run_mutation "damage life sign flip" "$RULES" \
  'self.players[idx].life -= n;' \
  'self.players[idx].life += n;'

run_mutation "pump power sign flip" "$RULES" \
  'perm.power_bonus += p;' \
  'perm.power_bonus -= p;'

run_mutation "sealed nonland cap off-by-eight" "$MODES" \
  'candidates.into_iter().take(24)' \
  'candidates.into_iter().take(16)'

run_mutation "quest prerequisite bypass" "$STORE" \
  'if !quest_node_unlocked(conn, &quest, &node)? {' \
  'if false {'

run_mutation "shop unlock check bypass" "$STORE" \
  'refresh_unlocks(conn)?;
    if !unlocked_set(conn)?.contains(kind) {' \
  'refresh_unlocks(conn)?;
    if false {'

run_mutation "planar adjacency bypass" "$MODES" \
  'if !adjacent.contains(&target_id) {' \
  'if false {'

echo "mutation kills: $kills/$total"
test "$kills" -eq "$total"
