#!/usr/bin/env bash
# Mutation battery for port-p34-magic-preconstructed-decks. Restores every touched
# source file, touches it to invalidate Cargo fingerprints, and verifies its
# original SHA-256 before exiting.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
SRC="crates/port-p34-magic-preconstructed-decks/src/lib.rs"
BACKUP="$(mktemp "${TMPDIR:-/tmp}/p34-mutate-backup.XXXXXX")"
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
  if cargo test -p port-p34-magic-preconstructed-decks --quiet >/dev/null 2>&1; then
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

run_mutation "printed decklist annotations disabled" \
  'let differs = !sc.eq_ignore_ascii_case(deck_set) || number != "*";' \
  'let differs = false;'

run_mutation "foil flag parsed as non-foil" \
  'if strip_tag_ci(&mut card_name, "[foil]") {
            foil = true;
        }' \
  'if strip_tag_ci(&mut card_name, "[foil]") {
            foil = false;
        }'

run_mutation "deck type exact section size inverted" \
  'SizeRule::Exact(n) => *n == size,' \
  'SizeRule::Exact(n) => *n != size,'

run_mutation "cross-set annotation index disabled" \
  'let annotated = !sc.eq_ignore_ascii_case(&p.set_code);' \
  'let annotated = false;'

run_mutation "browse set filter inverted" \
  'where_parts.push("set_code_upper = UPPER(?)".to_string());' \
  'where_parts.push("set_code_upper <> UPPER(?)".to_string());'

run_mutation "source metadata never read" \
  'if let Some(v) = rest.strip_prefix("SOURCE:") {
                if !v.trim().is_empty() {
                    source_count += 1;
                }
            }' \
  'if let Some(v) = rest.strip_prefix("SOURCE:") {
                let _ = v;
            }'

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
