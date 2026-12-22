#!/usr/bin/env bash
# Mutation battery for port-p43-mtg-scanner. Every touched source file is
# restored and touched to invalidate Cargo fingerprints, then SHA-256 verified.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
SRC="crates/port-p43-mtg-scanner/src/lib.rs"
BACKUP="$(mktemp "${TMPDIR:-/tmp}/p43-mutate-backup.XXXXXX")"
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
  if cargo test -p port-p43-mtg-scanner --quiet >/dev/null 2>&1; then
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

run_mutation "FR language token no longer parsed" \
  'if data.lang.is_empty() && (token == "EN" || token == "FR") {' \
  'if data.lang.is_empty() && token == "EN" {'

run_mutation "reserved lands bin disabled" \
  'if card.card_type == "L" {' \
  'if card.card_type == "Q" {'

run_mutation "glyph match confidence floored at one half" \
  'Some((ch, 1.0 - dist as f64 / 35.0))' \
  'Some((ch, 0.5))'

run_mutation "reserved filter index 2 accepted" \
  'if !(3..=MAX_FILTER_INDEX).contains(&index) {' \
  'if !(2..=MAX_FILTER_INDEX).contains(&index) {'

run_mutation "filter index ceiling widened past 15" \
  'pub const MAX_FILTER_INDEX: u8 = 15;' \
  'pub const MAX_FILTER_INDEX: u8 = 20;'

run_mutation "workflow stage sum no longer two seconds" \
  'pub const WORKFLOW_STAGE_SECONDS: [f64; 4] = [0.5, 0.9, 0.3, 0.3];' \
  'pub const WORKFLOW_STAGE_SECONDS: [f64; 4] = [0.5, 1.0, 0.3, 0.3];'

run_mutation "image axis limit disabled" \
  'if width > MAX_IMAGE_AXIS || height > MAX_IMAGE_AXIS {' \
  'if false {'

restore
trap - EXIT
AFTER_SHA="$(sha256sum "$SRC" | awk '{print $1}')"
if [ "$AFTER_SHA" != "$ORIG_SHA" ]; then
  echo "restore FAILED: $ORIG_SHA != $AFTER_SHA"
  exit 1
fi
echo "mutation battery: $kills/$total killed; restored sha256 $AFTER_SHA"
if [ "$kills" -ne "$total" ]; then
  echo "MUTATION SURVIVORS PRESENT"
  exit 1
fi
