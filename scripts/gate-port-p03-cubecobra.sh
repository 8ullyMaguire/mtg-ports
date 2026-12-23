#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="$ROOT/target"

python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P03-cubecobra.csv')
rows = list(csv.DictReader(p.open()))
required = ['id','upstream','surface','behavior','test','status','evidence']
if len(rows) != 28:
    sys.exit(f'expected 28 parity rows, got {len(rows)}')
if list(rows[0].keys()) != required:
    sys.exit(f'bad columns: {list(rows[0].keys())}')
allowed = {'pass','blocked','out-of-scope'}
for i, r in enumerate(rows, 1):
    if r['id'] != f'P03-{i:02d}':
        sys.exit(f'bad row id order: {r["id"]} at {i}')
    for k in required:
        if not (r.get(k) or '').strip():
            sys.exit(f'empty {k} in {r.get("id")}')
    if r['status'] not in allowed:
        sys.exit(f'bad status in {r["id"]}: {r["status"]}')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out={sum(r["status"]=="out-of-scope" for r in rows)}')
PY

echo "fixtures:"
sha256sum \
  crates/port-p03-cubecobra/fixtures/cards.jsonl \
  crates/port-p03-cubecobra/fixtures/cube.json \
  crates/port-p03-cubecobra/fixtures/fixture-cube.csv \
  crates/port-p03-cubecobra/assets/index.html

cargo test -p port-p03-cubecobra --quiet
cargo build --release -p port-p03-cubecobra
BIN="$CARGO_TARGET_DIR/release/port-p03-cubecobra"
if [ ! -x "$BIN" ]; then
  echo "release binary missing: $BIN" >&2
  exit 1
fi
"$BIN" --version

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p03-smoke.XXXXXX")"
SERVER_PID=""
cleanup() {
  if [ -n "$SERVER_PID" ]; then kill "$SERVER_PID" 2>/dev/null || true; fi
  rm -rf "$SMOKE_DIR"
}
trap cleanup EXIT

echo "smoke: CLI..."
python3 - "$BIN" "$SMOKE_DIR/cli-data" "$ROOT" "$SMOKE_DIR" <<'PY'
import json, os, subprocess, sys
binp, data, root, smoke = sys.argv[1:5]
fixture_csv = open(os.path.join(root, 'crates/port-p03-cubecobra/fixtures/fixture-cube.csv')).read()

def call(args, data_dir=data, headless=True, global_args=()):
    cmd = [binp, '--data-dir', data_dir]
    if headless:
        cmd.append('--headless')
    cmd.extend(global_args)
    cmd.extend(args)
    p = subprocess.run(cmd, capture_output=True, text=True)
    if p.returncode != 0:
        raise SystemExit(f"{' '.join(cmd)} failed ({p.returncode}): {p.stderr[:400]}")
    return p

def j(args, **kw):
    p = call(args, **kw)
    try:
        return json.loads(p.stdout)
    except Exception as exc:
        raise SystemExit(f'bad JSON for {args}: {exc}: {p.stdout[:300]} {p.stderr[:300]}')

ver = subprocess.run([binp, '--version'], capture_output=True, text=True)
assert ver.returncode == 0 and 'port-p03-cubecobra 0.1.0' in ver.stdout, ver.stdout

browse = j(['browse', '--query', 'owner:fixture tag:fixture'])
assert browse['total'] == 1 and browse['data'][0]['slug'] == 'fixture-cube', browse
csv_out = call(['export', 'csv', 'fixture-cube']).stdout
assert csv_out == fixture_csv, 'CLI export csv differs from committed fixture'

a = j(['analytics', 'fixture-cube', '--board', 'mainboard'])
assert a['count'] == 3 and a['counts']['creatures'] == 1 and a['curve']['2'] == 1, a
leg = j(['legality', 'fixture-cube'])
assert leg['summary']['modern']['legal'] >= 1, leg['summary']
assert any(c['path'] == 'Lands' for c in j(['cube', 'categories', 'fixture-cube'])['flat'])

