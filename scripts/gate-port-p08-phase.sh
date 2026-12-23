#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P08-phase.csv')
rows = list(csv.DictReader(p.open(newline='')))
required = ['id','upstream','surface','behavior','test','status','evidence']
if not rows:
    sys.exit('empty parity file')
if list(rows[0].keys()) != required:
    sys.exit(f'bad columns: {list(rows[0].keys())}')
allowed = {'pass','blocked','out-of-scope'}
ids = [f'P08-{i:02d}' for i in range(1, 20)]
seen = [r.get('id') for r in rows]
if seen != ids:
    sys.exit(f'expected P08-01..P08-19 in order, got {seen}')
for r in rows:
    for k in required:
        if not (r.get(k) or '').strip():
            sys.exit(f'empty {k} in {r.get("id")}')
    if r['status'] not in allowed:
        sys.exit(f'bad status in {r["id"]}: {r["status"]}')
    if r['status'] == 'pass' and (r['test'].lower().startswith('n/a') or r['evidence'].lower().startswith('n/a')):
        sys.exit(f'pass row has n/a test/evidence: {r["id"]}')
    if r['status'] == 'blocked' and 'EXACT MISSING' not in r['evidence']:
        sys.exit(f'blocked row lacks exact missing input: {r["id"]}')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out-of-scope={sum(r["status"]=="out-of-scope" for r in rows)}')
PY
cargo test -p port-p08-phase --quiet
cargo build --release -p port-p08-phase
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p08-phase"
SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p08-smoke.XXXXXX")"
SERVER_PID=""
cleanup() {
  rm -rf "$SMOKE_DIR"
  if [ -n "$SERVER_PID" ]; then kill "$SERVER_PID" 2>/dev/null || true; fi
}
trap cleanup EXIT
PORT="$(python3 - <<'PY'
import socket
s=socket.socket(); s.bind(('127.0.0.1',0)); print(s.getsockname()[1]); s.close()
PY
)"
python3 - "$BIN" "$PORT" "$SMOKE_DIR" "$ROOT" <<'PY'
import base64, gzip, hashlib, json, os, socket, struct, subprocess, sys, time, urllib.error, urllib.request

bin_path, port, smoke, root = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
data = os.path.join(smoke, 'data')
fixture_path = os.path.join(root, 'crates/port-p08-phase/fixtures/card-export-fixture.json')
game_started_path = os.path.join(root, 'crates/port-p08-phase/fixtures/adapter-contract/game_started.json')

def cli(*args, expect=0):
    cmd = [bin_path, '--headless', '--data-dir', data, *args]
    proc = subprocess.run(cmd, capture_output=True, text=True)
    if proc.returncode != expect:
        raise SystemExit(f'CLI failed {cmd}: rc={proc.returncode} stdout={proc.stdout!r} stderr={proc.stderr!r}')
    return proc.stdout

def cli_json(*args):
    return json.loads(cli(*args))

version = subprocess.run([bin_path, '--version'], capture_output=True, text=True, check=True).stdout
assert 'port-p08-phase' in version and '0.1.0' in version, version

compat = cli('compat', 'verify')
assert 'verified 16 fixtures' in compat and 'manifest_sha256=' in compat, compat
assert 'adapter-contract/game_started.json sha256=' in compat, compat
fixture_bytes = open(fixture_path, 'rb').read()
validate = cli('cards', 'validate', fixture_path)
assert validate.strip().startswith('OK: 3 cards parsed from '), validate
imported = cli_json('cards', 'import', fixture_path, '--source', 'smoke-import')
assert imported['imported'] == 3 and imported['sha256'] == hashlib.sha256(fixture_bytes).hexdigest(), imported
search = cli_json('cards', 'search', 'bolt')
assert search['count'] == 1 and search['cards'][0]['name'] == 'Lightning Bolt', search
probe = cli_json('probe', 'matrix')
assert probe['total'] == 24 and probe['supported'] == 23 and probe['unsupported'] == 1, probe
ajani = cli_json('probe', 'card', 'Ajani Goldmane')
assert ajani['supported'] is False and ajani['gap_count'] == 1 and ajani['gap_labels'], ajani
coverage = cli_json('coverage', 'report')
assert coverage['partial'] is True and coverage['full_corpus_claim'] is False, coverage

