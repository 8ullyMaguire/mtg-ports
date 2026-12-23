#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
SRC="crates/port-p18-deckscraper/src/core.rs"
BATCH_SRC="crates/port-p18-deckscraper/src/batch.rs"
BACKUP="$(mktemp "${TMPDIR:-/tmp}/p18-mutate-backup.XXXXXX")"
BACKUP2="$(mktemp "${TMPDIR:-/tmp}/p18-mutate-batch-backup.XXXXXX")"
cp "$SRC" "$BACKUP"
cp "$BATCH_SRC" "$BACKUP2"
ORIG_SHA="$(sha256sum "$SRC" | awk '{print $1}')"
BATCH_ORIG_SHA="$(sha256sum "$BATCH_SRC" | awk '{print $1}')"
restore() {
  cp "$BACKUP" "$SRC"
  touch "$SRC"
  cp "$BACKUP2" "$BATCH_SRC"
  touch "$BATCH_SRC"
  rm -f "$BACKUP" "$BACKUP2"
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
  if cargo test -p port-p18-deckscraper --quiet >/dev/null 2>&1; then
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

run_mutation "basic lands counted in ownership denominator" \
  'if is_basic_land_name(&card.name) {' \
  'if false && is_basic_land_name(&card.name) {'

run_mutation "minimum ownership threshold made exclusive" \
  'if hit.owned_pct < opts.min_owned_pct {' \
  'if hit.owned_pct <= opts.min_owned_pct {'

run_mutation "max missing boundary made exclusive" \
  'if hit.missing > max_missing {' \
  'if hit.missing >= max_missing {'

run_mutation "budget boundary made exclusive" \
  'if !matches!(hit.total_cents, Some(c) if c <= budget) {' \
  'if !matches!(hit.total_cents, Some(c) if c < budget) {'

run_mutation "one-decimal ownership rounding collapsed to integer" \
  '((owned_required as f64 / required as f64) * 1000.0).round() / 10.0' \
  '((owned_required as f64 / required as f64) * 100.0).round()'

run_mutation "average inclusion ratio denominator off by one" \
  'let inclusion = present as f64 / deck_count as f64;' \
  'let inclusion = present as f64 / (deck_count as f64 + 1.0);'

run_mutation "owned cubes excluded from default visibility" \
  'matches!(visibility, "public" | "owned")' \
  'matches!(visibility, "public")'

run_mutation "edhrec source permission re-enabled" \
  '("edhrec", "disabled"),' \
  '("edhrec", "manual_export"),'

run_batch_mutation() {
  local name="$1" old="$2" new="$3"
  total=$((total + 1))
  python3 - "$BATCH_SRC" "$old" "$new" <<'PY'
import sys
path, old, new = sys.argv[1], sys.argv[2], sys.argv[3]
src = open(path).read()
if old not in src:
    raise SystemExit(f'mutation anchor not found: {old!r}')
open(path, 'w').write(src.replace(old, new, 1))
PY
  if cargo test -p port-p18-deckscraper --quiet >/dev/null 2>&1; then
    echo "MUTATION SURVIVED: $name"
    cp "$BACKUP2" "$BATCH_SRC"
    touch "$BATCH_SRC"
  else
    echo "mutation killed: $name"
    kills=$((kills + 1))
    cp "$BACKUP2" "$BATCH_SRC"
    touch "$BATCH_SRC"
  fi
}

run_batch_mutation "batch normal deck threshold made exclusive" \
  'if hit.owned_pct < cfg.normal_deck_threshold {' \
  'if hit.owned_pct <= cfg.normal_deck_threshold {'

run_batch_mutation "batch average threshold made exclusive" \
  'if avg.owned_pct < cfg.average_deck_threshold {' \
  'if avg.owned_pct <= cfg.average_deck_threshold {'

run_batch_mutation "batch cube min card count boundary off by one" \
  'if (hit.cards_total as usize) < cfg.min_cube_card_count {' \
  'if (hit.cards_total as usize) <= cfg.min_cube_card_count {'

restore
trap - EXIT
AFTER_SHA="$(sha256sum "$SRC" | awk '{print $1}')"
BATCH_AFTER_SHA="$(sha256sum "$BATCH_SRC" | awk '{print $1}')"
if [ "$ORIG_SHA" != "$AFTER_SHA" ]; then
  echo "restore verification FAILED: $ORIG_SHA != $AFTER_SHA" >&2
  exit 1
fi
if [ "$BATCH_ORIG_SHA" != "$BATCH_AFTER_SHA" ]; then
  echo "restore verification FAILED (batch): $BATCH_ORIG_SHA != $BATCH_AFTER_SHA" >&2
  exit 1
fi
echo "restored source sha256: $AFTER_SHA"
echo "restored batch source sha256: $BATCH_AFTER_SHA"
echo "mutation battery: $kills/$total killed"
test "$kills" -eq "$total"