cube = j(['cube', 'create', '--name', 'Smoke Cube', '--owner', 'smoke', '--visibility', 'public', '--slug', 'smoke-cube'])
cid = cube['id']
assert cube['slug'] == 'smoke-cube' and cube['owner'] == 'smoke', cube
real = j(['card', 'add', cid, '--name', 'Abrupt Decay', '--category', 'Removal/Instants', '--tags', 'removal,smoke', '--notes', 'smoke row', '--user', 'smoke'])
row_real = real['card']['index']
assert real['card']['oracle_id'] and real['card']['set'] == 'gk1', real
custom = j(['card', 'custom', cid, '--name', 'Smoke Golem', '--type-line', 'Artifact Creature — Golem', '--cmc', '4', '--colors', 'R', '--rarity', 'rare', '--power', '3', '--toughness', '3', '--category', 'Customs', '--tags', 'smoke,custom', '--notes', 'smoke custom', '--user', 'smoke'])
assert custom['card']['custom'] is True and custom['card']['custom_data']['custom_name'] == 'Smoke Golem', custom
token = j(['card', 'token', cid, '--name', 'Smoke Token', '--type-line', 'Token Creature — Golem', '--token-of', 'Smoke Golem', '--user', 'smoke'])
assert token['card']['token'] is True and token['card']['token_of'] == 'Smoke Golem', token
listed = j(['card', 'list', cid, '--filter', 'tag:smoke', '--user', 'smoke'])
assert listed['total'] == 2, listed
edited = j(['card', 'edit', cid, str(row_real), '--board', 'maybeboard', '--tags', 'removal,smoke,moved', '--user', 'smoke'])
assert edited['card']['board'] == 'maybeboard' and edited['changelog']['text'], edited
show = j(['cube', 'show', cid, '--user', 'smoke'])
assert show['boards']['mainboard'] == 2 and show['boards']['maybeboard'] == 1, show['boards']
assert j(['cube', 'reorder-categories', cid, '--paths', 'Lands,Removal/Instants', '--user', 'smoke'])['flat']

cl = j(['changelog', 'list', cid, '--user', 'smoke'])
assert cl['total'] >= 4, cl
latest = cl['data'][0]
assert 'Mainboard:\nRemoved:\nAbrupt Decay' in latest['text'], latest['text']
assert 'Maybeboard:\nAdded:\nAbrupt Decay' in latest['text'], latest['text']
assert j(['changelog', 'show', cid, latest['id'], '--user', 'smoke'])['version'] == latest['version']
assert j(['changelog', 'text', cid, latest['id'], '--user', 'smoke'])['text'] == latest['text']
snap1 = j(['snapshot', cid, '1', '--user', 'smoke'])
assert snap1['mainboard'] == [], snap1
diff = j(['diff', cid, '--from', '1', '--to', '2', '--user', 'smoke'])
assert diff['boards']['mainboard']['added'][0]['name'] == 'Abrupt Decay', diff
cmp = j(['compare', 'fixture-cube', cid])
assert cmp['cube_a'] and cmp['cube_b'] and 'both' in cmp['counts'], cmp

sp1 = j(['sample-pack', cid, '--seed', 'cli-seed', '--size', '15'])
sp2 = j(['sample-pack', cid, '--seed', 'cli-seed', '--size', '15'])
assert sp1 == sp2 and sp1['size'] == 2, sp1
daily = j(['daily-p1p1', cid, '--date', '2026-03-03'])
assert daily['pack'] and daily['total_votes'] == 0, daily
vote = j(['p1p1-vote', cid, '2026-03-03', '--user', 'voter', '--card', daily['pack'][0]['name']])
assert vote['total_votes'] == 1, vote
bot = j(['bot-draft', cid, '--bots', '2', '--rounds', '1', '--seed', 'cli-bot'])
assert bot['total_picks'] == 30 and bot['log']['version'] == '2.1', bot

picks_path = os.path.join(smoke, 'picks.json')
with open(picks_path, 'w') as f:
    json.dump([
        {'user': 'alice', 'pack_id': 'p1', 'pick_number': 1, 'card': 'Abrupt Decay'},
        {'user': 'bob', 'pack_id': 'p2', 'pick_number': 1, 'card': 'Smoke Golem'}
    ], f)
