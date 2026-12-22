#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
SRC="crates/port-p05-edhrec/src/main.rs"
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
  if cargo test -p port-p05-edhrec --quiet >/dev/null 2>&1; then
    echo "MUTATION SURVIVED: $name" >&2
  else
    kills=$((kills+1))
    echo "mutation killed: $name"
  fi
  cp "$BAK" "$SRC"
}
run_mutation "synergy sign flip" '("let synergy = round4(inclusion - baseline_rate);", "let synergy = round4(inclusion + baseline_rate);")'
run_mutation "lift multiply instead of ratio" '("let lift = if baseline_rate > 0.0 { round4(inclusion / baseline_rate) } else { 0.0 };", "let lift = if baseline_rate > 0.0 { round4(inclusion * baseline_rate) } else { 0.0 };")'
run_mutation "budget band threshold broken" '("if price < 100.0 {", "if price < 0.0 {")'
run_mutation "tag detection disabled" '("patterns.iter().any(|p| haystack.contains(*p))", "patterns.iter().any(|_p| false)")'
run_mutation "similarity score zeroed" '("let score = round4(intersection as f64 / union as f64);", "let score = 0.0;")'
echo "mutation kills: $kills/$total"
test "$kills" -eq "$total"
