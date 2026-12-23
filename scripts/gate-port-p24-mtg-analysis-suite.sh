#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

echo "== parity matrix =="
python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P24-mtg-analysis-suite.csv')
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
expected = ([f'P24a-{i:02d}' for i in range(1, 12)] +
            [f'P24b-{i:02d}' for i in range(1, 12)] +
            [f'P24c-{i:02d}' for i in range(1, 15)])
if ids != expected:
    sys.exit(f'expected combined P24a/P24b/P24c inventory rows ({len(expected)}), got {len(ids)}: {ids}')
counts = {s: sum(r['status'] == s for r in rows) for s in ['pass','blocked','out-of-scope']}
if counts != {'pass': 32, 'blocked': 0, 'out-of-scope': 4}:
    sys.exit(f'unexpected status counts: {counts}')
print(f'parity rows: {len(rows)}; pass={counts["pass"]} blocked={counts["blocked"]} out={counts["out-of-scope"]}')
for r in rows:
    if r['status'] != 'pass':
        print(f'  {r["status"]}: {r["id"]} -> {r["evidence"][:140]}')
PY

echo "== source / policy checks =="
python3 - <<'PY'
import re, sys
from pathlib import Path
crate = Path('crates/port-p24-mtg-analysis-suite')
for forbidden in ['composer.json', 'package.json', 'node_modules', 'vendor']:
    if (crate / forbidden).exists():
        sys.exit(f'forbidden upstream runtime artifact in crate: {forbidden}')
src = '\n'.join(p.read_text() for p in sorted((crate / 'src').glob('*.rs')) if p.name != 'tests.rs')
for token in ['reqwest', 'ureq', 'Command::new', 'php-cgi', 'node_modules', 'socket.io', 'scraper::']:
    if token in src:
        sys.exit(f'forbidden runtime/network token in production source: {token}')
for p in sorted((crate / 'assets').glob('*')):
    text = p.read_text()
    if 'http://' in text or 'https://' in text or 'cdn.' in text:
        sys.exit(f'external URL/CDN found in embedded asset {p}')
notice = (crate / 'NOTICE.md').read_text()
for phrase in ['spider312/mtgas', 'Yomguithereal/mtgnode', 'alexzaworski/senseis-top', 'clean-room', 'not affiliated']:
    if phrase.lower() not in notice.lower():
        sys.exit(f'NOTICE missing {phrase}')
cargo = (crate / 'Cargo.toml').read_text()
for dep in ['axum', 'tokio', 'rusqlite', 'rust-embed', 'port-core', 'port-ui']:
    if not re.search(rf'(?m)^\s*{re.escape(dep)}\s*(=|\.)', cargo):
        sys.exit(f'Cargo.toml missing dependency {dep}')
print('source/policy PASS (no upstream runtime artifacts, no network/client code, no external asset URLs, NOTICE attribution)')
PY

echo "== fixture hashes =="
sha256sum crates/port-p24-mtg-analysis-suite/fixtures/cards.json \
          crates/port-p24-mtg-analysis-suite/fixtures/decks.json \
          crates/port-p24-mtg-analysis-suite/fixtures/sample-deck.txt \
          crates/port-p24-mtg-analysis-suite/fixtures/local-card.svg \
          crates/port-p24-mtg-analysis-suite/migrations/0001_init.sql \
          crates/port-p24-mtg-analysis-suite/NOTICE.md
CARDS_SHA="$(sha256sum crates/port-p24-mtg-analysis-suite/fixtures/cards.json | awk '{print $1}')"
DECKS_SHA="$(sha256sum crates/port-p24-mtg-analysis-suite/fixtures/decks.json | awk '{print $1}')"
SAMPLE_DECK_SHA="$(sha256sum crates/port-p24-mtg-analysis-suite/fixtures/sample-deck.txt | awk '{print $1}')"
SVG_SHA="$(sha256sum crates/port-p24-mtg-analysis-suite/fixtures/local-card.svg | awk '{print $1}')"

echo "== unit tests =="
cargo test -p port-p24-mtg-analysis-suite --quiet

echo "== release build =="
cargo build --release -p port-p24-mtg-analysis-suite
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p24-mtg-analysis-suite"
test -x "$BIN"

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p24-smoke.XXXXXX")"
SERVER_PID=""
cleanup() {
  rm -rf "$SMOKE_DIR"
  if [ -n "$SERVER_PID" ]; then kill "$SERVER_PID" 2>/dev/null || true; fi
}
trap cleanup EXIT

echo "== CLI smoke (actual release binary) =="
"$BIN" --version | grep -q '^port-p24-mtg-analysis-suite '
DATA="$SMOKE_DIR/data"
FIXTURE_DECK="crates/port-p24-mtg-analysis-suite/fixtures/sample-deck.txt"
FIXTURE_SVG="crates/port-p24-mtg-analysis-suite/fixtures/local-card.svg"
"$BIN" --headless --data-dir "$DATA" health > "$SMOKE_DIR/health.json"
"$BIN" --headless --data-dir "$DATA" provenance > "$SMOKE_DIR/provenance0.json"
python3 - "$BIN" "$DATA" "$SMOKE_DIR" "$FIXTURE_DECK" "$FIXTURE_SVG" "$CARDS_SHA" "$DECKS_SHA" "$SAMPLE_DECK_SHA" "$SVG_SHA" <<'PY'
import hashlib, json, os, stat, subprocess, sys
binp, data, smoke, fixture_deck, fixture_svg, cards_sha, decks_sha, sample_sha, svg_sha = sys.argv[1:10]

def run(*args, check=True):
    r = subprocess.run([binp, '--headless', '--data-dir', data, *args], capture_output=True, text=True)
    if check and r.returncode != 0:
        raise SystemExit(f'CLI failed ({r.returncode}): {args}\nSTDOUT {r.stdout}\nSTDERR {r.stderr}')
    return r

def jrun(*args):
    return json.loads(run(*args).stdout)

health = json.load(open(f'{smoke}/health.json'))
assert health['status'] == 'ok' and health['port'] == 'p24-mtg-analysis-suite', health
assert health['runtime'] == 'rust-single-binary' and health['source_mode'] == 'fixtures-only', health
assert health['network'] == 'disabled' and health['scraping'] == 'disabled', health
assert health['room_kinds'] == ['mtgas', 'mtgnode', 'senseis'], health
assert health['fixture_cards_sha256'] == cards_sha and health['fixture_decks_sha256'] == decks_sha, health
assert health['fixture_sample_deck_sha256'] == sample_sha, health
assert health['routes'] == 64 and health['ui_assets'] >= 4, health
stats = jrun('stats')
assert stats['cards'] >= 17 and stats['decks'] == 1 and stats['sets'] == 9, stats