pr = j(['pick-records', cid, '--file', picks_path, '--user', 'smoke'])
assert pr['imported'] == 2, pr
stats = j(['pick-stats', cid, '--user', 'smoke'])
assert stats['total_picks'] == 2 and stats['first_picks'] == 2, stats

assert j(['like', 'smoke-cube', '--user', 'smoker'])['like_count'] == 1
assert j(['unlike', 'smoke-cube', '--user', 'smoker'])['like_count'] == 0
assert j(['follow', 'smoke-cube', '--user', 'smoker'])['followed'] is True
assert len(j(['following', 'smoker'])['data']) == 1
assert j(['profile-set', 'alice', '--display-name', 'Alice', '--bio', 'curator'])['display_name'] == 'Alice'
assert j(['profile', 'alice'])['name'] == 'alice'
post = j(['blog', 'create', '--user', 'alice', '--title', 'Smoke post', '--body', 'Hello', '--cube-id', cid])
assert j(['blog', 'comment', str(post['id']), '--user', 'bob', '--body', 'Nice'])['post_id'] == post['id']
thread = j(['forum', 'create', '--user', 'alice', '--title', 'Smoke thread', '--body', 'Question'])
assert j(['forum', 'reply', str(thread['id']), '--user', 'bob', '--body', 'Answer'])['thread_id'] == thread['id']
assert len(j(['forum', 'list'])['data']) == 1

room = j(['draft-room', 'create', '--cube', 'smoke-cube', '--owner', 'smoke', '--name', 'CLI room', '--seats', '2', '--seed', 'cli-room'])
rid = room['id']
j(['draft-room', 'join', rid, '--name', 'smoke'])
j(['draft-room', 'join', rid, '--name', 'alice'])
started = j(['draft-room', 'start', rid, '--user', 'smoke'])
assert started['status'] == 'drafting', started
first_smoke = started['players'][0]['pack'][0]['name']
first_alice = started['players'][1]['pack'][0]['name']
j(['draft-room', 'pick', rid, '--name', 'smoke', '--card', first_smoke])
after = j(['draft-room', 'pick', rid, '--name', 'alice', '--card', first_alice])
assert after['rotations'] == 1 and len(after['players'][0]['picks']) == 1, after

prov = j(['provenance'])
assert any(p['source'].startswith('embedded:') for p in prov['data']), prov
assert any(p['source'].startswith('file:') for p in prov['data']), prov

export_path = os.path.join(smoke, 'export.json')
call(['browse'], global_args=('--export', export_path))
dump = json.load(open(export_path))
assert dump['object'] == 'mtg-ports-p03-export' and len(dump['cubes']) >= 2, dump.keys()
data2 = os.path.join(smoke, 'cli-data2')
imported = j(['browse'], data_dir=data2, global_args=('--import', export_path))
names = {c['name'] for c in imported['data']}
assert 'Smoke Cube' in names and 'Fixture Cube' in names, names
assert os.path.exists(os.path.join(data2, 'provenance.jsonl')), 'provenance.jsonl missing'
print('smoke: CLI walk PASS (records/cards/custom/tokens/export-import/analytics/legality/changelog/snapshots/diff/compare/sample-pack/p1p1/bot-draft/picks/likes/follows/profile/blog/forum/draft-room/provenance/global-import-export)')
PY

echo "smoke: HTTP..."
PORT="$(python3 - <<'PY'
import socket
s = socket.socket(); s.bind(('127.0.0.1', 0)); print(s.getsockname()[1]); s.close()
PY
)"
"$BIN" --data-dir "$SMOKE_DIR/http-data" serve --addr "127.0.0.1:$PORT" > "$SMOKE_DIR/server.log" 2>&1 &
SERVER_PID=$!
python3 - "$PORT" "$SMOKE_DIR" "$ROOT" <<'PY'
import json, os, sys, time, urllib.error, urllib.request
port, smoke, root = sys.argv[1:4]
base = f'http://127.0.0.1:{port}'
fixture_csv = open(os.path.join(root, 'crates/port-p03-cubecobra/fixtures/fixture-cube.csv'), newline='').read()

