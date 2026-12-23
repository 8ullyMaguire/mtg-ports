#!/usr/bin/env bash
# Build all 46 port binaries and write dist/SHA256SUMS.
# Usage: bash scripts/build-release-checksums.sh [--no-build] [out-dir]
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
NO_BUILD=0
if [ "${1:-}" = "--no-build" ]; then NO_BUILD=1; shift; fi
OUT="${1:-$ROOT/dist}"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
if [ "$NO_BUILD" -eq 0 ]; then
  CARGO_TARGET_DIR="$TARGET_DIR" cargo build --release --workspace --bins --locked
fi
mkdir -p "$OUT"
shopt -s nullglob
bins=()
for b in "$TARGET_DIR"/release/port-p*; do
  [ -f "$b" ] && [ -x "$b" ] && bins+=("$b")
done
if [ "${#bins[@]}" -ne 46 ]; then
  echo "expected 46 release binaries in $TARGET_DIR/release, found ${#bins[@]}" >&2
  exit 1
fi
names=()
for b in "${bins[@]}"; do
  names+=("$(basename "$b")")
done
( cd "$TARGET_DIR/release" && sha256sum "${names[@]}" ) > "$OUT/SHA256SUMS"
echo "wrote $OUT/SHA256SUMS (${#names[@]} binaries)"
