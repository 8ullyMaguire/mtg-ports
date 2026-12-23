#!/usr/bin/env bash
# Mutation battery for port-p46-mtg-to-xmage. Every touched source file is
# restored and touched to invalidate Cargo fingerprints, then SHA-256 verified.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
SRC="crates/port-p46-mtg-to-xmage/src/lib.rs"
BACKUP="$(mktemp "${TMPDIR:-/tmp}/p46-mutate-backup.XXXXXX")"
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
  if cargo test -p port-p46-mtg-to-xmage --quiet >/dev/null 2>&1; then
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

run_mutation "Moxfield PLST collector split disabled" \
  'if set == "PLST" {' \
  'if set == "PLSTX" {'

run_mutation "Moxfield promo set first-character drop removed" \
  'set = set[1..].to_string();' \
  'set = set.to_string();'

run_mutation "commander sideboard mapping disabled" \
  'let sideboard: Vec<DeckCard> = if deck.format == "commander" {' \
  'let sideboard: Vec<DeckCard> = if deck.format == "commanderx" {'

run_mutation "split-layout double-face exemption removed" \
  'if name.contains("//") && layout != "split" {' \
  'if name.contains("//") {'

run_mutation "unknown config key accepted" \
  'if !CONFIG_KEYS.contains(&key) {' \
  'if !CONFIG_KEYS.contains(&key) && false {'

run_mutation "MTGGoldfish sideboard divider not matched" \
  'let divider = "<th colspan='\''4'\''>\nSideboard";' \
  'let divider = "<th colspan='\''4'\''>\nSideboardX";'

run_mutation "MTGGoldfish format tag suffix not stripped" \
  'let format = strip_tags(format_line).trim().to_ascii_lowercase();' \
  'let format = format_line.trim().to_ascii_lowercase();'

run_mutation "MTGGoldfish deck id length check off by one" \
  'if digits.len() != 7 {' \
  'if digits.len() != 6 {'

run_mutation "saved-config blank usernames kept" \
  '        if !username.trim().is_empty() {
            pairs.push((source, username.trim().to_string()));' \
  '        if username.trim().is_empty() {
            pairs.push((source, username.trim().to_string()));'

run_mutation "problematic warning wording drift" \
  'format!("     [!] {count} card(s) might not have been imported incorrectly, check your deck.")' \
  'format!("     [!] {count} card(s) may have import problems, check your deck.")'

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
