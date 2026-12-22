#!/usr/bin/env bash
# Mutation battery for port-p42-mtg-card-analyzer. Every touched source file is
# restored and touched to invalidate Cargo fingerprints, then SHA-256 verified.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
SRC="crates/port-p42-mtg-card-analyzer/src/lib.rs"
BACKUP="$(mktemp "${TMPDIR:-/tmp}/p42-mutate-backup.XXXXXX")"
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
if src.count(old) != 1:
    raise SystemExit(f"mutation anchor is not unique ({src.count(old)}): {old!r}")
open(path, "w").write(src.replace(old, new, 1))
PY
  touch "$SRC"
  if cargo test -p port-p42-mtg-card-analyzer --quiet >/dev/null 2>&1; then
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

run_mutation "name punctuation normalization disabled" \
  'if ch.is_alphanumeric() {' \
  'if !ch.is_whitespace() {'

run_mutation "image pixel-axis limit disabled" \
  'if width > MAX_IMAGE_AXIS || height > MAX_IMAGE_AXIS {' \
  'if false {'

run_mutation "exact fuzzy match confidence zeroed" \
  'let percentage = if norm_name == query {
                1.0
            } else {' \
  'let percentage = if norm_name == query {
                0.0
            } else {'

run_mutation "generic mana symbols omitted from mana value" \
  'generic += n;
                mana_value += n as f64;' \
  'generic += n;
                mana_value += 0.0;'

run_mutation "mythic rarity mapped to rare" \
  '"M" => Some("mythic".into()),' \
  '"M" => Some("rare".into()),'

run_mutation "verified single-candidate decision downgraded" \
  '} else if matches.len() == 1 && verified_printing {
        "matched"' \
  '} else if matches.len() == 1 && verified_printing {
        "needs_attention"'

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
