#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
SRC="crates/port-p15-goldfishscrape/src/lib.rs"
BAK="$(mktemp)"
cp "$SRC" "$BAK"
restore() {
  cp "$BAK" "$SRC"
  touch "$SRC"
}
trap 'restore; rm -f "$BAK"' EXIT
restore

kills=0
total=0
run_mutation() {
  local name="$1" py="$2"
  total=$((total+1))
  python3 - "$SRC" "$py" <<'PY'
import sys
p = sys.argv[1]
s = open(p).read()
old, new = eval(sys.argv[2])
if old not in s:
    raise SystemExit(f"mutation anchor missing: {old[:80]!r}")
open(p, "w").write(s.replace(old, new, 1))
PY
  if cargo test -p port-p15-goldfishscrape --quiet >/dev/null 2>&1; then
    echo "MUTATION SURVIVED: $name" >&2
  else
    kills=$((kills+1))
    echo "mutation killed: $name"
  fi
  restore
  cmp -s "$BAK" "$SRC" || { echo "restore mismatch after $name" >&2; exit 1; }
}

# 1. Duplicate card lines in one section must sum their quantities.
run_mutation "drop duplicate-card quantity merge" \
  '("existing.quantity += entry.quantity;", "existing.quantity = entry.quantity;")'

# 2. Non-positive quantities must be rejected.
run_mutation "accept zero quantity in parser" \
  '("if quantity <= 0 || quantity > 999 {", "if quantity <= -100 || quantity > 999 {")'

# 3. Fixture alias cleanup must replace the misspelling.
run_mutation "disable clean_database alias replacement" \
  '("result = alias.clone();", "result = normalized.clone();")'

# 4. Disabled scraping source names must be refused.
run_mutation "allow disabled scraping sources" \
  '("if enabled == 0 {", "if enabled == 2 {")'

# 5. Repeated decklist content must be deduped by SHA-256.
run_mutation "disable decklist content-hash dedupe" \
  '("let sha = sha256_hex(raw.as_bytes());\n        if self.import_sha_exists(&sha)? {", "let sha = sha256_hex(raw.as_bytes());\n        if self.import_sha_exists(&format!(\"{sha}-missing\"))? {")'

# 6. Cheapest printing must win the deck price aggregation.
run_mutation "invert best USD price comparison" \
  '("Some(current) => usd < current,", "Some(current) => usd > current,")'

# 7. Banned cards must make a deck illegal.
run_mutation "ignore format ban list" \
  '("if f.banned.iter().any(|b| b.eq_ignore_ascii_case(&card.name)) {", "if f.banned.iter().any(|b| b.eq_ignore_ascii_case(\"__never_banned__\")) {")'

# 8. Meta share must divide by the format deck count.
run_mutation "wrong meta share denominator" \
  '("*n as f64 / total as f64", "*n as f64 / (total as f64 + 1.0)")'

echo "mutation kills: $kills/$total"
test "$kills" -eq "$total"
