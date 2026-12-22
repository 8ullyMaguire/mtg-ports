#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="$PWD/target"
SRC="crates/port-p02-archidekt/src/main.rs"
BAK="$(mktemp)"
cp "$SRC" "$BAK"
trap 'cp "$BAK" "$SRC"; rm -f "$BAK"' EXIT
kills=0
total=0
run_mutation() {
  local name="$1" py="$2"
  total=$((total+1))
  python3 - "$SRC" <<PY
import sys
p=sys.argv[1]; s=open(p).read(); old,new=$py
if old not in s: raise SystemExit('mutation anchor missing: $name')
open(p,'w').write(s.replace(old,new,1))
PY
  if cargo test -p port-p02-archidekt --quiet >/dev/null 2>&1; then
    echo "MUTATION SURVIVED: $name" >&2
  else
    kills=$((kills+1))
  fi
  cp "$BAK" "$SRC"
}
run_mutation "category any operator becomes all" '("    match rule.operator.as_str() {\n        \"any\" => matches.iter().any(|m| *m),", "    match rule.operator.as_str() {\n        \"any\" => matches.iter().all(|m| *m),")'
run_mutation "stats land count zeroed" '("            land_count += qty;", "            land_count += 0;")'
run_mutation "legality illegal_card error code renamed" '("\"code\": \"illegal_card\", \"format\": format, \"card\": card.name, \"status\": status,", "\"code\": \"legal_card\", \"format\": format, \"card\": card.name, \"status\": status,")'
run_mutation "playtest draw does not remove top card" '("fn draw_top<T: Clone>(library: &mut Vec<T>) -> Option<T> {\n    library.pop()\n}", "fn draw_top<T: Clone>(library: &mut Vec<T>) -> Option<T> {\n    library.first().cloned()\n}")'
run_mutation "vendor deck total ignores quantity" '("                Some(price) => total += price * qty,", "                Some(price) => total += price,")'
echo "mutation kills: $kills/$total"
test "$kills" -eq "$total"