# Rooms / senseis surface with password + spectators + reconnect.
room = jrun('create-room', '--code', 'SMOKE1', '--name', 'Smoke Room', '--kind', 'senseis',
            '--password', 'pw', '--max-seats', '5', '--starting-life', '20',
            '--user-id', 'host', '--host-name', 'Host')
assert room['code'] == 'SMOKE1' and room['password_required'] is True and len(room['seats']) == 1, room
bad = run('join-room', 'SMOKE1', '--user-id', 'alice', '--name', 'Alice', '--life', '20', '--password', 'wrong', check=False)
assert bad.returncode == 1 and 'INVALID_PASS' in bad.stderr, (bad.returncode, bad.stderr)
alice = jrun('join-room', 'SMOKE1', '--user-id', 'alice', '--name', 'Alice', '--life', '20', '--password', 'pw')
assert alice['seat'] == 2 and alice['room']['seats'][1]['name'] == 'Alice', alice
life = jrun('life', 'SMOKE1', '--seat', '1', '--delta', '1')
assert life['detail']['life'] == 21 and life['detail']['delta'] == 1, life
life = jrun('life', 'SMOKE1', '--user-id', 'alice', '--delta=-2')
assert life['detail']['life'] == 18 and life['detail']['delta'] == -2, life
life = jrun('set-life', 'SMOKE1', '--user-id', 'alice', '--value', '40')
assert life['detail']['life'] == 40, life
counter = jrun('counter', 'SMOKE1', '--seat', '1', '--name', 'poison', '--delta', '2')
assert counter['detail']['value'] == 2 and counter['detail']['name'] == 'poison', counter
turn = jrun('turn', 'SMOKE1')
assert turn['detail']['turn_seat'] == 2 and turn['detail']['round'] == 1, turn
seat = jrun('seat-update', 'SMOKE1', '--seat', '1', '--name', 'Smoke Host', '--color', '#123456')
assert seat['detail']['name'] == 'Smoke Host' and seat['detail']['color'] == '#123456', seat
chat = jrun('chat', 'SMOKE1', '--seat', '2', 'hello smoke')
assert chat['detail']['text'] == 'hello smoke' and chat['detail']['name'] == 'Alice', chat
share = jrun('share', 'SMOKE1')
assert share['share_path'] == '/r/SMOKE1' and share['password_required'] is True, share
log = jrun('log', 'SMOKE1', '--after', '0')
assert log['total'] == len(log['entries']) and log['total'] >= 6, log
assert all(e['seq'] > 0 and e['created_at'] for e in log['entries']), log
hist = jrun('history', 'SMOKE1')
assert hist['kind'] == 'senseis' and hist['chats'] == 1 and hist['total'] == log['total'], hist
left = jrun('leave-room', 'SMOKE1', '--user-id', 'alice')
assert left['left']['seat'] == 2, left
rejoin = jrun('join-room', 'SMOKE1', '--user-id', 'alice', '--name', 'Alice', '--life', '99', '--password', 'pw')
assert rejoin['reconnect'] is True and rejoin['seat'] == 2 and rejoin['room']['seats'][1]['life'] == 40, rejoin
spec = jrun('join-room', 'SMOKE1', '--user-id', 'watcher', '--name', 'Watcher', '--spectator', '--password', 'pw')
assert spec['spectator'] is True and spec['seat'] is None, spec
room = jrun('room', 'SMOKE1')
assert len(room['seats']) == 2 and len(room['spectators']) == 1 and room['spectators'][0]['user_id'] == 'watcher', room
reset = jrun('reset', 'SMOKE1')
assert reset['detail']['reset_count'] == 1 and reset['detail']['starting_life'] == 20, reset
assert all(s['life'] == 20 for s in reset['room']['seats']), reset

# Self-play / tabletop / card zones.
selfplay = jrun('create-room', '--code', 'SELF1', '--kind', 'mtgnode', '--self-play', '--max-seats', '2')
assert selfplay['self_play'] is True and len(selfplay['seats']) == 2, selfplay
assert selfplay['seats'][0]['user_id'] == 'local' and selfplay['seats'][1]['user_id'] == 'local#2', selfplay
loaded = jrun('load-deck', 'SELF1', '--seat', '1', '--deck-id', '1', '--seed', '42')
assert loaded['detail']['count'] >= 10 and len(loaded['detail']['order']) == loaded['detail']['count'], loaded
drawn = jrun('draw', 'SELF1', '--seat', '1', '--n', '2')
assert len(drawn['detail']['drawn']) == 2, drawn
card_name = drawn['detail']['drawn'][0]
played = jrun('play', 'SELF1', '--seat', '1', card_name)
assert played['detail']['to'] == 'battlefield' and played['detail']['from'] == 'hand', played
room = jrun('room', 'SELF1')
bf_card = next(c for c in room['seats'][0]['battlefield'] if c['name'] == card_name)
tapped = jrun('tap', 'SELF1', '--seat', '1', card_name)
assert tapped['detail']['tapped'] is True, tapped
untapped = jrun('untap', 'SELF1', '--seat', '1', card_name)
assert untapped['detail']['tapped'] is False, untapped
attack = jrun('attack', 'SELF1', '--seat', '1', card_name, '--target', '2')
assert attack['detail']['target'] == 2 and attack['detail']['card'] == card_name, attack
moved = jrun('move-card', 'SELF1', '--seat', '1', '--card', card_name, '--zone', 'graveyard', '--x', '12', '--y', '34')
assert moved['detail']['to'] == 'graveyard' and moved['detail']['from'] == 'battlefield', moved
room = jrun('room', 'SELF1')
assert any(c['name'] == card_name for c in room['seats'][0]['graveyard']), room['seats'][0]['graveyard']
shuffled = jrun('shuffle', 'SELF1', '--seat', '1', '--seed', '7')
assert shuffled['detail']['seed'] == 7 and shuffled['detail']['count'] == len(room['seats'][0]['library']), shuffled
bad_attack = run('attack', 'SELF1', '--seat', '1', card_name, '--target', '9', check=False)
assert bad_attack.returncode == 1 and 'USER_NOT_FOUND' in bad_attack.stderr, bad_attack.stderr

