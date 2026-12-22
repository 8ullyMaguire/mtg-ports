#!/usr/bin/env bash
# Mutation battery for port-p37-mana-suite. Restores every touched source file,
# touches restored files to invalidate Cargo fingerprints, and verifies the
# original hash before exiting.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
SRC="crates/port-p37-mana-suite/src/lib.rs"
BACKUP="$(mktemp "${TMPDIR:-/tmp}/p37-mutate-backup.XXXXXX")"
cp "$SRC" "$BACKUP"
ORIG_SHA="$(sha256sum "$SRC" | awk '{print $1}')"

restore_src() {
  cp "$BACKUP" "$SRC"
  touch "$SRC"
}

restore() {
  restore_src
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
count = src.count(old)
if count != 1:
    raise SystemExit(f"mutation anchor must occur exactly once (got {count}): {old!r}")
open(path, "w").write(src.replace(old, new, 1))
PY
  touch "$SRC"
  if cargo test -p port-p37-mana-suite --quiet >/dev/null 2>&1; then
    echo "MUTATION SURVIVED: $name"
    restore_src
  else
    echo "mutation killed: $name"
    kills=$((kills + 1))
    restore_src
  fi
}

run_mutation "loyalty range drops the inclusive 20 boundary" \
  "                && value >= 0.0
                && value <= 20.0" \
  "                && value >= 0.0
                && value < 20.0"

run_mutation "shadow/half no longer imply ms-cost" \
  "    if props.cost || props.shadow || props.half {" \
  "    if props.cost {"

run_mutation "T cost token maps to untap instead of tap" \
  "        \"T\" => Some(\"tap\")," \
  "        \"T\" => Some(\"untap\"),"

run_mutation "mana CSS class selector prefix corrupted" \
  "            \".ms-{}::before {{ content: \\\"{}\\\"; }}\\n\"," \
  "            \".ms-x{}::before {{ content: \\\"{}\\\"; }}\\n\","

run_mutation "fixed prop emits wrong class name" \
  "    if props.fixed {
        classes.push(\"ms-fw\".to_string());" \
  "    if props.fixed {
        classes.push(\"ms-fw-bad\".to_string());"

run_mutation "SVG origin marker claims upstream copy" \
  "data-origin=\\\"clean-room-p37\\\"" \
  "data-origin=\\\"upstream-copy\\\""

run_mutation "react-mana accepted as a glyph symbol source" \
  "    if source == \"mana\" || source == \"mtg-font\" {" \
  "    if source == \"mana\" || source == \"react-mana\" {"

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
