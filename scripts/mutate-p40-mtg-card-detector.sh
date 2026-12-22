#!/usr/bin/env bash
# Mutation battery for port-p40-mtg-card-detector. Restores every touched source
# file, touches restored files to invalidate Cargo fingerprints, and verifies
# original SHA-256 hashes before exiting.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
CRATE="crates/port-p40-mtg-card-detector/src"
LIB="$CRATE/lib.rs"
VISION="$CRATE/vision.rs"
BACKUP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/p40-mutate-backup.XXXXXX")"
cp "$LIB" "$BACKUP_DIR/lib.rs"
cp "$VISION" "$BACKUP_DIR/vision.rs"
ORIG_LIB_SHA="$(sha256sum "$LIB" | awk '{print $1}')"
ORIG_VISION_SHA="$(sha256sum "$VISION" | awk '{print $1}')"

restore() {
  cp "$BACKUP_DIR/lib.rs" "$LIB"
  cp "$BACKUP_DIR/vision.rs" "$VISION"
  touch "$LIB" "$VISION"
}
trap 'restore; rm -rf "$BACKUP_DIR"' EXIT

kills=0
total=0
run_mutation() {
  local name="$1" file="$2" old="$3" new="$4"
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
  if cargo test -p port-p40-mtg-card-detector --quiet >/dev/null 2>&1; then
    echo "MUTATION SURVIVED: $name"
  else
    echo "mutation killed: $name"
    kills=$((kills + 1))
  fi
  restore
}

run_mutation "seed skip on reopen disabled" "$LIB" \
  '        if existing > 0 {
            return Ok(());
        }' \
  '        if existing < 0 {
            return Ok(());
        }'

run_mutation "import image provenance removed" "$LIB" \
  '            port_core::record_provenance(
                &self.data_dir,
                &format!("{source_label}:image:{name}"),
                &sha,
                image_bytes.len(),
            )?;' \
  '            let _ = &sha;'

run_mutation "ambiguous match margin disabled" "$LIB" \
  '        if second.combined <= best.combined + AMBIGUOUS_MARGIN {' \
  '        if second.combined < best.combined {'

run_mutation "unknown-card distance threshold disabled" "$LIB" \
  '    if best.combined > MAX_COMBINED_DISTANCE {' \
  '    if best.combined > 999 {'

run_mutation "transform seed offset ignored" "$LIB" \
  '        let off = (seed % 17) as usize;' \
  '        let off = 0usize;'

run_mutation "detector foreground threshold inverted" "$VISION" \
  '            mask[y * w + x] = d > 12;' \
  '            mask[y * w + x] = d <= 12;'

restore
trap 'rm -rf "$BACKUP_DIR"' EXIT
AFTER_LIB_SHA="$(sha256sum "$LIB" | awk '{print $1}')"
AFTER_VISION_SHA="$(sha256sum "$VISION" | awk '{print $1}')"
if [ "$ORIG_LIB_SHA" != "$AFTER_LIB_SHA" ] || [ "$ORIG_VISION_SHA" != "$AFTER_VISION_SHA" ]; then
  echo "restore verification FAILED" >&2
  exit 1
fi
echo "restored source sha256: lib=$AFTER_LIB_SHA vision=$AFTER_VISION_SHA"
echo "mutation battery: $kills/$total killed"
test "$kills" -eq "$total"
test "$kills" -ge 3
