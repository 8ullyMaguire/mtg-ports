#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
BACKUP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p22-mut.XXXXXX")"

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
  if cargo test -p port-p22-mtg-ssm --quiet >/dev/null 2>&1; then
    echo "SURVIVED mutation: $label" >&2
    restore_one "$rel"
    exit 1
  fi
  echo "killed mutation: $label"
  restore_one "$rel"
  KILLED=$((KILLED + 1))
}

KILLED=0
LIB="crates/port-p22-mtg-ssm/src/lib.rs"

run_mutation "promo merge collector suffix" "$LIB" \
  "cnum.push('p');" \
  "cnum.push('x');"

run_mutation "diff count subtraction" "$LIB" \
  'nonfoil: l.nonfoil - r.nonfoil,' \
  'nonfoil: l.nonfoil + r.nonfoil,'

run_mutation "collection value cents" "$LIB" \
  'cc.nonfoil * price_cents(card.prices.usd) + cc.foil * price_cents(card.prices.usd_foil)' \
  'cc.nonfoil * price_cents(card.prices.usd)'

run_mutation "CSV set code uppercase" "$LIB" \
  '                .write_record([
                    set.code.to_uppercase(),' \
  '                .write_record([
                    set.code.clone(),'

if [ "$KILLED" -lt 3 ]; then
  echo "expected at least 3 killed mutations, got $KILLED" >&2
  exit 1
fi
# All restored files are touched and byte-identical; prove tests pass again.
cargo test -p port-p22-mtg-ssm --quiet
echo "mutations killed: $KILLED (all restored files touched and verified)"
