#!/usr/bin/env bash
# Mutation battery for port-p45-ironsmith. Touched source files are restored and
# touched (to invalidate Cargo fingerprints), then SHA-256 verified.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
CRATE="crates/port-p45-ironsmith"
BACKUP="$(mktemp -d "${TMPDIR:-/tmp}/p45-mutate-backup.XXXXXX")"
cp -r "$CRATE/src" "$BACKUP/src"
ORIG_SHA="$(cd "$CRATE/src" && sha256sum *.rs | sort)"

restore_all() {
  for f in "$CRATE"/src/*.rs; do
    b="$BACKUP/src/$(basename "$f")"
    if [ -f "$b" ]; then
      cp "$b" "$f"
      touch "$f"
    fi
  done
}
trap 'restore_all; rm -rf "$BACKUP"' EXIT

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
    raise SystemExit(f"mutation anchor not found: {old!r}")
if src.count(old) != 1:
    raise SystemExit(f"mutation anchor is not unique ({src.count(old)}): {old!r}")
open(path, "w").write(src.replace(old, new, 1))
PY
  touch "$file"
  if cargo test -p port-p45-ironsmith --quiet >/dev/null 2>&1; then
    echo "MUTATION SURVIVED: $name"
    restore_all
  else
    echo "mutation killed: $name"
    kills=$((kills + 1))
    restore_all
  fi
}

LIB="$CRATE/src/lib.rs"
ENG="$CRATE/src/engine.rs"

run_mutation "phyrexian symbol parsed as white mana" "$LIB" \
  'symbols.push(ManaSymbol::Phyrexian(c.to_string()));' \
  'symbols.push(ManaSymbol::White);'

run_mutation "commander deck header no longer recognised" "$LIB" \
  '"commander" => {
                section = "commander";
                continue;
            }' \
  '"commanderx" => {
                section = "commander";
                continue;
            }'

run_mutation "copy limit widened to ten" "$LIB" \
  'let limit = if fmt == "commander" { 1 } else { 4 };' \
  'let limit = if fmt == "commander" { 1 } else { 10 };'

run_mutation "minimum deck size check disabled" "$LIB" \
  'if total < 60 {' \
  'if total < 1 {'

run_mutation "lobby seat limit raised to five" "$LIB" \
  'pub const MAX_PLAYERS: usize = 4;' \
  'pub const MAX_PLAYERS: usize = 5;'

run_mutation "disconnect grace raised to ten minutes" "$LIB" \
  'pub const DISCONNECT_GRACE_SECONDS: i64 = 60;' \
  'pub const DISCONNECT_GRACE_SECONDS: i64 = 600;'

run_mutation "puzzle share link prefix changed" "$LIB" \
  'format!("ironsmith://puzzle/{}", hex::encode(json))' \
  'format!("ironsmith://puz/{}", hex::encode(json))'

run_mutation "clock stops deducting time" "$LIB" \
  '*remaining -= elapsed_ms.max(0);' \
  '*remaining -= 0;'

run_mutation "layer 7b set-base ignored" "$ENG" \
  'let (mut power, mut toughness) = match set_base {
        Some((_, p, t)) => (p, t),
        None => base,
    };' \
  'let (mut power, mut toughness) = match set_base {
        Some(_) => base,
        None => base,
    };'

run_mutation "deathtouch assigns two damage instead of lethal one" "$ENG" \
  'let lethal_needed = if a.deathtouch {
                1
            } else {
                (b.toughness.max(0) as u32).saturating_sub(b.damage).max(1)
            };' \
  'let lethal_needed = if a.deathtouch {
                2
            } else {
                (b.toughness.max(0) as u32).saturating_sub(b.damage).max(1)
            };'

run_mutation "double damage replacement no longer found" "$ENG" \
  '(ReplacementEffect::DoubleDamage { controller_only: true }, true) => return Some(perm.id),' \
  '(ReplacementEffect::DoubleDamage { controller_only: true }, true) => return None,'

run_mutation "trample overflow disabled" "$ENG" \
  'if a.trample && remaining > 0 {' \
  'if false && remaining > 0 {'

run_mutation "upkeep triggers collected for the wrong event" "$ENG" \
  'collect_trigger_event(game, TriggerEvent::Upkeep);' \
  'collect_trigger_event(game, TriggerEvent::EndStep);'

run_mutation "priority passes threshold off by one" "$ENG" \
  'if game.passes >= game.players.len() {' \
  'if game.passes > game.players.len() {'

restore_all
trap - EXIT
rm -rf "$BACKUP"
AFTER_SHA="$(cd "$CRATE/src" && sha256sum *.rs | sort)"
if [ "$AFTER_SHA" != "$ORIG_SHA" ]; then
  echo "restore FAILED"
  exit 1
fi
LIB_SHA="$(sha256sum "$LIB" | awk '{print $1}')"
ENG_SHA="$(sha256sum "$ENG" | awk '{print $1}')"
echo "mutation battery: $kills/$total killed; restored lib.rs sha256 $LIB_SHA engine.rs sha256 $ENG_SHA"
if [ "$kills" -ne "$total" ]; then
  echo "MUTATION SURVIVORS PRESENT"
  exit 1
fi
