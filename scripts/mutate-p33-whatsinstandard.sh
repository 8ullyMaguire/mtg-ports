#!/usr/bin/env bash
# Mutation battery for port-p33-whatsinstandard. Restores every touched source
# file, touches restored files to invalidate Cargo fingerprints, and verifies the
# original hash before exiting.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
SRC="crates/port-p33-whatsinstandard/src/lib.rs"
BACKUP="$(mktemp "${TMPDIR:-/tmp}/p33-mutate-backup.XXXXXX")"
cp "$SRC" "$BACKUP"
ORIG_SHA="$(sha256sum "$SRC" | awk '{print $1}')"

restore_src() {
  cp "$BACKUP" "$SRC"
  touch "$SRC"
}

restore() {
  restore_src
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
count = src.count(old)
if count != 1:
    raise SystemExit(f"mutation anchor must occur exactly once (got {count}): {old!r}")
open(path, "w").write(src.replace(old, new, 1))
PY
  touch "$SRC"
  if cargo test -p port-p33-whatsinstandard --quiet >/dev/null 2>&1; then
    echo "MUTATION SURVIVED: $name"
    restore_src
  else
    echo "mutation killed: $name"
    kills=$((kills + 1))
    restore_src
  fi
}

run_mutation "exact date boundary uses strict < instead of <=" \
  "            Some(exact) => parse_iso_ms(exact)
                .map(|ms| ms <= now_ms)
                .unwrap_or(false)," \
  "            Some(exact) => parse_iso_ms(exact)
                .map(|ms| ms < now_ms)
                .unwrap_or(false),"

run_mutation "rough quarter month shift (Q1 becomes February)" \
  "            let month = (q - 1) * 3 + 1;" \
  "            let month = (q - 1) * 3 + 2;"

run_mutation "relevant rounds keep only one unreleased round" \
  "            if unreleased_rounds <= 2 {" \
  "            if unreleased_rounds <= 1 {"

run_mutation "rounds sorted newest-first" \
  "    rounds.sort_by_key(|round| round.exit_ms());" \
  "    rounds.sort_by_key(|round| std::cmp::Reverse(round.exit_ms()));"

run_mutation "ban set-code filter inverted" \
  "        .filter(|ban| codes.contains(ban.set_code.as_str()))" \
  "        .filter(|ban| !codes.contains(ban.set_code.as_str()))"

run_mutation "mythic symbol rarity URL replaced with common" \
  "            mythic_rare: format!(\"{base}&rarity=M&set={code}\")," \
  "            mythic_rare: format!(\"{base}&rarity=C&set={code}\"),"

run_mutation "early quarter humanized as late" \
  "                \"Q1\" | \"Q2\" => return format!(\"early {}\", parts[1])," \
  "                \"Q1\" | \"Q2\" => return format!(\"late {}\", parts[1]),"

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