# Deck parse/import/list/detail/shuffle.
parsed = jrun('deck-parse', fixture_deck)
assert parsed['object'] == 'parsed_deck' and parsed['total_cards'] == 14 and parsed['main_count'] == 11, parsed
assert parsed['sideboard_count'] == 3 and parsed['unresolved'] == [], parsed
imported = jrun('deck-import', fixture_deck, '--name', 'Smoke Deck')
assert imported['id'] == 2 and imported['total_cards'] == 14 and imported['sha256'] == sample_sha, imported
decks = jrun('decks')
assert decks['total'] == 2, decks
detail = jrun('deck', '2')
assert detail['name'] == 'Smoke Deck' and detail['total_cards'] == 14, detail
sd = jrun('deck-shuffle', '2', '--seed', '42')
assert sd['seed'] == 42 and sd['count'] == 14 and len(sd['order']) == 14, sd
detail = jrun('deck', '2')
assert detail['shuffle_seed'] == 42 and detail['shuffled_order'] == sd['order'], detail

# Cards / sets / accounts / sessions / local images.
search = jrun('search-cards', 't:instant c:r')
assert search['total'] == 2 and {c['name'] for c in search['cards']} == {'Lightning Bolt', 'Shock'}, search
bolt = jrun('card', 'c-lightning-bolt')
assert bolt['name'] == 'Lightning Bolt' and bolt['remote_fetch'] is False and bolt['image_url'] is None, bolt
sets = jrun('sets')
assert sets['total'] == 9, sets
reg = jrun('register', 'smokeuser', '--password', 'pw')
assert reg['username'] == 'smokeuser' and reg['authenticated'] is True and len(reg['token']) == 64, reg
dup = run('register', 'smokeuser', '--password', 'pw', check=False)
assert dup.returncode == 1 and 'USER_EXISTS' in dup.stderr, dup.stderr
bad_login = run('login', 'smokeuser', '--password', 'wrong', check=False)
assert bad_login.returncode == 1 and 'INVALID_PASS' in bad_login.stderr, bad_login.stderr
login = jrun('login', 'smokeuser', '--password', 'pw')
assert login['token'] == reg['token'] and login['authenticated'] is True, login
me = jrun('me', reg['token'])
assert me['username'] == 'smokeuser', me
udeck = jrun('deck-import', fixture_deck, '--name', 'User Deck', '--user', 'smokeuser')
assert udeck['id'] == 3 and udeck['total_cards'] == 14, udeck
udecks = jrun('decks', '--user', 'smokeuser')
assert udeck['id'] in [d['id'] for d in udecks['decks']], udecks
image = jrun('image-import', fixture_svg, '--name', 'Sol Ring')
assert image['slug'] == 'sol-ring' and image['image_url'] == '/api/images/sol-ring' and image['sha256'] == svg_sha, image
assert image['local_source'] is True and image['remote_fetch'] is False and image['path'] == 'images/sol-ring.svg', image
images = jrun('images')
assert images['total'] == 1 and images['remote_fetch'] is False and images['source_mode'] == 'local-only', images

# Global export/import and provenance.
exported = jrun('export', f'{smoke}/export.json')
assert exported['exported']['rooms'] == 2 and exported['exported']['users'] == 1, exported
assert exported['exported']['decks'] == 3 and exported['exported']['images'] == 1, exported
assert os.path.getsize(f'{smoke}/export.json') > 500
prov = jrun('provenance')
assert prov['imports'] >= 3 and prov['scraping'] == 'disabled', prov
assert prov['embedded_fixtures']['cards']['sha256'] == cards_sha, prov
assert prov['embedded_fixtures']['decks']['sha256'] == decks_sha, prov
assert prov['embedded_fixtures']['sample_deck']['sha256'] == sample_sha, prov
assert prov['embedded_fixtures']['local_card']['sha256'] == svg_sha, prov
assert 'spider312/mtgas' in prov['notice'] and 'not affiliated' in prov['notice'], prov
records = prov['records']
assert any(r.get('source') == 'embedded:fixtures/cards.json' for r in records), records
assert any(r.get('source') == f'file:{fixture_deck}' for r in records), records
assert any(r.get('source') == f'file:{fixture_svg}' for r in records), records
provlog = open(f'{data}/provenance.jsonl').read()
assert cards_sha in provlog and decks_sha in provlog and sample_sha in provlog and svg_sha in provlog

# Import into a fresh data dir via the `import` verb and via global --import/--export.
data2 = f'{smoke}/data2'
r = subprocess.run([binp, '--headless', '--data-dir', data2, 'import', f'{smoke}/export.json'], capture_output=True, text=True)
assert r.returncode == 0, r.stderr
imp = json.loads(r.stdout)
assert imp['imported']['rooms'] == 2 and imp['imported']['users'] == 1 and imp['imported']['decks'] == 3, imp
assert imp['imported']['images'] == 1, imp
r2 = subprocess.run([binp, '--headless', '--data-dir', data2, 'room', 'SMOKE1'], capture_output=True, text=True)
assert r2.returncode == 0, r2.stderr
room2 = json.loads(r2.stdout)
assert room2['seats'][0]['name'] == 'Smoke Host' and len(room2['seats']) == 2, room2
data3 = f'{smoke}/data3'
r3 = subprocess.run([binp, '--headless', '--data-dir', data3, '--import', f'{smoke}/export.json'], capture_output=True, text=True)
assert r3.returncode == 0, r3.stderr
gimp = json.loads(r3.stdout)
assert gimp['imported']['rooms'] == 2 and gimp['imported']['images'] == 1, gimp
r4 = subprocess.run([binp, '--headless', '--data-dir', data3, '--export', f'{smoke}/export3.json'], capture_output=True, text=True)
assert r4.returncode == 0, r4.stderr
gexp = json.loads(r4.stdout)
assert gexp['exported']['rooms'] == 2 and os.path.getsize(f'{smoke}/export3.json') > 500, gexp

