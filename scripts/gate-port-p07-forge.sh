#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P07-forge.csv')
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
if len(rows) != 21:
    sys.exit(f'expected 21 P07 rows, got {len(rows)}')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out={sum(r["status"]=="out-of-scope" for r in rows)}')
PY
cargo test -p port-p07-forge --quiet
cargo build --release -p port-p07-forge
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p07-forge"
SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p07-smoke.XXXXXX")"
cleanup() { rm -rf "$SMOKE_DIR"; }
trap cleanup EXIT
PORT="$(python3 - <<'PY'
import socket
s=socket.socket(); s.bind(('127.0.0.1',0)); print(s.getsockname()[1]); s.close()
PY
)"
python3 - "$BIN" "$PORT" "$SMOKE_DIR" <<'PY'
import base64, json, os, socket, struct, subprocess, sys, time, urllib.error, urllib.request
bin_path, port, smoke = sys.argv[1], sys.argv[2], sys.argv[3]
data = os.path.join(smoke, 'data')

def cli_at(data_dir, *args, expect=0):
    cmd = [bin_path, '--headless', '--data-dir', data_dir, *args]
    proc = subprocess.run(cmd, capture_output=True, text=True)
    if proc.returncode != expect:
        raise SystemExit(f'CLI failed {cmd}: rc={proc.returncode} stdout={proc.stdout!r} stderr={proc.stderr!r}')
    return json.loads(proc.stdout) if proc.stdout.strip() else None

def cli(*args, expect=0):
    return cli_at(data, *args, expect=expect)

version = subprocess.run([bin_path, '--version'], capture_output=True, text=True, check=True, env={'PATH': ''}).stdout
assert 'port-p07-forge' in version and '0.1.0' in version, version
clean_env = {'PATH': '', 'HOME': smoke}
clean_run = subprocess.run([bin_path, '--headless', '--data-dir', os.path.join(smoke, 'clean-data'), 'duel-list'],
                           capture_output=True, text=True, check=True, env=clean_env)
assert json.loads(clean_run.stdout)['count'] == 3

cards = cli('cards', 'list', '--q', 'Bolt')
assert cards['total_cards'] >= 1 and any(c['name'] == 'Lightning Bolt' for c in cards['cards']), cards
bolt = cli('cards', 'get', 'Lightning Bolt')
assert bolt['id'] == 'fx-017' and bolt['name'] == 'Lightning Bolt' and bolt['mana_cost'] == '{R}', bolt
assert cli('cards', 'list', '--color', 'R', '--type', 'Creature')['total_cards'] >= 3

shop = cli('shop', 'list')
assert shop['gold'] == 100 and len(shop['boosters']) == 3, shop
bought = cli('shop', 'buy', 'starter')
assert bought['gold'] == 75 and bought['owned'] == 1, bought
opened = cli('shop', 'open', 'starter')
assert opened['cards_added'] == 5 and opened['owned'] == 0, opened
assert any(a['id'] == 'pack_rat' for a in opened['achievements_unlocked']), opened

puz = cli('puzzle', 'show', 'pz-bolt')
assert puz['solved'] is False
checked = cli('puzzle', 'check', 'pz-bolt', '--actions', json.dumps(puz['solution_actions']))
assert checked['solved'] is True and checked['objective_met'] is True and checked['reward_gold'] == 20, checked

assert cli('tutorial', 'start', 'tut-1')['progress']['step'] == 0
cli('tutorial', 'step', 'tut-1', '--action', json.dumps({'op': 'play_land', 'card': 'Forest'}))
cli('tutorial', 'step', 'tut-1', '--action', json.dumps({'op': 'cast', 'card': 'Grizzly Bears'}))
tut_done = cli('tutorial', 'step', 'tut-1', '--action', json.dumps({'op': 'combat'}))
assert tut_done['completed'] is True and tut_done['reward_gold'] == 15, tut_done

duel = cli('duel', 'bolt_kill', '--seed', '1')
assert duel['winner'] == 0 and duel['expected_match'] is True, duel
duel_id = duel['duel_id']
assert cli('duel-list')['count'] == 3

