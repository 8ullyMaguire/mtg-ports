#!/usr/bin/env bash
# P41 mutation battery: apply one targeted behavioral mutation at a time,
# require the port tests to kill it, restore the source and touch it so Cargo
# recompiles clean source.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="$ROOT/target"

IMAGE="crates/port-p41-mtg-card-reader/src/image.rs"
LIB="crates/port-p41-mtg-card-reader/src/lib.rs"

BACKUP="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p41-mut.XXXXXX")"
restore() {
  cp "$BACKUP/image.rs" "$IMAGE"
  cp "$BACKUP/lib.rs" "$LIB"
  touch "$IMAGE" "$LIB"
}
cleanup() {
  restore
  rm -rf "$BACKUP"
}
trap cleanup EXIT

cp "$IMAGE" "$BACKUP/image.rs"
cp "$LIB" "$BACKUP/lib.rs"

kills=0
total=0

mutate() {
  local file="$1" old="$2" new="$3" label="$4"
  total=$((total + 1))
  python3 - "$file" "$old" "$new" <<'PY'
import sys
path, old, new = sys.argv[1], sys.argv[2], sys.argv[3]
text = open(path, encoding='utf-8').read()
count = text.count(old)
if count != 1:
    raise SystemExit(f"mutation anchor count {count} != 1 in {path}: {old!r}")
open(path, 'w', encoding='utf-8').write(text.replace(old, new, 1))
PY
  # Make sure the mutated source is newer than the previous build artifact.
  touch "$file"
  set +e
  out="$(cargo test -p port-p41-mtg-card-reader --quiet 2>&1)"
  rc=$?
  set -e
  restore
  if [ "$rc" -eq 0 ]; then
    echo "SURVIVED: $label"
    echo "$out"
    echo "mutation kills: $kills/$total (FAIL)"
    exit 1
  fi
  kills=$((kills + 1))
  echo "KILLED: $label"
}

mutate "$IMAGE" \
  "let passed = (f64::from(d1) < 0.75 * f64::from(d2)) || (d1 == 0 && d2 > 0);" \
  "let passed = false;" \
  "descriptor ratio-test match acceptance forced false"

mutate "$LIB" \
  'let line = format!("{qty} {name}");' \
  'let line = format!("{name} {qty}");' \
  "decklist line swaps quantity and card name"

mutate "$LIB" \
  "if let Some((set_code, number)) = sel.split_once(':') {" \
  "if let Some((set_code, number)) = sel.split_once('|') {" \
  "set:collector_number card selector parsing disabled"

mutate "$LIB" \
  "let conf = good as f64 / denom;" \
  "let conf = 0.0;" \
  "recognition confidence forced to zero"

echo "mutation kills: $kills/$total"
test "$kills" -eq "$total"