# Exit codes + data-dir permissions.
assert run('--bogus-flag', check=False).returncode == 2
set_life_bad = run('set-life', 'SMOKE1', '--seat', '1', '--value', '10000', check=False)
assert set_life_bad.returncode == 1 and 'INVALID_LIFE' in set_life_bad.stderr, set_life_bad.stderr
missing_card = run('card', 'c-missing', check=False)
assert missing_card.returncode == 1 and 'not_found' in missing_card.stderr, missing_card.stderr
assert stat.S_IMODE(os.stat(f'{data}/port.sqlite3').st_mode) == 0o600
assert stat.S_IMODE(os.stat(data).st_mode) == 0o700
print('CLI smoke PASS (health, rooms/life/counters/turn/chat/share/log/reset/reconnect/spectator, self-play tabletop/zones/shuffle, decks/cards/sets, accounts/session, local images, export/import, provenance, exit codes, permissions)')
PY

echo "== HTTP + WebSocket smoke (actual release binary) =="
PORT="$(python3 - <<'PY'
import socket
s = socket.socket(); s.bind(('127.0.0.1', 0)); print(s.getsockname()[1]); s.close()
PY
)"
SERVER_DATA="$SMOKE_DIR/server-data"
"$BIN" --data-dir "$SERVER_DATA" serve --addr "127.0.0.1:$PORT" > "$SMOKE_DIR/server.log" 2>&1 &
SERVER_PID=$!
python3 - "$PORT" "$SMOKE_DIR" "$FIXTURE_DECK" "$FIXTURE_SVG" "$CARDS_SHA" "$DECKS_SHA" "$SAMPLE_DECK_SHA" "$SVG_SHA" <<'PY'
import base64, hashlib, json, os, secrets, socket, struct, sys, time, urllib.error, urllib.parse, urllib.request
port, smoke, fixture_deck, fixture_svg, cards_sha, decks_sha, sample_sha, svg_sha = sys.argv[1:9]
base = f"http://127.0.0.1:{port}"
for _ in range(120):
    try:
        urllib.request.urlopen(base + "/healthz", timeout=1).read(); break
    except Exception:
        time.sleep(0.1)
else:
    raise SystemExit("server did not start")

def req(path, code=200, method="GET", body=None, headers=None, raw=False):
    data = body if isinstance(body, (bytes, type(None))) else json.dumps(body).encode()
    hdrs = {"Content-Type": "application/json"} if body is not None and not isinstance(body, bytes) else {}
    hdrs.update(headers or {})
    r = urllib.request.Request(base + path, data=data, method=method, headers=hdrs)
    try:
        resp = urllib.request.urlopen(r, timeout=8)
        status, payload, ctype = resp.status, resp.read(), resp.headers.get("Content-Type", "")
    except urllib.error.HTTPError as e:
        status, payload, ctype = e.code, e.read(), e.headers.get("Content-Type", "")
    if status != code:
        raise SystemExit(f"{path}: HTTP {status} expected {code}: {payload[:400]!r}")
    if raw:
        return payload, ctype
    return json.loads(payload), ctype

health, _ = req("/healthz")
assert health["status"] == "ok" and health["port"] == "p24-mtg-analysis-suite", health
assert health["runtime"] == "rust-single-binary" and health["ui_assets"] >= 4, health
assert health["cards"] >= 17 and health["decks"] == 1 and health["sets"] == 9 and health["rooms"] == 0, health
assert health["routes"] == 64 and health["source_mode"] == "fixtures-only", health
assert health["fixture_cards_sha256"] == cards_sha and health["fixture_decks_sha256"] == decks_sha, health
assert health["fixture_sample_deck_sha256"] == sample_sha and health["network"] == "disabled", health

prov, _ = req("/provenance")
assert prov["embedded_fixtures"]["cards"]["sha256"] == cards_sha and prov["imports"] == 0, prov
assert "spider312/mtgas" in prov["notice"] and prov["records"], prov
stats, _ = req("/api/stats")
assert stats["object"] == "stats" and stats["decks"] == 1 and stats["cards"] >= 17, stats

# Embedded UI/assets.
ui, ui_ct = req("/", raw=True)
ui_s = ui.decode()
assert "text/html" in ui_ct and "<form" in ui_s and "<label" in ui_s, ui_ct
assert "P24 MTG Analysis Suite local port" in ui_s and "Shared life counter (senseis-top)" in ui_s, ui_s[:300]
assert "Main lobby (mtgnode)" in ui_s and "Deck builder (mtgnode)" in ui_s and "draggable" not in ui_s
assert "/app.js" in ui_s and "/style.css" in ui_s and "viewport" in ui_s
assert "http://" not in ui_s and "https://" not in ui_s
for alias in ["/lobby", "/deck-builder", "/index.php", "/play.php", "/deckbuilder.php", "/ws_server.php"]:
    # /ws_server.php is WebSocket-only, not a GET page; only page aliases are fetched as HTML here.
    if alias == "/ws_server.php":
        continue
    alias_ui, alias_ct = req(alias, raw=True)
    assert alias_ui == ui and "text/html" in alias_ct, alias
js, js_ct = req("/app.js", raw=True)
assert "javascript" in js_ct and b"draggable=\"true\"" in js and b"WebSocket" in js and b"/api/rooms" in js, js_ct
assert b"SET_LIFE_REQUEST" in js and b"INCREMENT_LIFE" in js and b"spectate" in js and b"localStorage" in js
assert b"http://" not in js and b"https://" not in js
css, css_ct = req("/style.css", raw=True)
assert "text/css" in css_ct and b"focus-visible" in css and b"@media (max-width: 720px)" in css
assert b"prefers-reduced-motion" in css and b"min-height: 46px" in css
assert b"http://" not in css and b"https://" not in css
sample_bytes, sample_ct = req("/api/sample-deck", raw=True)
assert sample_bytes == open(fixture_deck, "rb").read(), "sample deck not byte-identical to fixture"
assert "text/plain" in sample_ct

