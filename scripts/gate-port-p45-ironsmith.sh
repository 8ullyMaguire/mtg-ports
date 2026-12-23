#!/usr/bin/env bash
# Gate for P45 ironsmith: parity validation, blocked-row absence checks,
# fixture hashes, unit tests, release + wasm builds, CLI/HTTP/UI smoke walk and
# the mutation battery.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

python3 - <<'PY'
import csv, re, sys
from pathlib import Path
p = Path('parity/P45-ironsmith.csv')
rows = list(csv.DictReader(p.open(newline='')))
required = ['id','upstream','surface','behavior','test','status','evidence']
if not rows:
    sys.exit('empty parity file')
if list(rows[0].keys()) != required:
    sys.exit(f'bad columns: {list(rows[0].keys())}')
allowed = {'pass','blocked','out-of-scope'}
ids = set()
for r in rows:
    if None in r or None in r.values():
        sys.exit(f'extra/missing columns in {r.get("id")}: {r}')
    for k in required:
        if not (r.get(k) or '').strip():
            sys.exit(f'empty {k} in {r.get("id")}')
    if r['status'] not in allowed:
        sys.exit(f'bad status in {r["id"]}: {r["status"]}')
    if 'todo' in [v.strip().lower() for v in r.values()]:
        sys.exit(f'todo row remains: {r["id"]}')
    if r['id'] in ids:
        sys.exit(f'duplicate id: {r["id"]}')
    ids.add(r['id'])
    if r['status'] == 'blocked' and not r['evidence'].startswith('grep'):
        sys.exit(f'blocked row {r["id"]} evidence must start with a measured grep')
inventory_ids = {f'P45-{i:02d}' for i in range(1, 38)}
if not inventory_ids.issubset(ids):
    sys.exit(f'missing inventory rows: {sorted(inventory_ids - ids)}')
if len(rows) != 37:
    sys.exit(f'expected 37 P45 rows, got {len(rows)}')
counts = {s: sum(r['status'] == s for r in rows) for s in ['pass','blocked','out-of-scope']}
print(f"parity rows: {len(rows)}; pass={counts['pass']} blocked={counts['blocked']} out={counts['out-of-scope']}")

crate = Path('crates/port-p45-ironsmith')
sources = list((crate / 'src').glob('*.rs')) + list((crate / 'assets').glob('*'))
bootstrapping = []
for f in sources:
    if f.is_file():
        bootstrapping.append((str(f), f.read_text(errors='ignore')))
blocked_patterns = {
    'P45-11 drag/alternative costs': r'dragstart|adventure|alternative_cost',
    'P45-25 webrtc/lan discovery': r'webrtc|datachannel|mdns|lan_discovery',
    'P45-30 zkp/mental poker': r'zkp|mental_poker|mental-poker|zero.knowledge',
}
for label, pat in blocked_patterns.items():
    rx = re.compile(pat, re.IGNORECASE)
    hits = [(f, rx.findall(text)) for f, text in bootstrapping if rx.search(text)]
    if hits:
        sys.exit(f'blocked row {label} is contradicted: {hits[:3]}')
print(f'blocked-row absence greps: {len(blocked_patterns)} patterns, 0 matches')

if (crate / 'build.rs').exists() or (crate / 'package.json').exists() or (crate / 'node_modules').exists():
    sys.exit('unexpected runtime/build helper inside the crate')
for f, text in bootstrapping:
    if re.search(r'Command::new\(\s*"(node|npm|npx|java|python3?|php|ruby)"', text):
        sys.exit(f'runtime child process found in {f}')
print('runtime absence: single Rust binary, wasm32 lib, no Node/JVM/Python/PHP/Ruby runner')
PY