quest1 = cli('quest', 'complete-event', 'event-1-1', '--result', 'win')
assert quest1['node_completed'] is True and quest1['reward_gold'] == 20, quest1
quest2 = cli('quest', 'complete-event', 'event-1-2', '--result', 'win')
assert quest2['chapter_completed'] is True and 'premium' in quest2['unlocked_boosters'], quest2
qstatus = cli('quest', 'status')
assert qstatus['chapters'][0]['completed'] is True and qstatus['chapters'][1]['nodes'][0]['unlocked'] is True, qstatus

gauntlet = cli('gauntlet', 'start', 'gauntlet-core', '--seed', '7')
grun = gauntlet['run_id']
for _ in range(2):
    gauntlet = cli('gauntlet', 'play-round', grun, '--result', 'win')
gauntlet = cli('gauntlet', 'play-round', grun, '--result', 'win')
assert gauntlet['trophy'] is True and gauntlet['status'] == 'complete', gauntlet
assert cli('gauntlet', 'trophies')['count'] >= 1

planar = cli('planar', 'start', 'conquest-core', '--seed', '5')
prun = planar['run_id']
planar = cli('planar', 'conquer', prun, '--result', 'win')
planar = cli('planar', 'move', prun, '--to', 'plane-mountain')
planar = cli('planar', 'conquer', prun, '--result', 'win')
planar = cli('planar', 'move', prun, '--to', 'plane-throne')
planar = cli('planar', 'conquer', prun, '--result', 'win')
assert planar['status'] == 'complete' and planar['trophy_name'] == 'Planar Crown' and len(planar['conquered']) == 3, planar

planechase = cli('variant', 'start', 'planechase', '--players', 'Alice,Bob', '--seed', '7')
assert planechase['state']['variant'] == 'planechase' and planechase['state']['plane_deck_count'] == 3, planechase
archenemy = cli('variant', 'start', 'archenemy', '--players', 'Alice,Bob,Carol', '--seed', '3')
assert archenemy['state']['archenemy'] == 'Alice' and archenemy['state']['players'][0]['life'] == 40, archenemy
vanguard = cli('variant', 'start', 'vanguard', '--players', 'Alice,Bob', '--avatar', 'av-sorin')
assert vanguard['state']['players'][0]['life'] == 18 and vanguard['state']['avatar']['id'] == 'av-sorin', vanguard
commander = cli('variant', 'start', 'commander', '--players', 'Alice,Bob', '--commander', 'cmd-kaalia')
assert commander['state']['players'][0]['command_zone'] == ['Kaalia of the Vast'] and commander['state']['commander_damage_threshold'] == 21, commander

ai = cli('ai', 'difficulties')
assert len(ai['difficulties']) == 4, ai
built = cli('ai', 'build-deck', '--colors', 'R,G', '--format', 'constructed', '--seed', '7')
assert built['deck_size'] == 60 and built['lands'] == 20 and built['stats']['legal_constructed'] is True, built
gen = cli('deck', 'generate', 'Smoke Deck', '--colors', 'R,G', '--format', 'constructed', '--seed', '7')
deck_id = gen['id']
assert gen['total_cards'] == 60 and gen['stats']['legal_constructed'] is True, gen
assert cli('deck', 'stats', deck_id)['stats']['total_cards'] == 60
assert cli('deck', 'list')['count'] >= 1

sealed = cli('limited', 'sealed', '--seed', '7', '--packs', '6')
assert sealed['pool_size'] == 30 and sealed['deck']['total_cards'] == 40 and sealed['deck']['stats']['lands'] == 16, sealed
draft = cli('limited', 'draft-create', '--seed', '7', '--seats', '2', '--packs', '2')
draft_id = draft['draft_id']
picks = 0
while draft['status'] == 'drafting' and picks < 50:
    draft = cli('limited', 'draft-pick', draft_id, '--seat', '0', '--card', 'auto')
    picks += 1
assert picks == 10 and draft['status'] == 'complete' and draft['pools'][0]['count'] == 10, draft

net = cli('net', 'room-create', 'Smoke Table', '--host', 'alice')
net_room = net['id']
cli('net', 'room-join', net_room, '--user', 'bob')
cli('net', 'room-send', net_room, '--user', 'bob', '--message', 'cli hello')
net_act = cli('net', 'room-action', net_room, '--user', 'bob', '--action', json.dumps({'op': 'play_land', 'card': 'Mountain'}))
assert len(net_act['state']['actions']) == 1, net_act
assert cli('net', 'room-list')['count'] >= 1

