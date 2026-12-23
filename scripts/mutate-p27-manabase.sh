#!/usr/bin/env bash
# Mutation battery for port-p27-manabase. Restores every touched source file and
# verifies its original hash before exiting.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
SRC="crates/port-p27-manabase/src/lib.rs"
BACKUP="$(mktemp "${TMPDIR:-/tmp}/p27-mutate-backup.XXXXXX")"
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
  if cargo test -p port-p27-manabase --lib --quiet >/dev/null 2>&1; then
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

run_mutation "white mana pip parsed as blue" \
  '"W" => pool.w += 1,' \
  '"W" => pool.u += 1,'

run_mutation "mulligan 7-card land filter drops 6-land hands" \
  '7 => &[0, 1, 6, 7],' \
  '7 => &[0, 1, 7],'

run_mutation "checklands always enter tapped" \
  $'    !controlled\n}' \
  $'    let _ = controlled;\n    true\n}'

run_mutation "Urborg stops granting black mana" \
  "if urborg && color == 'B' {" \
  "if false && urborg && color == 'B' {"

run_mutation "fetch search ignores basic land subtypes" \
  'if card_info.subtypes.iter().any(|s| s == basic) {' \
  'if card_info.subtypes.iter().any(|s| s == basic) { let _ = basic; } if false {'

run_mutation "Chained to the Rocks ignores Mountain requirement" \
  'if name == "Chained to the Rocks" && !state.mountain_in_play(db) {' \
  'if false && name == "Chained to the Rocks" && !state.mountain_in_play(db) {'

run_mutation "confidence markers suppressed in report renderers" \
  'err >= 0.0005' \
  'err >= 9.0'

run_mutation "comparison probability reads turn 1 instead of the spell CMC turn" \
  'let turn = cmc as usize;' \
  'let turn = 1usize;'

run_mutation "comparison includes non-shared spells" \
  'if !in_all {' \
  'if false {'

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
