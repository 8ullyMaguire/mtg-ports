#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

CORE="crates/port-p24-mtg-analysis-suite/src/core.rs"
STORE="crates/port-p24-mtg-analysis-suite/src/store.rs"
BACKUP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/p24-mutate-backup.XXXXXX")"
cp "$CORE" "$BACKUP_DIR/core.rs"
cp "$STORE" "$BACKUP_DIR/store.rs"
ORIG_CORE_SHA="$(sha256sum "$CORE" | awk '{print $1}')"
ORIG_STORE_SHA="$(sha256sum "$STORE" | awk '{print $1}')"

restore() {
  cp "$BACKUP_DIR/core.rs" "$CORE"
  cp "$BACKUP_DIR/store.rs" "$STORE"
  touch "$CORE" "$STORE"
}

cleanup() {
  restore
  rm -rf "$BACKUP_DIR"
}
trap cleanup EXIT

kills=0
total=0
run_mutation() {
  local file="$1" name="$2" old="$3" new="$4"
  total=$((total + 1))
  python3 - "$file" "$old" "$new" <<'PY'
import sys
path, old, new = sys.argv[1], sys.argv[2], sys.argv[3]
src = open(path).read()
count = src.count(old)
if count != 1:
    raise SystemExit(f'mutation anchor count {count} (want 1) in {path}: {old!r}')
open(path, 'w').write(src.replace(old, new, 1))
PY
  if cargo test -p port-p24-mtg-analysis-suite --quiet >/dev/null 2>&1; then
    echo "MUTATION SURVIVED: $name"
    restore
  else
    echo "mutation killed: $name"
    kills=$((kills + 1))
    restore
  fi
}

run_mutation "$CORE" "life increment sign inverted" \
  'let delta = sign * magnitude;' \
  'let delta = -sign * magnitude;'

run_mutation "$CORE" "room max-seat limit off by one" \
  'if max_seats == 0 || max_seats > MAX_ROOM_SIZE {' \
  'if max_seats == 0 || max_seats > MAX_ROOM_SIZE + 1 {'

run_mutation "$CORE" "draw takes bottom of library instead of top" \
  'let card = self.seats[idx].library.remove(0);' \
  'let card = self.seats[idx].library.pop().unwrap();'

run_mutation "$CORE" "shuffle ignores requested seed" \
  'let mut state = seed;' \
  'let mut state = 1;'

run_mutation "$CORE" "self-attack guard disabled" \
  'if target == seat_no {' \
  'if false && target == seat_no {'

run_mutation "$CORE" "reset zeroes life instead of restoring starting life" \
  'seat.life = self.starting_life;' \
  'seat.life = 0;'

run_mutation "$CORE" "counter delta application dropped" \
  'validate_counter(old as i64 + delta)?' \
  'validate_counter(old as i64)?'

run_mutation "$CORE" "room password verification disabled" \
  'if &got == expected {' \
  'if true || &got == expected {'

run_mutation "$STORE" "deck import provenance recording dropped" \
  'record_provenance(&self.data_dir, source, &sha, raw_text.len()).map_err(anyhow_to_room)?;' \
  'let _ = (source, &sha, raw_text.len());'

run_mutation "$STORE" "local image source mode misreported as remote" \
  '"source_mode": "local-only",' \
  '"source_mode": "remote",'

restore
trap - EXIT
rm -rf "$BACKUP_DIR"

AFTER_CORE_SHA="$(sha256sum "$CORE" | awk '{print $1}')"
AFTER_STORE_SHA="$(sha256sum "$STORE" | awk '{print $1}')"
if [ "$ORIG_CORE_SHA" != "$AFTER_CORE_SHA" ] || [ "$ORIG_STORE_SHA" != "$AFTER_STORE_SHA" ]; then
  echo "restore verification FAILED: core $ORIG_CORE_SHA != $AFTER_CORE_SHA or store $ORIG_STORE_SHA != $AFTER_STORE_SHA" >&2
  exit 1
fi
echo "restored core.rs sha256: $AFTER_CORE_SHA"
echo "restored store.rs sha256: $AFTER_STORE_SHA"
echo "mutation battery: $kills/$total killed"
test "$kills" -eq "$total"
test "$kills" -ge 3
