#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
ENGINE="crates/port-p17-mtg-mcp-server/src/engine.rs"
WORKFLOWS="crates/port-p17-mtg-mcp-server/src/workflows.rs"
PROVIDERS="crates/port-p17-mtg-mcp-server/src/providers.rs"
BAK_DIR="$(mktemp -d)"
cp "$ENGINE" "$BAK_DIR/engine.rs"
cp "$WORKFLOWS" "$BAK_DIR/workflows.rs"
cp "$PROVIDERS" "$BAK_DIR/providers.rs"
restore() {
  cp "$BAK_DIR/engine.rs" "$ENGINE"
  cp "$BAK_DIR/workflows.rs" "$WORKFLOWS"
  cp "$BAK_DIR/providers.rs" "$PROVIDERS"
}
trap 'restore; rm -rf "$BAK_DIR"' EXIT
kills=0
total=0
run_mutation() {
  local name="$1" file="$2" py="$3"
  total=$((total+1))
  python3 - "$file" <<PY
import sys
p=sys.argv[1]; s=open(p).read(); old,new=$py
if old not in s: raise SystemExit('mutation anchor missing: $name')
open(p,'w').write(s.replace(old,new,1))
PY
  if cargo test -p port-p17-mtg-mcp-server --quiet >/dev/null 2>&1; then
    echo "MUTATION SURVIVED: $name" >&2
  else
    kills=$((kills+1))
    echo "mutation killed: $name"
  fi
  restore
}
run_mutation "commander land count formula zeroed" "$ENGINE" '("(33.0 + avg_cmc * 1.5)", "(33.0 + avg_cmc * 0.0)")'
run_mutation "combo bracket escalation disabled" "$ENGINE" '("if max_combo_bracket > bracket {", "if false && max_combo_bracket > bracket {")'
run_mutation "combo card matching broken" "$ENGINE" '("combo_card_names(c).iter().any(|n| n.to_lowercase() == needle)", "combo_card_names(c).iter().any(|n| n.to_lowercase() == \"__none__\")")'
run_mutation "synergy per dollar multiply instead of divide" "$WORKFLOWS" '("let value = synergy / price;", "let value = synergy * price;")'
run_mutation "deck copy limit disabled" "$WORKFLOWS" '("if *qty > max {", "if *qty > max * 10 {")'
run_mutation "metagame tier threshold broken" "$PROVIDERS" '("if share > 10.0 {", "if share > 100.0 {")'
echo "mutation kills: $kills/$total"
test "$kills" -eq "$total"
