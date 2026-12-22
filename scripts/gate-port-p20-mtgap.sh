#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

echo "== parity matrix =="
python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P20-mtgap.csv')
rows = list(csv.DictReader(p.open()))
required = ['id','upstream','surface','behavior','test','status','evidence']
if not rows:
    sys.exit('empty parity file')
if list(rows[0].keys()) != required:
    sys.exit(f'bad columns: {list(rows[0].keys())}')
allowed = {'pass','blocked','out-of-scope'}
for r in rows:
    for k in required:
        if not (r.get(k) or '').strip():
            sys.exit(f'empty {k} in {r.get("id")}')
    if r['status'] not in allowed:
        sys.exit(f'bad status in {r["id"]}: {r["status"]}')
    if r['status'] == 'pass' and ('todo' in r['test'].lower() or 'todo' in r['evidence'].lower()):
        sys.exit(f'todo marker in pass row {r["id"]}')
ids = [r['id'] for r in rows]
expected = [f'P20-{i:02d}' for i in range(1, 18)]
if ids != expected:
    sys.exit(f'expected 17 inventory rows P20-01..P20-17, got {ids}')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out={sum(r["status"]=="out-of-scope" for r in rows)}')
for r in rows:
    if r['status'] != 'pass':
        print(f'  {r["status"]}: {r["id"]} -> {r["evidence"][:120]}')
PY

echo "== fixture hashes =="
sha256sum \
  crates/port-p20-mtgap/fixtures/player.log \
  crates/port-p20-mtgap/fixtures/grp-map.json \
  crates/port-p20-mtgap/fixtures/card-catalog.json \
  crates/port-p20-mtgap/migrations/0001_init.sql

echo "== unit tests =="
cargo test -p port-p20-mtgap --quiet

echo "== release build =="
cargo build --release -p port-p20-mtgap
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p20-mtgap"
test -x "$BIN"
"$BIN" --version

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p20-smoke.XXXXXX")"
SERVER_PID=""
cleanup() {
  rm -rf "$SMOKE_DIR"
  if [ -n "$SERVER_PID" ]; then
    kill "$SERVER_PID" 2>/dev/null || true
    wait "$SERVER_PID" 2>/dev/null || true
  fi
}
trap cleanup EXIT

echo "== CLI smoke =="
D1="$SMOKE_DIR/cli"
"$BIN" --version | grep -q 'port-p20-mtgap'
"$BIN" --help > "$SMOKE_DIR/help.txt"
grep -q 'import-log' "$SMOKE_DIR/help.txt"
grep -q 'deckbuild' "$SMOKE_DIR/help.txt"

"$BIN" --headless --data-dir "$D1" collection > "$SMOKE_DIR/collection.json"
"$BIN" --headless --data-dir "$D1" wildcards > "$SMOKE_DIR/wildcards.json"
"$BIN" --headless --data-dir "$D1" boosters > "$SMOKE_DIR/boosters.json"
"$BIN" --headless --data-dir "$D1" decks > "$SMOKE_DIR/decks.json"
"$BIN" --headless --data-dir "$D1" matches > "$SMOKE_DIR/matches.json"
"$BIN" --headless --data-dir "$D1" search --q bolt > "$SMOKE_DIR/search-bolt.json"
"$BIN" --headless --data-dir "$D1" search --owned --rarity mythic > "$SMOKE_DIR/search-mythic.json"
"$BIN" --headless --data-dir "$D1" deckbuild --deck-id deck-burn > "$SMOKE_DIR/deckbuild-burn.json"
"$BIN" --headless --data-dir "$D1" deckbuild --deck-id deck-stompy > "$SMOKE_DIR/deckbuild-stompy.json"
"$BIN" --headless --data-dir "$D1" catalog > "$SMOKE_DIR/catalog.json"
"$BIN" --headless --data-dir "$D1" stats > "$SMOKE_DIR/stats.json"
"$BIN" --headless --data-dir "$D1" provenance > "$SMOKE_DIR/provenance.json"

