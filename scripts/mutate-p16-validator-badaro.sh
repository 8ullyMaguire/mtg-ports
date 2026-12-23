#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
SRC="crates/port-p16-validator-badaro/src/core.rs"
BAK="$(mktemp)"
cp "$SRC" "$BAK"
restore() { cp "$BAK" "$SRC"; rm -f "$BAK"; }
trap restore EXIT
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
  if cargo test -p port-p16-validator-badaro --quiet >/dev/null 2>&1; then
    echo "MUTATION SURVIVED: $name" >&2
  else
    kills=$((kills+1))
  fi
  cp "$BAK" "$SRC"
  touch "$SRC"
}
run_mutation "negate ban list check" '("if format.banned.iter().any(|b| b.eq_ignore_ascii_case(&name)) {", "if false {")'
run_mutation "raise copy limit by one" '("else { format.rules.max_copies };", "else { format.rules.max_copies + 1 };")'
run_mutation "disable set-list membership check" '("if known && legal_printings.is_empty() {", "if known {")'
run_mutation "disable basic land exemption" '("let basic_exempt = format.rules.basic_land_exempt && is_basic_land(printings, &name);", "let basic_exempt = false;")'
run_mutation "flip deck minimum comparison" '("if main_count < format.rules.min_maindeck {", "if main_count > format.rules.min_maindeck {")'
run_mutation "skip card-list banned precedence" '("let (legal, reason, message) = if banned {", "let (legal, reason, message) = if false {")'
run_mutation "treat card-list unknown as legal" '("} else if printings.is_empty() || !in_format {", "} else if false {")'
cp "$BAK" "$SRC"
touch "$SRC"
echo "mutation kills: $kills/$total"
test "$kills" -eq "$total"