# Rooms: create/join/password/full/action/log/history/share/spectator.
room, _ = req("/api/rooms", method="POST", body={"code":"HTTP1","name":"HTTP Room","kind":"senseis","max_seats":4,"starting_life":30,"user_id":"host","host_name":"Host"})
assert room["code"] == "HTTP1" and room["starting_life"] == 30 and room["share_path"] == "/r/HTTP1", room
assert len(room["seats"]) == 1 and room["seats"][0]["life"] == 30 and room["password_required"] is False, room
join, _ = req("/api/rooms/HTTP1/join", method="POST", body={"user_id":"u2","name":"U2","life":30})
assert join["seat"] == 2 and join["reconnect"] is False, join
assert join["room"]["seats"][1]["name"] == "U2" and join["users"][0]["userId"] == "host", join
act, _ = req("/api/rooms/HTTP1/action", method="POST", body={"type":"INCREMENT_LIFE","seat":2})
assert act["detail"]["life"] == 31 and act["detail"]["delta"] == 1, act
act, _ = req("/api/rooms/HTTP1/action", method="POST", body={"type":"SET_LIFE_REQUEST","roomId":"HTTP1","userId":"u2","life":"27"})
assert act["detail"]["life"] == 27, act
act, _ = req("/api/rooms/HTTP1/action", method="POST", body={"type":"COUNTER","seat":2,"name":"poison","delta":2})
assert act["detail"]["value"] == 2, act
act, _ = req("/api/rooms/HTTP1/action", method="POST", body={"type":"NEXT_TURN"})
assert act["detail"]["turn_seat"] == 2 and act["detail"]["round"] == 1, act
act, _ = req("/api/rooms/HTTP1/action", method="POST", body={"type":"SEAT_UPDATE","seat":1,"name":"HTTP Host","color":"#abcdef"})
assert act["detail"]["name"] == "HTTP Host" and act["detail"]["color"] == "#abcdef", act
act, _ = req("/api/rooms/HTTP1/action", method="POST", body={"type":"CHAT","seat":2,"text":"http hello"})
assert act["detail"]["text"] == "http hello" and act["detail"]["name"] == "U2", act
act, _ = req("/api/rooms/HTTP1/action", method="POST", body={"type":"SET_LIFE_REQUEST","seat":1,"value":10000}, code=400)
assert act["code"] == "INVALID_LIFE", act
err, _ = req("/api/rooms/HTTP1/action", method="POST", body={"type":"NOPE","seat":1}, code=400)
assert err["code"] == "bad_request" and "unknown action" in err["details"], err
share, _ = req("/api/rooms/HTTP1/share")
assert share["share_path"] == "/r/HTTP1" and share["kind"] == "senseis", share
log, _ = req("/api/rooms/HTTP1/log?after=0")
assert log["total"] >= 7 and len(log["entries"]) == log["total"], log
assert any(e["kind"] == "chat" and e["payload"]["text"] == "http hello" for e in log["entries"]), log
log2, _ = req("/api/rooms/HTTP1/log?after=3")
assert all(e["seq"] > 3 for e in log2["entries"]), log2
hist, _ = req("/api/rooms/HTTP1/history")
assert hist["kind"] == "senseis" and hist["chats"] == 1 and hist["total"] == log["total"], hist
spec, _ = req("/api/rooms/HTTP1/join", method="POST", body={"user_id":"spec","name":"Watcher","spectator":True})
assert spec["spectator"] is True and spec["seat"] is None, spec
state_room, _ = req("/api/rooms/HTTP1")
assert len(state_room["seats"]) == 2 and len(state_room["spectators"]) == 1 and state_room["spectators"][0]["user_id"] == "spec", state_room
inc_spec, _ = req("/api/rooms/HTTP1/action", method="POST", body={"type":"INCREMENT_LIFE","user_id":"spec"}, code=404)
assert inc_spec["code"] == "USER_NOT_FOUND", inc_spec
lobby, _ = req("/api/rooms")
entry = next(r for r in lobby["rooms"] if r["roomId"] == "HTTP1")
assert entry["spectatorCount"] == 1 and entry["seatCount"] == 2 and entry["userCount"] == 2, entry
assert any(r["roomId"] == "HTTP1" for r in req("/api/game/get_and_clean")[0]["games"]), "get_and_clean missing room"
shared_ui, shared_ct = req("/r/HTTP1", raw=True)
assert shared_ui == ui and "text/html" in shared_ct
spect_ui, spect_ct = req("/spectate/HTTP1", raw=True)
assert spect_ui == ui and "text/html" in spect_ct
err, _ = req("/r/NOPE", code=404)
assert err["code"] == "ROOM_NOT_FOUND", err

# Password and room capacity.
req("/api/rooms", method="POST", body={"code":"PRIV1","kind":"mtgas","password":"pw","max_seats":2,"starting_life":20,"user_id":"p1"})
err, _ = req("/api/rooms/PRIV1/join", method="POST", body={"user_id":"p2","password":"wrong"}, code=403)
assert err["code"] == "INVALID_PASS", err
priv_join, _ = req("/api/rooms/PRIV1/join", method="POST", body={"user_id":"p2","name":"P2","password":"pw"})
assert priv_join["seat"] == 2, priv_join
err, _ = req("/api/rooms/PRIV1/join", method="POST", body={"user_id":"p3","password":"pw"}, code=409)
assert err["code"] == "ROOM_FULL", err
err, _ = req("/api/rooms/PRIV1/join", method="POST", body={}, code=400)
assert err["code"] == "MISSING_USER_ID", err
err, _ = req("/api/rooms/PRIV1/leave", method="POST", body={}, code=400)
assert err["code"] == "bad_request", err
req("/api/rooms", method="POST", body={"code":"BADKIND","kind":"bogus"}, code=400)

