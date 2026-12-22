#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="$PWD/target"
python3 - <<'PY'
import csv, hashlib, sys
from pathlib import Path
p = Path('parity/P02-archidekt.csv')
rows = list(csv.DictReader(p.open()))
required = ['id','upstream','surface','behavior','test','status','evidence']
if len(rows) != 23:
    sys.exit(f'expected 23 P02 parity rows, got {len(rows)}')
if list(rows[0].keys()) != required:
    sys.exit(f'bad columns: {list(rows[0].keys())}')
allowed = {'pass','blocked','out-of-scope'}
for r in rows:
    for k in required:
        if not (r.get(k) or '').strip():
            sys.exit(f'empty {k} in {r.get("id")}')
    if r['status'] not in allowed:
        sys.exit(f'bad status in {r["id"]}: {r["status"]}')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out={sum(r["status"]=="out-of-scope" for r in rows)}')
for fixture in ['crates/port-p02-archidekt/fixtures/cards.jsonl',
                'crates/port-p02-archidekt/migrations/0001_init.sql',
                'crates/port-p02-archidekt/assets/ui.html']:
    data = Path(fixture).read_bytes()
    print(f'fixture {fixture}: sha256={hashlib.sha256(data).hexdigest()} bytes={len(data)}')
PY
cargo test -p port-p02-archidekt --quiet
cargo build --release -p port-p02-archidekt
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p02-archidekt"
SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p02-smoke.XXXXXX")"
PORT="$(python3 - <<'PY'
import socket
s=socket.socket(); s.bind(('127.0.0.1',0)); print(s.getsockname()[1]); s.close()
PY
)"
SERVER_PID=""
trap 'rm -rf "$SMOKE_DIR"; if [ -n "$SERVER_PID" ]; then kill "$SERVER_PID" 2>/dev/null || true; fi' EXIT
DATA="$SMOKE_DIR/data"
"$BIN" --version > "$SMOKE_DIR/version.txt"
"$BIN" --headless --data-dir "$DATA" register alice pw --display-name Alice > "$SMOKE_DIR/register.json"
"$BIN" --headless --data-dir "$DATA" login alice pw > "$SMOKE_DIR/login.json"
TOKEN="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["token"])' "$SMOKE_DIR/login.json")"
"$BIN" --headless --data-dir "$DATA" deck-create alice "Gate deck" --format modern --visibility public --folder modern/aggro --tags aggro,burn --description "gate smoke deck" > "$SMOKE_DIR/deck.json"
DECK="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["id"])' "$SMOKE_DIR/deck.json")"
"$BIN" --headless --data-dir "$DATA" card-add "$DECK" "Abrupt Decay" --qty 4 --board main --category Removal --tags instant,removal --note "gate smoke" --owner alice > "$SMOKE_DIR/add1.json"
"$BIN" --headless --data-dir "$DATA" card-add "$DECK" "Swarmyard" --qty 4 --board side --owner alice > "$SMOKE_DIR/add2.json"
"$BIN" --headless --data-dir "$DATA" card-add "$DECK" "Mesa Enchantress" --qty 2 --board considering --owner alice > "$SMOKE_DIR/add3.json"
"$BIN" --headless --data-dir "$DATA" category-rule-add "$DECK" "Removal" --operator any --field tag --values instant --color "#cc3333" --owner alice > "$SMOKE_DIR/rule.json"
"$BIN" --headless --data-dir "$DATA" category-apply "$DECK" --owner alice > "$SMOKE_DIR/apply.json"
"$BIN" --headless --data-dir "$DATA" stats "$DECK" > "$SMOKE_DIR/stats.json"
"$BIN" --headless --data-dir "$DATA" legality "$DECK" modern > "$SMOKE_DIR/legality.json"
"$BIN" --headless --data-dir "$DATA" playtest "$DECK" --seed 42 --hand-size 7 > "$SMOKE_DIR/playtest.json"
"$BIN" --headless --data-dir "$DATA" goldfish "$DECK" --seed 42 --turns 5 > "$SMOKE_DIR/goldfish.json"
"$BIN" --headless --data-dir "$DATA" share "$DECK" --owner alice > "$SMOKE_DIR/share.json"
SHARE_TOKEN="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["share_token"])' "$SMOKE_DIR/share.json")"
"$BIN" --headless --data-dir "$DATA" share-get "$SHARE_TOKEN" > "$SMOKE_DIR/share_get.json"
"$BIN" --headless --data-dir "$DATA" versions "$DECK" > "$SMOKE_DIR/versions.json"
"$BIN" --headless --data-dir "$DATA" compare "$DECK" "$DECK" > "$SMOKE_DIR/compare.json"
"$BIN" --headless --data-dir "$DATA" diff "$DECK" 1 2 > "$SMOKE_DIR/diff.json"
"$BIN" --headless --data-dir "$DATA" export-deck "$DECK" "$SMOKE_DIR/export_deck.json" --format json > "$SMOKE_DIR/export.json"
"$BIN" --headless --data-dir "$DATA" export-deck "$DECK" "$SMOKE_DIR/deck.txt" --format text > "$SMOKE_DIR/export_text.json"
"$BIN" --headless --data-dir "$DATA" import-deck bob "$SMOKE_DIR/export_deck.json" --name "Imported deck" > "$SMOKE_DIR/import_deck.json"
"$BIN" --headless --data-dir "$DATA" collection-create alice Binder > "$SMOKE_DIR/collection.json"
COLL="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["id"])' "$SMOKE_DIR/collection.json")"
"$BIN" --headless --data-dir "$DATA" collection-add "$COLL" "Abrupt Decay" --qty 2 > "$SMOKE_DIR/collection_add.json"
"$BIN" --headless --data-dir "$DATA" deck-get "$DECK" --collection "$COLL" > "$SMOKE_DIR/owned.json"
"$BIN" --headless --data-dir "$DATA" comment "$DECK" bob "gate smoke comment" > "$SMOKE_DIR/comment.json"
"$BIN" --headless --data-dir "$DATA" like "$DECK" bob > "$SMOKE_DIR/like.json"
"$BIN" --headless --data-dir "$DATA" notifications alice --token "$TOKEN" > "$SMOKE_DIR/notifications.json"
"$BIN" --headless --data-dir "$DATA" activity --user alice > "$SMOKE_DIR/activity.json"
"$BIN" --headless --data-dir "$DATA" folders --owner alice > "$SMOKE_DIR/folders.json"
"$BIN" --headless --data-dir "$DATA" --export "$SMOKE_DIR/library.json" deck-list --owner alice > /dev/null
"$BIN" --headless --data-dir "$SMOKE_DIR/data-import" --import "$SMOKE_DIR/export_deck.json" deck-list --owner local > "$SMOKE_DIR/global_import.json"
python3 - "$SMOKE_DIR" "$DECK" "$COLL" "$SHARE_TOKEN" <<'PY'
import csv, json, sys
from pathlib import Path
smoke = Path(sys.argv[1]); deck_id = int(sys.argv[2]); coll_id = int(sys.argv[3]); share_token = sys.argv[4]
load = lambda name: json.loads((smoke/name).read_text())
parity = {r['id']: r for r in csv.DictReader(open('parity/P02-archidekt.csv'))}
assert len(parity) == 23
assert (smoke/'version.txt').read_text().startswith('port-p02-archidekt ')
reg = load('register.json'); assert reg['username'] == 'alice' and 'password_hash' not in reg
login = load('login.json'); assert login['token']
deck = load('deck.json'); assert deck['id'] == deck_id and deck['folder'] == 'modern/aggro'
add1 = load('add1.json'); assert len(add1['cards']) == 1
apply = load('apply.json'); assert apply['matched'] >= 1
stats = load('stats.json'); assert stats['total_cards'] == 4 and stats['land_count'] == 0 and stats['average_cmc'] == 2.0
legality = load('legality.json'); assert legality['format'] == 'modern' and legality['legal'] is False
assert any(e['code'] == 'too_few_cards' for e in legality['errors'])
assert not any(e['code'] == 'illegal_card' for e in legality['errors'])
pt = load('playtest.json'); assert len(pt['state']['hand']) == 4 and pt['state']['library'] == []
gf = load('goldfish.json'); assert gf['opening_hand_size'] == 4 and gf['turns'] == 5
share = load('share.json'); assert share['share_token'] == share_token and share['share_url'].endswith(share_token)
share_get = load('share_get.json'); assert share_get['shared'] is True and len(share_get['cards']) == 3
versions = load('versions.json'); assert versions['count'] >= 6
compare = load('compare.json'); assert compare['identical'] is True
diff = load('diff.json'); assert diff['from'] == 1 and diff['to'] == 2 and diff['added']
exported = load('export_deck.json'); assert exported['schema'] == 'archidekt-port-deck-v1'
assert exported['source'] == 'local-clean-room-port' and len(exported['cards']) == 3
assert '4 Abrupt Decay' in (smoke/'deck.txt').read_text()
imported = load('import_deck.json'); assert imported['owner'] == 'bob' and len(imported['cards']) == 3
coll = load('collection.json'); assert coll['owner'] == 'alice'
owned = load('owned.json'); assert owned['ownership']['collection_id'] == coll_id
assert owned['ownership']['total_cards'] == 4 and owned['ownership']['owned_cards'] == 2
assert owned['ownership']['percent_owned'] == 50.0
decay = next(c for c in owned['cards'] if c['name'] == 'Abrupt Decay')
assert decay['owned'] is False and decay['owned_qty'] == 2 and decay['board'] == 'main'
comments = load('comment.json'); assert comments['author'] == 'bob'
liked = load('like.json'); assert liked['likes'] == 1
notes = load('notifications.json'); assert notes['count'] == 2
activity = load('activity.json'); assert activity['count'] > 0
folders = load('folders.json'); assert folders['tree'][0]['path'] == 'modern'
assert folders['tree'][0]['children'][0]['path'] == 'modern/aggro'
lib = load('library.json'); assert lib['schema'] == 'archidekt-port-library-v1' and lib['count'] == 2
global_import = load('global_import.json'); assert global_import['count'] == 1 and global_import['decks'][0]['name'] == 'Gate deck'
print('CLI smoke: p02-archidekt accounts/decks/boards/categories/stats/legality/playtest/goldfish/share/versions/compare/diff/import-export/collections/owned/notifications/activity/folders/global-import PASS')
PY
"$BIN" --data-dir "$DATA" serve --addr "127.0.0.1:$PORT" > "$SMOKE_DIR/server.log" 2>&1 &
SERVER_PID=$!
python3 - "$PORT" "$SMOKE_DIR" "$DECK" "$COLL" "$SHARE_TOKEN" "$TOKEN" <<'PY'
import json, sys, time, urllib.request, urllib.error
from pathlib import Path
port, smoke, deck_id, coll_id, share_token, token = sys.argv[1], Path(sys.argv[2]), int(sys.argv[3]), int(sys.argv[4]), sys.argv[5], sys.argv[6]
base = f'http://127.0.0.1:{port}'
for _ in range(100):
    try:
        urllib.request.urlopen(base + '/healthz', timeout=1).read(); break
    except Exception:
        time.sleep(0.1)
