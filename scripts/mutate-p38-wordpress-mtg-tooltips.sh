#!/usr/bin/env bash
# Mutation battery for port-p38-wordpress-mtg-tooltips. Restores every touched
# source file, touches it to invalidate Cargo fingerprints, and verifies its
# original SHA-256 before exiting.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
SRC="crates/port-p38-wordpress-mtg-tooltips/src/lib.rs"
BACKUP="$(mktemp "${TMPDIR:-/tmp}/p38-mutate-backup.XXXXXX")"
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
  if cargo test -p port-p38-wordpress-mtg-tooltips --quiet >/dev/null 2>&1; then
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

run_mutation "card set/number suffix parsing disabled" \
  'return (name, Some(set), Some(digits));' \
  'return (s.to_string(), None, None);'

run_mutation "shortcard [c] alias removed" \
  'pub const CARD_TAGS: &[&str] = &["mtg_card", "card", "c"];' \
  'pub const CARD_TAGS: &[&str] = &["mtg_card", "card"];'

run_mutation "deck column break before Lands disabled" \
  '} else if next_name.contains("Lands") && !second_column {' \
  '} else if false && next_name.contains("Lands") && !second_column {'

run_mutation "settings font-size empty fallback wrong" \
  'if self.font_size <= 0 {
            self.font_size = DEFAULT_FONT_SIZE;
        }' \
  'if self.font_size <= 0 {
            self.font_size = 42;
        }'

run_mutation "missing tooltip reports found=true" \
  'None => Ok(json!({
                "found": false,
                "name": lookup_name,' \
  'None => Ok(json!({
                "found": true,
                "name": lookup_name,'

run_mutation "deck title html escaping disabled" \
  '<h3 class=\"mtg_deck_title\">{}</h3>",
            esc_html(title)' \
  '<h3 class=\"mtg_deck_title\">{}</h3>",
            title.clone()'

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
