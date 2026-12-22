#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P06-cockatrice.csv')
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
if len(rows) != 39:
    sys.exit(f'expected 39 P06 rows (24 client + 15 server), got {len(rows)}')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out={sum(r["status"]=="out-of-scope" for r in rows)}')
PY
cargo test -p port-p06-cockatrice --quiet
cargo build --release -p port-p06-cockatrice
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p06-cockatrice"
SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p06-smoke.XXXXXX")"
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
python3 - "$BIN" "$PORT" "$SMOKE_DIR" <<'PY'
import base64, hashlib, json, os, socket, struct, subprocess, sys, time, urllib.error, urllib.request
bin_path, port, smoke = sys.argv[1], sys.argv[2], sys.argv[3]
data = os.path.join(smoke, 'data')

def cli(*args, expect=0):
    cmd = [bin_path, '--headless', '--data-dir', data, 'client', *args]
    proc = subprocess.run(cmd, capture_output=True, text=True)
    if proc.returncode != expect:
        raise SystemExit(f'CLI failed {cmd}: rc={proc.returncode} stdout={proc.stdout!r} stderr={proc.stderr!r}')
    return json.loads(proc.stdout) if proc.stdout.strip() else None

version = subprocess.run([bin_path, '--version'], capture_output=True, text=True, check=True).stdout
assert 'port-p06-cockatrice' in version and '0.1.0' in version, version

cli('register', 'root', 'pw', '--role', 'admin')
cli('register', 'alice', 'pw')
cli('register', 'bob', 'pw')
cli('register', 'carol', 'pw')
room = cli('room-create', 'Smoke Table', '--owner', 'alice')['id']
cli('join', room, 'bob')
cli('join', room, 'carol')
life = cli('seat-life', room, '1', '--delta', '3')
assert life['life'] == 23, life
seat_counter = cli('seat-counter', room, '1', 'poison', '--delta', '2')
assert seat_counter['counters']['poison'] == 2
cli('seat-color', room, '1', '#123456')
cli('seat-assign', room, '2', 'carol', '--color', '#654321')
perm = cli('permanent-create', room, '--user', 'bob', '--card-id', 'The Darkhold', '--pt', '3/4', '--annotation', 'smoke')
assert perm['name'] == 'The Darkhold' and perm['pt'] == '3/4', perm
token = cli('permanent-create', room, '--user', 'bob', 'Goblin Token', '--token', '--pt', '1/1')
assert token['is_token'] is True and token['pt'] == '1/1', token
attached = cli('attach', perm['id'], token['id'])
assert attached['attached_to'] == token['id'], attached
detached = cli('detach', perm['id'])
assert detached['attached_to'] is None, detached
dice = cli('dice', room, '--user', 'bob', '--sides', '6', '--count', '3')
assert len(dice['values']) == 3 and all(1 <= v <= 6 for v in dice['values']), dice
coin = cli('coin', room, '--user', 'bob', '--count', '2')
assert len(coin['results']) == 2 and all(r in ('heads', 'tails') for r in coin['results']), coin
cli('sideboard-add', room, 'bob', 'The Darkhold', '--qty', '2')
sb = cli('sideboard-list', room, 'bob')
assert sb['total'] == 2, sb
cli('chat-send', room, 'bob', 'hello from bob')
cli('chat-send', room, 'carol', 'hello from carol')
cli('ignore-add', 'alice', 'bob')
history = cli('chat-history', room, '--user', 'alice')
msgs = [m['message'] for m in history['messages']]
assert 'hello from bob' not in msgs and 'hello from carol' in msgs, msgs
cli('buddy-add', 'alice', 'bob')
cli('login', 'bob', 'pw')
buddy = cli('buddy-list', 'alice')
assert 'bob' in buddy['online'], buddy
motd = cli('motd-set', 'root', 'Welcome smoke table')
assert motd['motd'] == 'Welcome smoke table', motd
share = cli('replay-share', room, '--actor', 'alice')
assert share['event_count'] >= 5, share
replay = cli('replay-get', share['share_token'])
assert len(replay['events']) == share['event_count'], replay
export_path = os.path.join(smoke, 'events.jsonl')
exported = cli('log-export', room, export_path)
assert exported['exported'] >= share['event_count'], exported
assert sum(1 for _ in open(export_path)) == exported['exported']