python3 - "$SMOKE_DIR" "$D1" "$(sha256sum "$ROOT/crates/port-p20-mtgap/fixtures/player.log" | awk '{print $1}')" <<'PY'
import json, os, stat, sys
from pathlib import Path
smoke, d1, fixture_sha = Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3]
def load(name):
    return json.loads((smoke / name).read_text())
col = load('collection.json')
assert col['copies'] == 56 and col['distinct'] == 10, col
assert col['unresolved_grp_ids'] == [9999], col
assert col['wildcards'] == {'Common': 3, 'Uncommon': 1, 'Rare': 2, 'Mythic': 0}, col['wildcards']
assert col['wildcard_total'] == 6 and col['booster_total'] == 4 and col['vault_progress'] == 42.5, col
bolt = next(c for c in col['cards'] if c['grp_id'] == 1001)
assert bolt['name'] == 'Lightning Bolt' and bolt['qty'] == 2, bolt
wild = load('wildcards.json'); assert wild['total'] == 6, wild
boosters = load('boosters.json')
assert boosters['total'] == 4 and boosters['vault_progress'] == 42.5 and len(boosters['boosters']) == 2, boosters
decks = load('decks.json'); assert decks['count'] == 2, decks
burn = next(d for d in decks['decks'] if d['id'] == 'deck-burn')
assert burn['main_count'] == 36 and burn['sideboard_count'] == 2, burn
assert burn['main'][0]['name'] == 'Lightning Bolt' and burn['main'][0]['qty'] == 4, burn['main'][0]
stompy = next(d for d in decks['decks'] if d['id'] == 'deck-stompy')
assert stompy['main_count'] == 28 and stompy['sideboard_count'] == 0, stompy
matches = load('matches.json')
assert (matches['count'], matches['wins'], matches['losses'], matches['draws']) == (3, 2, 1, 0), matches
assert [m['match_id'] for m in matches['matches']] == ['m-1', 'm-2', 'm-3'], matches['matches']
search = load('search-bolt.json')
assert search['total'] == 1 and search['count'] == 1 and search['cards'][0]['name'] == 'Lightning Bolt' and search['cards'][0]['owned'] == 2, search
mythic = load('search-mythic.json')
assert mythic['total'] == 2 and [c['name'] for c in mythic['cards']] == ['Seasoned Pyromancer', 'Wrenn and Six'], mythic
engine = load('deckbuild-burn.json')
assert engine['object'] == 'deckbuild' and engine['deck_id'] == 'deck-burn', engine
assert (engine['desired_total'], engine['owned_total'], engine['coverage_pct']) == (38, 33, 86.8), engine
assert engine['basics_needed'] == 2 and engine['craftable'] is False, engine
assert len(engine['missing']) == 3 and sum(m['qty'] for m in engine['missing']) == 5, engine['missing']
plan = {w['rarity']: w for w in engine['wildcard_plan']}
assert plan['common']['needed'] == 2 and plan['common']['available'] == 3 and plan['common']['shortfall'] == 0, plan
assert plan['mythic']['needed'] == 1 and plan['mythic']['available'] == 0 and plan['mythic']['shortfall'] == 1, plan
assert [s['name'] for s in engine['suggestions']] == ['Seasoned Pyromancer'], engine['suggestions']
stompy_plan = load('deckbuild-stompy.json')
assert (stompy_plan['desired_total'], stompy_plan['owned_total'], stompy_plan['coverage_pct'], stompy_plan['basics_needed']) == (28, 24, 85.7, 2), stompy_plan
assert stompy_plan['craftable'] is True, stompy_plan
assert load('catalog.json')['count'] == 11
stats = load('stats.json'); assert stats['imports'] == 1 and stats['fixture_log_sha256'] == fixture_sha, stats
prov = load('provenance.json')
assert len(prov['records']) == 3 and prov['imports'] == 0, prov
assert prov['embedded_fixtures'][0]['sha256'] == fixture_sha, prov['embedded_fixtures']
assert 'clean-room port notice' in prov['notice']
# Modes: data dir 0700, SQLite + provenance 0600.
assert stat.S_IMODE(d1.stat().st_mode) == 0o700, oct(d1.stat().st_mode)
assert stat.S_IMODE((d1 / 'port.sqlite3').stat().st_mode) == 0o600
assert stat.S_IMODE((d1 / 'provenance.jsonl').stat().st_mode) == 0o600
prov_lines = [json.loads(l) for l in (d1 / 'provenance.jsonl').read_text().splitlines() if l.strip()]
assert any(r['source'] == 'embedded:fixtures/player.log' and r['sha256'] == fixture_sha for r in prov_lines), prov_lines
print('CLI seed/read/deckbuild/UI-data smoke PASS')
PY