requests_path = os.path.join(smoke, 'requests.json')
with open(requests_path, 'w') as f:
    json.dump([
        {'main_deck': ['Lightning Bolt', 'Forest'], 'selected_format': 'standard'},
        {'main_deck': ['Unknown Card'], 'selected_format': 'standard'},
    ], f)
deck = cli_json('deck-check', fixture_path, requests_path)
assert deck[0]['valid'] is True and deck[1]['valid'] is False, deck

# CLI game/replay/codec walk.
game = cli_json('game', 'new', '--seed', '42', '--name', 'alice')
code, host_token = game['game_code'], game['player_token']
assert len(host_token) == 32 and game['state']['players'][1]['hand'] == [], game
cli('game', 'join', code, '--name', 'bob')
view0 = cli_json('game', 'show', code, '--viewer', '0')
assert len(view0['state']['players'][0]['hand']) == 7 and view0['state']['players'][1]['hand'] == [], view0
acted = cli_json('game', 'action', code, '--seat', '0', '--token', host_token, 'pass')
assert acted['revision'] == 1, acted
export_path = os.path.join(smoke, 'game-export.json')
cli('game', 'export', code, '--token', host_token, '--file', export_path)
copy = cli_json('game', 'import', export_path, '--code', 'COPY01')
assert copy['imported'] is True and copy['state_hash'], copy
replay = cli_json('game', 'replay-share', code)
assert replay['frames'] == 1, replay
replay_get = cli_json('replay', 'get', replay['token'])
assert replay_get['frames_count'] == 1 and replay_get['frames'][0]['action']['type'] == 'PassPriority', replay_get

state_a = os.path.join(smoke, 'state-a.json')
state_b = os.path.join(smoke, 'state-b.json')
base_obj = {'turn_number': 1, 'padding': 'x' * 512, 'players': [{'life': 20}, {'life': 20}]}
next_obj = {'turn_number': 1, 'padding': 'x' * 512, 'players': [{'life': 20}, {'life': 17}]}
open(state_a, 'w').write(json.dumps(base_obj, sort_keys=True, separators=(',', ':')))
open(state_b, 'w').write(json.dumps(next_obj, sort_keys=True, separators=(',', ':')))
hashed = cli_json('codec', 'hash', state_a)
assert len(hashed['state_hash']) == 64, hashed
frame_path = os.path.join(smoke, 'frame.json')
delta_meta = cli_json('codec', 'delta', state_a, state_b, '--base-revision', '1', '--revision', '2', '--out', frame_path)
assert delta_meta['kind'] == 'Delta', delta_meta
applied = cli_json('codec', 'apply', state_a, frame_path, '--base-revision', '1')
assert applied['state'] == next_obj and applied['revision'] == 2, applied