for _ in range(120):
    try:
        urllib.request.urlopen(base + '/healthz', timeout=1).read()
        break
    except Exception:
        time.sleep(0.1)
else:
    raise SystemExit('server did not start (see ' + os.path.join(smoke, 'server.log') + ')')

def req(method, path, body=None, raw=False):
    data = None
    headers = {}
    if body is not None:
        data = json.dumps(body).encode()
        headers['Content-Type'] = 'application/json'
    r = urllib.request.Request(base + path, data=data, headers=headers, method=method)
    try:
        resp = urllib.request.urlopen(r, timeout=5)
        status, content, rh = resp.status, resp.read(), dict(resp.headers)
    except urllib.error.HTTPError as e:
        status, content, rh = e.code, e.read(), dict(e.headers)
    if raw:
        return status, rh, content
    return status, rh, (json.loads(content) if content else None)

def jget(path, code=200):
    s, _, v = req('GET', path)
    assert s == code, f'GET {path}: HTTP {s} expected {code}: {v}'
    return v

def jsend(method, path, body=None, code=200):
    s, _, v = req(method, path, body)
    assert s == code, f'{method} {path}: HTTP {s} expected {code}: {v}'
    return v

health = jget('/healthz')
assert health['status'] == 'ok' and health['port'] == 'p03-cubecobra' and health['runtime'] == 'rust-single-binary', health
assert health['ui'] == 'embedded' and health['ui_assets'] >= 1 and health['catalogue_cards'] == 11, health
ui = req('GET', '/', raw=True)[2].decode()
assert 'CubeCobra local port' in ui and '<form' in ui and '--accent' in ui and '(max-width: 720px)' in ui and 'minmax(0, 1fr)' in ui, 'embedded UI missing markers'
assert all(m in ui for m in ['class="hero"', 'id="cube-list" class="cube-grid"', 'id="cube-view"', 'id="pack-view"', 'id="analytics-view"', 'id="tags-view"', 'id="history-view"', 'aria-expanded', 'position: sticky', 'id="toast"']), 'embedded UI missing parity-close markers'
assert jget('/api/definitely-missing', 404)['code'] == 'not_found'

assert jget('/api/cubes?q=owner:fixture%20tag:fixture')['total'] == 1
fx = jget('/api/cubes/fixture-cube')
assert len(fx['cards']['mainboard']) == 3 and len(fx['cards']['maybeboard']) == 1, fx['boards']
export = jget('/api/cubes/fixture-cube/export.csv') if False else req('GET', '/api/cubes/fixture-cube/export.csv', raw=True)[2].decode()
assert export == fixture_csv, 'HTTP export.csv differs from fixture'
assert jget('/api/cubes/fixture-cube/analytics?board=mainboard')['count'] == 3
assert jget('/api/cubes/fixture-cube/legality?board=mainboard')['summary']['modern']['legal'] >= 1

cube = jsend('POST', '/api/cubes', {'name': 'HTTP Cube', 'owner': 'web', 'visibility': 'private', 'slug': 'http-cube'})
cid = cube['id']
assert jsend('GET', f'/api/cubes/{cid}', code=404)['code'] == 'not_found'
assert jsend('GET', f'/api/cubes/{cid}?user=web')['id'] == cid
pub = jsend('POST', f'/api/cubes/{cid}/publish', {'visibility': 'public', 'slug': 'http-cube-pub', 'user': 'web'})
assert pub['slug'] == 'http-cube-pub' and pub['visibility'] == 'public', pub
assert jsend('POST', f'/api/cubes/{cid}/publish', {'visibility': 'public', 'user': 'other'}, code=403)['code'] == 'forbidden'

