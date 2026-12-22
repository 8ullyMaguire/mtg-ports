#!/usr/bin/env bash
# Mutation battery for port-p29-magic-search-engine. Restores every touched source
# file (touching it so Cargo invalidates fingerprints) and verifies its original hash.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
SRC="crates/port-p29-magic-search-engine/src/lib.rs"
BACKUP="$(mktemp "${TMPDIR:-/tmp}/p29-mutate-backup.XXXXXX")"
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
    raise SystemExit(f"mutation anchor not unique: {old!r}")
open(path, "w").write(src.replace(old, new, 1))
PY
  touch "$SRC"
  if cargo test -p port-p29-magic-search-engine --quiet >/dev/null 2>&1; then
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

run_mutation "color equality relaxed to superset" \
  "        Cmp::Eq => card == query," \
  "        Cmp::Eq => card.is_superset(query),"

run_mutation "type exact equality relaxed to superset" \
  "                        Cmp::Eq => c_set == q_set," \
  "                        Cmp::Eq => q_set.is_subset(&c_set),"

run_mutation "mana equality always true" \
  "        sorted_tokens(cost.to_vec()) == sorted_tokens(query.to_vec())" \
  "        true"

run_mutation "banned check confused with restricted" \
  "                    let is_banned = card
                        .legalities
                        .get(&f)
                        .map(|s| s == \"banned\")" \
  "                    let is_banned = card
                        .legalities
                        .get(&f)
                        .map(|s| s == \"restricted\")"

run_mutation "oracle self-reference tilde ignored" \
  "    if !pat.contains('~') {" \
  "    if true {"

run_mutation "unary negation inverted to always true" \
  "        Expr::Not(inner) => !eval_expr(inner, card, printing, ctx)," \
  "        Expr::Not(_inner) => true,"

restore
trap - EXIT
AFTER_SHA="$(sha256sum "$SRC" | awk '{print $1}')"
if [ "$ORIG_SHA" != "$AFTER_SHA" ]; then
  echo "restore verification FAILED: $ORIG_SHA != $AFTER_SHA" >&2
  exit 1
fi
touch "$SRC"
echo "restored source sha256: $AFTER_SHA"
echo "mutation battery: $kills/$total killed"
test "$kills" -eq "$total"
test "$kills" -ge 3
