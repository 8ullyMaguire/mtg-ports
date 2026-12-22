#!/usr/bin/env bash
# Mutation battery for port-p28-mtgrecommender. Restores every touched source file,
# touches it to invalidate Cargo's fingerprint, and verifies the original hash.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
SRC="crates/port-p28-mtgrecommender/src/lib.rs"
BACKUP="$(mktemp "${TMPDIR:-/tmp}/p28-mutate-backup.XXXXXX")"
cp "$SRC" "$BACKUP"
ORIG_SHA="$(sha256sum "$SRC" | awk '{print $1}')"

restore() {
  if [ -f "$BACKUP" ]; then
    cp "$BACKUP" "$SRC"
    touch "$SRC"
    rm -f "$BACKUP"
  fi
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
  if cargo test -p port-p28-mtgrecommender --quiet >/dev/null 2>&1; then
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

run_mutation "decklist zero-quantity validation disabled" \
  "if qty == 0 {" \
  "if qty == 999999 {"

run_mutation "jaccard denominator off by one" \
  "co / union" \
  "co / (union + 1.0)"

run_mutation "card similarity returns squared distance" \
  "                .sum::<f64>()
                .sqrt();
            rows.push((other.clone()" \
  "                .sum::<f64>();
            rows.push((other.clone()"

run_mutation "recommend-cards no longer excludes seed cards" \
  "if seeds.contains_key(card) {
                continue;
            }" \
  "if false && seeds.contains_key(card) {
                continue;
            }"

run_mutation "card recommendation score ignores its published weights" \
  "let score = SCORE_WEIGHTS_CARDS[0].1 * cooc_score" \
  "let score = 0.45 * cooc_score"

run_mutation "k-means cluster sizes miscounted" \
  "sizes[idx] += 1;" \
  "sizes[idx] += 2;"

run_mutation "deck recommendation containment denominator off by one" \
  "let containment = shared_count as f64 / seeds.len() as f64;" \
  "let containment = shared_count as f64 / (seeds.len() as f64 + 1.0);"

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