# Global --export and --import.
"$BIN" --headless --data-dir "$D1" --export "$SMOKE_DIR/snapshot-cli.json" > "$SMOKE_DIR/export-summary.json"
python3 - "$SMOKE_DIR/snapshot-cli.json" "$SMOKE_DIR/export-summary.json" <<'PY'
import json, stat, sys
from pathlib import Path
snap_path, summary_path = Path(sys.argv[1]), Path(sys.argv[2])
summary = json.loads(summary_path.read_text())
assert summary['object'] == 'export' and summary['exported']['collection_copies'] == 56, summary
assert summary['exported']['decks'] == 2 and summary['exported']['matches'] == 3, summary
snap = json.loads(snap_path.read_text())
assert snap['schema'] == 'port-p20-mtgap.snapshot.v1' and snap['collection']['copies'] == 56, snap
assert len(snap['decks']) == 2 and len(snap['matches']) == 3 and len(snap['catalog']) == 11, snap
assert snap['grp_map']['1001'] == 'Lightning Bolt', snap['grp_map']
assert stat.S_IMODE(snap_path.stat().st_mode) == 0o600
print('CLI global --export smoke PASS')
PY
AUTO="$SMOKE_DIR/auto"
python3 - "$SMOKE_DIR" <<'PY'
import json, sys
from pathlib import Path
smoke = Path(sys.argv[1])
inner = json.dumps({
    "InventoryInfo": {
        "Cards": {"1001": 4, "1012": 1},
        "WildCard": {"Common": 1, "Mythic": 2},
        "Boosters": [{"SetCode": "M21", "Count": 2}],
        "VaultProgress": 10.0
    },
    "DeckSummaries": [{
        "DeckId": "deck-cli",
        "Name": "CLI Custom",
        "CardsMain1": [[1001, 4]],
        "CardsSideboard": [[1006, 1]]
    }],
    "MatchGameRoomStateChangedEvent": {"matchGameRoom": {"matchId": "m-1", "stateType": "MatchCompleted", "finalMatchResult": {"winningTeamId": 1}}}
})
line2 = json.dumps({"Payload": json.dumps({"MatchGameRoomStateChangedEvent": {"matchGameRoom": {"matchId": "m-cli", "stateType": "MatchCompleted", "finalMatchResult": {"winningTeamId": 1}}}})})
(smoke / 'custom.log').write_text(json.dumps({"CurrentModule": "Inventory", "Payload": inner}) + "\n" + line2 + "\n")
(smoke / 'map.json').write_text(json.dumps({"2001": "Opt"}))
(smoke / 'deck.txt').write_text("4 Lightning Bolt (M10) 123 *F*\n\nSideboard\n1 Supreme Verdict\n")
(smoke / 'deck_opt.txt').write_text("2 Opt\n")
(smoke / 'bad.log').write_text("not an arena log\n{\"foo\":1}\n")
(smoke / 'bad.txt').write_text("4 Nonexistent Card\n")
(smoke / 'bad_map.json').write_text("{\"x\": 1}\n")
PY
"$BIN" --headless --data-dir "$AUTO" --import "$SMOKE_DIR/custom.log" > "$SMOKE_DIR/auto-import.json"
python3 - "$SMOKE_DIR/auto-import.json" <<'PY'
import json, sys
summary = json.loads(open(sys.argv[1]).read())
assert summary['object'] == 'import_log' and summary['collection_copies'] == 5, summary
assert summary['matches_added'] == 1 and summary['matches_duplicate'] == 1, summary
assert summary['decks_imported'] == 1 and summary['collection_replaced'] is True, summary
print('CLI global --import smoke PASS')
PY