# Self-play debug + mtgnode playground routes and card zones.
dbg, _ = req("/api/rooms", method="POST", body={"code":"DBG1","name":"Debug","kind":"mtgnode","self_play":True,"max_seats":2,"starting_life":20,"user_id":"local"})
assert dbg["self_play"] is True and len(dbg["seats"]) == 2 and dbg["seats"][1]["user_id"] == "local#2", dbg
dbg_ui, dbg_ct = req("/playground/DBG1", raw=True)
assert dbg_ui == ui and "text/html" in dbg_ct
debug_ui, debug_ct = req("/playground/debug", raw=True)
assert debug_ui == ui and "text/html" in debug_ct
req("/api/rooms/DBG1/action", method="POST", body={"type":"LOAD_DECK","seat":1,"deck_id":1,"seed":42})
draw2, _ = req("/api/rooms/DBG1/action", method="POST", body={"type":"DRAW","seat":1,"n":2})
card_name = draw2["detail"]["drawn"][0]
played, _ = req("/api/rooms/DBG1/action", method="POST", body={"type":"PLAY_CARD","seat":1,"card":card_name})
assert played["detail"]["to"] == "battlefield", played
room_dbg, _ = req("/api/rooms/DBG1")
card_id = next(c["id"] for c in room_dbg["seats"][0]["battlefield"] if c["name"] == card_name)
tap, _ = req("/api/rooms/DBG1/action", method="POST", body={"type":"TAP","seat":1,"card_id":card_id})
assert tap["detail"]["tapped"] is True, tap
untap, _ = req("/api/rooms/DBG1/action", method="POST", body={"type":"UNTAP","seat":1,"card_id":card_id})
assert untap["detail"]["tapped"] is False, untap
attack, _ = req("/api/rooms/DBG1/action", method="POST", body={"type":"ATTACK","seat":1,"card_id":card_id,"target":2})
assert attack["detail"]["target"] == 2, attack
move, _ = req("/api/rooms/DBG1/action", method="POST", body={"type":"DRAG_DROP","seat":1,"card_id":card_id,"zone":"graveyard","x":10,"y":20})
assert move["detail"]["to"] == "graveyard" and move["detail"]["from"] == "battlefield", move
req("/api/rooms", method="POST", body={"code":"JOIN2","name":"Join Room","kind":"mtgas","max_seats":3,"starting_life":20,"user_id":"p1","host_name":"P1"})
conn, _ = req("/playground/JOIN2/connect", method="POST", body={"user_id":"p2","name":"P2"})
assert conn["player"] == 2 and conn["kicked"] is False and conn["room_code"] == "JOIN2", conn
msg, _ = req("/playground/JOIN2/message", method="POST", body={"head":"CHAT","body":{"seat":2,"text":"playground hello"}})
assert msg["detail"]["text"] == "playground hello", msg
err, _ = req("/playground/NOPE", code=404)
assert err["code"] == "not_found", err

# Load fixture deck through HTTP action and verify deterministic order.
req("/api/rooms", method="POST", body={"code":"TAB1","kind":"mtgas","max_seats":2,"starting_life":20,"user_id":"t1"})
deck_text = open(fixture_deck).read()
loaded, _ = req("/api/rooms/TAB1/action", method="POST", body={"type":"LOAD_DECK","seat":1,"deck_id":1,"seed":9})
assert loaded["detail"]["count"] >= 10 and loaded["detail"]["order"] == loaded["detail"]["order"], loaded

# Deck builder: parse/import/list/detail/shuffle/delete + accounts/sessions + routes.
parsed, _ = req("/api/deck/parse", method="POST", body={"text": deck_text})
assert parsed["total_cards"] == 14 and parsed["main_count"] == 11 and parsed["sideboard_count"] == 3 and parsed["unresolved"] == [], parsed
parsed_alias, _ = req("/deck/parse", method="POST", body={"text": deck_text})
assert parsed_alias["cards"] == parsed["cards"], parsed_alias
user, _ = req("/user/create?username=httpuser&password=pw")
assert user["username"] == "httpuser" and len(user["token"]) == 64 and user["authenticated"] is True, user
auth, _ = req("/ajax/login/authenticate", method="POST", body={"username":"httpuser","password":"pw"})
assert auth["authenticated"] is True and auth["token"] == user["token"] and auth["user"]["username"] == "httpuser", auth
bad_auth, _ = req("/ajax/login/authenticate", method="POST", body={"username":"httpuser","password":"wrong"})
assert bad_auth["authenticated"] is False and bad_auth["code"] == "INVALID_PASS", bad_auth
missing_auth, _ = req("/ajax/login/authenticate", method="POST", body={})
assert missing_auth["authenticated"] is False and missing_auth["code"] == "MISSING_USER_ID", missing_auth
reg, _ = req("/api/accounts/register", method="POST", body={"username":"httpuser2","password":"pw2"})
assert reg["authenticated"] is True and reg["username"] == "httpuser2", reg
dup, _ = req("/api/accounts/register", method="POST", body={"username":"httpuser2","password":"pw2"}, code=409)
assert dup["code"] == "USER_EXISTS", dup
login, _ = req("/api/accounts/login", method="POST", body={"username":"httpuser2","password":"pw2"})
assert login["token"] == reg["token"], login
me, _ = req("/api/accounts/me", headers={"Authorization": "Bearer " + login["token"]})
assert me["username"] == "httpuser2", me
err, _ = req("/api/accounts/me", headers={"Authorization": "Bearer bad"}, code=403)
assert err["code"] == "INVALID_PASS", err
deck, _ = req("/api/decks", method="POST", body={"name":"HTTP Deck","text":deck_text,"username":"httpuser"})
assert deck["id"] == 2 and deck["name"] == "HTTP Deck" and deck["total_cards"] == 14, deck
assert deck["import"]["total_cards"] == 14 and deck["import"]["unresolved"] == [] and len(deck["import"]["sha256"]) == 64, deck
deck2, _ = req("/api/decks", method="POST", body={"name":"Cards Deck","cards":[{"name":"Lightning Bolt","qty":4},{"name":"Opt","qty":2}],"username":"httpuser"})
assert deck2["id"] == 3 and deck2["total_cards"] == 6, deck2
all_decks, _ = req("/api/decks")
assert all_decks["total"] == 3 and any(d["id"] == 2 for d in all_decks["decks"]), all_decks
udecks, _ = req("/user/httpuser/decks")
assert udecks["total"] == 2 and {d["id"] for d in udecks["decks"]} == {2, 3}, udecks
udetail, _ = req("/deck/2/detail")
assert udetail["name"] == "HTTP Deck" and udetail["total_cards"] == 14, udetail
shuf, _ = req("/api/decks/2/shuffle", method="POST", body={"seed":42})
assert shuf["seed"] == 42 and shuf["count"] == 14 and len(shuf["order"]) == 14, shuf
detail, _ = req("/api/decks/2")
assert detail["shuffle_seed"] == 42 and detail["shuffled_order"] == shuf["order"], detail
deleted, _ = req("/api/decks/3", method="DELETE")
assert deleted["deleted"] == 1, deleted
missing_deck, _ = req("/api/decks/999", code=404)
assert missing_deck["code"] == "USER_NOT_FOUND", missing_deck

