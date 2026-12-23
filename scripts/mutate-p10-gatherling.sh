#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
SRC="crates/port-p10-gatherling/src/core.rs"
BACKUP="$(mktemp "${TMPDIR:-/tmp}/p10-mutate-backup.XXXXXX")"
cp "$SRC" "$BACKUP"
restore() { cp "$BACKUP" "$SRC"; rm -f "$BACKUP"; }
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
  if cargo test -p port-p10-gatherling --quiet >/dev/null 2>&1; then
    echo "MUTATION SURVIVED: $name"
    restore
    cp "$BACKUP" "$SRC" 2>/dev/null || true
    # Re-establish backup for next mutation.
    cp "$SRC" "$BACKUP"
  else
    echo "mutation killed: $name"
    kills=$((kills + 1))
    cp "$BACKUP" "$SRC"
  fi
}

run_mutation "tiebreak 0.33 floor removed" \
  'let mut p = (opp.matches_won as f64 + (opp.draws as f64 * 0.333)) / opp.matches_played as f64;
                if p < 0.33 { p = 0.33; }' \
  'let mut p = (opp.matches_won as f64 + (opp.draws as f64 * 0.333)) / opp.matches_played as f64;
                if p < 0.33 { p = 0.0; }'

run_mutation "bye points changed 3 -> 2" \
  'e.score += 3;
                e.byes += 1;' \
  'e.score += 2;
                e.byes += 1;'

run_mutation "report agreement check inverted" \
  'if aw2 == bl2 && bw2 == al2 {' \
  'if aw2 != bl2 && bw2 != al2 {'

run_mutation "four-of limit relaxed 4 -> 5" \
  '} else if singleton == 0 && !basic && *amt > 4 {' \
  '} else if singleton == 0 && !basic && *amt > 5 {'

run_mutation "match result winner letter flipped" \
  'let final_res = if aw2 > bw2 { "A" } else if bw2 > aw2 { "B" } else { "D" };' \
  'let final_res = if aw2 > bw2 { "B" } else if bw2 > aw2 { "A" } else { "D" };'

run_mutation "verified player statistic inverted" \
  '"verified": count("SELECT COUNT(*) FROM players WHERE verified=1"),' \
  '"verified": count("SELECT COUNT(*) FROM players WHERE verified=0"),'

run_mutation "ratings leaderboard sort flipped" \
  'ORDER BY r.rating DESC, lower(r.player)' \
  'ORDER BY r.rating ASC, lower(r.player)'

run_mutation "metagame percentage denominator off by one" \
  'let pct = if total_entries > 0 { (n * 100) / total_entries } else { 0 };' \
  'let pct = if total_entries > 0 { (n * 100) / (total_entries + 1) } else { 0 };'

run_mutation "average CMC divides by spell count + 1" \
  'let avg_cmc = if spells > 0 { cmc_sum / spells as f64 } else { 0.0 };' \
  'let avg_cmc = if spells > 0 { cmc_sum / (spells + 1) as f64 } else { 0.0 };'

restore
trap - EXIT
echo "mutation battery: $kills/$total killed"
test "$kills" -eq "$total"