# Custom CLI log, map and deck imports.
"$BIN" --headless --data-dir "$D1" import-log "$SMOKE_DIR/custom.log" --source smoke:custom > "$SMOKE_DIR/custom-summary.json"
"$BIN" --headless --data-dir "$D1" import-map "$SMOKE_DIR/map.json" --source smoke:map > "$SMOKE_DIR/map-summary.json"
"$BIN" --headless --data-dir "$D1" import-deck "$SMOKE_DIR/deck.txt" --name "Smoke Deck" --source smoke:deck > "$SMOKE_DIR/deck-summary.json"
"$BIN" --headless --data-dir "$D1" import-deck "$SMOKE_DIR/deck_opt.txt" --name "Opt Deck" --source smoke:opt-deck > "$SMOKE_DIR/opt-summary.json"
"$BIN" --headless --data-dir "$D1" collection > "$SMOKE_DIR/collection-custom.json"
"$BIN" --headless --data-dir "$D1" decks > "$SMOKE_DIR/decks-custom.json"
"$BIN" --headless --data-dir "$D1" matches > "$SMOKE_DIR/matches-custom.json"
"$BIN" --headless --data-dir "$D1" deck deck-smoke-deck > "$SMOKE_DIR/deck-smoke.json"
"$BIN" --headless --data-dir "$D1" deck deck-opt-deck > "$SMOKE_DIR/deck-opt.json"
python3 - "$SMOKE_DIR" <<'PY'
import json, sys
from pathlib import Path
smoke = Path(sys.argv[1])
def load(name):
    return json.loads((smoke / name).read_text())
s = load('custom-summary.json')
assert s['collection_copies'] == 5 and s['collection_distinct'] == 2, s
assert s['wildcard_total'] == 3 and s['booster_total'] == 2 and s['vault_progress'] == 10.0, s
assert s['decks_imported'] == 1 and s['matches_added'] == 1 and s['matches_duplicate'] == 1, s
col = load('collection-custom.json')
assert col['copies'] == 5 and col['distinct'] == 2 and col['unresolved_grp_ids'] == [1012], col
assert col['wildcards'] == {'Common': 1, 'Mythic': 2}, col['wildcards']
assert col['boosters'] == [{'set_code': 'M21', 'count': 2}] and col['vault_progress'] == 10.0, col
matches = load('matches-custom.json')
assert (matches['count'], matches['wins'], matches['losses']) == (4, 3, 1), matches
assert any(m['match_id'] == 'm-cli' for m in matches['matches'])
decks = load('decks-custom.json'); assert decks['count'] == 5, decks
assert load('map-summary.json')['entries'] == 1
ds = load('deck-summary.json'); assert ds['id'] == 'deck-smoke-deck' and ds['main_count'] == 4 and ds['sideboard_count'] == 1, ds
smoke_deck = load('deck-smoke.json')
assert smoke_deck['main'][0]['name'] == 'Lightning Bolt' and smoke_deck['main'][0]['grp_id'] == 1001, smoke_deck
os_ = load('opt-summary.json'); assert os_['id'] == 'deck-opt-deck' and os_['main_count'] == 2, os_
opt_deck = load('deck-opt.json'); assert opt_deck['main'][0]['name'] == 'Opt' and opt_deck['main'][0]['grp_id'] == 2001, opt_deck
print('CLI import-log/import-map/import-deck and deck lookup smoke PASS')
PY

