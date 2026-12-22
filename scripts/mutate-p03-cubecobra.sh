#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="$ROOT/target"
SRC="crates/port-p03-cubecobra/src/main.rs"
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
  if cargo test -p port-p03-cubecobra --quiet >/dev/null 2>&1; then
    echo "MUTATION SURVIVED: $name" >&2
  else
    kills=$((kills+1))
  fi
  cp "$BAK" "$SRC"
}
run_mutation "let non-owners view private cubes" \
  '("\"private\" => actor == Some(cube.owner.as_str()),", "\"private\" => true,")'
run_mutation "disable CSV formula neutralization" \
  '("text = format!(\"\x27{text}\");", "text = text.clone();")'
run_mutation "or instead of and in card filter" \
  '("FExpr::And(items) => items.iter().all(|item| eval_filter(item, card)),", "FExpr::And(items) => items.iter().any(|item| eval_filter(item, card)),")'
run_mutation "do not increment changelog version" \
  '("let new_version = cube.version + 1;", "let new_version = cube.version;")'
run_mutation "disable seeded pack shuffle" \
  '("for i in (1..len).rev() {", "for i in (0..0).rev() {")'
echo "mutation kills: $kills/$total"
test "$kills" -eq "$total"
