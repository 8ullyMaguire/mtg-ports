#!/usr/bin/env bash
# Install a checksum-verified port release binary.
# Usage: bash scripts/install-port.sh <port-name> [--prefix DIR] [--checksums FILE] [--source DIR] [--no-verify]
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
NAME=""
PREFIX="${HOME}/.local/bin"
CHECKSUMS="$ROOT/dist/SHA256SUMS"
SOURCE="$ROOT/target/release"
VERIFY=1
while [ $# -gt 0 ]; do
  case "$1" in
    --prefix) PREFIX="$2"; shift 2 ;;
    --checksums) CHECKSUMS="$2"; shift 2 ;;
    --source) SOURCE="$2"; shift 2 ;;
    --no-verify) VERIFY=0; shift ;;
    -h|--help) sed -n '2,3p' "$0"; exit 0 ;;
    *) NAME="$1"; shift ;;
  esac
done
if [ -z "$NAME" ]; then echo "usage: $0 <port-name> [--prefix DIR] [--checksums FILE] [--source DIR] [--no-verify]" >&2; exit 2; fi
case "$NAME" in port-p*) ;; p*) NAME="port-$NAME" ;; *) echo "expected port-pXX-... or pXX-..., got $NAME" >&2; exit 2 ;; esac
BIN="$SOURCE/$NAME"
if [ ! -x "$BIN" ]; then echo "binary not found or not executable: $BIN" >&2; exit 1; fi
if [ "$VERIFY" -eq 1 ]; then
  if [ ! -f "$CHECKSUMS" ]; then
    echo "checksum file not found: $CHECKSUMS (run scripts/build-release-checksums.sh first)" >&2
    exit 1
  fi
  expected="$(awk -v n="$NAME" '$2 == n { print $1 }' "$CHECKSUMS")"
  if [ -z "$expected" ]; then echo "$NAME not listed in $CHECKSUMS" >&2; exit 1; fi
  actual="$(sha256sum "$BIN" | awk '{print $1}')"
  if [ "$expected" != "$actual" ]; then
    echo "sha256 mismatch for $NAME: expected $expected, got $actual" >&2
    exit 1
  fi
fi
mkdir -p "$PREFIX"
install -m 0755 "$BIN" "$PREFIX/$NAME"
echo "installed $PREFIX/$NAME"
"$PREFIX/$NAME" --version 2>/dev/null || true
