#!/usr/bin/env bash
# Mutation battery for port-p39-decker. Restores every touched source file,
# touches it to invalidate Cargo fingerprints, and verifies its original SHA-256.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
SRC="crates/port-p39-decker/src/lib.rs"
BACKUP="$(mktemp "${TMPDIR:-/tmp}/p39-mutate-backup.XXXXXX")"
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
  if cargo test -p port-p39-decker --quiet >/dev/null 2>&1; then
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

run_mutation "deck text card count off-by-one" \
  'let count: u32 = digits.parse().ok()?;' \
  'let count: u32 = digits.parse::<u32>().ok()? + 1;'

run_mutation "magic header no longer identifies as magic" \
  '"Magic: The Gathering" | "Magic" | "MTG" => "magic",' \
  '"Magic: The Gathering" | "Magic" | "MTG" => "none",'

run_mutation "TTS BackIsHidden flag flipped off" \
  '"BackIsHidden": true,' \
  '"BackIsHidden": false,'

run_mutation "TTS CardID formula shifted" \
  'let card_id = key * 100 + 1;' \
  'let card_id = key * 100 + 2;'

run_mutation "TTS load DeckIDs/ContainedObjects length check disabled" \
  'if deck_ids.len() != contained.len() {' \
  'if false {'

run_mutation "TTS load DeckIDs vs CardID mismatch check disabled" \
  'if deck_id != card_id {' \
  'if false {'

run_mutation "editor add-card merge overwrites copies" \
  'entry.copies = entry.copies.saturating_add(copies);' \
  'entry.copies = copies;'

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
