#!/usr/bin/env bash
# P04 Draftmancer mutation battery: each mutation must be killed by the test suite.
set -euo pipefail
cd "$(dirname "$0")/.."
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"

ROOT="$PWD"
DRAFT="$ROOT/crates/port-p04-draftmancer/src/draft.rs"
CORE="$ROOT/crates/port-p04-draftmancer/src/core.rs"
UI="$ROOT/crates/port-p04-draftmancer/src/ui.rs"
BACKUP="$(mktemp -d "${TMPDIR:-/tmp}/p04-mutate.XXXXXX")"
cp "$DRAFT" "$BACKUP/draft.rs"
cp "$CORE" "$BACKUP/core.rs"
cp "$UI" "$BACKUP/ui.rs"
restore() {
  cp "$BACKUP/draft.rs" "$DRAFT"
  cp "$BACKUP/core.rs" "$CORE"
  cp "$BACKUP/ui.rs" "$UI"
}
cleanup() {
  restore
  rm -rf "$BACKUP"
}
trap cleanup EXIT

kills=0
total=0

mutate() {
  local file="$1" old="$2" new="$3" label="$4"
  total=$((total + 1))
  python3 - "$file" "$old" "$new" <<'PY'
import sys
path, old, new = sys.argv[1], sys.argv[2], sys.argv[3]
text = open(path, encoding="utf-8").read()
if text.count(old) != 1:
    raise SystemExit(f"anchor not unique ({text.count(old)}): {old!r}")
open(path, "w", encoding="utf-8").write(text.replace(old, new, 1))
PY
  if cargo test -p port-p04-draftmancer --quiet >/dev/null 2>&1; then
    echo "MUTATION SURVIVED: $label"
  else
    echo "MUTATION KILLED: $label"
    kills=$((kills + 1))
  fi
  restore
}

mutate "$DRAFT" \
  'score += 0.35 * picked;' \
  'score += 0.0 * picked;' \
  'local bot colour weight dropped to zero'

mutate "$DRAFT" \
  'let show_cards = !is_spectator && (own || !hide_others);' \
  'let show_cards = !is_spectator;' \
  'hidePicks no longer hides other players pools and picks'

mutate "$CORE" \
  'if humans.len() as i64 >= room.max_players {' \
  'if humans.len() as i64 > room.max_players + 100 {' \
  'maxPlayers admission guard disabled'

mutate "$DRAFT" \
  'TOURNAMENT_TIMER[remaining.min(TOURNAMENT_TIMER.len() - 1)]' \
  'TOURNAMENT_TIMER[0]' \
  'tournament timer ladder collapsed to zero'

mutate "$UI" \
  '<span id="pick-prompt" class="prompt">Pick a card</span>' \
  '<span id="pick-prompt" class="prompt">Pick something</span>' \
  'embedded draft client pick prompt removed'

mutate "$UI" \
  'btn.addEventListener("dblclick", function (ev) { ev.preventDefault(); doPick(index); });' \
  'btn.addEventListener("dblclick", function (ev) { ev.preventDefault(); });' \
  'draft client double-click pick wired out'

echo "mutation kills: $kills/$total"
test "$kills" -eq "$total"
