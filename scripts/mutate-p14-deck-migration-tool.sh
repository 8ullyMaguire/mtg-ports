#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
SRC="crates/port-p14-deck-migration-tool/src/lib.rs"
BACKUP="$(mktemp "${TMPDIR:-/tmp}/p14-mutate-backup.XXXXXX")"
cp "$SRC" "$BACKUP"

restore() {
  if [ -f "$BACKUP" ]; then
    cp "$BACKUP" "$SRC"
    touch "$SRC"
  fi
}

kills=0
total=0
run_mutation() {
  local name="$1" old="$2" new="$3"
  total=$((total + 1))
  cp "$BACKUP" "$SRC"
  touch "$SRC"
  python3 - "$SRC" "$old" "$new" <<'PY'
import sys
path, old, new = sys.argv[1], sys.argv[2], sys.argv[3]
src = open(path).read()
if old not in src:
    raise SystemExit(f'mutation anchor not found: {old!r}')
open(path, 'w').write(src.replace(old, new, 1))
PY
  if cargo test -p port-p14-deck-migration-tool --quiet >/dev/null 2>&1; then
    echo "MUTATION SURVIVED: $name"
  else
    echo "mutation killed: $name"
    kills=$((kills + 1))
  fi
  cp "$BACKUP" "$SRC"
  touch "$SRC"
}

run_mutation "format_deck_name lowercase removed" \
  'let lowered = name.to_lowercase();' \
  'let lowered = name.to_string();'

run_mutation "format_deck_name retains pre-existing underscores" \
  "' ' | '-' => out.push('_')," \
  "' ' | '-' | '_' => out.push('_'),"

run_mutation "dck header set code not uppercased" \
  'format!("// Set: {} ({})", set_name, set_code.to_uppercase()),' \
  'format!("// Set: {} ({})", set_name, set_code.to_lowercase()),'

run_mutation "dck sideboard marker changed" \
  'lines.push("SB:".to_string());' \
  'lines.push("SIDEBOARD:".to_string());'

run_mutation "dck output path set code not uppercased" \
  'let set_upper = self.set_code.to_uppercase();' \
  'let set_upper = self.set_code.to_lowercase();'

run_mutation "precon pool board filter inverted" \
  'where_parts.push("dc.board = ?".to_string());' \
  'where_parts.push("dc.board != ?".to_string());'

restore
if ! cmp -s "$BACKUP" "$SRC"; then
  echo "ERROR: restored source differs from backup" >&2
  exit 1
fi
touch "$SRC"
rm -f "$BACKUP"
trap - EXIT
echo "mutation battery: $kills/$total killed"
test "$kills" -eq "$total"