real = jsend('POST', f'/api/cubes/{cid}/cards', {'name': 'Mesa Enchantress', 'category': 'Creatures', 'tags': ['smoke', 'creature'], 'notes': 'http', 'user': 'web'})
row_real = real['card']['index']
assert real['card']['oracle_id'], real
custom = jsend('POST', f'/api/cubes/{cid}/cards/custom', {'name': 'HTTP Golem', 'type_line': 'Artifact Creature — Golem', 'cmc': 3, 'colors': ['R'], 'tags': ['smoke', 'custom'], 'user': 'web'})
row_custom = custom['card']['index']
assert custom['card']['custom'] is True
tok = jsend('POST', f'/api/cubes/{cid}/tokens', {'name': 'HTTP Token', 'type_line': 'Token Creature — Golem', 'token_of': 'HTTP Golem', 'user': 'web'})
assert tok['card']['token'] is True
assert jget(f'/api/cubes/{cid}/cards?filter=tag:smoke&user=web')['total'] == 2
assert jsend('GET', f'/api/cubes/{cid}/cards?filter=%22unterminated&user=web', code=400)['code'] == 'bad_query'
edited = jsend('PATCH', f'/api/cubes/{cid}/cards/{row_real}', {'board': 'maybeboard', 'notes': 'moved', 'user': 'web'})
assert edited['card']['board'] == 'maybeboard'
assert jsend('DELETE', f'/api/cubes/{cid}/cards/{row_custom}?user=web')['removed']['name'] == 'HTTP Golem'
cats = jget(f'/api/cubes/{cid}/categories?user=web')
assert any(n['path'] == 'Creatures' for n in cats['tree']), cats
assert jget(f'/api/cubes/{cid}/analytics?board=mainboard&user=web')['count'] >= 1
assert jget(f'/api/cubes/{cid}/legality?board=maybeboard&user=web')['cards']

cl = jget(f'/api/cubes/{cid}/changelog?user=web')
assert cl['total'] >= 4, cl
latest = cl['data'][0]
assert 'Mainboard:' in latest['text'], latest
assert jget(f'/api/cubes/{cid}/changelog/{latest["id"]}?user=web')['id'] == latest['id']
text = req('GET', f'/api/cubes/{cid}/changelog/{latest["id"]}/text?user=web', raw=True)[2].decode()
assert text == latest['text'], 'changelog text route mismatch'
assert jget(f'/api/cubes/{cid}/snapshot/1?user=web')['mainboard'] == []
diff = jget(f'/api/cubes/{cid}/diff?from=1&to=2&user=web')
assert diff['boards']['mainboard']['added'][0]['name'] == 'Mesa Enchantress', diff
assert jsend('POST', f'/api/cubes/{cid}/restore', {'version': 4, 'user': 'web'})['restored_version'] == 4

sp1 = jget(f'/api/cubes/{cid}/sample-pack?seed=http-seed&size=15&user=web')
sp2 = jget(f'/api/cubes/{cid}/sample-pack?seed=http-seed&size=15&user=web')
assert sp1 == sp2 and len(sp1['pack']) == 3, sp1
daily = jget(f'/api/cubes/{cid}/p1p1?date=2026-02-02&user=web')
assert daily['pack'] and daily['total_votes'] == 0, daily
voted = jsend('POST', f'/api/cubes/{cid}/p1p1/2026-02-02/vote', {'user': 'voter', 'card': daily['pack'][0]['name']})
assert voted['total_votes'] == 1, voted
assert jget(f'/api/cubes/{cid}/p1p1?date=2026-02-02&user=web')['total_votes'] == 1
bot = jsend('POST', f'/api/cubes/{cid}/bot-draft', {'bots': 2, 'rounds': 1, 'seed': 'http-bot', 'user': 'web'})
assert bot['total_picks'] == 30 and bot['log']['version'] == '2.1', bot
picks_raw = json.dumps([
    {'user': 'alice', 'pack_id': 'p1', 'pick_number': 1, 'card': 'Mesa Enchantress'},
    {'user': 'bob', 'pack_id': 'p2', 'pick_number': 1, 'card': 'HTTP Token'}
])
pr = jsend('POST', f'/api/cubes/{cid}/pick-records', {'raw': picks_raw, 'user': 'web'})
assert pr['imported'] == 2, pr
stats = jget(f'/api/cubes/{cid}/pick-stats?user=web')
assert stats['total_picks'] == 2 and stats['first_picks'] == 2, stats
cmp = jget('/api/compare?cube_a=fixture-cube&cube_b=http-cube-pub')
assert cmp['counts']['cube_a_mainboard'] == 3, cmp

