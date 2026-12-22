#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
SRC="crates/port-p06-cockatrice/src/main.rs"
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
  if cargo test -p port-p06-cockatrice --quiet >/dev/null 2>&1; then
    echo "MUTATION SURVIVED: $name" >&2
  else
    kills=$((kills+1))
    echo "mutation killed: $name"
  fi
  cp "$BAK" "$SRC"
}
run_mutation "dice range off-by-one" '("values.push((state % sides as u64) as u32 + 1);", "values.push((state % sides as u64) as u32);")'
run_mutation "life delta sign flip" '("old_life + delta", "old_life - delta")'
run_mutation "ignore filter inversion" '("!viewer_ignored.contains(author)", "viewer_ignored.contains(author)")'
run_mutation "ban expiry comparison flip" '("expires_at.map(|e| e > now).unwrap_or(true)", "expires_at.map(|e| e < now).unwrap_or(true)")'
run_mutation "allow self-attach" '("if card_id == target {", "if false {")'
echo "mutation kills: $kills/$total"
test "$kills" -eq "$total"