# CLI error exits.
set +e
"$BIN" --headless --data-dir "$D1" import-log "$SMOKE_DIR/bad.log" >/dev/null 2> "$SMOKE_DIR/bad-log.err"; rc_bad_log=$?
"$BIN" --headless --data-dir "$D1" import-deck "$SMOKE_DIR/bad.txt" >/dev/null 2> "$SMOKE_DIR/bad-deck.err"; rc_bad_deck=$?
"$BIN" --headless --data-dir "$D1" import-map "$SMOKE_DIR/bad_map.json" >/dev/null 2> "$SMOKE_DIR/bad-map.err"; rc_bad_map=$?
"$BIN" --headless --data-dir "$D1" search --rarity bogus >/dev/null 2> "$SMOKE_DIR/bad-query.err"; rc_bad_query=$?
"$BIN" --headless --data-dir "$D1" deck no-such-deck >/dev/null 2> "$SMOKE_DIR/not-found.err"; rc_not_found=$?
set -e
test "$rc_bad_log" -ne 0
test "$rc_bad_deck" -ne 0
test "$rc_bad_map" -ne 0
test "$rc_bad_query" -ne 0
test "$rc_not_found" -ne 0
grep -q 'bad_log' "$SMOKE_DIR/bad-log.err"
grep -q 'bad_deck' "$SMOKE_DIR/bad-deck.err"
grep -q 'bad_map' "$SMOKE_DIR/bad-map.err"
grep -q 'bad_query' "$SMOKE_DIR/bad-query.err"
grep -q 'not_found' "$SMOKE_DIR/not-found.err"
echo "CLI error-envelope smoke PASS"

echo "== HTTP smoke =="
SERVER_DATA="$SMOKE_DIR/server"
PORT="$(python3 - <<'PY'
import socket
s = socket.socket(); s.bind(('127.0.0.1', 0)); print(s.getsockname()[1]); s.close()
PY
)"
"$BIN" --data-dir "$SERVER_DATA" serve --addr "127.0.0.1:$PORT" > "$SMOKE_DIR/server.log" 2>&1 &
SERVER_PID=$!
python3 - "$PORT" "$BIN" "$SERVER_DATA" "$ROOT" "$SMOKE_DIR" "$TARGET_DIR" <<'PY'
import hashlib, json, subprocess, sys, time, urllib.request, urllib.error
from pathlib import Path
port, binary, data_dir, root, smoke, target_dir = sys.argv[1:7]
base = f"http://127.0.0.1:{port}"
root, smoke, data_dir = Path(root), Path(smoke), Path(data_dir)
for _ in range(150):
    try:
        urllib.request.urlopen(base + "/healthz", timeout=1).read(); break
    except Exception:
        time.sleep(0.1)
else:
    raise SystemExit("server did not become ready")

def req(path, method="GET", body=None, raw=False):
    data = None
    headers = {}
    if body is not None:
        data = json.dumps(body).encode()
        headers["Content-Type"] = "application/json"
    r = urllib.request.Request(base + path, data=data, headers=headers, method=method)
    try:
        with urllib.request.urlopen(r, timeout=10) as resp:
            content = resp.read()
            ctype = resp.headers.get("Content-Type", "")
            status = resp.status
    except urllib.error.HTTPError as e:
        content = e.read()
        ctype = e.headers.get("Content-Type", "")
        status = e.code
    if raw:
        return status, ctype, content
    return status, ctype, json.loads(content.decode())

def ok(path, method="GET", body=None):
    status, ctype, value = req(path, method, body)
    assert status == 200, (path, status, value)
    assert "application/json" in ctype, (path, ctype)
    return value

def err(path, code, method="GET", body=None, status_expected=400):
    status, ctype, value = req(path, method, body)
    assert status == status_expected, (path, status, value)
    assert value.get("object") == "error" and value.get("code") == code, (path, value)
    assert value.get("status") == status_expected and value.get("details"), (path, value)
    return value

fixture_log = root / "crates/port-p20-mtgap/fixtures/player.log"
fixture_map = root / "crates/port-p20-mtgap/fixtures/grp-map.json"
fixture_catalog = root / "crates/port-p20-mtgap/fixtures/card-catalog.json"
sha = lambda p: hashlib.sha256(p.read_bytes()).hexdigest()

