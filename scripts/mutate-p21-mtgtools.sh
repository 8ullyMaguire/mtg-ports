#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
SRC="crates/port-p21-mtgtools/src/core.rs"
BACKUP="$(mktemp "${TMPDIR:-/tmp}/p21-mutate-backup.XXXXXX")"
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
  if cargo test -p port-p21-mtgtools --quiet >/dev/null 2>&1; then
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

run_mutation "unknown set reference accepted on snapshot import" \
  'if !sets_by_code.contains_key(&card.set) {' \
  'if false && !sets_by_code.contains_key(&card.set) {'

run_mutation "exact list equality collapsed to always-match" \
  'let sa: BTreeSet<&String> = a.iter().collect();
                let sv: BTreeSet<&String> = v.iter().collect();
                sa == sv' \
  'let _sa: BTreeSet<&String> = a.iter().collect();
                let _sv: BTreeSet<&String> = v.iter().collect();
                true'

run_mutation "loose numeric comparison made strict greater-than" \
  '*v >= *a' \
  '*v > *a'

run_mutation "mythic rare-slot upgrade disabled" \
  '    } else if !mythic_pool.is_empty() {
        let mythic_loose: Vec<Card> = cards
            .iter()
            .filter(|c| c.rarity.to_lowercase().contains("mythic"))
            .cloned()
            .collect();
        for _ in 0..num_rares {
            if rng.below(8) == 0 {' \
  '    } else if !mythic_pool.is_empty() {
        let mythic_loose: Vec<Card> = cards
            .iter()
            .filter(|c| c.rarity.to_lowercase().contains("mythic"))
            .cloned()
            .collect();
        for _ in 0..num_rares {
            if false && rng.below(8) == 0 {'

run_mutation "sideboard prefix spacing changed" \
  'out.push_str(&format!("SB: {} {} [{}]\n", cards.len(), card.name, card.set));' \
  'out.push_str(&format!("SB:{} {} [{}]\n", cards.len(), card.name, card.set));'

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
