#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
SRC="crates/port-p23-macaco/src/core.rs"
BACKUP="$(mktemp "${TMPDIR:-/tmp}/p23-mutate-backup.XXXXXX")"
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
  if cargo test -p port-p23-macaco --quiet >/dev/null 2>&1; then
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

run_mutation "foil Card Kingdom price index wrong" \
  'prices.get(if foil { 1 } else { 0 }).copied().unwrap_or(0.0)' \
  'prices.get(if foil { 2 } else { 0 }).copied().unwrap_or(0.0)'

run_mutation "non-foil parsed as foil" \
  'foil: parts.len() > 3,' \
  'foil: parts.len() >= 3,'

run_mutation "cmc upper bound made exclusive" \
  '.map(|n| cmc <= n)' \
  '.map(|n| cmc < n)'

run_mutation "duplicate filename allocation overwrites existing" \
  'if !full.exists() || current_fsurl == Some(full_str.as_str()) {' \
  'if full.exists() || current_fsurl == Some(full_str.as_str()) {'

run_mutation "USD price fallback inverted" \
  'if ck != 0.0 { ck } else { cardmarket(prices, foil) }' \
  'if ck == 0.0 { ck } else { cardmarket(prices, foil) }'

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
