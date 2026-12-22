#!/usr/bin/env bash
# Mutation battery for port-p44-mage-xmage. Every touched source file is restored
# and touched to invalidate Cargo fingerprints, then SHA-256 verified.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
SRC="crates/port-p44-mage-xmage/src/lib.rs"
BACKUP="$(mktemp "${TMPDIR:-/tmp}/p44-mutate-backup.XXXXXX")"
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
  if cargo test -p port-p44-mage-xmage --quiet >/dev/null 2>&1; then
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

run_mutation "unknown surface validation disabled" \
  '        if !SURFACES.contains(&surface) {
            return Err(format!("bad_snapshot: case {id} has unknown surface {surface}"));
        }' \
  '        if false {
            return Err(format!("bad_snapshot: case {id} has unknown surface {surface}"));
        }'

run_mutation "case equality comparison returns true" \
  '                if oc.value == ec.value {' \
  '                if true {'
run_mutation "duplicate case id check disabled" \
  '        if seen.contains(&id) {' \
  '        if false {'

run_mutation "missing_engine status relabeled mismatch" \
  '                    status: "missing_engine".to_string(),' \
  '                    status: "mismatch".to_string(),'

run_mutation "parity verdict relabeled divergent" \
  '        "parity"
    } else {' \
  '        "divergent"
    } else {'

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