health = ok("/healthz")
assert health["status"] == "ok" and health["port"] == "p20-mtgap" and health["runtime"] == "rust-single-binary", health
assert health["collection_copies"] == 56 and health["collection_distinct"] == 10, health
assert health["wildcards"] == 6 and health["boosters"] == 4 and health["vault_progress"] == 42.5, health
assert health["decks"] == 2 and health["matches"] == 3 and health["imports"] == 1 and health["catalog_cards"] == 11, health
assert health["routes"] == 21 and health["network"] == "disabled", health
assert health["fixture_log_sha256"] == sha(fixture_log), health
assert health["fixture_map_sha256"] == sha(fixture_map), health
assert health["fixture_catalog_sha256"] == sha(fixture_catalog), health

prov = ok("/provenance")
assert prov["object"] == "provenance" and len(prov["records"]) == 3 and prov["imports"] == 0, prov
assert prov["embedded_fixtures"][0]["sha256"] == sha(fixture_log), prov
assert "clean-room port notice" in prov["notice"] and "Razviar/mtgap" in prov["attribution"]

status, ctype, raw_log = req("/api/fixture-log", raw=True)
assert status == 200 and "text/plain" in ctype and raw_log == fixture_log.read_bytes(), (status, ctype, len(raw_log))
assert hashlib.sha256(raw_log).hexdigest() == sha(fixture_log)

col = ok("/api/collection")
assert col["copies"] == 56 and col["distinct"] == 10 and col["unresolved_grp_ids"] == [9999], col
assert col["wildcard_total"] == 6 and col["boosters"][0]["set_code"] == "ELD" and col["vault_progress"] == 42.5, col
assert ok("/api/wildcards")["total"] == 6
boosters = ok("/api/boosters")
assert boosters["total"] == 4 and boosters["vault_progress"] == 42.5 and len(boosters["boosters"]) == 2, boosters

decks = ok("/api/decks")
assert decks["count"] == 2, decks
burn = ok("/api/decks/deck-burn")
assert burn["main_count"] == 36 and burn["sideboard_count"] == 2, burn
assert burn["main"][0]["name"] == "Lightning Bolt" and burn["main"][0]["qty"] == 4, burn["main"][0]
err("/api/decks/nope", "not_found", status_expected=404)

matches = ok("/api/matches")
assert (matches["count"], matches["wins"], matches["losses"], matches["draws"]) == (3, 2, 1, 0), matches
assert [m["match_id"] for m in matches["matches"]] == ["m-1", "m-2", "m-3"], matches
catalog = ok("/api/catalog")
assert catalog["count"] == 11, catalog
stats = ok("/api/stats")
assert stats == ok("/stats"), (stats, ok("/stats"))
assert stats["collection_copies"] == 56 and stats["fixture_log_sha256"] == sha(fixture_log), stats

exported = ok("/api/export")
assert exported["schema"] == "port-p20-mtgap.snapshot.v1" and exported["collection"]["copies"] == 56, exported
assert len(exported["decks"]) == 2 and len(exported["matches"]) == 3 and len(exported["catalog"]) == 11, exported

search = ok("/api/cards?q=bolt")
assert search["total"] == 1 and search["count"] == 1 and search["cards"][0]["name"] == "Lightning Bolt" and search["cards"][0]["owned"] == 2, search
assert search == ok("/api/search?q=bolt"), search
mythic = ok("/api/cards?owned=true&rarity=mythic")
assert mythic["total"] == 2 and [c["name"] for c in mythic["cards"]] == ["Seasoned Pyromancer", "Wrenn and Six"], mythic
limited = ok("/api/cards?limit=2")
assert limited["total"] == 12 and limited["count"] == 2, limited
assert [c["name"] for c in limited["cards"]] == ["Craw Wurm", "Forest"], limited["cards"]
assert ok("/api/cards?set=m10")["total"] == 8
err("/api/cards?rarity=bogus", "bad_query")
err("/api/cards?limit=abc", "bad_query")
err("/api/cards?limit=0", "bad_query")
err("/api/cards?limit=501", "bad_query")
err("/api/cards?owned=maybe", "bad_query")
err("/api/nope", "not_found", status_expected=404)
err("/api/does-not-exist", "not_found", method="POST", body={}, status_expected=404)