tags = jget('/api/tags')
assert any(t['tag'] == 'smoke' and t['cubes'] >= 1 for t in tags['tags']), tags
tagpage = jget('/api/tags/removal')
assert len(tagpage['cards']) == 1 and len(tagpage['cubes']) >= 1, tagpage

assert jsend('POST', '/api/users', {'name': 'alice', 'display_name': 'Alice', 'bio': 'curator'})['display_name'] == 'Alice'
assert jget('/api/users/alice')['name'] == 'alice'
assert jsend('GET', '/api/users/nobody', code=404)['code'] == 'not_found'
post = jsend('POST', '/api/blog', {'user': 'alice', 'title': 'HTTP post', 'body': 'Hello', 'cube_id': cid})
assert jsend('POST', f'/api/blog/{post["id"]}/comments', {'user': 'bob', 'body': 'Nice'})['post_id'] == post['id']
assert len(jget(f'/api/blog/{post["id"]}')['comments']) == 1
thread = jsend('POST', '/api/forum', {'user': 'alice', 'title': 'HTTP thread', 'body': 'Question'})
assert jsend('POST', f'/api/forum/{thread["id"]}/posts', {'user': 'bob', 'body': 'Reply'})['thread_id'] == thread['id']
assert len(jget(f'/api/forum/{thread["id"]}')['posts']) == 1
assert jget('/api/forum')['total'] == 1

room = jsend('POST', '/api/draft-rooms', {'cube_id': 'http-cube-pub', 'owner': 'web', 'name': 'HTTP room', 'seats': 2, 'seed': 'http-room'})
rid = room['id']
jsend('POST', f'/api/draft-rooms/{rid}/join', {'name': 'alice'})
jsend('POST', f'/api/draft-rooms/{rid}/join', {'name': 'bob'})
assert jsend('POST', f'/api/draft-rooms/{rid}/join', {'name': 'carol'}, code=409)['code'] == 'conflict'
started = jsend('POST', f'/api/draft-rooms/{rid}/start', {'user': 'web'})
assert started['status'] == 'drafting', started
alice_card = started['players'][0]['pack'][0]['name']
bob_card = started['players'][1]['pack'][0]['name']
after_a = jsend('POST', f'/api/draft-rooms/{rid}/pick', {'name': 'alice', 'card': alice_card})
assert len(after_a['players'][0]['picks']) == 1 and after_a['rotations'] == 0
after_b = jsend('POST', f'/api/draft-rooms/{rid}/pick', {'name': 'bob', 'card': bob_card})
assert after_b['rotations'] == 1 and len(after_b['players'][1]['picks']) == 1
state = jget(f'/api/draft-rooms/{rid}')
assert state['status'] == 'drafting' and state['players'][0]['pick_count'] == 1

assert jsend('POST', f'/api/cubes/{cid}/like', {'user': 'web'})['like_count'] == 1
assert jsend('DELETE', f'/api/cubes/{cid}/like', {'user': 'web'})['like_count'] == 0
assert jsend('POST', f'/api/cubes/{cid}/follow', {'user': 'web'})['followed'] is True
assert len(jget('/api/users/web/following')['data']) == 1

assert jsend('POST', f'/api/cubes/{cid}/cards', {'user': 'web'}, code=404)['code'] == 'not_found'
prov = jget('/api/provenance')
assert any(p['source'] == 'http:pick-records' for p in prov['data']), prov
print('smoke: HTTP walk PASS (healthz/UI/404/browse/ownership/visibility/cards/custom/tokens/filter/errors/categories/analytics/legality/changelog/snapshot/diff/restore/sample-pack/p1p1/bot-draft/picks/compare/tags/users/blog/forum/draft-room/likes/follows/provenance)')
PY
kill "$SERVER_PID" 2>/dev/null || true
wait "$SERVER_PID" 2>/dev/null || true
SERVER_PID=""

bash "$ROOT/scripts/mutate-p03-cubecobra.sh"
echo "P03 gate: PASS"
