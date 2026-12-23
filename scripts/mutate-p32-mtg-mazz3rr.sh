#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
SRC="crates/port-p32-mtg-mazz3rr/src/lib.rs"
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
    raise SystemExit(f"mutation anchor missing: {old[:100]!r}")
if s.count(old) > 1:
    raise SystemExit(f"mutation anchor not unique ({s.count(old)}): {old[:100]!r}")
open(p, "w").write(s.replace(old, new, 1))
PY
  if cargo test -p port-p32-mtg-mazz3rr --quiet >/dev/null 2>&1; then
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
  '("existing.quantity += entry.quantity;\n        } else {\n            merged.push(entry);", "existing.quantity = entry.quantity;\n        } else {\n            merged.push(entry);")'

# 2. Non-positive quantities must be rejected.
run_mutation "accept zero quantity in parser" \
  '("if quantity <= 0 || quantity > 999 {", "if quantity <= -100 || quantity > 999 {")'

# 3. Four-of cap (and commander singleton cap) must be enforced.
run_mutation "relax four-of playset cap" \
  '("let max_playset = if commander.is_empty() { 4 } else { 1 };", "let max_playset = if commander.is_empty() { 400 } else { 1 };")'

# 4. Disabled scraping source names must be refused by name.
run_mutation "hide disabled source rows from refusal path" \
  '("SELECT enabled, reason FROM sources WHERE name = ?1", "SELECT enabled, reason FROM sources WHERE name = ?1 AND enabled = 1")'

# 5. Repeated deck content must be deduped by raw SHA-256.
run_mutation "disable deck content-hash dedupe" \
  '("if self.deck_sha_exists(&sha)? {", "if false && self.deck_sha_exists(&sha)? {")'

# 6. Card snapshot content must be deduped by SHA-256.
run_mutation "disable card snapshot content-hash dedupe" \
  '("if self.snapshot_sha_exists(&sha)? {", "if false && self.snapshot_sha_exists(&sha)? {")'

# 7. Low average CMC decks must classify as aggro.
run_mutation "invert aggro average-CMC threshold" \
  '("archetype = if avg_cmc < MIN_AGGRO_CMC {", "archetype = if avg_cmc > MIN_AGGRO_CMC {")'

# 8. Arena (regular) export must emit the regular decklist.
run_mutation "export extended decklist for arena format" \
  '("\"arena\" | \"regular\" => Ok(deck.decklist.clone()),", "\"arena\" | \"regular\" => Ok(deck.decklist_extended.clone()),")'

# 9. Forge/XMage metadata `Name=`/`NAME:` headers must populate metadata.name
#    so exports import back with their deck name.
run_mutation "drop exported deck Name metadata on import" \
  '("        \"name\" => metadata.name = Some(value),", "        \"name\" => metadata.name = None,")'

# 10. XMage card lines put `[SET:COLLECTOR]` before the card name; that prefix
#     must be parsed rather than left as part of the name.
run_mutation "stop parsing XMage [SET:COLLECTOR] prefix" \
  '("if let Some((set_code, collector, card_name)) = split_xmage_prefix(rest) {", "if let Some((set_code, collector, card_name)) = Option::<(String, String, String)>::None {")'

# 11. Forge/XMage exports use the `.dck` extension in generated filenames.
run_mutation "use wrong extension for forge/xmage export filenames" \
  '("\"forge\" | \"xmage\" => \"dck\",", "\"forge\" | \"xmage\" => \"txt\",")'

echo "mutation kills: $kills/$total"
test "$kills" -eq "$total"