# Card catalog routes.
search, _ = req("/api/cards/search?query=" + urllib.parse.quote("t:instant c:r"))
assert search["total"] == 2 and {c["name"] for c in search["cards"]} == {"Lightning Bolt", "Shock"}, search
alias_search, _ = req("/cards/search?query=Goblin")
assert alias_search["total"] >= 2 and {"Goblin Guide", "Krenko, Mob Boss"}.issubset({c["name"] for c in alias_search["cards"]}), alias_search
bad_query, _ = req("/api/cards/search?query=", code=400)
assert bad_query["code"] == "bad_query", bad_query
bad_query2, _ = req("/api/cards/search?query=" + urllib.parse.quote("cmc<abc"), code=400)
assert bad_query2["code"] == "bad_query", bad_query2
card, _ = req("/api/cards/c-lightning-bolt")
assert card["name"] == "Lightning Bolt" and card["remote_fetch"] is False and card["image_url"] is None, card
card_alias, _ = req("/card/c-lightning-bolt")
assert card_alias["name"] == "Lightning Bolt", card_alias
missing_card, _ = req("/card/c-missing", code=404)
assert missing_card["code"] == "not_found", missing_card
batch, _ = req("/cards?cards=" + urllib.parse.quote('["c-lightning-bolt","c-opt"]'), method="POST")
assert batch["total"] == 2 and {c["name"] for c in batch["cards"]} == {"Lightning Bolt", "Opt"}, batch
batch2, _ = req("/cards", method="POST", body={"cards":["c-opt"]})
assert batch2["total"] == 1 and batch2["cards"][0]["name"] == "Opt", batch2
sets, _ = req("/api/sets")
assert sets["total"] == 9 and any(s["code"] == "ELD" for s in sets["sets"]), sets
set_alias, _ = req("/sets")
assert set_alias["total"] == 9, set_alias
set_one, _ = req("/set/ELD")
assert set_one["set"]["code"] == "ELD", set_one
set_cards, _ = req("/set/ELD/cards")
assert set_cards["total"] == 2 and set_cards["set"] == "ELD", set_cards
missing_set, _ = req("/api/set/NOPE", code=404)
assert missing_set["code"] == "not_found", missing_set

# Local card images (no remote fetch).
svg_text = open(fixture_svg).read()
img, _ = req("/api/images", method="POST", body={"name":"Sol Ring","content":svg_text,"filename":"local-card.svg"})
assert img["slug"] == "sol-ring" and img["image_url"] == "/api/images/sol-ring" and img["sha256"] == svg_sha, img
assert img["local_source"] is True and img["remote_fetch"] is False and img["path"] == "images/sol-ring.svg", img
imgs, _ = req("/api/images")
assert imgs["total"] == 1 and imgs["remote_fetch"] is False and imgs["source_mode"] == "local-only", imgs
img_bytes, img_ct = req("/api/images/sol-ring", raw=True)
assert img_bytes == open(fixture_svg, "rb").read() and "image/svg+xml" in img_ct, img_ct
sol, _ = req("/api/cards/c-sol-ring")
assert sol["image_url"] == "/api/images/sol-ring" and sol["image_source"] == "local" and sol["remote_fetch"] is False, sol
missing_img, _ = req("/api/images/Lightning%20Bolt", code=404)
assert missing_img["code"] == "not_found", missing_img
bad_img, _ = req("/api/images", method="POST", body={"name":"X","content":"abc","filename":"x.exe"}, code=400)
assert bad_img["code"] == "bad_request", bad_img

# Export/import/provenance/stats/errors.
exported, _ = req("/api/export")
assert exported["schema"] == "port-p24-mtg-analysis-suite.export.v1", exported
assert len(exported["rooms"]) >= 4 and len(exported["users"]) == 2 and len(exported["decks"]) == 2 and len(exported["images"]) == 1, {k: len(exported[k]) for k in ["rooms","users","decks","images"]}
assert all(s in exported["attribution"] for s in ["mtgas", "mtgnode", "senseis-top", "no copied upstream code"]), exported
imp, _ = req("/api/import", method="POST", body=exported)
assert imp["imported"]["rooms"] == len(exported["rooms"]) and imp["imported"]["users"] == 2, imp
bad_imp, _ = req("/api/import", method="POST", body={"schema":"wrong"}, code=400)
assert bad_imp["code"] == "bad_request", bad_imp
prov2, _ = req("/provenance")
assert prov2["imports"] >= 1 and any(r.get("source") == "api:import" for r in prov2["records"]), prov2
stats2, _ = req("/api/stats")
assert stats2["users"] == 2 and stats2["images"] == 1 and stats2["decks"] >= 2, stats2
err, _ = req("/api/rooms/NOPE", code=404)
assert err["code"] == "ROOM_NOT_FOUND", err
err, _ = req("/api/nope", code=404)
assert err["code"] == "not_found", err
err, _ = req("/api/rooms/HTTP1/action", method="POST", body={"type":"NOPE"}, code=400)
assert err["code"] == "bad_request", err
bad_json = req("/api/rooms", method="POST", body=b"{not-json", headers={"Content-Type":"application/json"}, code=400)
assert bad_json[0]["code"] == "bad_request", bad_json

# --- minimal RFC6455 WebSocket client (stdlib only) ---
class Ws:
    def __init__(self, port):
        self.sock = socket.create_connection(("127.0.0.1", port), timeout=8)
        key = base64.b64encode(os.urandom(16)).decode()
        handshake = (f"GET /ws HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\n"
                     f"Connection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n")
        self.sock.sendall(handshake.encode())
        buf = b""
        while b"\r\n\r\n" not in buf:
            chunk = self.sock.recv(4096)
            if not chunk:
                raise SystemExit("ws handshake closed")
            buf += chunk
        head, rest = buf.split(b"\r\n\r\n", 1)
        if b" 101 " not in head.split(b"\r\n")[0] + b" ":
            raise SystemExit(f"ws handshake failed: {head!r}")
        self.buf = rest
    def _read(self, n):
        while len(self.buf) < n:
            chunk = self.sock.recv(4096)
            if not chunk:
                raise SystemExit("ws closed")
            self.buf += chunk
        out, self.buf = self.buf[:n], self.buf[n:]
        return out
    def send_frame(self, opcode, payload=b""):
        mask = secrets.token_bytes(4)
        header = bytearray([0x80 | opcode])
        ln = len(payload)
        if ln < 126:
            header.append(0x80 | ln)
        elif ln < 65536:
            header.append(0x80 | 126); header += struct.pack("!H", ln)
        else:
            header.append(0x80 | 127); header += struct.pack("!Q", ln)
        header += mask
        masked = bytes(b ^ mask[i % 4] for i, b in enumerate(payload))
        self.sock.sendall(bytes(header) + masked)
    def send_text(self, text):
        self.send_frame(0x1, text.encode())
    def send_json(self, obj):
        self.send_text(json.dumps(obj))
    def recv_text(self):
        while True:
            b1, b2 = self._read(2)
            opcode = b1 & 0x0f
            masked = (b2 & 0x80) != 0
            ln = b2 & 0x7f
            if ln == 126:
                ln = struct.unpack("!H", self._read(2))[0]
            elif ln == 127:
                ln = struct.unpack("!Q", self._read(8))[0]
            mask = self._read(4) if masked else None
            payload = self._read(ln)
            if mask:
                payload = bytes(b ^ mask[i % 4] for i, b in enumerate(payload))
            if opcode == 0x1:
                return payload.decode()
            if opcode == 0x8:
                raise SystemExit("ws closed by server")
            if opcode == 0x9:
                self.send_frame(0xA, payload)
            # ignore pong/continuation
    def recv_json_until(self, mtype, pred=None):
        deadline = time.time() + 8
        seen = []
        while time.time() < deadline:
            msg = json.loads(self.recv_text())
            seen.append(msg)
            if msg.get("type") == mtype and (pred is None or pred(msg)):
                return msg
        raise SystemExit(f"ws timeout waiting for {mtype}; saw {seen}")
    def close(self):
        try:
            self.send_frame(0x8, b"")
        except Exception:
            pass
        self.sock.close()