# HTTP + WS + UI + restart smoke.
server = subprocess.Popen([bin_path, '--data-dir', data, 'serve', '--addr', f'127.0.0.1:{port}'],
                          stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
try:
    def wait_health(p=port):
        deadline = time.time() + 20
        while time.time() < deadline:
            try:
                with urllib.request.urlopen(f'http://127.0.0.1:{p}/healthz', timeout=2) as r:
                    body = json.loads(r.read().decode())
                    if body.get('status') == 'ok':
                        return body
            except Exception:
                time.sleep(0.15)
        raise SystemExit(f'server on port {p} never became healthy: {server.stderr.read() if server.poll() is not None else ""}')
    health = wait_health()
    assert health['port'] == 'p08-phase' and health['runtime'] == 'rust-single-binary', health
    assert health['protocol_version'] == 159 and health['fixtures'] == 16, health
    assert health['card_data'].endswith('P08-02'), health

    def request(method, path, data=None, content_type='application/json', p=port, expect=200):
        body = None
        headers = {}
        if data is not None:
            if isinstance(data, (dict, list)):
                body = json.dumps(data).encode()
            elif isinstance(data, str):
                body = data.encode()
            else:
                body = data
            headers['Content-Type'] = content_type
        req = urllib.request.Request(f'http://127.0.0.1:{p}{path}', data=body, headers=headers, method=method)
        try:
            with urllib.request.urlopen(req, timeout=5) as r:
                raw = r.read()
                status = r.status
        except urllib.error.HTTPError as e:
            raw = e.read()
            status = e.code
        if status != expect:
            raise SystemExit(f'{method} {path} expected {expect} got {status}: {raw[:400]!r}')
        return raw

    def jrequest(method, path, data=None, p=port, expect=200):
        return json.loads(request(method, path, data, p=p, expect=expect).decode())

    assert request('GET', '/health', p=port).decode() == 'ok'
    info = jrequest('GET', '/info')
    assert info['protocol_version'] == 159 and info['lobby_protocol_version'] == 16 and info['mode'] == 'Full', info
    assert info['server_version'] == '0.148.0-parity' and info['build_commit'] == '7b2e7ba', info
    assert 'p08_phase_up 1' in request('GET', '/metrics').decode()

    fixtures = jrequest('GET', '/api/fixtures')
    assert fixtures['count'] == 16 and len(fixtures['fixtures']) == 16, fixtures
    served_fixture = request('GET', '/api/fixtures/adapter-contract/game_started.json')
    assert served_fixture == open(game_started_path, 'rb').read(), 'fixture bytes differ from phase fixture'
    notfound = jrequest('GET', '/api/fixtures/nope.json', expect=404)
    assert notfound['error'] == 'not_found', notfound

    cards = jrequest('GET', '/api/cards?q=lightning')
    assert cards['count'] == 1 and cards['cards'][0]['name'] == 'Lightning Bolt', cards
    missing_card = jrequest('GET', '/api/cards/NotARealCard', expect=404)
    assert missing_card['error'] == 'not_found', missing_card
    imported_http = jrequest('POST', '/api/cards/import', fixture_bytes)
    assert imported_http['imported'] == 3 and imported_http['sha256'] == hashlib.sha256(fixture_bytes).hexdigest(), imported_http

    probe_http = jrequest('GET', '/api/probe/cards')
    assert probe_http['summary'] == {'total': 24, 'supported': 23, 'unsupported': 1, 'with_gaps': 1}, probe_http['summary']
    ajani_http = jrequest('GET', '/api/probe/cards/Ajani%20Goldmane')
    assert ajani_http['supported'] is False and ajani_http['gap_labels'], ajani_http
    probe_run = jrequest('POST', '/api/probe/run', {})
    assert probe_run['total'] == 24 and probe_run['supported'] == 23, probe_run
    coverage_http = jrequest('GET', '/api/coverage/report')
    assert coverage_http['partial'] is True and coverage_http['full_corpus_claim'] is False, coverage_http
    assert coverage_http['probe_summary']['total'] == 24 and coverage_http['probe_summary']['supported'] == 23, coverage_http
    deck_check_http = jrequest('POST', '/api/deck-check', {
        'export': json.loads(fixture_bytes),
        'requests': [
            {'main_deck': ['Lightning Bolt', 'Forest'], 'selected_format': 'standard'},
            {'main_deck': ['Unknown Card'], 'selected_format': 'standard'},
        ],
    })
    assert deck_check_http[0]['valid'] is True and deck_check_http[1]['valid'] is False, deck_check_http
    assert deck_check_http[1]['missing'] == ['Unknown Card'], deck_check_http
    bad_deck_check = jrequest('POST', '/api/deck-check', {'export': {}, 'requests': []}, expect=400)
    assert bad_deck_check['error'] == 'bad_request', bad_deck_check

    created = jrequest('POST', '/api/games', {'seed': 43, 'name': 'alice'})
    hcode, htoken = created['game_code'], created['player_token']
    assert created['state']['players'][1]['hand'] == [], created
    state0 = jrequest('GET', f'/api/games/{hcode}?viewer=0')
    state1 = jrequest('GET', f'/api/games/{hcode}?viewer=1')
    assert len(state0['state']['players'][0]['hand']) == 7 and state0['state']['players'][1]['hand'] == [], state0
    assert len(state1['state']['players'][1]['hand']) == 7 and state1['state']['players'][0]['hand'] == [], state1
    joined = jrequest('POST', f'/api/games/{hcode}/join', {'name': 'bob'})
    assert joined['seat'] == 1 and joined['player_token'], joined
    rejected = jrequest('POST', f'/api/games/{hcode}/action',
                        {'seat': 1, 'token': joined['player_token'], 'action': {'type': 'PassPriority'}}, expect=400)
    assert rejected['error'] == 'action_rejected' and rejected['reason'] == 'NotYourPriority', rejected
    unauth = jrequest('POST', f'/api/games/{hcode}/action',
                      {'seat': 0, 'token': 'wrong', 'action': {'type': 'PassPriority'}}, expect=401)
    assert unauth['error'] == 'unauthorized', unauth
    acted_http = jrequest('POST', f'/api/games/{hcode}/action',
                          {'seat': 0, 'token': htoken, 'action': {'type': 'PassPriority'}})
    assert acted_http['revision'] == 1 and acted_http['state']['waiting_for']['data']['player'] == 1, acted_http
    lobby = jrequest('GET', '/api/games')
    assert lobby['count'] >= 2 and any(g['game_code'] == hcode for g in lobby['games']), lobby
    exported = jrequest('GET', f'/api/games/{hcode}/export?token={htoken}')
    assert exported['format'] == 'phase-authoritative-state-v1' and len(exported['state_hash']) == 64, exported
    exported['game_code'] = 'HTTPCP'
    imported_game = jrequest('POST', '/api/games/HTTPCP/import', exported)
    assert imported_game['imported'] is True and imported_game['state_hash'] == exported['state_hash'], imported_game
    shared = jrequest('POST', f'/api/games/{hcode}/replay', {})
    assert shared['frames'] == 1, shared
    replay_http = jrequest('GET', f"/api/replays/{shared['token']}")
    assert replay_http['frames_count'] == 1, replay_http
    replay_imported = jrequest('POST', '/api/replays', replay_http)
    assert replay_imported['imported'] is True, replay_imported

    codec_hash = jrequest('POST', '/api/codec/hash', {'state': base_obj})
    assert codec_hash['state_hash'] == hashed['state_hash'], codec_hash
    codec_delta = jrequest('POST', '/api/codec/delta', {'base': base_obj, 'next': next_obj, 'base_revision': 1, 'revision': 2})
    assert codec_delta['kind'] == 'Delta', codec_delta
    codec_apply = jrequest('POST', '/api/codec/apply', {'base': base_obj, 'base_revision': 1, 'frame': codec_delta})
    assert codec_apply['state'] == next_obj and codec_apply['revision'] == 2, codec_apply

    ui = request('GET', '/').decode()
    for needle in ['P08 phase local port', 'id="gameForm"', 'id="joinForm"', 'id="stateForm"', 'id="actionForm"', 'id="probeForm"', 'id="codecForm"', 'id="replayForm"', 'id="fixtureForm"', 'Draft contract fixture',
                   'class="app"', 'data-view-panel="home"', 'data-view-panel="play"', 'data-view-panel="online"', 'data-view-panel="draft"', 'data-view-panel="decks"',
                   'id="deckCheckForm"', 'id="cardImportForm"', 'id="whatsNewDialog"', 'id="loadStateDialog"', 'id="settingsDialog"', 'id="coverageStats"', 'id="fixtureList"']:
        assert needle in ui, f'UI missing {needle!r}'
    # Browser UI also serves embedded assets and named 404 for unknown paths.
    unknown = jrequest('GET', '/no-such-asset.js', expect=404)
    assert unknown['error'] == 'not_found', unknown

    # WebSocket protocol walk: handshake, binary envelope, create/join/action/ping.
    def ws_connect(p=port):
        sock = socket.create_connection(('127.0.0.1', p), timeout=5)
        key = base64.b64encode(os.urandom(16)).decode()
        handshake = (
            f'GET /ws HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\n'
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
        return sock, f

    def ws_send(sock, value):
        payload = json.dumps(value).encode()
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

    def ws_recv(sock, f):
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
        if opcode == 1:
            return json.loads(payload.decode())
        if opcode == 2:
            assert payload, 'empty binary envelope'
            fmt, body = payload[0], payload[1:]
            if fmt == 0:
                raw = body
            elif fmt == 1:
                raw = gzip.decompress(body)
            else:
                raise SystemExit(f'unknown wire envelope format {fmt}')
            return json.loads(raw.decode())
        return None

    def ws_until(sock, f, want_types, limit=40):
        for _ in range(limit):
            msg = ws_recv(sock, f)
            if msg is None:
                raise SystemExit(f'websocket closed while waiting for {want_types}')
            if msg.get('type') in want_types:
                return msg
        raise SystemExit(f'did not receive {want_types}')

    def ws_until_state(sock, f, min_revision, limit=60):
        for _ in range(limit):
            msg = ws_recv(sock, f)
            if msg is None:
                raise SystemExit('websocket closed while waiting for StateUpdate')
            if msg.get('type') == 'StateUpdate' and msg.get('data', {}).get('state_revision', -1) >= min_revision:
                return msg
        raise SystemExit(f'did not receive StateUpdate revision >= {min_revision}')

    ws1, f1 = ws_connect()
    hello1 = ws_until(ws1, f1, {'ServerHello'})
    assert hello1['data']['protocol_version'] == 159 and hello1['data']['mode'] == 'Full', hello1
    assert 'GzipEnvelopeV1' in hello1['data']['wire_formats'], hello1
    ws_send(ws1, {'type': 'ClientHello', 'data': {
        'client_version': '0.1.0', 'build_commit': '7b2e7ba', 'protocol_version': 159,
        'lobby_protocol_version': 16, 'wire_formats': ['GzipEnvelopeV1'], 'state_codecs': ['StateCodecV1']}})
    hello2 = ws_until(ws1, f1, {'ServerHello'})
    assert hello2['data']['selected_state_codec'] == 'StateCodecV1', hello2
    ws_send(ws1, {'type': 'CreateGame', 'data': {'seed': 44, 'name': 'ws-host'}})
    created_ws = ws_until(ws1, f1, {'GameCreated'})
    wcode, wtoken = created_ws['data']['game_code'], created_ws['data']['player_token']
    started_ws = ws_until(ws1, f1, {'GameStarted'})
    assert started_ws['data']['your_player'] == 0 and len(started_ws['data']['state']['players'][0]['hand']) == 7, started_ws
    assert started_ws['data']['state']['players'][1]['hand'] == [], started_ws

    ws2, f2 = ws_connect()
    ws_until(ws2, f2, {'ServerHello'})
    ws_send(ws2, {'type': 'ClientHello', 'data': {
        'client_version': '0.1.0', 'build_commit': '7b2e7ba', 'protocol_version': 159,
        'wire_formats': ['GzipEnvelopeV1'], 'state_codecs': ['StateCodecV1']}})
    ws_until(ws2, f2, {'ServerHello'})
    ws_send(ws2, {'type': 'JoinGame', 'data': {'game_code': wcode, 'name': 'ws-guest'}})
    started2 = ws_until(ws2, f2, {'GameStarted'})
    assert started2['data']['your_player'] == 1 and len(started2['data']['state']['players'][1]['hand']) == 7, started2
    ws_send(ws2, {'type': 'Action', 'data': {'action': {'type': 'PassPriority'}}})
    rejected_ws = ws_until(ws2, f2, {'ActionRejected'})
    assert rejected_ws['data']['rejection']['code'] == 'NotYourPriority', rejected_ws
    ws_send(ws1, {'type': 'Action', 'data': {'action': {'type': 'PassPriority'}}})
    update1 = ws_until_state(ws1, f1, 1)
    assert update1['data']['state_revision'] == 1 and update1['data']['state']['waiting_for']['data']['player'] == 1, update1
    ws_send(ws2, {'type': 'ResyncState'})
    resync2 = ws_until_state(ws2, f2, 1)
    assert resync2['data']['state_revision'] >= 1, resync2
    ws_send(ws1, {'type': 'Ping', 'data': {'timestamp': 12345}})
    pong = ws_until(ws1, f1, {'Pong'})
    assert pong['data']['timestamp'] == 12345, pong
    ws_send(ws1, {'type': 'SubscribeLobby', 'data': {}})
    lobby_ws = ws_until(ws1, f1, {'LobbyUpdate'})
    assert any(g['game_code'] == wcode for g in lobby_ws['data']['games']), lobby_ws
    ws1.close(); ws2.close()

    # Restart the server on the same data dir; games and replays must restore.
    server.terminate()
    server.wait(timeout=10)
    probe_sock = socket.socket(); probe_sock.bind(('127.0.0.1', 0)); port2 = probe_sock.getsockname()[1]; probe_sock.close()
    server2 = subprocess.Popen([bin_path, '--data-dir', data, 'serve', '--addr', f'127.0.0.1:{port2}'],
                               stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
    try:
        health2 = wait_health(port2)
        assert health2['games'] >= 3, health2
        restored = jrequest('GET', f'/api/games/{hcode}?viewer=0', p=port2)
        assert restored['revision'] == 1 and restored['state']['waiting_for']['data']['player'] == 1, restored
        restored_replay = jrequest('GET', f"/api/replays/{shared['token']}", p=port2)
        assert restored_replay['frames_count'] == 1, restored_replay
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

print('smoke walk: p08-phase CLI + HTTP + WebSocket + /healthz + UI + codec + replay + restart restore PASS')
PY
SERVER_PID=""
bash "$ROOT/scripts/mutate-p08-phase.sh"
echo "P08 gate: PASS"
