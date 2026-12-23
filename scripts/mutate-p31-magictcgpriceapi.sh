#!/usr/bin/env bash
# Mutation battery for port-p31-magictcgpriceapi. Restores every touched source
# file, touches it so Cargo recompiles, and verifies the original hash.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
SRC="crates/port-p31-magictcgpriceapi/src/lib.rs"
BACKUP="$(mktemp "${TMPDIR:-/tmp}/p31-mutate-backup.XXXXXX")"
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
    raise SystemExit(f"mutation anchor is not unique: {old!r}")
open(path, "w").write(src.replace(old, new, 1))
PY
  touch "$SRC"
  if cargo test -p port-p31-magictcgpriceapi --quiet >/dev/null 2>&1; then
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

run_mutation "dollar formatting adds a whole dollar" \
  'format!("{sign}${}.{:02}", abs / 100, abs % 100)' \
  'format!("{sign}${}.{:02}", abs / 100 + 1, abs % 100)'

run_mutation "legacy JSON array loses python separator space" \
  'out.push_str(", ");' \
  'out.push_str(",");'

run_mutation "set code matching disabled" \
  '                || obs.set_name_lower == set_lower
                || obs.set_code_lower == set_lower)' \
  '                || obs.set_name_lower == set_lower
                || obs.set_code_lower == "\u{0}")'

run_mutation "latest quote picks oldest observation" \
  '            .filter(|o| {
                Self::matches_printing(o, &name, &set)
                    && o.provider.eq_ignore_ascii_case(provider)
            })
            .max_by(|a, b| {' \
  '            .filter(|o| {
                Self::matches_printing(o, &name, &set)
                    && o.provider.eq_ignore_ascii_case(provider)
            })
            .min_by(|a, b| {'

run_mutation "history sorted newest first" \
  '        rows.sort_by(|a, b| {
            (date_rank(&a.observed_at), a.id).cmp(&(date_rank(&b.observed_at), b.id))
        });' \
  '        rows.sort_by(|a, b| {
            (date_rank(&b.observed_at), b.id).cmp(&(date_rank(&a.observed_at), a.id))
        });'

run_mutation "cache entries never expire" \
  'if now_ms >= entry.expires_at_ms {' \
  'if now_ms >= u64::MAX {'

run_mutation "empty cardname legacy array loses original slot count" \
  'LegacyEndpoint::Tcgplayer => "[\"\", \"\", \"\"]",' \
  'LegacyEndpoint::Tcgplayer => "[\"\", \"\"]",'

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
