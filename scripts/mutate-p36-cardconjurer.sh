#!/usr/bin/env bash
# Mutation battery for port-p36-cardconjurer. Restores every touched source file,
# touches restored files to invalidate Cargo fingerprints, and verifies original
# SHA-256 hashes before exiting.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

FILES=(
  "crates/port-p36-cardconjurer/src/lib.rs"
  "crates/port-p36-cardconjurer/src/store.rs"
)
BACKUP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/p36-mutate-backup.XXXXXX")"

restore() {
  for f in "${FILES[@]}"; do
    cp "$BACKUP_DIR/$(basename "$f")" "$f"
    touch "$f"
  done
}

cleanup() {
  restore
  rm -rf "$BACKUP_DIR"
}

for f in "${FILES[@]}"; do
  cp "$f" "$BACKUP_DIR/$(basename "$f")"
  sha256sum "$f"
done > "$BACKUP_DIR/sums.txt"
trap cleanup EXIT

kills=0
total=0
run_mutation() {
  local file="$1" name="$2" old="$3" new="$4"
  total=$((total + 1))
  python3 - "$file" "$old" "$new" <<'PY'
import sys
path, old, new = sys.argv[1], sys.argv[2], sys.argv[3]
src = open(path).read()
if old not in src:
    raise SystemExit(f"mutation anchor not found in {path}: {old!r}")
open(path, "w").write(src.replace(old, new, 1))
PY
  touch "$file"
  if cargo test -p port-p36-cardconjurer --quiet >/dev/null 2>&1; then
    echo "MUTATION SURVIVED: $name"
    cp "$BACKUP_DIR/$(basename "$file")" "$file"
    touch "$file"
  else
    echo "mutation killed: $name"
    kills=$((kills + 1))
    cp "$BACKUP_DIR/$(basename "$file")" "$file"
    touch "$file"
  fi
}

LIB="crates/port-p36-cardconjurer/src/lib.rs"
STORE="crates/port-p36-cardconjurer/src/store.rs"

run_mutation "$LIB" "card name validation disabled" \
  'if self.name.trim().is_empty() {
            return Err(PortError::new("missing_name", "a card needs a name"));
        }' \
  'if false {
            return Err(PortError::new("missing_name", "a card needs a name"));
        }'

run_mutation "$LIB" "X mana symbol parser broken" \
  'if s == "X" {
        return Ok(ManaSymbol::X);
    }' \
  'if s == "XX" {
        return Ok(ManaSymbol::X);
    }'

run_mutation "$LIB" "remote art data URL prefix accepted" \
  'let Some(rest) = url.strip_prefix("data:") else {' \
  'let Some(rest) = url.strip_prefix("DATA:") else {'

run_mutation "$LIB" "hybrid mana symbol rejected" \
  'if a_ok && b_ok {
                return Ok(ManaSymbol::Hybrid(a_ch, b_ch));
            }' \
  'if false && a_ok && b_ok {
                return Ok(ManaSymbol::Hybrid(a_ch, b_ch));
            }'

run_mutation "$STORE" "card search filter never matches" \
  'if !hay.contains(q) {
                        return false;
                    }' \
  'if !hay.contains(q) {
                        return true;
                    }'

run_mutation "$STORE" "built-in template write protection disabled" \
  'if existing.built_in {
            return Err(PortError::new(
                "builtin_template_read_only",
                format!("built-in template `{id}` is read-only; create a custom template instead"),
            ));
        }' \
  'if false {
            return Err(PortError::new(
                "builtin_template_read_only",
                format!("built-in template `{id}` is read-only; create a custom template instead"),
            ));
        }'

restore
AFTER="$(for f in "${FILES[@]}"; do sha256sum "$f"; done)"
if ! diff -u "$BACKUP_DIR/sums.txt" <(printf '%s\n' "$AFTER"); then
  echo "restore verification FAILED" >&2
  exit 1
fi
rm -rf "$BACKUP_DIR"
trap - EXIT
echo "mutation battery: $kills/$total killed"
test "$kills" -eq "$total"
test "$kills" -ge 3