ws = Ws(int(port))
ws.send_json({"type":"LIST_ROOMS_REQUEST"})
listed = ws.recv_json_until("LIST_ROOMS_SUCCESS")
assert any(r["roomId"] == "HTTP1" for r in listed["rooms"]), listed
ws_room, _ = req("/api/rooms", method="POST", body={"code":"WS1","kind":"senseis","max_seats":4,"starting_life":20,"user_id":"ws_host","host_name":"WS Host"})
ws.send_json({"type":"JOIN_ROOM_REQUEST","roomId":"WS1","userId":"wsuser","name":"WS User"})
joined = ws.recv_json_until("JOIN_ROOM_SUCCESS", lambda m: m.get("roomId") == "WS1")
assert joined["seat"] == 2 and joined["roomId"] == "WS1" and joined["userId"] == "wsuser", joined
assert joined["room"]["seats"][1]["name"] == "WS User", joined
assert joined["users"][0]["userId"] == "ws_host", joined
ws.send_json({"type":"SET_LIFE_REQUEST","roomId":"WS1","userId":"wsuser","life":"33"})
upd = ws.recv_json_until("UPDATE_USERS", lambda m: m.get("roomId") == "WS1" and any(s["seat"] == 2 and s["life"] == 33 for s in m.get("room", {}).get("seats", [])))
assert any(u["userId"] == "wsuser" and u["life"] == 33 for u in upd["users"]), upd
ws.send_json({"type":"INCREMENT_LIFE","roomId":"WS1","seat":1})
upd2 = ws.recv_json_until("UPDATE_USERS", lambda m: m.get("roomId") == "WS1" and any(s["seat"] == 1 and s["life"] == 21 for s in m.get("room", {}).get("seats", [])))
assert upd2["room"]["seats"][0]["life"] == 21, upd2
ws.send_json({"type":"LEAVE_ROOM_REQUEST","roomId":"WS1","userId":"wsuser"})
left = ws.recv_json_until("LEAVE_ROOM_SUCCESS", lambda m: m.get("roomId") == "WS1")
assert left["roomId"] == "WS1", left
ws.send_json({"type":"JOIN_ROOM_REQUEST","roomId":"NOPE","userId":"x"})
werr = ws.recv_json_until("WS_ERROR", lambda m: m.get("error") == "ROOM_NOT_FOUND")
assert werr["cause"] == "JOIN_ROOM_REQUEST", werr
req("/api/rooms", method="POST", body={"code":"WSPRIV","kind":"senseis","password":"pw","max_seats":2,"user_id":"p1"})
ws.send_json({"type":"JOIN_ROOM_REQUEST","roomId":"WSPRIV","userId":"x","password":"wrong"})
werr2 = ws.recv_json_until("WS_ERROR", lambda m: m.get("error") == "INVALID_PASS")
assert werr2["cause"] == "JOIN_ROOM_REQUEST", werr2
ws.send_text("not-json")
werr3 = ws.recv_json_until("WS_ERROR", lambda m: m.get("error") == "UNKNOWN_ERROR")
assert werr3["cause"] == "parse", werr3
ws.close()
print("HTTP+WS smoke PASS (health, UI/assets/aliases, rooms/life/counters/turn/chat/share/log/history/spectator/password/full, self-play/playground, deck builder/accounts, cards/sets, local images, export/import/provenance/stats/errors, WebSocket LIST/JOIN/UPDATE_USERS/LEAVE/WS_ERROR)")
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
python3 - "$PORT2" <<'PY'
import json, sys, time, urllib.request
port = sys.argv[1]
base = f"http://127.0.0.1:{port}"
for _ in range(120):
    try:
        urllib.request.urlopen(base + "/healthz", timeout=1).read(); break
    except Exception:
        time.sleep(0.1)
else:
    raise SystemExit("server did not restart")
def get(path):
    return json.loads(urllib.request.urlopen(base + path, timeout=5).read())
health = get("/healthz")
assert health["rooms"] >= 4 and health["decks"] >= 2 and health["users"] == 2 and health["images"] == 1, health
room = get("/api/rooms/HTTP1")
assert room["seats"][0]["name"] == "HTTP Host" and room["seats"][1]["life"] == 27 and len(room["spectators"]) == 1, room
log = get("/api/rooms/HTTP1/log")
assert any(e["kind"] == "chat" and e["payload"]["text"] == "http hello" for e in log["entries"]), log
wsroom = get("/api/rooms/WS1")
assert wsroom["seats"][0]["life"] == 21, wsroom
images = get("/api/images")
assert images["total"] == 1 and images["images"][0]["sha256"], images
print("HTTP restart persistence PASS")
PY
kill "$SERVER_PID" 2>/dev/null || true
wait "$SERVER_PID" 2>/dev/null || true
SERVER_PID=""

echo "== mutation battery =="
bash "$ROOT/scripts/mutate-p24-mtg-analysis-suite.sh"

echo "P24 gate: PASS"