server = subprocess.Popen([bin_path, '--data-dir', data, 'serve', '--addr', f'127.0.0.1:{port}'],
                          stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
try:
    base = f'http://127.0.0.1:{port}'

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
    assert health['status'] == 'ok' and health['port'] == 'p06-cockatrice' and health['rooms'] >= 1, health
    rooms = jrequest('GET', '/api/rooms?actor=alice')
    assert any(r['id'] == room for r in rooms['rooms']), rooms
    info = jrequest('GET', f'/api/rooms/{room}?actor=alice')
    assert info['seats'][0]['life'] == 23 and len(info['permanents']) == 2, info
    assert jrequest('GET', '/api/cards?q=Darkhold')['total_cards'] == 1
    http_dice = jrequest('POST', f'/api/rooms/{room}/dice', {'user': 'bob', 'sides': 8, 'count': 2})
    assert len(http_dice['values']) == 2 and all(1 <= v <= 8 for v in http_dice['values']), http_dice
    posted = jrequest('POST', f'/api/rooms/{room}/chat', {'user': 'bob', 'message': 'http chat hello'})
    assert posted['message'] == 'http chat hello'
    hist = jrequest('GET', f'/api/rooms/{room}/chat?user=carol')
    assert any(m['message'] == 'http chat hello' for m in hist['messages'])
    presence = jrequest('GET', f'/api/presence?room={room}&actor=alice')
    assert 'bob' in presence['online'] and set(['bob', 'carol']) <= set(presence['players']), presence
    audit = jrequest('GET', '/api/audit?actor=root')
    assert any(e['action'] == 'game_start' or e['action'] == 'replay_share' for e in audit['entries']) or len(audit['entries']) > 0
    assert jrequest('POST', f'/api/rooms/{room}/replay', {'actor': 'alice'})['event_count'] >= 1

    private = jrequest('POST', '/api/rooms', {'name': 'Private Smoke', 'owner': 'alice', 'visibility': 'private', 'password': 'secret'})
    assert private['password_protected'] is True and private['id'] != room
    bob_rooms = jrequest('GET', '/api/rooms?actor=bob')
    assert all(r['id'] != private['id'] for r in bob_rooms['rooms'])
    jrequest('POST', f"/api/rooms/{private['id']}/join", {'user': 'bob', 'password': 'wrong'}, expect=403)
    joined = jrequest('POST', f"/api/rooms/{private['id']}/join", {'user': 'bob', 'password': 'secret'})
    assert joined['joined'] is True
    jrequest('POST', '/api/users/role', {'actor': 'root', 'user': 'bob', 'role': 'moderator'}, expect=400)

    # Raw WebSocket smoke: handshake + send chat JSON action + read broadcast frames.
    sock = socket.create_connection(('127.0.0.1', port), timeout=5)
    key = base64.b64encode(os.urandom(16)).decode()
    handshake = (
        f'GET /ws?user=bob&room={room} HTTP/1.1\r\n'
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
    assert hello and json.loads(hello)['type'] == 'hello', hello
    ws_send(json.dumps({'action': 'chat', 'room': room, 'user': 'bob', 'message': 'ws hello'}))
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
    assert 'Cockatrice port' in ui and '<form' in ui and 'replayForm' in ui, 'embedded UI missing expected forms'
    assert 'name="viewport"' in ui and '@media' in ui and 'max-width:720px' in ui

    # Restart server on same data dir to demonstrate state restore.
    server.terminate()
    server.wait(timeout=10)
    probe = socket.socket(); probe.bind(('127.0.0.1', 0)); port2 = probe.getsockname()[1]; probe.close()
    server2 = subprocess.Popen([bin_path, '--data-dir', data, 'serve', '--addr', f'127.0.0.1:{port2}'],
                               stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
    try:
        health2 = wait_health(port2)
        assert health2['rooms'] >= 2, health2
        restored = jrequest('GET', f'/api/rooms/{room}?actor=alice', p=port2)
        assert restored['seats'][0]['life'] == 23 and len(restored['permanents']) == 2, restored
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

print('smoke walk: p06-cockatrice CLI + HTTP + WebSocket + /healthz + UI + restart restore PASS')
PY
SERVER_PID=""
bash "$ROOT/scripts/mutate-p06-cockatrice.sh"
echo "P06 gate: PASS"