log = cli('replay', 'game-log', '--session', duel_id)
assert log['count'] >= 4, log
replay = cli('replay', 'create', '--kind', 'duel', '--session', duel_id, '--title', 'Smoke Replay')
replay_id = replay['id']
assert replay['event_count'] == log['count'] and len(replay['events']) >= 4, replay
assert cli('replay', 'show', replay_id)['event_count'] == log['count']
export_path = os.path.join(smoke, 'replay.json')
exported = cli('replay', 'export', replay_id, '--output', export_path)
assert exported['event_count'] == log['count']
with open(export_path) as f:
    exported_json = json.load(f)
assert len(exported_json['events']) == log['count']

profile = cli('profile', 'show')
gold_before = profile['gold']
assert gold_before > 100, profile
save_path = os.path.join(smoke, 'save.json')
prof_export = cli('profile', 'export', '--output', save_path)
assert prof_export['exported'] is True and prof_export['schema'] == 'p07-profile-v1', prof_export
with open(save_path) as f:
    snapshot = json.load(f)
assert snapshot['schema'] == 'p07-profile-v1' and snapshot['profile']['gold'] == gold_before, snapshot['profile']

# CLI profile import into a fresh data dir restores the snapshot.
data2 = os.path.join(smoke, 'data2')
imported = cli_at(data2, 'profile', 'import', '--file', save_path)
assert imported['imported'] is True, imported
profile2 = cli_at(data2, 'profile', 'show')
assert profile2['gold'] == gold_before and profile2['stats'] == profile['stats'], profile2

