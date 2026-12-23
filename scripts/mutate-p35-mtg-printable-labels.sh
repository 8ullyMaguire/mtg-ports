#!/usr/bin/env bash
# Mutation battery for port-p35-mtg-printable-labels. Restores every touched
# source file, touches it to invalidate Cargo fingerprints, and verifies its
# original SHA-256 before exiting.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
CRATE="crates/port-p35-mtg-printable-labels"
FILES=("$CRATE/src/lib.rs" "$CRATE/src/render.rs" "$CRATE/src/png.rs")
BACKUP="$(mktemp -d "${TMPDIR:-/tmp}/p35-mutate-backup.XXXXXX")"
declare -A ORIG_SHA
for f in "${FILES[@]}"; do
  cp "$f" "$BACKUP/$(basename "$f")"
  ORIG_SHA["$f"]="$(sha256sum "$f" | awk '{print $1}')"
done

restore() {
  for f in "${FILES[@]}"; do
    cp "$BACKUP/$(basename "$f")" "$f"
    touch "$f"
  done
}
trap restore EXIT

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
  if cargo test -p port-p35-mtg-printable-labels --quiet >/dev/null 2>&1; then
    echo "MUTATION SURVIVED: $name"
    restore
  else
    echo "mutation killed: $name"
    kills=$((kills + 1))
    restore
  fi
}

run_mutation "pagination page number forced to first page" \
  "$CRATE/src/lib.rs" \
  'let page = (idx / per_page + 1) as i64;' \
  'let page = 1i64;'

run_mutation "landscape orientation swap disabled" \
  "$CRATE/src/lib.rs" \
  'std::mem::swap(&mut page_w, &mut page_h);' \
  '// mutation: landscape swap removed'

run_mutation "set selection release-date ordering reversed" \
  "$CRATE/src/lib.rs" \
  'selected.sort_by(|a, b| {
            a.release_date
                .cmp(&b.release_date)' \
  'selected.sort_by(|a, b| {
            b.release_date
                .cmp(&a.release_date)'

run_mutation "rare variant accent colour replaced with black" \
  "$CRATE/src/lib.rs" \
  '"rare" => [0xa4, 0x8f, 0x4c],' \
  '"rare" => [0, 0, 0],'

run_mutation "compact sheet grid columns reduced from four to two" \
  "$CRATE/src/lib.rs" \
  '"sheet" => (4u32, 15u32),' \
  '"sheet" => (2u32, 15u32),'

run_mutation "sheet cut ticks disabled" \
  "$CRATE/src/render.rs" \
  'if layout.layout == "sheet" {
        push_cut_ticks(&mut ops, layout, accent);
    }' \
  'if layout.layout == "sheet" {
        // mutation: cut ticks removed
    }'

run_mutation "divider SVG name text replaced by set code" \
  "$CRATE/src/render.rs" \
  '        y: label.y_pt + label.height_pt * 0.68,
        text: label.name_line.clone(),' \
  '        y: label.y_pt + label.height_pt * 0.68,
        text: label.code_line.clone(),'

run_mutation "SVG multi-page canvas height ignores page count" \
  "$CRATE/src/render.rs" \
  'let total_h = layout.page_height_pt * pages as f64;' \
  'let total_h = layout.page_height_pt;'

run_mutation "PNG deflate end-of-block symbol replaced" \
  "$CRATE/src/png.rs" \
  'write_fixed_symbol(&mut bw, 256); // end of block' \
  'write_fixed_symbol(&mut bw, 255); // mutated end of block'

restore
trap - EXIT
for f in "${FILES[@]}"; do
  AFTER_SHA="$(sha256sum "$f" | awk '{print $1}')"
  if [ "${ORIG_SHA[$f]}" != "$AFTER_SHA" ]; then
    echo "restore verification FAILED for $f: ${ORIG_SHA[$f]} != $AFTER_SHA" >&2
    exit 1
  fi
  echo "restored $f sha256: $AFTER_SHA"
done
rm -rf "$BACKUP"
echo "mutation battery: $kills/$total killed"
test "$kills" -eq "$total"
test "$kills" -ge 3
