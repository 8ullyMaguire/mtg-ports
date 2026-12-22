#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
BACKUP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p13-mut.XXXXXX")"

restore_all() {
  if [ -d "$BACKUP_DIR" ]; then
    while IFS= read -r b; do
      rel="${b#$BACKUP_DIR/}"
      if [ -f "$ROOT/$rel" ]; then
        cp "$b" "$ROOT/$rel"
        touch "$ROOT/$rel"
      fi
    done < <(find "$BACKUP_DIR" -type f 2>/dev/null)
  fi
}
cleanup() {
  restore_all
  rm -rf "$BACKUP_DIR"
}
trap cleanup EXIT

backup_file() {
  rel="$1"
  if [ ! -f "$BACKUP_DIR/$rel" ]; then
    mkdir -p "$BACKUP_DIR/$(dirname "$rel")"
    cp "$ROOT/$rel" "$BACKUP_DIR/$rel"
  fi
}

restore_one() {
  rel="$1"
  cp "$BACKUP_DIR/$rel" "$ROOT/$rel"
  touch "$ROOT/$rel"
  cmp -s "$BACKUP_DIR/$rel" "$ROOT/$rel" || { echo "restore mismatch for $rel" >&2; exit 1; }
}

run_mutation() {
  label="$1"; rel="$2"; old="$3"; new="$4"
  backup_file "$rel"
  MUT_FILE="$ROOT/$rel" MUT_OLD="$old" MUT_NEW="$new" python3 - <<'PY'
import os, sys
path = os.environ['MUT_FILE']
old = os.environ['MUT_OLD']
new = os.environ['MUT_NEW']
text = open(path).read()
count = text.count(old)
if count != 1:
    sys.exit(f'mutation anchor count={count} in {path}: {old!r}')
open(path, 'w').write(text.replace(old, new, 1))
PY
  if cmp -s "$ROOT/$rel" "$BACKUP_DIR/$rel"; then
    echo "mutation did not change file: $label" >&2
    restore_one "$rel"
    exit 1
  fi
  if cargo test -p port-p13-best-mtg-deck --quiet >/dev/null 2>&1; then
    echo "SURVIVED mutation: $label" >&2
    restore_one "$rel"
    exit 1
  fi
  echo "killed mutation: $label"
  restore_one "$rel"
  KILLED=$((KILLED + 1))
}

KILLED=0
CORE="crates/port-p13-best-mtg-deck/src/core.rs"

run_mutation "basic land injection count" "$CORE" \
  '("island", 25)' \
  '("island", 26)'

run_mutation "cards-needed accounting" "$CORE" \
  'cards_you_need: cards_total - your_cards,' \
  'cards_you_need: cards_total,'

run_mutation "collection tab cleaning" "$CORE" \
  ".replace('\t', \" \")" \
  ".replace('\t', \"\")"

run_mutation "arena wildcard accounting" "$CORE" \
  'm.insert(rarity.to_string(), json!(cur + copies));' \
  'm.insert(rarity.to_string(), json!(cur));'

run_mutation "deck formatter title exceptions" "$CORE" \
  "} else if exceptions.contains(w) {
            out.push((*w).to_string());" \
  "} else if exceptions.contains(w) {
            out.push(cap(w));"

if [ "$KILLED" -lt 3 ]; then
  echo "expected at least 3 killed mutations, got $KILLED" >&2
  exit 1
fi
# All restored files are touched and byte-identical; prove tests pass again.
cargo test -p port-p13-best-mtg-deck --quiet
echo "mutations killed: $KILLED (all restored files touched and verified)"