else:
    raise SystemExit('server did not start')

def req(path, method='GET', body=None, headers=None, code=200):
    data = None if body is None else json.dumps(body).encode()
    h = {'Content-Type': 'application/json'}
    if headers: h.update(headers)
    r = urllib.request.Request(base + path, data=data, headers=h, method=method)
    try:
        resp = urllib.request.urlopen(r, timeout=5)
        status = resp.status; raw = resp.read()
    except urllib.error.HTTPError as e:
        status = e.code; raw = e.read()
    if status != code:
        raise SystemExit(f'{method} {path}: HTTP {status} expected {code}: {raw[:300]!r}')
    return raw

def jreq(path, method='GET', body=None, headers=None, code=200):
    return json.loads(req(path, method, body, headers, code))

health = jreq('/healthz')
assert health['status'] == 'ok' and health['port'] == 'p02-archidekt' and health['cards'] == 11
meta = jreq('/api/meta')
assert meta['clean_room'] is True and meta['schema'] == 'archidekt-port-deck-v1' and len(meta['fixture_sha256']) == 64
listed = jreq('/api/decks?owner=alice')
assert listed['count'] == 1 and listed['decks'][0]['id'] == deck_id
view = jreq(f'/api/decks/{deck_id}?collection={coll_id}')
assert len(view['cards']) == 3 and view['ownership']['percent_owned'] == 50.0
assert view['totals']['tcgplayer']['total'] == 7.56
assert view['category_rules'] and view['categories']
stats = jreq(f'/api/decks/{deck_id}/stats')
assert stats['total_cards'] == 4 and stats['average_cmc'] == 2.0
leg = jreq(f'/api/decks/{deck_id}/legality?format=modern')
assert leg['legal'] is False and any(e['code'] == 'too_few_cards' for e in leg['errors'])
badleg = jreq(f'/api/decks/{deck_id}/legality?format=bogus', code=400)
assert badleg['object'] == 'error' and badleg['code'] == 'bad_format'
pt = jreq(f'/api/decks/{deck_id}/playtest/start', 'POST', {'seed': 42, 'hand_size': 7})
assert len(pt['state']['hand']) == 4 and pt['state']['library'] == []
sid = pt['id']
drawn = jreq(f'/api/decks/{deck_id}/playtest/{sid}/draw', 'POST', {})
assert drawn['drawn'] is None and drawn['state']['hand'] == pt['state']['hand']
turned = jreq(f'/api/decks/{deck_id}/playtest/{sid}/turn', 'POST', {})
assert turned['state']['turn'] == 2
gf = jreq(f'/api/decks/{deck_id}/goldfish?seed=42&turns=5')
assert gf['opening_hand_size'] == 4 and gf['turns'] == 5
assert jreq(f'/api/decks/{deck_id}/versions')['count'] >= 6
assert jreq(f'/api/decks/{deck_id}/compare/{deck_id}')['identical'] is True
diff = jreq(f'/api/decks/{deck_id}/diff?from=1&to=2')
assert diff['from'] == 1 and diff['to'] == 2 and diff['added']
shared = jreq(f'/api/share/{share_token}')
assert shared['shared'] is True and len(shared['cards']) == 3
comments = jreq(f'/api/decks/{deck_id}/comments')
assert comments['count'] == 1 and comments['comments'][0]['body'] == 'gate smoke comment'
jreq(f'/api/decks/{deck_id}/comments', 'POST', {'body': 'http comment'}, {'X-Session-Token': token}, 200)
assert jreq(f'/api/decks/{deck_id}/comments')['count'] == 2
like = jreq(f'/api/decks/{deck_id}/like', 'POST', {'user': 'bob'})
assert like['likes'] == 1
assert jreq(f'/api/decks/{deck_id}/like?user=bob', 'DELETE', code=200)['likes'] == 0
notes = jreq('/api/notifications?user=alice')
assert notes['count'] >= 2
act = jreq('/api/activity?user=alice')
assert act['count'] > 0
browse = jreq('/api/browse?q=Gate%20deck')
gate_deck = next(d for d in browse['decks'] if d['name'] == 'Gate deck')
assert gate_deck['total_cards'] == 4
folders = jreq('/api/folders?owner=alice')
assert folders['tree'][0]['children'][0]['path'] == 'modern/aggro'
cards = jreq('/api/cards?q=decay')
assert cards['total_cards'] == 1 and cards['data'][0]['prices']['tcgplayer'] == 1.89
assert jreq('/api/cards/Abrupt%20Decay')['name'] == 'Abrupt Decay'
colls = jreq('/api/collections?owner=alice')
assert colls['count'] == 1
# Accounts + settings over HTTP.
reg = jreq('/api/register', 'POST', {'username': 'charlie', 'password': 'pw', 'display_name': 'Charlie'})
assert reg['username'] == 'charlie'
login = jreq('/api/login', 'POST', {'username': 'charlie', 'password': 'pw'})
charlie = login['token']
settings = jreq('/api/users/charlie/settings', 'POST', {'token': charlie, 'display_name': 'Charlie B', 'bio': 'smoke', 'settings': {'comment_notifications': False}})
assert settings['display_name'] == 'Charlie B' and settings['settings']['comment_notifications'] is False
# Deck CRUD + category rule + board move over HTTP.
newdeck = jreq('/api/decks', 'POST', {'name': 'HTTP deck', 'format': 'modern', 'folder': 'http/test', 'tags': ['api']}, {'X-Session-Token': charlie})
nid = newdeck['id']
assert newdeck['owner'] == 'charlie'
jreq(f'/api/decks/{nid}/cards', 'POST', {'name': 'Abrupt Decay', 'qty': 4, 'board': 'main', 'tags': ['instant']}, {'X-Session-Token': charlie})
jreq(f'/api/decks/{nid}/cards', 'POST', {'name': 'Swarmyard', 'qty': 2, 'board': 'side'}, {'X-Session-Token': charlie})
rule = jreq(f'/api/decks/{nid}/category-rules', 'POST', {'category': 'Instant Removal', 'operator': 'all', 'field': 'tag', 'values': ['instant'], 'color': '#00aa88'}, {'X-Session-Token': charlie})
assert rule['category'] == 'Instant Removal'
applied = jreq(f'/api/decks/{nid}/category-rules/apply', 'POST', {}, {'X-Session-Token': charlie})
assert applied['matched'] == 1
catlist = jreq(f'/api/decks/{nid}/categories')
assert catlist['categories'][0]['color'] == '#00aa88'
moved = jreq(f'/api/decks/{nid}/cards/move', 'POST', {'name': 'Swarmyard', 'from_board': 'side', 'to_board': 'maybeboard'}, {'X-Session-Token': charlie})
assert any(c['name'] == 'Swarmyard' and c['board'] == 'maybeboard' for c in moved['cards'])
removed = jreq(f'/api/decks/{nid}/cards/remove', 'POST', {'name': 'Swarmyard'}, {'X-Session-Token': charlie})
assert all(c['name'] != 'Swarmyard' for c in removed['cards'])
forked = jreq(f'/api/decks/{nid}/fork', 'POST', {'new_owner': 'alice'})
assert forked['forked_from'] == nid and forked['owner'] == 'alice'
# Permission-gated URL import over HTTP.
denied = jreq('/api/import/url', 'POST', {'owner': 'charlie', 'url': 'http://127.0.0.1:9/x', 'permission': False}, code=403)
assert denied['code'] == 'permission_required'
netdenied = jreq('/api/import/url', 'POST', {'owner': 'charlie', 'url': 'http://127.0.0.1:9/x', 'permission': True}, code=403)
assert netdenied['code'] == 'network_disabled'
url_deck = jreq('/api/import/url', 'POST', {'owner': 'charlie', 'url': f'file://{smoke}/deck.txt', 'permission': True, 'name': 'HTTP URL import'})
assert len(url_deck['cards']) == 3 and url_deck['imported_from_url'].startswith('file://')
# Deck import/export routes.
exported = jreq(f'/api/decks/{deck_id}/export')
assert exported['schema'] == 'archidekt-port-deck-v1'
text = req(f'/api/decks/{deck_id}/export?shape=text').decode()
assert '4 Abrupt Decay' in text
imp = jreq('/api/decks/import', 'POST', {'owner': 'charlie', 'shape': 'text', 'data': '2 Abrupt Decay\nSideboard\n1 Swarmyard\n', 'name': 'HTTP text import'})
assert len(imp['cards']) == 2
# Error envelopes and UI.
nf = jreq('/api/decks/99999', code=404)
assert nf['object'] == 'error' and nf['status'] == 404 and nf['code'] == 'deck_not_found'
nf2 = jreq('/api/does-not-exist', code=404)
assert nf2['object'] == 'error' and nf2['code'] == 'not_found'
ui = req('/').decode()
assert '<title>Archidekt port (P02)' in ui and '<form' in ui and '--accent:#f58a1f' in ui and '(max-width:720px)' in ui
for marker in ['draggable=true', 'playtest-table', 'folder-tree', 'board-tabs', 'category-tree', 'settings-form', 'import-text', 'data-board="command"', 'owned']:
    assert marker in ui, f'UI missing {marker}'
assert 'Browse &amp; discover' in ui and req('/browse').decode() == ui
print('HTTP smoke: p02-archidekt health/meta/decks/boards/categories/stats/legality/playtest/goldfish/versions/compare/diff/share/comments/likes/notifications/activity/browse/folders/cards/collections/accounts/settings/fork/import-url/import-export/errors/UI PASS')
PY
kill "$SERVER_PID" 2>/dev/null || true
wait "$SERVER_PID" 2>/dev/null || true
SERVER_PID=""
bash "$ROOT/scripts/mutate-p02-archidekt.sh"
echo "P02 gate: PASS"
