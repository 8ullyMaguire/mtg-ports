#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
SRC="crates/port-p12-heirloom/src/lib.rs"
BAK="$(mktemp)"
cp "$SRC" "$BAK"
restore() {
  cp "$BAK" "$SRC"
  touch "$SRC"
}
trap 'restore; rm -f "$BAK"' EXIT
kills=0
total=0
run_mutation() {
  local name="$1" py="$2"
  total=$((total+1))
  python3 - "$SRC" <<PY
import sys
p=sys.argv[1]; s=open(p).read(); old,new=$py
if old not in s: raise SystemExit('mutation anchor missing: $name')
if s.count(old) != 1: raise SystemExit('mutation anchor not unique: $name (%d)' % s.count(old))
open(p,'w').write(s.replace(old,new,1))
PY
  if cargo test -p port-p12-heirloom --quiet >/dev/null 2>&1; then
    echo "MUTATION SURVIVED: $name" >&2
    restore
  else
    kills=$((kills+1))
    echo "killed: $name"
    restore
    echo "restored: $name (touched $SRC)"
  fi
}
run_mutation "raise v2 usd cap" '("pub const V2_USD_CAP: f64 = 0.5;", "pub const V2_USD_CAP: f64 = 5.0;")'
run_mutation "raise v2 tix cap" '("pub const V2_TIX_CAP: f64 = 0.2;", "pub const V2_TIX_CAP: f64 = 2.0;")'
run_mutation "ignore promo/precon original rarity" '("if rarity_rank(&orig) > rarity_rank(&printed) {", "if false && rarity_rank(&orig) > rarity_rank(&printed) {")'
run_mutation "require every printing cheap (break one-printing-any rule)" '("    if !eligible.is_empty() {\n        EvalResult {\n            legal: true,", "    if !eligible.is_empty() && rejected.is_empty() {\n        EvalResult {\n            legal: true,")'
run_mutation "overwrite lowest-seen with new price instead of min" '("(Some(a), Some(b)) => Some(a.min(b)),", "(Some(_a), Some(b)) => Some(b),")'
run_mutation "replace trend average with latest price" '("let trend = tail.iter().sum::<f64>() / tail.len() as f64;", "let trend = latest;")'
run_mutation "drop legacy-legal gate in v1" '("    if !card.legacy_legal {\n        return EvalResult {\n            legal: false,\n            reason: \"not_legacy_legal\".to_string(),", "    if false && !card.legacy_legal {\n        return EvalResult {\n            legal: false,\n            reason: \"not_legacy_legal\".to_string(),")'
restore
if ! cmp -s "$SRC" "$BAK"; then
  echo "restored source differs from backup" >&2
  exit 1
fi
touch "$SRC"
echo "mutation kills: $kills/$total"
test "$kills" -eq "$total"
