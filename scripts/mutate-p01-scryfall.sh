#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
SRC="crates/port-p01-scryfall/src/main.rs"
BAK="$(mktemp)"
cp "$SRC" "$BAK"
trap 'cp "$BAK" "$SRC"; rm -f "$BAK"' EXIT
kills=0
total=0
run_mutation() {
  local name="$1" py="$2"
  total=$((total+1))
  python3 - "$SRC" <<PY
import sys
p=sys.argv[1]; s=open(p).read(); old,new=$py
if old not in s: raise SystemExit('mutation anchor missing: $name')
open(p,'w').write(s.replace(old,new,1))
PY
  if cargo test -p port-p01-scryfall --quiet >/dev/null 2>&1; then
    echo "MUTATION SURVIVED: $name" >&2
  else
    kills=$((kills+1))
  fi
  cp "$BAK" "$SRC"
}
run_mutation "negate AND semantics" '("Expr::And(terms) => terms.iter().all(|term| eval_expr(term, card))", "Expr::And(terms) => terms.iter().any(|term| eval_expr(term, card))")'
run_mutation "break set equality" '("text(\"set\").eq_ignore_ascii_case(value)", "false")'
run_mutation "break bad-query error code" '("error_json(400, \"bad_query\", &e)", "error_json(400, \"not_found\", &e)")'
run_mutation "drop all-sets UI workflow" '("data-workflow=sets-panel", "data-workflow=sets-workflow-gone")'
run_mutation "drop numeric comparison terms" '("split_numeric_term(&tok)", "Option::<(String, String)>::None")'
run_mutation "break named 404 error" '("found.ok_or_else(|| (StatusCode::NOT_FOUND, Json(error_json(404, \"not_found\", &format!(\"No card found with the name {name}\")))))", "Ok(Value::Null)")' 
echo "mutation kills: $kills/$total"
test "$kills" -eq "$total"
