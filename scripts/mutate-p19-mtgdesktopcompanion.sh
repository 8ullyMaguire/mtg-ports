#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
CRATE="crates/port-p19-mtgdesktopcompanion"
SRC="$CRATE/src/core.rs"
BACKUP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/p19-mutate-backup.XXXXXX")"
BACKUP="$BACKUP_DIR/core.rs"
cp -a "$SRC" "$BACKUP"
ORIG_SHA="$(sha256sum "$SRC" | awk '{print $1}')"
restore() {
  cp -a "$BACKUP" "$SRC"
  touch "$SRC"
  rm -rf "$BACKUP_DIR"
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
  if cargo test -p port-p19-mtgdesktopcompanion --quiet >/dev/null 2>&1; then
    echo "MUTATION SURVIVED: $name"
    cp -a "$BACKUP" "$SRC"
    touch "$SRC"
    restore
    trap - EXIT
    exit 1
  else
    echo "mutation killed: $name"
    kills=$((kills + 1))
    cp -a "$BACKUP" "$SRC"
    touch "$SRC"
  fi
}

run_mutation "condition LP collapsed into MP" \
  '        "lp" | "lightly played" | "light played" => "LP",' \
  '        "lp" | "lightly played" | "light played" => "MP",'

run_mutation "set filter parsed as name filter" \
  '                    "set" | "s" | "edition" => Filter::Set(value),' \
  '                    "set" | "s" | "edition" => Filter::Name(value),'

run_mutation "finish ignored when looking up vendor prices" \
  '                && p.finish.eq_ignore_ascii_case(&line.finish)' \
  '                && true'

run_mutation "average cmc denominator off by one" \
  '        round2(cmc_sum / nonlands as f64)' \
  '        round2(cmc_sum / (nonlands as f64 + 1.0))'

run_mutation "curve bucket counts lines instead of copies" \
  '                    curve[bucket.min(7)] += line.qty;' \
  '                    curve[bucket.min(7)] += 1;'

run_mutation "basic lands penalised by copy limit" \
  '        if !is_basic_land_name(&card.name) {' \
  '        if true {'

run_mutation "price alert refires on every evaluation while above" \
  '    let fired = condition && !triggered && !prev_condition;' \
  '    let fired = condition;'

run_mutation "collection csv foil flag dropped" \
  '        let foil = parse_bool(&get(foil_i)).map_err(|e| format!("row {}: {e}", idx + 2))?;' \
  '        let foil = false;'

run_mutation "mtga import drops set code from printing" \
  '            let set_code = rest[open + 1..close].trim().to_ascii_uppercase();' \
  '            let set_code = String::new();'

run_mutation "sealed booster rare slot duplicated" \
  '    let slots: [(&str, usize); 4] = [("common", 10), ("uncommon", 3), ("rare", 1), ("land", 1)];' \
  '    let slots: [(&str, usize); 4] = [("common", 10), ("uncommon", 3), ("rare", 2), ("land", 1)];'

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