server = subprocess.Popen([bin_path, '--data-dir', data, 'serve', '--addr', f'127.0.0.1:{port}'],
                          stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
try:
    def wait_health(p):
        for _ in range(150):
            try:
                with urllib.request.urlopen(f'http://127.0.0.1:{p}/healthz', timeout=1) as r:
                    return json.loads(r.read())
            except Exception:
                time.sleep(0.1)
        raise SystemExit('server did not start')

    def request(method, path, body=None, expect=200, p=None):
        url = f'http://127.0.0.1:{p or port}{path}'
        data_bytes = None if body is None else json.dumps(body).encode()
        req = urllib.request.Request(url, data=data_bytes, method=method,
                                     headers={'Content-Type': 'application/json'} if body is not None else {})
        try:
            with urllib.request.urlopen(req, timeout=5) as r:
                status, raw = r.status, r.read()
        except urllib.error.HTTPError as e:
            status, raw = e.code, e.read()
        if status != expect:
            raise SystemExit(f'{method} {path}: HTTP {status} expected {expect}: {raw[:300]!r}')
        return raw

    def jrequest(method, path, body=None, expect=200, p=None):
        raw = request(method, path, body, expect, p)
        return json.loads(raw) if raw else None

    health = wait_health(port)
    assert health['status'] == 'ok' and health['port'] == 'p07-forge', health
    assert health['runtime'] == 'rust-single-binary' and health['rules_core'] == 'rust-rules-core', health
    assert health['java_runtime'] is False and health['cards'] == 34 and health['websocket'] == '/ws', health
    assert health['ui_assets'] >= 0, health

    http_profile = jrequest('GET', '/api/profile')
    assert http_profile['gold'] == gold_before, http_profile
    http_shop = jrequest('GET', '/api/shop')
    assert len(http_shop['boosters']) == 3 and http_shop['gold'] == gold_before, http_shop
    jrequest('POST', '/api/shop/buy', {'kind': 'nope'}, expect=404)
    jrequest('POST', '/api/shop/buy', {}, expect=400)
    assert jrequest('GET', '/api/quest')['chapters'][0]['completed'] is True
    assert jrequest('POST', '/api/quest/events/event-1-1/complete', {'result': 'win'}, expect=409)['code'] == 'conflict'

    http_cards = jrequest('GET', '/api/cards?q=Bolt')
    assert any(c['name'] == 'Lightning Bolt' for c in http_cards['cards']), http_cards
    card_raw = jrequest('GET', '/api/cards/fx-017')
    assert card_raw['name'] == 'Lightning Bolt', card_raw
    jrequest('GET', '/api/cards/missing-card', expect=404)

    puz2 = jrequest('GET', '/api/puzzles/pz-combat')
    solved2 = jrequest('POST', '/api/puzzles/pz-combat/check', {'actions': puz2['solution_actions']})
    assert solved2['solved'] is True and solved2['reward_gold'] == 20, solved2

    assert len(jrequest('GET', '/api/tutorials')['lessons']) == 2
    assert len(jrequest('GET', '/api/gauntlets')['gauntlets']) == 2
    assert jrequest('GET', '/api/trophies')['count'] >= 2
    assert len(jrequest('GET', '/api/planar/campaigns')['campaigns']) == 1
    assert len(jrequest('GET', '/api/variants')['variants']) == 4
    assert len(jrequest('GET', '/api/ai/difficulties')['difficulties']) == 4
    http_ai = jrequest('POST', '/api/ai/build-deck', {'colors': 'R,G', 'format': 'constructed', 'seed': 7})
    assert http_ai['deck_size'] == 60 and http_ai['stats']['legal_constructed'] is True, http_ai
    assert jrequest('GET', '/api/decks')['count'] >= 1
    assert jrequest('GET', f'/api/decks/{deck_id}/stats')['stats']['total_cards'] == 60

    http_sealed = jrequest('POST', '/api/limited/sealed', {'seed': 7, 'packs': 6, 'pack_kind': 'starter'})
    assert http_sealed['pool_size'] == 30 and http_sealed['deck']['stats']['lands'] == 16, http_sealed
    http_draft = jrequest('POST', '/api/drafts', {'seed': 7, 'seats': 2, 'packs': 2})
    hd_id = http_draft['draft_id']
    hpicks = 0
    while http_draft['status'] == 'drafting' and hpicks < 50:
        http_draft = jrequest('POST', f'/api/drafts/{hd_id}/pick', {'seat': 0, 'card': 'auto'})
        hpicks += 1
    assert hpicks == 10 and http_draft['status'] == 'complete', http_draft

    assert jrequest('GET', '/api/duels')['count'] == 3
    http_duel = jrequest('POST', '/api/duels/run', {'scenario': 'starter_duel', 'seed': 1})
    assert http_duel['expected_match'] is True and http_duel['scenario_id'] == 'starter_duel', http_duel

    assert jrequest('GET', '/api/replays')['count'] >= 1
    assert jrequest('GET', f'/api/replays/{replay_id}')['event_count'] == log['count']
    dl = jrequest('GET', f'/api/replays/{replay_id}/export')
    assert len(dl['events']) == log['count'], dl
    http_replay = jrequest('POST', '/api/replays', {'kind': 'duel', 'session': http_duel['duel_id'], 'title': 'HTTP Replay'})
    assert http_replay['event_count'] >= 4, http_replay

    http_room = jrequest('POST', '/api/net/rooms', {'name': 'HTTP Table', 'host': 'alice'})
    hroom = http_room['id']
    jrequest('POST', f'/api/net/rooms/{hroom}/join', {'user': 'bob'})
    jrequest('POST', f'/api/net/rooms/{hroom}/messages', {'user': 'bob', 'message': 'http hello'})
    msgs = jrequest('GET', f'/api/net/rooms/{hroom}/messages')
    assert any(m['message'] == 'http hello' for m in msgs['messages']), msgs
    hact = jrequest('POST', f'/api/net/rooms/{hroom}/action', {'user': 'bob', 'action': {'op': 'end_turn'}})
    assert len(hact['state']['actions']) == 1 and hact['state']['turn'] == 2, hact

    jrequest('GET', '/api/not-a-route', expect=404)

    # Raw WebSocket smoke: hello, live chat broadcast, ping/pong.
    sock = socket.create_connection(('127.0.0.1', port), timeout=5)
    key = base64.b64encode(os.urandom(16)).decode()
    handshake = (
        f'GET /ws?user=bob&room={hroom} HTTP/1.1\r\n'
        f'Host: 127.0.0.1:{port}\r\n'
        'Upgrade: websocket\r\nConnection: Upgrade\r\n'
        f'Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n'
    )
    sock.sendall(handshake.encode())
    f = sock.makefile('rb')
    status_line = f.readline()
    assert b'101' in status_line, status_line
    while True:
        line = f.readline()
        if line in (b'\r\n', b'\n', b''):
            break
    def ws_send(text):
        payload = text.encode()
        mask = os.urandom(4)
        header = bytearray([0x81])
        n = len(payload)
        if n < 126:
            header.append(0x80 | n)
        elif n < 65536:
            header.append(0x80 | 126); header += struct.pack('!H', n)
        else:
            header.append(0x80 | 127); header += struct.pack('!Q', n)
        header += mask
        masked = bytes(b ^ mask[i % 4] for i, b in enumerate(payload))
        sock.sendall(bytes(header) + masked)
    def ws_recv():
        h = f.read(2)
        if len(h) < 2:
            return None
        opcode = h[0] & 0x0f
        masked = bool(h[1] & 0x80)
        n = h[1] & 0x7f
        if n == 126:
            n = struct.unpack('!H', f.read(2))[0]
        elif n == 127:
            n = struct.unpack('!Q', f.read(8))[0]
        mask = f.read(4) if masked else None
        payload = f.read(n)
        if mask:
            payload = bytes(b ^ mask[i % 4] for i, b in enumerate(payload))
        if opcode == 8:
            return None
        return payload.decode(errors='replace')
    hello = ws_recv()
    assert hello and json.loads(hello)['type'] == 'hello' and json.loads(hello)['port'] == 'p07-forge', hello
    ws_send(json.dumps({'action': 'chat', 'room': hroom, 'user': 'bob', 'message': 'ws hello'}))
    found = False
    for _ in range(12):
        frame = ws_recv()
        if frame is None:
            break
        if 'ws hello' in frame:
            found = True
            break
    assert found, 'websocket chat broadcast not received'
    ws_send(json.dumps({'action': 'ping'}))
    pong = False
    for _ in range(8):
        frame = ws_recv()
        if frame and 'pong' in frame:
            pong = True
            break
    assert pong, 'websocket ping/pong not received'
    sock.close()

    ui = request('GET', '/').decode()
    for needle in ['Forge port (P07)', 'id="shopBuy"', 'id="puzzleCheck"', 'id="gauntletStart"', 'id="replayShow"', 'id="netCreate"', 'Planar Conquest', 'Provenance', 'Play Mode: Constructed', 'id="duelRun"', 'role="tablist"', 'aria-live="polite"', 'for="shopKind"', ':focus-visible']:
        assert needle in ui, f'embedded UI missing {needle}'
    for needle in ['https://', 'cdn.']:
        assert needle not in ui, f'embedded UI has external asset reference {needle}'
    ui_spa = request('GET', '/some/client/path').decode()
    assert 'Forge port (P07)' in ui_spa

    # Restart server on same data dir to prove SQLite restore.
    pre_restart_profile = jrequest('GET', '/api/profile')
    pre_restart_gold = pre_restart_profile['gold']
    server.terminate()
    server.wait(timeout=10)
    probe = socket.socket(); probe.bind(('127.0.0.1', 0)); port2 = probe.getsockname()[1]; probe.close()
    server2 = subprocess.Popen([bin_path, '--data-dir', data, 'serve', '--addr', f'127.0.0.1:{port2}'],
                               stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
    try:
        health2 = wait_health(port2)
        assert health2['cards'] == 34 and health2['port'] == 'p07-forge', health2
        restored_profile = jrequest('GET', '/api/profile', p=port2)
        assert restored_profile['gold'] == pre_restart_gold, restored_profile
        restored_room = jrequest('GET', f'/api/net/rooms/{hroom}', p=port2)
        assert any(m['message'] == 'http hello' for m in restored_room['messages']), restored_room
        assert any(m['message'] == 'ws hello' for m in restored_room['messages']), restored_room
        assert jrequest('GET', '/api/replays', p=port2)['count'] >= 2
        assert jrequest('GET', '/api/decks', p=port2)['count'] >= 1
    finally:
        server2.terminate()
        try:
            server2.wait(timeout=10)
        except Exception:
            server2.kill()
finally:
    if server.poll() is None:
        server.terminate()
        try:
            server.wait(timeout=10)
        except Exception:
            server.kill()

print('smoke walk: p07-forge CLI + HTTP + WebSocket + /healthz + UI + profile import + restart restore PASS')
PY
bash "$ROOT/scripts/mutate-p07-forge.sh"
echo "P07 gate: PASS"