err("/api/import-log", "bad_request", method="POST", body={})
err("/api/import-log", "bad_log", method="POST", body={"log": "junk\n"})
err("/api/import-map", "bad_request", method="POST", body={})
err("/api/import-map", "bad_map", method="POST", body={"map": {"x": 1}})
err("/api/import-map", "bad_map", method="POST", body={"map": 5})
err("/api/import-deck", "bad_request", method="POST", body={})
err("/api/import-deck", "bad_deck", method="POST", body={"deck": "4 Nonexistent Card\n"})
err("/api/deckbuild", "bad_request", method="POST", body={})
err("/api/deckbuild", "not_found", method="POST", body={"deck_id": "nope"}, status_expected=404)

burn_plan = ok("/api/deckbuild", "POST", {"deck_id": "deck-burn"})
assert burn_plan["coverage_pct"] == 86.8 and burn_plan["craftable"] is False and burn_plan["basics_needed"] == 2, burn_plan
assert {w["rarity"]: w for w in burn_plan["wildcard_plan"]}["mythic"]["shortfall"] == 1
text_plan = ok("/api/deckbuild", "POST", {"deck": "4 Lightning Bolt\nSideboard\n1 Supreme Verdict\n"})
assert (text_plan["desired_total"], text_plan["owned_total"], text_plan["coverage_pct"], text_plan["craftable"]) == (5, 3, 60.0, True), text_plan

# CLI JSON equality against the same server data dir.
def cli_json(*args):
    out = subprocess.check_output([binary, "--headless", "--data-dir", str(data_dir), *args], text=True)
    return json.loads(out)
assert cli_json("collection") == col, "CLI collection != HTTP"
assert cli_json("decks") == decks, "CLI decks != HTTP"
assert cli_json("matches") == matches, "CLI matches != HTTP"
assert cli_json("search", "--q", "bolt") == search, "CLI search != HTTP"
assert cli_json("stats") == stats, "CLI stats != HTTP"
assert cli_json("deckbuild", "--deck-id", "deck-burn") == burn_plan, "CLI deckbuild != HTTP"

# HTTP custom imports and error envelopes.
custom_inner = json.dumps({
    "InventoryInfo": {
        "Cards": {"1008": 6, "1013": 1},
        "WildCard": {"Uncommon": 4},
        "Boosters": [{"SetCode": "M22", "Count": 1}],
        "VaultProgress": 5.0
    },
    "DeckSummaries": [{"DeckId": "deck-http", "Name": "HTTP Custom", "CardsMain1": [[1008, 4]], "CardsSideboard": []}],
    "MatchGameRoomStateChangedEvent": {"matchGameRoom": {"matchId": "m-http", "stateType": "MatchCompleted", "finalMatchResult": {"winningTeamId": 1}}}
})
custom_log = json.dumps({"CurrentModule": "Inventory", "Payload": custom_inner}) + "\n"
imp = ok("/api/import-log", "POST", {"log": custom_log, "source": "api:smoke"})
assert imp["collection_copies"] == 7 and imp["collection_distinct"] == 2 and imp["collection_replaced"] is True, imp
assert imp["decks_imported"] == 1 and imp["matches_added"] == 1, imp
col2 = ok("/api/collection")
assert col2["copies"] == 7 and col2["distinct"] == 2 and col2["unresolved_grp_ids"] == [1013], col2
assert col2["wildcards"] == {"Uncommon": 4} and col2["boosters"] == [{"set_code": "M22", "count": 1}] and col2["vault_progress"] == 5.0, col2
matches2 = ok("/api/matches")
assert (matches2["count"], matches2["wins"], matches2["losses"]) == (4, 3, 1), matches2
assert ok("/api/decks")["count"] == 3

