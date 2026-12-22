#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
SRC_DIR="crates/port-p08-phase/src"
BAK_DIR="$(mktemp -d)"
cp -a "$SRC_DIR/." "$BAK_DIR/"
cleanup() {
  cp -a "$BAK_DIR/." "$SRC_DIR/"
  find "$SRC_DIR" -type f -exec touch {} +
  rm -rf "$BAK_DIR"
}
trap cleanup EXIT
kills=0
total=0
run_mutation() {
  local name="$1" file="$2" py="$3"
  total=$((total+1))
  cp -a "$BAK_DIR/." "$SRC_DIR/"
  find "$SRC_DIR" -type f -exec touch {} +
  python3 - "$SRC_DIR/$file" <<PY
import sys
p=sys.argv[1]; s=open(p).read(); old,new=$py
if old not in s: raise SystemExit('mutation anchor missing: $name')
open(p,'w').write(s.replace(old,new,1))
PY
  if cargo test -p port-p08-phase --quiet >/dev/null 2>&1; then
    echo "MUTATION SURVIVED: $name" >&2
  else
    kills=$((kills+1))
    echo "mutation killed: $name"
  fi
  cp -a "$BAK_DIR/." "$SRC_DIR/"
  find "$SRC_DIR" -type f -exec touch {} +
}
run_mutation "viewer filter inversion leaks opponent hands" "engine.rs" \
  '("if index as u32 != viewer {", "if index as u32 == viewer {")'
run_mutation "lightning bolt damage 3 -> 2" "engine.rs" \
  '("let new_life = old_life - 3;", "let new_life = old_life - 2;")'
run_mutation "delta base-hash verification inverted" "codec.rs" \
  '("if actual_base_hash != base_hash {", "if actual_base_hash == base_hash {")'
run_mutation "wire compression threshold 256 -> 0" "wire.rs" \
  '("pub const COMPRESSION_THRESHOLD: usize = 256;", "pub const COMPRESSION_THRESHOLD: usize = 0;")'
run_mutation "card export schema check disabled" "fixtures.rs" \
  '("if !obj.get(\"card_type\").is_some_and(Value::is_object) {", "if false {")'
echo "mutation kills: $kills/$total"
test "$kills" -eq "$total"
