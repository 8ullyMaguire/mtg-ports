#!/usr/bin/env bash
# Mutation battery for port-p30-mtg-hunter. Restores every touched source file,
# touches it so Cargo recompiles, and verifies the original hash before exit.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
SRC="crates/port-p30-mtg-hunter/src/lib.rs"
BACKUP="$(mktemp "${TMPDIR:-/tmp}/p30-mutate-backup.XXXXXX")"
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
  if cargo test -p port-p30-mtg-hunter --quiet >/dev/null 2>&1; then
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

run_mutation "prefix wildcard degraded to exact token match" \
  "hay.iter().any(|tok| tok.starts_with(term_raw))" \
  "hay.iter().any(|tok| tok == term_raw)"

run_mutation "boolean AND evaluated as OR" \
  "expr_matches(left, card, field) && expr_matches(right, card, field)" \
  "expr_matches(left, card, field) || expr_matches(right, card, field)"

run_mutation "NOT operator dropped" \
  "Expr::Not(inner) => !expr_matches(inner, card, field)," \
  "Expr::Not(inner) => expr_matches(inner, card, field),"

run_mutation "colour only-mode exact-set match disabled" \
  "if only {
        return card_set == sel_set;
    }" \
  "if only {
        return true;
    }"

run_mutation "paper price upper bound made exclusive" \
  "Some(v) => min.map(|m| v >= m).unwrap_or(true) && max.map(|m| v <= m).unwrap_or(true)," \
  "Some(v) => min.map(|m| v >= m).unwrap_or(true) && max.map(|m| v < m).unwrap_or(true),"

run_mutation "deal savings percentage denominator changed to price" \
  "Some(hi) if hi > price && hi > 0.0 => (((hi - price) / hi) * 1000.0).round() / 10.0," \
  "Some(hi) if hi > price && hi > 0.0 => (((hi - price) / price) * 1000.0).round() / 10.0,"

run_mutation "alert max price bound made exclusive" \
  "        if let Some(max) = max_price {
            if price > max {" \
  "        if let Some(max) = max_price {
            if price >= max {"

run_mutation "CMC minimum bound made exclusive" \
  "if cmc < min {" \
  "if cmc <= min {"

run_mutation "power filter ignored" \
  "if !multi_match(&powers_card, &query.powers, selected_op(&query.power_op), false) {" \
  "if false && !multi_match(&powers_card, &query.powers, selected_op(&query.power_op), false) {"

run_mutation "toughness filter ignored" \
  "if !multi_match(&toughness_card, &query.toughnesses, selected_op(&query.toughness_op), false) {" \
  "if false && !multi_match(&toughness_card, &query.toughnesses, selected_op(&query.toughness_op), false) {"

run_mutation "power facet buckets dropped" \
  "\"powers\": buckets(powers)," \
  "\"powers\": buckets(BTreeMap::new()),"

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
