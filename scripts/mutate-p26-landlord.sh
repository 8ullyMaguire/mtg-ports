#!/usr/bin/env bash
# Mutation battery for port-p26-landlord. Restores every touched source file and
# verifies its original hash before exiting.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
SRC="crates/port-p26-landlord/src/lib.rs"
BACKUP="$(mktemp "${TMPDIR:-/tmp}/p26-mutate-backup.XXXXXX")"
cp "$SRC" "$BACKUP"
ORIG_SHA="$(sha256sum "$SRC" | awk '{print $1}')"

restore() {
  cp "$BACKUP" "$SRC"
  touch "$SRC"
  rm -f "$BACKUP"
}
trap restore EXIT

kills=0
total=0
run_mutation() {
  local name="$1" old="$2" new="$3"
  total=$((total + 1))
  python3 - "$SRC" "$old" "$new" <<'PY'
import sys
path, old, new = sys.argv[1], sys.argv[2], sys.argv[3]
src = open(path).read()
if old not in src:
    raise SystemExit(f"mutation anchor not found: {old!r}")
open(path, "w").write(src.replace(old, new, 1))
PY
  touch "$SRC"
  if cargo test -p port-p26-landlord --quiet >/dev/null 2>&1; then
    echo "MUTATION SURVIVED: $name"
    cp "$BACKUP" "$SRC"
    touch "$SRC"
  else
    echo "mutation killed: $name"
    kills=$((kills + 1))
    cp "$BACKUP" "$SRC"
    touch "$SRC"
  fi
}

run_mutation "red mana pip parsed as green" \
  "'R' => ManaCost::from_rgbuwc(count, 0, 0, 0, 0, 0)," \
  "'R' => ManaCost::from_rgbuwc(0, count, 0, 0, 0, 0),"

run_mutation "London mulligan land filter disabled" \
  "let sufficient_land_count = !land_filter.contains(&land_count);" \
  "let sufficient_land_count = true;"

run_mutation "acceptable-hand mulligan requirement ignored" \
  "let disregard_acceptable = norm.acceptable_hands.is_empty();" \
  "let disregard_acceptable = true;"

run_mutation "recommended land count first threshold made inclusive" \
  "let result = if cmc < 0.8 {" \
  "let result = if cmc <= 0.8 {"

run_mutation "base64 decoder accepts data after padding" \
  "if padding > 0 {" \
  "if false && padding > 0 {"

run_mutation "base64 decoder keeps padding bytes" \
  "let expected_len = vals.len() / 4 * 3 - padding;" \
  "let expected_len = vals.len() / 4 * 3;"

restore
trap - EXIT
AFTER_SHA="$(sha256sum "$SRC" | awk '{print $1}')"
if [ "$ORIG_SHA" != "$AFTER_SHA" ]; then
  echo "restore verification FAILED: $ORIG_SHA != $AFTER_SHA" >&2
  exit 1
fi
echo "restored source sha256: $AFTER_SHA"
echo "mutation battery: $kills/$total killed"
test "$kills" -eq "$total"
test "$kills" -ge 3