mp = ok("/api/import-map", "POST", {"map": {"2002": "Counterspell"}})
assert mp["entries"] == 1, mp
opt_search = ok("/api/cards?q=counterspell")
assert opt_search["total"] == 1 and opt_search["cards"][0]["name"] == "Counterspell" and opt_search["cards"][0]["owned"] == 0, opt_search
deck_http = ok("/api/import-deck", "POST", {"text": "4 Counterspell\n", "name": "HTTP Deck", "source": "api:smoke"})
assert deck_http["id"] == "deck-http-deck" and deck_http["main_count"] == 4, deck_http
detail = ok("/api/decks/deck-http-deck")
assert detail["main"][0]["grp_id"] == 2002 and detail["main"][0]["name"] == "Counterspell", detail
deck_json = ok("/api/import-deck", "POST", {"deck": {"id": "deck-json-http", "name": "JSON HTTP", "main": [{"name": "Lightning Bolt", "qty": 2}], "sideboard": {"Supreme Verdict": 1}}})
assert deck_json["id"] == "deck-json-http" and deck_json["main_count"] == 2 and deck_json["sideboard_count"] == 1, deck_json
assert ok("/api/decks")["count"] == 5

# UI.
status, ctype, html = req("/", raw=True)
html_s = html.decode()
assert status == 200 and "text/html" in ctype, (status, ctype)
for needle in ["P20 mtgap local port", "<form", "<label", "Player.log", "/app.js", "/style.css", "aria-label"]:
    assert needle in html_s, needle
assert "http://" not in html_s and "https://" not in html_s
status, ctype, js = req("/app.js", raw=True)
js_s = js.decode()
assert status == 200 and "javascript" in ctype and "focus-visible" not in js_s, (status, ctype)
for needle in ["/api/import-log", "/api/cards", "/api/deckbuild", "/api/decks"]:
    assert needle in js_s, needle
assert "http://" not in js_s and "https://" not in js_s
status, ctype, css = req("/style.css", raw=True)
css_s = css.decode()
assert status == 200 and "text/css" in ctype and "focus-visible" in css_s, (status, ctype)
assert "http://" not in css_s and "https://" not in css_s
err("/nope.js", "not_found", status_expected=404)
print("HTTP smoke PASS (health, provenance, fixture bytes, all API routes, CLI equality, imports, errors, UI)")
PY

# Restart persistence.
kill "$SERVER_PID" 2>/dev/null || true
wait "$SERVER_PID" 2>/dev/null || true
SERVER_PID=""
PORT2="$(python3 - <<'PY'
import socket
s = socket.socket(); s.bind(('127.0.0.1', 0)); print(s.getsockname()[1]); s.close()
PY
)"
"$BIN" --data-dir "$SERVER_DATA" serve --addr "127.0.0.1:$PORT2" > "$SMOKE_DIR/server2.log" 2>&1 &
SERVER_PID=$!
python3 - "$PORT2" "$SERVER_DATA" <<'PY'
import json, sys, time, urllib.request
port, data_dir = sys.argv[1], sys.argv[2]
base = f"http://127.0.0.1:{port}"
for _ in range(150):
    try:
        urllib.request.urlopen(base + "/healthz", timeout=1).read(); break
    except Exception:
        time.sleep(0.1)
else:
    raise SystemExit("server did not restart")
def get(path):
    return json.loads(urllib.request.urlopen(base + path, timeout=5).read())
health = get("/healthz")
assert health["collection_copies"] == 7 and health["collection_distinct"] == 2, health
assert health["wildcards"] == 4 and health["boosters"] == 1 and health["vault_progress"] == 5.0, health
assert health["matches"] == 4 and health["decks"] == 5 and health["imports"] == 5, health
col = get("/api/collection")
assert col["copies"] == 7 and col["unresolved_grp_ids"] == [1013], col
assert get("/api/decks/deck-json-http")["main_count"] == 2
prov = get("/provenance")
assert len(prov["records"]) == 7 and prov["imports"] == 4, prov
print("HTTP restart persistence PASS")
PY
kill "$SERVER_PID" 2>/dev/null || true
wait "$SERVER_PID" 2>/dev/null || true
SERVER_PID=""

echo "== mutation battery =="
bash "$ROOT/scripts/mutate-p20-mtgap.sh"

echo "P20 gate: PASS"
