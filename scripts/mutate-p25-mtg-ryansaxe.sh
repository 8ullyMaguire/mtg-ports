#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
SRC="crates/port-p25-mtg-ryansaxe/src/core.rs"
BACKUP="$(mktemp "${TMPDIR:-/tmp}/p25-mutate-backup.XXXXXX")"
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
    raise SystemExit(f'mutation anchor not found: {old!r}')
open(path, 'w').write(src.replace(old, new, 1))
PY
  if cargo test -p port-p25-mtg-ryansaxe --quiet >/dev/null 2>&1; then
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

run_mutation "card names no longer canonicalized to lowercase" \
  'pub fn canonical_name(name: &str) -> String {
    name.split("//")
        .next()
        .unwrap_or(name)
        .trim()
        .to_lowercase()
}' \
  'pub fn canonical_name(name: &str) -> String {
    name.split("//")
        .next()
        .unwrap_or(name)
        .trim()
        .to_string()
}'

run_mutation "empty expansion accepted instead of rejected" \
  'if raw_cards.is_empty() {
        bail!("bad_query: expansion has no cards");
    }' \
  'if false {
        bail!("bad_query: expansion has no cards");
    }'

run_mutation "draft import kind misdetected as game" \
  'if first_line.contains("pack_card_") || first_line.contains("pack_number") {
        return "draft";
    }' \
  'if first_line.contains("pack_card_") || first_line.contains("pack_number") {
        return "game";
    }'

run_mutation "17Lands refused source re-enabled" \
  'if src == "17lands_api" || src == "17lands_scrape" || src.contains("17lands_scrape") {
        bail!("source_refused: 17Lands scraping/api permission mode is disabled; use a permitted CSV/JSON import");
    }' \
  'if false {
        bail!("source_refused: 17Lands scraping/api permission mode is disabled; use a permitted CSV/JSON import");
    }'

run_mutation "empty pack accepted by recommendation" \
  'if offered.is_empty() {
        bail!("bad_query: pack must contain at least one card name");
    }' \
  'if false {
        bail!("bad_query: pack must contain at least one card name");
    }'

run_mutation "basic allocation drops remainder loop" \
  'while assigned < n_basics && !remainders.is_empty() {' \
  'while false && assigned < n_basics && !remainders.is_empty() {'

run_mutation "deck builder targets 22 spells instead of 23" \
  'let target_spells = 23u32.min(total_nonbasic);' \
  'let target_spells = 22u32.min(total_nonbasic);'

run_mutation "deck builder fills to 39 cards instead of 40" \
  'let basics_needed = 40u32.saturating_sub(selected_count);' \
  'let basics_needed = 39u32.saturating_sub(selected_count);'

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
