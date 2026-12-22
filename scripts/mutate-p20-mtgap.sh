#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
SRC="crates/port-p20-mtgap/src/core.rs"
BACKUP="$(mktemp "${TMPDIR:-/tmp}/p20-mutate-backup.XXXXXX")"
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
  if cargo test -p port-p20-mtgap --quiet >/dev/null 2>&1; then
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

run_mutation "matchId duplicate suppression disabled" \
  'if state.matches.iter().any(|m| m.id == id) {' \
  'if false && state.matches.iter().any(|m| m.id == id) {'

run_mutation "WildCard tier canonicalization broken" \
  '"mythic" => "Mythic".to_string(),' \
  '"mythic" => "MythicTier".to_string(),'

run_mutation "booster count off by one" \
  '*state.boosters.entry(set).or_insert(0) += count;' \
  '*state.boosters.entry(set).or_insert(0) = count + 1;'

run_mutation "collection copy quantity incremented" \
  'state.collection.insert(grp, qty);' \
  'state.collection.insert(grp, qty + 1);'

run_mutation "deck card array quantity doubled" \
  '*out.entry(grp).or_insert(0) += qty;' \
  '*out.entry(grp).or_insert(0) = qty * 2;'

run_mutation "owned-only search filter inverted" \
  'if opts.owned && owned == 0 {' \
  'if opts.owned && owned > 0 {'

run_mutation "basic lands charged to wildcard plan" \
  'if basic {' \
  'if false && basic {'

run_mutation "wildcard shortfall direction reversed" \
  'let shortfall = need.saturating_sub(available);' \
  'let shortfall = available.saturating_sub(need);'

run_mutation "main/sideboard collection allocation double-counts" \
  'let remaining = owned_avail.saturating_sub(take_main);' \
  'let remaining = owned_avail;'

run_mutation "coverage percentage rounding collapsed to integer" \
  '((owned_total as f64 / desired_total as f64) * 1000.0).round() / 10.0' \
  '((owned_total as f64 / desired_total as f64) * 100.0).round()'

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