echo "fixture hashes:"
sha256sum crates/port-p45-ironsmith/fixtures/*.json \
  crates/port-p45-ironsmith/assets/* \
  crates/port-p45-ironsmith/migrations/*.sql \
  crates/port-p45-ironsmith/src/lib.rs \
  crates/port-p45-ironsmith/src/engine.rs \
  crates/port-p45-ironsmith/src/main.rs

echo "unit tests:"
TEST_OUT="$(cargo test -p port-p45-ironsmith --quiet 2>&1)"
echo "$TEST_OUT" | grep -E "test result:" | head -4
echo "$TEST_OUT" | grep -q "29 passed"

echo "release build:"
cargo build --release -p port-p45-ironsmith
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p45-ironsmith"
test -x "$BIN"

echo "wasm32 build:"
cargo build -p port-p45-ironsmith --lib --target wasm32-unknown-unknown --release
WASM="$TARGET_DIR/wasm32-unknown-unknown/release/port_p45_ironsmith.wasm"
test -f "$WASM"
python3 - "$WASM" <<'PY'
import sys
b = open(sys.argv[1], 'rb').read()
assert b[:4] == b'\x00asm', 'not a wasm module'
def uleb(b, i):
    r = 0; s = 0
    while True:
        x = b[i]; i += 1; r |= (x & 0x7f) << s; s += 7
        if not x & 0x80:
            return r, i
i = 8
exports = []
while i < len(b):
    sec = b[i]; i += 1
    size, i = uleb(b, i)
    end = i + size
    if sec == 7:
        cnt, j = uleb(b, i)
        for _ in range(cnt):
            ln, j = uleb(b, j)
            name = b[j:j+ln].decode(); j += ln
            kind = b[j]; j += 1
            idx, j = uleb(b, j)
            exports.append((name, kind))
    i = end
names = {n for n, _ in exports}
need = {'memory', 'p45_alloc', 'p45_free', 'p45_call', 'p45_last_len'}
missing = need - names
assert not missing, f'missing wasm exports: {sorted(missing)}'
print(f'wasm exports verified: {len(b)} bytes; {sorted(need)}')
PY

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p45-smoke.XXXXXX")"
cleanup() { rm -rf "$SMOKE_DIR"; }
trap cleanup EXIT

echo "smoke walk:"
python3 - "$BIN" "$SMOKE_DIR" "$ROOT" <<'PY'
import json, os, re, subprocess, sys, time, urllib.error, urllib.request

BIN, SMOKE, ROOT = sys.argv[1], sys.argv[2], os.path.abspath(sys.argv[3])
crate = os.path.join(ROOT, 'crates', 'port-p45-ironsmith')
cli_data = os.path.join(SMOKE, 'cli_data')
os.makedirs(cli_data, exist_ok=True)

def run(args, expect=0):
    proc = subprocess.run([BIN, '--data-dir', cli_data] + args, capture_output=True, text=True)
    assert proc.returncode == expect, f'CLI {args} rc={proc.returncode} stderr={proc.stderr[-400:]}'
    return proc.stdout, proc.stderr

out, _ = run(['cards', '--query', 'ember'])
assert json.loads(out)['count'] == 2
out, _ = run(['card', 'Ember Altar'])
assert json.loads(out)['name'] == 'Ember Altar'
out, _ = run(['compile', '--oracle', 'Flying, Trample'])
assert [a['keyword'] for a in json.loads(out)['abilities']] == ['flying', 'trample']
_, err = run(['card', 'Nonexistent'], expect=1)
assert 'not_found' in err
out, _ = run(['new-game', '--seed', '45', '--players', 'Alice,Bob'])
ng = json.loads(out)
assert ng['phase'] == 'precombat_main' and ng['state_hash']
deck = ('Deck\n'
        '4 Bear Cub\n4 Bolt of Lightning\n4 Spark\n4 Healing Touch\n4 Growth\n4 Fatal Strike\n'
        '4 Cancel Spell\n4 Raise Banner\n4 Tireless Growth\n4 Watchful Owl\n4 Thought Seer\n'
        '4 Sentinel of Growth\n4 Silver Knight\n4 Dawn Scribe\n4 Kindly Hermit\n4 Forge Mountain\n')
deck_path = os.path.join(SMOKE, 'deck.txt')
open(deck_path, 'w').write(deck)
out, _ = run(['deck-parse', '--file', deck_path])
assert json.loads(out)['total'] == 64
out, _ = run(['legality', '--file', deck_path, '--format', 'standard'])
rep = json.loads(out)
assert rep['legal'] is False and any(i['kind'] == 'not_legal' for i in rep['issues'])  # Bolt of Lightning is not Standard-legal
out, _ = run(['legality', '--file', deck_path, '--format', 'modern'])
assert json.loads(out)['legal'] is True
out, _ = run(['puzzles'])
assert json.loads(out)['count'] == 2
pid = json.loads(out)['puzzles'][0]['id']
out, _ = run(['puzzle-link', pid])
assert json.loads(out)['link'].startswith('ironsmith://puzzle/')
out, _ = run(['puzzle-load', pid])
assert json.loads(out)['id']
out, _ = run(['wasm', 'version'])
assert json.loads(out)['port'] == 'p45-ironsmith'
_, err = run(['wasm', 'nope_op'], expect=1)
assert 'wasm op failed' in err
out, _ = run(['help-legacy'])
assert len(json.loads(out)['shortcuts']) == 14
out, _ = run(['--export', os.path.join(SMOKE, 'state.json')])
assert json.loads(out)['games'] >= 1
out, _ = run(['--import', os.path.join(SMOKE, 'state.json')])
assert json.loads(out)['imported'] is True

assets = {n: open(os.path.join(crate, 'assets', n)).read() for n in ['index.html', 'style.css', 'app.js']}
assert 'aria-live' in assets['index.html'] and 'role="status"' in assets['index.html']
assert 'Ironsmith P45' in assets['index.html']
assert 'prefers-reduced-motion' in assets['style.css'] and 'focus-visible' in assets['style.css']
assert 'data-theme' in assets['style.css'] and 'data-animations' in assets['style.css']
assert 'color: #e8eef4' in assets['style.css'] and '--accent: #1f5fa8' in assets['style.css']
assert 'keydown' in assets['app.js'] and 'fetch(' in assets['app.js'] and 'applySettings' in assets['app.js']
assert 'menuDialog' in assets['index.html'] and 'role="tab"' in assets['index.html']
assert 'endTurnButton' in assets['index.html'] and 'cardPreview' in assets['index.html'] and 'phaseExplain' in assets['index.html']
assert '.game-card' in assets['style.css'] and '.seat-hud' in assets['style.css'] and '.zone-pile' in assets['style.css']
assert 'buildCardEl' in assets['app.js'] and 'buildHandBacks' in assets['app.js'] and 'showPreview' in assets['app.js']
assert 'onEndTurn' in assets['app.js'] and 'cycleStop' in assets['app.js'] and 'showZone' in assets['app.js']
for name, text in assets.items():
    assert not re.search(r'https?://', text), f'external URL in {name}'

http_data = os.path.join(SMOKE, 'http_data')
os.makedirs(http_data, exist_ok=True)
import socket
sock = socket.socket(); sock.bind(('127.0.0.1', 0)); port = sock.getsockname()[1]; sock.close()
server = subprocess.Popen([BIN, '--data-dir', http_data, 'serve', '--addr', f'127.0.0.1:{port}'],
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE)

def http(method, path, body=None, expect=200):
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(f'http://127.0.0.1:{port}{path}', data=data, method=method)
    if data is not None:
        req.add_header('Content-Type', 'application/json')
    try:
        with urllib.request.urlopen(req, timeout=5) as resp:
            raw = resp.read().decode()
            status = resp.status
    except urllib.error.HTTPError as e:
        raw = e.read().decode(); status = e.code
    assert status == expect, f'{method} {path} -> {status} (wanted {expect}): {raw[:300]}'
    try:
        return json.loads(raw)
    except Exception:
        return raw

try:
    health = None
    for _ in range(80):
        try:
            health = http('GET', '/healthz')
            break
        except Exception:
            time.sleep(0.1)
    assert health and health['status'] == 'ok' and health['port'] == 'p45-ironsmith'
    assert health['routes'] == 45 and health['cards'] == 36 and health['ui_assets'] == 3
    assert health['wasm_exports'] == ['p45_alloc', 'p45_free', 'p45_call', 'p45_last_len']
    assert health['disconnect_grace_seconds'] == 60 and 'ironsmith' in health['attribution']
    assert health['max_players'] == 4 and health['shared_ui_assets'] >= 1

    root = http('GET', '/')
    assert 'Ironsmith P45' in root and 'aria-live' in root
    assert 'prefers-reduced-motion' in http('GET', '/assets/style.css')
    assert 'applySettings' in http('GET', '/assets/app.js')
    js = http('GET', '/assets/app.js')
    css = http('GET', '/assets/style.css')
    assert 'target-arrow' in js and 'targetOverlay' in js and 'auto_pass' in js and 'goldfish' in js
    assert '#targetOverlay line' in css and '.targetable' in css and 'targetOverlay' in css
    assert 'playingAs' in root and 'goldfish' in root and 'autoPassToggle' in root
    http('GET', '/assets/missing.css', expect=404)
    http('GET', '/api/nope', expect=404)

    status = http('GET', '/api/status')
    assert status['counts']['cards'] == 36 and len(status['formats']) == 7

    cards = http('GET', '/api/cards')
    assert cards['count'] == 36
    assert http('GET', '/api/cards/Ember%20Altar')['name'] == 'Ember Altar'
    http('GET', '/api/cards/Nope', expect=404)
    assert len(http('GET', '/api/cards?q=ember')['cards']) == 2
    assert http('GET', '/api/cards?format=pauper')['count'] > 0

    comp = http('POST', '/api/compile', {'oracle_text': 'Flying, Trample'})
    assert [a['keyword'] for a in comp['abilities']] == ['flying', 'trample']
    bad = http('POST', '/api/compile', {'oracle_text': 'Bogus'}, expect=400)
    assert bad['error'] == 'bad_oracle'
    http('POST', '/api/compile', {'card': 'Nope'}, expect=404)
    custom = http('POST', '/api/cards/custom', {'name': 'W', 'mana_cost': '{W}', 'types': ['Instant'], 'oracle_text': 'Gain 3 life.'})
    assert custom['compiled'] is True and custom['card']['name'] == 'W'
    bad_card = http('POST', '/api/cards/custom', {'name': 'X', 'mana_cost': '{Q}', 'types': ['Instant'], 'oracle_text': 'Gain 3 life.'}, expect=400)
    assert bad_card['error'] == 'bad_cost'

    assert http('GET', '/api/decks/catalogue')['count'] == 6
    assert http('GET', '/api/decks/catalogue?format=modern')['count'] >= 1
    assert http('GET', '/api/decks/catalogue?featured=true')['count'] >= 1
    parsed = http('POST', '/api/decks/parse', {'text': deck})
    assert parsed['total'] == 64 and len(parsed['deck']['deck']) == 16
    leg = http('POST', '/api/decks/legality', {'text': deck, 'format': 'modern'})
    assert leg['report']['legal'] is True
    leg_bad = http('POST', '/api/decks/legality', {'text': 'Deck\n5 Bear Cub\n', 'format': 'standard'})
    assert leg_bad['report']['legal'] is False
    kinds = {i['kind'] for i in leg_bad['report']['issues']}
    assert 'too_many_copies' in kinds and 'deck_size' in kinds
    http('POST', '/api/decks/parse', {'text': '4 Bear Cub (ZZZ) 999'}, expect=400)
    unk = http('POST', '/api/decks/legality', {'text': 'Deck\n60 Made Up Card\n', 'format': 'standard'})
    assert any(i['kind'] == 'unknown_card' for i in unk['report']['issues'])

    puz = http('GET', '/api/puzzles')
    assert puz['count'] == 2
    pid = puz['puzzles'][0]['id']
    assert http('GET', f'/api/puzzles/{pid}')['id'] == pid
    http('GET', '/api/puzzles/nope', expect=404)
    loaded = http('POST', f'/api/puzzles/{pid}/load', {})
    assert loaded['players'] and loaded['battlefield']
    share = http('POST', '/api/puzzles/share', {'id': pid})
    assert share['link'].startswith('ironsmith://puzzle/')
    back = http('POST', '/api/puzzles/shared', {'link': share['link']})
    assert back['puzzle']['id'] == pid
    http('POST', '/api/puzzles/shared', {'link': 'ironsmith://lobby/L1'}, expect=400)

    created = http('POST', '/api/games', {'seed': 45, 'players': ['Alice', 'Bob']})
    gid = created['game']['id']
    g = http('GET', f'/api/games/{gid}')
    assert g['game']['phase'] == 'precombat_main' and any(a['type'] == 'pass_priority' for a in g['legal'])
    hand = g['game']['players'][0]['hand']
    land = next((cid for cid in hand if g['game']['cards'][str(cid)]['def_name'].startswith('Forge')), None)
    assert land is not None, 'opening hand should contain an authored basic land'
    acted = http('POST', f'/api/games/{gid}/action', {'action': {'type': 'play_land', 'player': 0, 'card': land}})
    assert acted['game']['players'][0]['land_played'] is True
    assert len(acted['game']['battlefield']) == 1
    prio = acted['game']['priority']
    r1 = http('POST', f'/api/games/{gid}/action', {'action': {'type': 'pass_priority', 'player': prio}})
    assert r1['game']['phase'] == 'precombat_main' and r1['game']['priority'] == 1
    r2 = http('POST', f'/api/games/{gid}/action', {'action': {'type': 'pass_priority', 'player': 1}})
    assert r2['game']['phase'] == 'begin_combat'
    resync = http('GET', f'/api/games/{gid}/resync')
    assert resync['replay_verified'] is True and resync['state_hash'] == resync['replay_hash']
    perm_id = r2['game']['battlefield'][0]['id']
    layer = http('GET', f'/api/games/{gid}/layers/{perm_id}')
    assert 'final' in layer and 'layer_7a_base' in layer
    bad_action = http('POST', f'/api/games/{gid}/action', {'action': {'type': 'pass_priority', 'player': 9}}, expect=400)
    assert bad_action['error']
    http('GET', '/api/games/nope', expect=404)

    tab = http('POST', '/api/games', {'board': {
        'seed': 45, 'active': 0, 'turn': 1, 'phase': 'precombat_main',
        'players': [
            {'name': 'A', 'life': 20, 'battlefield': [{'name': 'Forge Plains'}, {'name': 'Forge Island'}, {'name': 'Forge Mountain'}, {'name': 'Forge Forest'}]},
            {'name': 'B', 'life': 20}
        ]}})
    bid = tab['game']['id']
    plan = http('POST', f'/api/games/{bid}/mana-plan', {
        'player': 0, 'cost': '{2}{R}', 'require': ['G'], 'exclude': ['U'], 'prefer': ['G'], 'execute': True})
    assert plan['plan']['ok'] is True and len(plan['plan']['taps']) == 3 and plan['executed'] is True
    assert all(t['color'] != 'U' for t in plan['plan']['taps'])
    undo = http('POST', f'/api/games/{bid}/mana-undo', {})
    assert undo['tapped'] == 0 and undo['pool_total'] == 0
    bad_plan = http('POST', f'/api/games/{bid}/mana-plan', {'player': 0, 'cost': '{W}{W}{W}'})
    assert bad_plan['plan']['ok'] is False and bad_plan['plan']['replan'] is True
    clock = http('POST', f'/api/games/{bid}/clock', {'base_ms': 1000, 'active': 0, 'elapsed_ms': 1500})
    cert = clock['certificate']
    assert cert is not None and cert['loser'] == 0 and len(cert['sha256']) == 64
    over = http('GET', f'/api/games/{bid}')
    assert over['game']['game_over']['winner'] == 1

    apgame = http('POST', '/api/games', {'board': {
        'seed': 45, 'active': 0, 'turn': 1, 'phase': 'precombat_main',
        'players': [
            {'name': 'A', 'life': 20, 'hand': [], 'library': []},
            {'name': 'B', 'life': 20, 'hand': [], 'library': []}
        ]}})
    apid = apgame['game']['id']
    ap_hold = http('POST', f'/api/games/{apid}/auto-pass', {'hold_priority': True})
    assert ap_hold['game']['phase'] == 'precombat_main' and ap_hold['events'][0].startswith('hold priority')
    ap_run = http('POST', f'/api/games/{apid}/auto-pass', {'hold_priority': False})
    assert ap_run['game']['phase'] == 'declare_attackers' and len(ap_run['events']) >= 4

    gf = http('POST', '/api/games', {'seed': 45, 'players': ['Solo', 'Bot'], 'goldfish': True})
    assert gf['game']['goldfish'] is True
    gfig = gf['game']['id']
    gfp = http('POST', f'/api/games/{gfig}/action', {'action': {'type': 'pass_priority', 'player': 0}})
    assert gfp['game']['phase'] == 'begin_combat' and gfp['game']['priority'] == 0

    tg = http('POST', '/api/games', {'board': {
        'seed': 45, 'active': 0, 'turn': 1, 'phase': 'precombat_main',
        'custom_cards': [{'name': 'Twin Spark', 'mana_cost': '{2}', 'types': ['Instant'],
                          'oracle_text': 'Deal 1 damage to any target. Deal 1 damage to any target.'},
                         {'name': 'Muster', 'mana_cost': '{1}', 'types': ['Instant'], 'oracle_text': 'Choose a creature.'}],
        'players': [
            {'name': 'A', 'life': 20, 'hand': ['Twin Spark'], 'battlefield': [{'name': 'Forge Mountain'}, {'name': 'Forge Mountain'}]},
            {'name': 'B', 'life': 20, 'battlefield': [{'name': 'Bear Cub'}]}
        ]}})
    tgid = tg['game']['id']
    tgl = http('GET', f'/api/games/{tgid}')['legal']
    cast = next(a for a in tgl if a['type'] == 'cast_spell')
    assert len(cast['targets']) == 2 and len(cast['target_options']) == 2
    assert any(o['kind'] == 'player' for o in cast['target_options'][0])
    bear_id = next(p['id'] for p in tg['game']['battlefield'] if p['def_name'] == 'Bear Cub')
    http('POST', f'/api/games/{tgid}/action', {'action': {
        'type': 'cast_spell', 'player': 0, 'card': cast['card'],
        'targets': [{'kind': 'player', 'player': 1}, {'kind': 'permanent', 'id': bear_id}]}})
    http('POST', f'/api/games/{tgid}/action', {'action': {'type': 'pass_priority', 'player': 0}})
    tgdone = http('POST', f'/api/games/{tgid}/action', {'action': {'type': 'pass_priority', 'player': 1}})
    assert tgdone['game']['players'][1]['life'] == 19
    assert next(p for p in tgdone['game']['battlefield'] if p['id'] == bear_id)['damage'] == 1

    obj = http('POST', '/api/games', {'board': {
        'seed': 45, 'active': 0, 'turn': 1, 'phase': 'precombat_main',
        'custom_cards': [{'name': 'Muster', 'mana_cost': '{1}', 'types': ['Instant'], 'oracle_text': 'Choose a creature.'}],
        'players': [
            {'name': 'A', 'life': 20, 'hand': ['Muster'], 'battlefield': [{'name': 'Forge Mountain'}]},
            {'name': 'B', 'life': 20, 'battlefield': [{'name': 'Bear Cub'}]}
        ]}})
    oid = obj['game']['id']
    oc = next(a for a in http('GET', f'/api/games/{oid}')['legal'] if a['type'] == 'cast_spell')
    http('POST', f'/api/games/{oid}/action', {'action': {'type': 'cast_spell', 'player': 0, 'card': oc['card'], 'targets': []}})
    http('POST', f'/api/games/{oid}/action', {'action': {'type': 'pass_priority', 'player': 0}})
    http('POST', f'/api/games/{oid}/action', {'action': {'type': 'pass_priority', 'player': 1}})
    ostate = http('GET', f'/api/games/{oid}')
    assert ostate['game']['pending_decision']['kind']['kind'] == 'objects' and ostate['game']['pending_decision']['options']
    olabel = ostate['game']['pending_decision']['options'][0]
    och = http('POST', f'/api/games/{oid}/action', {'action': {'type': 'choose_decision', 'player': 0, 'choice': [olabel]}})
    assert och['game']['chosen_objects'] and 'Chooses' in och['events'][0]

    wv = http('POST', '/api/wasm/call', {'op': 'version'})
    assert wv['port'] == 'p45-ironsmith'
    wc = http('POST', '/api/wasm/call', {'op': 'compile_oracle', 'payload': {'oracle_text': 'Flying'}})
    assert wc['abilities'][0]['kind'] == 'keyword'
    http('POST', '/api/wasm/call', {'op': 'nope_op'}, expect=400)
    wasm_info = http('GET', '/api/wasm')
    assert 'verify' in wasm_info['ops'] and 'wasm32-unknown-unknown' in wasm_info['target']

    help_json = http('GET', '/api/help')
    assert len(help_json['shortcuts']) == 14 and len(help_json['phases']) == 12
    assert http('GET', '/api/settings')['keys'] == ['player_name', 'theme', 'animations', 'card_scale', 'preferred_format', 'relay_mode', 'auto_pass', 'hold_priority']
    assert http('POST', '/api/settings/set', {'key': 'theme', 'value': 'light'})['updated'] is True
    assert http('GET', '/api/settings')['settings']['theme'] == 'light'
    http('POST', '/api/settings/set', {'key': 'bogus', 'value': 1}, expect=400)

    lobby = http('POST', '/api/lobbies', {'host': 'Alice', 'format': 'modern', 'public': True, 'hide_ip': True})
    code = lobby['lobby']['code']
    assert code == 'L0001' and lobby['invite'].startswith('ironsmith://lobby/L0001')
    assert http('GET', '/api/lobbies?format=modern')['count'] == 1
    assert http('GET', '/api/lobbies?format=legacy')['count'] == 0
    assert http('POST', f'/api/lobbies/{code}/join', {'name': 'Bob'})['lobby']['players'][1]['name'] == 'Bob'
    started_early = http('POST', f'/api/lobbies/{code}/start', {'name': 'Alice'}, expect=400)
    assert started_early['error']
    http('POST', f'/api/lobbies/{code}/ready', {'name': 'Alice', 'ready': True})
    http('POST', f'/api/lobbies/{code}/ready', {'name': 'Bob', 'ready': True})
    assert http('POST', f'/api/lobbies/{code}/start', {'name': 'Alice'})['lobby']['state'] == 'started'
    assert http('POST', f'/api/lobbies/{code}/chat', {'name': 'Bob', 'text': 'gl hf'})['message']['sender'] == 'Bob'
    http('POST', f'/api/lobbies/{code}/chat', {'name': 'Eve', 'text': 'hi'}, expect=404)
    disc = http('POST', f'/api/lobbies/{code}/disconnect', {'name': 'Bob', 'at': 1000000})
    assert disc['lobby']['paused'] is True
    ident = disc['lobby']['players'][1]['identity']
    rec = http('POST', f'/api/lobbies/{code}/reconnect', {'identity': ident})
    assert rec['lobby']['paused'] is False
    http('POST', f'/api/lobbies/{code}/reconnect', {'identity': 'bogus'}, expect=404)
    paused = http('POST', f'/api/lobbies/{code}/pause', {'name': 'Alice', 'paused': True})
    assert paused['lobby']['paused'] is True
    http('POST', f'/api/lobbies/{code}/pause', {'name': 'Bob', 'paused': True}, expect=400)
    http('POST', f'/api/lobbies/{code}/pause', {'name': 'Alice', 'paused': False})
    relay = http('POST', f'/api/lobbies/{code}/relay', {'name': 'Alice', 'payload': {'type': 'move', 'card': 12}})
    assert relay['message']['seq'] == 1
    wire = json.dumps(relay['message'])
    assert '127.0.0.1' not in wire and '192.168.' not in wire and 'card' in wire
    polled = http('GET', f'/api/lobbies/{code}/relay?since=0')
    assert polled['count'] == 1 and polled['messages'][0]['from'] == 'Alice'
    http('POST', f'/api/lobbies/{code}/relay', {'name': 'Eve', 'payload': {}}, expect=404)
    disc2 = http('POST', f'/api/lobbies/{code}/disconnect', {'name': 'Bob', 'at': 2000000})
    tick_before = http('POST', f'/api/lobbies/{code}/tick', {'now': 2059999})
    assert tick_before['forfeited'] == []
    tick_after = http('POST', f'/api/lobbies/{code}/tick', {'now': 2060000})
    assert tick_after['forfeited'] == ['Bob'] and tick_after['lobby']['state'] == 'finished'
    full = http('POST', '/api/lobbies', {'host': 'H2', 'format': 'standard'})
    c2 = full['lobby']['code']
    for extra in ['Bob', 'Carol', 'Dave']:
        assert http('POST', f'/api/lobbies/{c2}/join', {'name': extra})['lobby']['players'][-1]['name'] == extra
    fifth = http('POST', f'/api/lobbies/{c2}/join', {'name': 'Eve'}, expect=409)
    assert fifth['error'] == 'lobby_full'
    http('POST', f'/api/lobbies/{code}/join', {'name': 'Carol'}, expect=400)
    rematch = http('POST', f'/api/lobbies/{code}/rematch', {'name': 'Alice'})
    assert rematch['lobby']['rematch_count'] == 1
    http('GET', '/api/lobbies/NOPE', expect=404)

    ex = http('GET', '/api/export')
    assert ex['schema'] == 'p45-state-v1' and ex['count'] >= 3 and len(ex['sha256']) == 64
    imp = http('POST', '/api/import', ex)
    assert imp['imported'] is True and imp['games'] >= 3
    final = http('GET', '/healthz')
    assert final['status'] == 'ok' and final['persisted_games'] >= 3
finally:
    server.terminate()
    try:
        server.wait(timeout=5)
    except subprocess.TimeoutExpired:
        server.kill()
    server.wait()

print('smoke walk: CLI + HTTP + UI + wasm + provenance PASSED')
PY

echo "mutation battery:"
bash scripts/mutate-p45-ironsmith.sh

echo "PASS"
