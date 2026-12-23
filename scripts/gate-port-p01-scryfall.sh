#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P01-scryfall.csv')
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
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out={sum(r["status"]=="out-of-scope" for r in rows)}')
PY
cargo test -p port-p01-scryfall --quiet
cargo build --release -p port-p01-scryfall
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p01-scryfall"
SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p01-smoke.XXXXXX")"
trap 'rm -rf "$SMOKE_DIR"' EXIT
PORT="$(python3 - <<'PY'
import socket
s=socket.socket(); s.bind(('127.0.0.1',0)); print(s.getsockname()[1]); s.close()
PY
)"
"$BIN" --headless --data-dir "$SMOKE_DIR/data" search 'set:mdd' > "$SMOKE_DIR/search.json"
"$BIN" --headless --data-dir "$SMOKE_DIR/data" named --exact 'Abrupt Decay' > "$SMOKE_DIR/named.json"
"$BIN" --headless --data-dir "$SMOKE_DIR/data" export "$SMOKE_DIR/export.jsonl"
"$BIN" --data-dir "$SMOKE_DIR/data" serve --addr "127.0.0.1:$PORT" > "$SMOKE_DIR/server.log" 2>&1 &
SERVER_PID=$!
trap 'rm -rf "$SMOKE_DIR"; kill "$SERVER_PID" 2>/dev/null || true' EXIT
python3 - "$PORT" "$SMOKE_DIR" <<'PY'
import json, sys, time, urllib.request, urllib.error
port, smoke = sys.argv[1], sys.argv[2]
base = f'http://127.0.0.1:{port}'
for _ in range(100):
    try:
        urllib.request.urlopen(base + '/healthz', timeout=1).read(); break
    except Exception:
        time.sleep(0.1)
else:
    raise SystemExit('server did not start')

def get(path, code=200):
    try:
        r = urllib.request.urlopen(base + path, timeout=5)
        status = r.status; data = r.read()
    except urllib.error.HTTPError as e:
        status = e.code; data = e.read()
    if status != code:
        raise SystemExit(f'{path}: HTTP {status} expected {code}: {data[:200]!r}')
    return data

def jget(path, code=200):
    return json.loads(get(path, code))

health = jget('/healthz')
assert health['status'] == 'ok' and health['port'] == 'p01-scryfall', health
search = jget('/cards/search?q=set:mdd')
assert search['object'] == 'list' and search['total_cards'] == 3, search
named = jget('/cards/named?exact=Abrupt%20Decay')
fixture = [json.loads(l) for l in open('crates/port-p01-scryfall/fixtures/cards.jsonl') if l.strip()]
expected = next(c for c in fixture if c['name'] == 'Abrupt Decay')
assert named == expected, 'named card differs from exact fixture'
for path in ['/cards/' + expected['id'], '/cards/' + expected['oracle_id']]:
    card = jget(path)
    assert card['id'] == expected['id'], path
assert jget('/cards/' + expected['id'] + '/rulings')['object'] == 'list'
assert jget('/cards/' + expected['id'] + '/legalities')['object'] == 'legalities'
assert jget('/sets')['object'] == 'list'
assert jget('/sets/mdd')['code'] == 'mdd'
assert jget('/symbology')['object'] == 'list'
assert jget('/catalog/rarities')['object'] == 'catalog'
assert jget('/bulk-data')['object'] == 'list'
assert jget('/prices')['object'] == 'list'
assert jget('/cards/autocomplete?q=dark')['data'] == ['The Darkhold']
assert jget('/cards/search?q=name:%22unterminated', 400)['code'] == 'bad_query'
assert jget('/cards/search?q=name:Darkhold%20cmc%3C%3D3')['total_cards'] == 1
assert jget('/cards/named?exact=Definitely%20Missing', 404)['code'] == 'not_found'
manifest = json.loads((urllib.request.urlopen(urllib.request.Request(base + '/cards/manifest', data=b'{}', headers={'Content-Type':'application/json'}, method='POST'), timeout=5)).read())
assert manifest['object'] == 'manifest'
assert jget('/cards/migrations')['object'] == 'list'
ui = get('/').decode()
assert '<form' in ui and 'Scryfall' in ui and '<style' in ui and '@media' in ui and '--bg' in ui
for needle in ['Advanced Search','Syntax Guide','All Sets','Random Card','id="advanced-panel"','id="syntax-panel"','id="sets-panel"','id="random-panel"','aria-label="Primary"','data-action="advanced"','data-action="syntax"','data-action="sets"','data-action="random"','data-workflow=sets-panel']:
    assert needle in ui, f'UI missing {needle}'
print('smoke walk: p01-scryfall CLI search/named/export + HTTP health/cards/sets/symbology/catalog/bulk/prices/autocomplete/errors/manifest/migrations/UI PASS')
PY
bash "$ROOT/scripts/mutate-p01-scryfall.sh"
echo "P01 gate: PASS"
