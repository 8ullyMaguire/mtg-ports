#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
SRC="crates/port-p11-legality-checker/src/lib.rs"
BAK="$(mktemp)"
cp "$SRC" "$BAK"
ORIG_HASH="$(sha256sum "$SRC" | awk '{print $1}')"
cleanup() {
  cp "$BAK" "$SRC"
  touch "$SRC"
  rm -f "$BAK"
}
trap cleanup EXIT
kills=0
total=0
run_mutation() {
  local name="$1" py="$2"
  total=$((total+1))
  python3 - "$SRC" <<PY
import sys
p = sys.argv[1]
s = open(p).read()
old, new = $py
if old not in s:
    raise SystemExit('mutation anchor missing: $name')
open(p, 'w').write(s.replace(old, new, 1))
PY
  if cargo test -p port-p11-legality-checker --quiet >/dev/null 2>&1; then
    echo "MUTATION SURVIVED: $name" >&2
  else
    echo "mutation killed: $name"
    kills=$((kills+1))
  fi
  cp "$BAK" "$SRC"
  touch "$SRC"
}
run_mutation "disable banned precedence in deck validation" '("if banned_cards.contains(&card_lower) {", "if false && banned_cards.contains(&card_lower) {")'
run_mutation "invert percentile direction" '("let raw = (len as f64 * percentage).ceil() as isize - 1;", "let raw = (len as f64 * (1.0 - percentage)).ceil() as isize - 1;")'
run_mutation "disable CardFilter banned exclusion" '("if self.is_banned(&card.name) {", "if false && self.is_banned(&card.name) {")'
run_mutation "break comment line skipping" '("if text.is_empty() || text.starts_with(\u0027#\u0027) {", "if text.is_empty() || text.starts_with(\u0027@\u0027) {")'
run_mutation "invert update threshold comparison" '("Some(days) => days >= threshold_days,", "Some(days) => days < threshold_days,")'
run_mutation "change Moxfield header count" '("    \u0022Count\u0022,", "    \u0022Qty\u0022,")'
cp "$BAK" "$SRC"
touch "$SRC"
CUR_HASH="$(sha256sum "$SRC" | awk '{print $1}')"
if [ "$CUR_HASH" != "$ORIG_HASH" ]; then
  echo "mutation restore hash mismatch" >&2
  exit 1
fi
echo "mutation kills: $kills/$total"
test "$kills" -eq "$total"
test "$kills" -ge 3
