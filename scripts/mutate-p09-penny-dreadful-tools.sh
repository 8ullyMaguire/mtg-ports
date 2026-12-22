#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
SRC="crates/port-p09-penny-dreadful/src/lib.rs"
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
  if cargo test -p port-p09-penny-dreadful --quiet >/dev/null 2>&1; then
    echo "MUTATION SURVIVED: $name" >&2
  else
    kills=$((kills+1))
  fi
  cp "$BAK" "$SRC"
}
run_mutation "negate season ban precedence" '("return (false, \"banned\".to_string());", "return (true, \"banned\".to_string());")'
run_mutation "negate addition legality" '("return (true, \"addition\".to_string());", "return (false, \"addition\".to_string());")'
run_mutation "wrong trophy threshold" '("let trophy = wins == 5 && losses == 0 && draws == 0;", "let trophy = wins == 4 && losses == 0 && draws == 0;")'
run_mutation "flip matchup winner comparison" '("if lg > rg {", "if lg < rg {")'
run_mutation "break MTGO cast parser" '("line.split_once(\" casts \")", "line.split_once(\" castz \")")'
run_mutation "raise archetype key-card threshold" '("Some((id, score)) if score >= 2 => Ok(Some(id)),", "Some((id, score)) if score >= 99 => Ok(Some(id)),")'
echo "mutation kills: $kills/$total"
test "$kills" -eq "$total"
