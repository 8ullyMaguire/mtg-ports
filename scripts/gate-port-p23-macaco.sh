#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
CRATE="crates/port-p23-macaco"

echo "== parity matrix =="
python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P23-macaco.csv')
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
expected = [f'P23-{i:02d}' for i in range(1, 13)]
if ids != expected:
    sys.exit(f'expected 12 inventory rows P23-01..P23-12, got {ids}')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out={sum(r["status"]=="out-of-scope" for r in rows)}')
for r in rows:
    if r['status'] != 'pass':
        print(f'  {r["status"]}: {r["id"]} -> {r["evidence"][:160]}')
PY

echo "== fixture hashes =="
sha256sum "$CRATE/fixtures/metadata.json" "$CRATE/fixtures/sets.json" "$CRATE/fixtures/sample-manifest.json" "$CRATE/fixtures/backside.jpg" "$CRATE/fixtures/images/sol-ring.jpg" "$CRATE/fixtures/golden/export-macaco.txt" "$CRATE/migrations/0001_init.sql"

echo "== unit tests =="
cargo test -p port-p23-macaco --quiet

echo "== release build =="
cargo build --release -p port-p23-macaco
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p23-macaco"
test -x "$BIN"

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p23-smoke.XXXXXX")"
SERVER_PID=""
cleanup() {
  rm -rf "$SMOKE_DIR"
  if [ -n "$SERVER_PID" ]; then kill "$SERVER_PID" 2>/dev/null || true; fi
}
trap cleanup EXIT

echo "== CLI smoke (actual release binary) =="
"$BIN" --version | grep -q '^port-p23-macaco '
DATA="$SMOKE_DIR/data"
FIXTURE_METADATA="$CRATE/fixtures/metadata.json"
FIXTURE_MANIFEST="$CRATE/fixtures/sample-manifest.json"
FIXTURE_JPEG="$CRATE/fixtures/images/sol-ring.jpg"
META_SHA="$(sha256sum "$FIXTURE_METADATA" | awk '{print $1}')"
MANIFEST_SHA="$(sha256sum "$FIXTURE_MANIFEST" | awk '{print $1}')"
JPEG_SHA="$(sha256sum "$FIXTURE_JPEG" | awk '{print $1}')"
MAP_JSON="$(python3 - "$FIXTURE_METADATA" <<'PY'
import json,sys
d=json.load(open(sys.argv[1]))
print(len(d["data"]), sum(len(v) for v in d["data"].values()), len(d["locales"]))
PY
)"
read -r META_SETS META_CARDS META_LOCALES <<<"$MAP_JSON"

"$BIN" --headless --data-dir "$DATA" fixture "$SMOKE_DIR/coll" > "$SMOKE_DIR/fixture.json"
"$BIN" --headless --data-dir "$DATA" scan "$SMOKE_DIR/coll" --remember > "$SMOKE_DIR/scan.json"
"$BIN" --headless --data-dir "$DATA" collection --query "rarity=common" > "$SMOKE_DIR/filtered.json"
"$BIN" --headless --data-dir "$DATA" duplicates > "$SMOKE_DIR/duplicates.json"
"$BIN" --headless --data-dir "$DATA" sets > "$SMOKE_DIR/sets.json"
"$BIN" --headless --data-dir "$DATA" set-cards c21 > "$SMOKE_DIR/set_cards.json"
"$BIN" --headless --data-dir "$DATA" search "kultivieren" > "$SMOKE_DIR/search.json"
"$BIN" --headless --data-dir "$DATA" card c21 263 > "$SMOKE_DIR/card_de.json"
"$BIN" --headless --data-dir "$DATA" statistics > "$SMOKE_DIR/statistics.json"
"$BIN" --headless --data-dir "$DATA" preview --edition c21 --number 263 > "$SMOKE_DIR/preview.json"
"$BIN" --headless --data-dir "$DATA" settings > "$SMOKE_DIR/settings_default.json"
"$BIN" --headless --data-dir "$DATA" set-settings --language en --currency usd --theme glass --dark-mode dark --empty-folders false > "$SMOKE_DIR/settings_set.json"
"$BIN" --headless --data-dir "$DATA" settings > "$SMOKE_DIR/settings_persisted.json"
"$BIN" --headless --data-dir "$DATA" card c21 263 > "$SMOKE_DIR/card_en.json"
"$BIN" --headless --data-dir "$DATA" provenance > "$SMOKE_DIR/provenance.json"
"$BIN" --headless --data-dir "$DATA" imports > "$SMOKE_DIR/imports.json"

# Golden exports from the untouched fixture collection.
"$BIN" --headless --data-dir "$DATA" export "$SMOKE_DIR/export-macaco.txt" --format auto > "$SMOKE_DIR/export_macaco_meta.json"
"$BIN" --headless --data-dir "$DATA" export "$SMOKE_DIR/export-manabox.txt" --format manabox > "$SMOKE_DIR/export_manabox_meta.json"
"$BIN" --headless --data-dir "$DATA" export "$SMOKE_DIR/export-deckstats.txt" --format auto > "$SMOKE_DIR/export_deckstats_meta.json"
cmp "$SMOKE_DIR/export-macaco.txt" "$CRATE/fixtures/golden/export-macaco.txt"
cmp "$SMOKE_DIR/export-manabox.txt" "$CRATE/fixtures/golden/export-manabox.txt"
cmp "$SMOKE_DIR/export-deckstats.txt" "$CRATE/fixtures/golden/export-deckstats.txt"

# Cache import / list / check / delete and image plan.
"$BIN" --headless --data-dir "$DATA" cache --import-file "$FIXTURE_JPEG" --edition c21 --number 263 --language en --variant both > "$SMOKE_DIR/cache_import.json"
"$BIN" --headless --data-dir "$DATA" cache > "$SMOKE_DIR/cache_list.json"
"$BIN" --headless --data-dir "$DATA" cache --check > "$SMOKE_DIR/cache_check.json"
"$BIN" --headless --data-dir "$DATA" cache --delete 'full_[c21.263.en].jpg' --delete 'preview_[c21.263.en].jpg' > "$SMOKE_DIR/cache_delete.json"
"$BIN" --headless --data-dir "$DATA" cache > "$SMOKE_DIR/cache_after.json"
"$BIN" --headless --data-dir "$DATA" images c21 > "$SMOKE_DIR/images_c21.json"
"$BIN" --headless --data-dir "$DATA" images m21 > "$SMOKE_DIR/images_m21.json"

# Add, move, delete, mkdir, text imports.
"$BIN" --headless --data-dir "$DATA" add --edition m21 --number 168 --language de --folder Binder > "$SMOKE_DIR/add.json"
ADD_FILE="$SMOKE_DIR/coll/Binder/[m21.168.de](1).jpg"
test -f "$ADD_FILE"
ADD_SHA="$(sha256sum "$ADD_FILE" | awk '{print $1}')"
"$BIN" --headless --data-dir "$DATA" move --fsurl "$ADD_FILE" --folder Binder/Trade > "$SMOKE_DIR/move.json"
MOVED_FILE="$SMOKE_DIR/coll/Binder/Trade/[m21.168.de](1).jpg"
test -f "$MOVED_FILE"
test ! -e "$ADD_FILE"
test "$(sha256sum "$MOVED_FILE" | awk '{print $1}')" = "$ADD_SHA"
"$BIN" --headless --data-dir "$DATA" delete --fsurl "$MOVED_FILE" > "$SMOKE_DIR/delete.json"
test ! -e "$MOVED_FILE"
"$BIN" --headless --data-dir "$DATA" mkdir Binder/New > "$SMOKE_DIR/mkdir.json"
"$BIN" --headless --data-dir "$DATA" import-text "$CRATE/fixtures/import-macaco.txt" --folder Inbox > "$SMOKE_DIR/import_macaco.json"
"$BIN" --headless --data-dir "$DATA" import-text "$CRATE/fixtures/import-deckstats.dec" --folder Inbox --format auto > "$SMOKE_DIR/import_deckstats.json"

# Delver backup + mapping fixture DBs.
python3 - "$SMOKE_DIR" "$FIXTURE_JPEG" <<'PY'
import sqlite3, sys
smoke, jpeg = sys.argv[1], sys.argv[2]
img = open(jpeg, 'rb').read()
m = sqlite3.connect(f'{smoke}/mapping.sqlite')
m.executescript("CREATE TABLE editions (_id INTEGER PRIMARY KEY, tl_abb TEXT); CREATE TABLE cards (_id INTEGER PRIMARY KEY, number TEXT, edition INTEGER);")
m.execute("INSERT INTO editions VALUES (1,'C21')")
m.execute("INSERT INTO cards VALUES (10,'263',1)")
m.commit(); m.close()
b = sqlite3.connect(f'{smoke}/delver.sqlite')
b.executescript("CREATE TABLE lists (_id INTEGER PRIMARY KEY, name TEXT); CREATE TABLE cards (_id INTEGER PRIMARY KEY, list INTEGER, card INTEGER, foil INTEGER, language TEXT, quantity INTEGER, image BLOB);")
b.execute("INSERT INTO lists VALUES (1,'Trade/Binder')")
b.execute("INSERT INTO cards VALUES (1,1,10,0,'English',2,?)", (img,))
b.commit(); b.close()
PY
"$BIN" --headless --data-dir "$DATA" import-delver "$SMOKE_DIR/delver.sqlite" --folder Inbox --mapping "$SMOKE_DIR/mapping.sqlite" > "$SMOKE_DIR/import_delver.json"
"$BIN" --headless --data-dir "$DATA" collection > "$SMOKE_DIR/collection_final.json"
"$BIN" --headless --data-dir "$DATA" provenance > "$SMOKE_DIR/provenance_final.json"

# Global --import/--export snapshot in a second data dir, with custom metadata.
GLOBAL_DATA="$SMOKE_DIR/global-data"
python3 - "$SMOKE_DIR" <<'PY'
import json, sys
smoke = sys.argv[1]
custom = {"ZZZ": {"9": {"name": "Test Card", "rarity": "rare", "prices": [1.0, 2.0, 3.0, 4.0]}}}
json.dump(custom, open(f'{smoke}/custom-metadata.json', 'w'))
json.dump({"schema": "bad", "data": {}}, open(f'{smoke}/bad-metadata.json', 'w'))
open(f'{smoke}/not-jpeg.bin', 'wb').write(b'not a jpeg payload')
PY
"$BIN" --headless --data-dir "$GLOBAL_DATA" --import "$SMOKE_DIR/custom-metadata.json" > "$SMOKE_DIR/global_import.json"
"$BIN" --headless --data-dir "$GLOBAL_DATA" sets > "$SMOKE_DIR/global_sets.json"
"$BIN" --headless --data-dir "$GLOBAL_DATA" search "test card" > "$SMOKE_DIR/global_search.json"
"$BIN" --headless --data-dir "$GLOBAL_DATA" --export "$SMOKE_DIR/state-export.json" > "$SMOKE_DIR/global_export.json"
"$BIN" --headless --data-dir "$GLOBAL_DATA" provenance > "$SMOKE_DIR/global_provenance.json"

# Exit codes: 0 success, 1 validation/policy/runtime refusal, 2 usage.
set +e
"$BIN" --headless --data-dir "$DATA" export "$SMOKE_DIR/bad.txt" --format csv > /dev/null 2> "$SMOKE_DIR/err_format.txt"; rc_format=$?
"$BIN" --headless --data-dir "$DATA" import-text "$SMOKE_DIR/missing.txt" > /dev/null 2> "$SMOKE_DIR/err_missing.txt"; rc_missing=$?
"$BIN" --bogus-flag > /dev/null 2> "$SMOKE_DIR/err_usage.txt"; rc_usage=$?
"$BIN" --headless --data-dir "$DATA" images m21 --download > /dev/null 2> "$SMOKE_DIR/err_download.txt"; rc_download=$?
"$BIN" --headless --data-dir "$DATA" import-delver "$SMOKE_DIR/delver.sqlite" --folder Inbox --mapping "$SMOKE_DIR/nope.sqlite" > /dev/null 2> "$SMOKE_DIR/err_delver.txt"; rc_delver=$?
"$BIN" --headless --data-dir "$GLOBAL_DATA" import-metadata "$SMOKE_DIR/bad-metadata.json" > /dev/null 2> "$SMOKE_DIR/err_meta.txt"; rc_meta=$?
"$BIN" --headless --data-dir "$DATA" cache --import-file "$SMOKE_DIR/not-jpeg.bin" --edition c21 --number 263 --language en > /dev/null 2> "$SMOKE_DIR/err_image.txt"; rc_image=$?
set -e
test "$rc_format" -eq 1
test "$rc_missing" -eq 1
test "$rc_usage" -eq 2
test "$rc_download" -eq 1
test "$rc_delver" -eq 1
test "$rc_meta" -eq 1
test "$rc_image" -eq 1
grep -q 'network_disabled' "$SMOKE_DIR/err_download.txt"
grep -q 'delver_mapping_missing' "$SMOKE_DIR/err_delver.txt"
grep -q 'not a JPEG' "$SMOKE_DIR/err_image.txt"
test -s "$SMOKE_DIR/state-export.json"

python3 - "$SMOKE_DIR" "$DATA" "$GLOBAL_DATA" "$META_SETS" "$META_CARDS" "$META_LOCALES" "$META_SHA" "$MANIFEST_SHA" "$JPEG_SHA" "$FIXTURE_METADATA" "$FIXTURE_MANIFEST" "$FIXTURE_JPEG" <<'PY'
import json, os, sys, sqlite3
smoke, data, global_data = sys.argv[1], sys.argv[2], sys.argv[3]
meta_sets, meta_cards, meta_locales = map(int, sys.argv[4:7])
meta_sha, manifest_sha, jpeg_sha, fixture_metadata, fixture_manifest, fixture_jpeg = sys.argv[7:13]
def load(name):
    return json.load(open(os.path.join(smoke, name)))
defsha = None

fx = load('fixture.json')
assert fx['object'] == 'fixture_written' and len(fx['files']) == 10, fx
assert fx['manifest_sha256'] == manifest_sha
assert fx['manifest'] == json.load(open(fixture_manifest))

scan = load('scan.json')
assert scan['object'] == 'collection' and scan['total_cards'] == 7 and scan['folder_count'] == 5, scan
assert list(scan['collection'].keys()) == ['.', 'Binder', 'Binder/Foil', 'Binder/Trade', 'Sideboard']
assert len(scan['collection']['.']) == 2
assert scan['collection']['Binder/Foil'][0]['foil'] is True
assert scan['collection']['Binder/Foil'][0]['name'] == 'Opt'
binder = {c['language']: c for c in scan['collection']['Binder']}
assert sorted(c['name'] for c in scan['collection']['Binder']) == ['Cultivate', 'Kultivieren'], binder
assert binder['de']['name'] == 'Kultivieren' and binder['de']['metadata']['price'] == 0.2, binder
assert binder['en']['name'] == 'Cultivate' and binder['en']['metadata']['price'] == 0.2, binder
assert all('.hidden' not in c['fsurl'] for f in scan['collection'].values() for c in f)
assert all(not os.path.exists(os.path.splitext(c['fsurl'])[0] + '.json') for f in scan['collection'].values() for c in f)

flt = load('filtered.json')
assert flt['query'] == 'rarity=common' and flt['view_count'] == 4, flt
assert flt['filter']['tags']['rarity'] == ['common']

dup = load('duplicates.json')
assert dup['total_cards'] == 7 and dup['duplicate_groups'] == 1 and dup['duplicate_printings'] == 2, dup
assert dup['groups'][0]['identifier'] == 'c21.263.en' and dup['groups'][0]['count'] == 2

sets = load('sets.json')
assert sets['total'] == 5 and sets['sets'][0]['edition'] == 'C21' and sets['sets'][0]['owned'] == 1, sets
m21 = next(s for s in sets['sets'] if s['edition'] == 'M21')
assert m21['owned'] == 1 and m21['count'] == 2, sets
sc = load('set_cards.json')
assert sc['edition'] == 'C21' and len(sc['cards']) == 1 and sc['cards'][0]['owned'] is True and sc['cards'][0]['number'] == '263'

sea = load('search.json')
assert sea['total'] == 1 and sea['cards'][0]['name'] == 'Cultivate' and sea['cards'][0]['edition'] == 'M21'

card_de = load('card_de.json')
assert card_de['name'] == 'Sol-Ring' and card_de['owned'] is True and card_de['price'] == 1.1, card_de
assert len(card_de['variants']) == 2 and card_de['prices'] == [1.25, 2.5, 1.1, 2.2]

stats = load('statistics.json')
assert stats['cards'] == 7 and stats['title'] == 'Collection' and stats['icon'] == 'M', stats
assert stats['price']['num'] == 7 and stats['price']['min'] == 0.09 and stats['price']['max'] == 1.1, stats['price']
assert abs(stats['price']['sum'] - 3.29) < 1e-9 and abs(stats['price']['avg'] - 3.29/7) < 1e-9, stats['price']
assert stats['mana']['values'] == {'1': 3, '2': 2, '3': 2} and stats['mana']['sum'] == 13.0

prev = load('preview.json')
assert prev['object'] == 'preview' and prev['preview']['source'] == 'backside'
assert prev['preview']['network'] == 'disabled' and prev['preview']['backside_bytes'] > 0
assert prev['preview']['image_url'].startswith('https://api.scryfall.com/cards/c21/263/')

s0 = load('settings_default.json')
assert s0['language'] == 'de' and s0['currency'] == 'eur' and s0['theme'] == 'rounded' and s0['darkMode'] == 'auto'
assert s0['emptyFolders'] is True and len(s0['themes']) == 5
s1 = load('settings_set.json')
assert s1['rescan'] is True and s1['language'] == 'en' and s1['currency'] == 'usd' and s1['theme'] == 'glass'
assert s1['darkMode'] == 'dark' and s1['emptyFolders'] is False and s1['themeResolved'] == 'light'
assert s1['path'] == os.path.realpath(os.path.join(smoke, 'coll')) or s1['path'].endswith('/coll'), s1['path']
s2 = load('settings_persisted.json')
assert s2['language'] == 'en' and s2['currency'] == 'usd' and s2['theme'] == 'glass'
card_en = load('card_en.json')
assert card_en['name'] == 'Sol Ring' and card_en['price'] == 1.25, card_en

prov = load('provenance.json')
assert prov['embedded_fixture'] == 'embedded:fixtures/metadata.json'
assert prov['embedded_fixture_sha256'] == meta_sha
assert prov['sample_manifest_sha256'] == manifest_sha
assert prov['metadata_source'] == 'embedded:fixtures/metadata.json'
assert any(r['source'] == 'embedded:fixtures/metadata.json' for r in prov['records'])
assert 'clean-room' in prov['notice'] and 'never scrapes' in prov['attribution']

for name, fmt, sha_name in [('export_macaco_meta.json','macaco',None), ('export_manabox_meta.json','manabox',None), ('export_deckstats_meta.json','deckstats',None)]:
    m = load(name)
    assert m['object'] == 'export_written' and m['format'] == fmt and m['bytes'] > 0
    assert m['sha256'] == __import__('hashlib').sha256(open(m['file'],'rb').read()).hexdigest()

ci = load('cache_import.json')
assert ci['identifier'] == 'c21.263.en' and ci['variant'] == 'both' and ci['bytes'] == len(open(fixture_jpeg,'rb').read())
assert ci['sha256'] == jpeg_sha and len(ci['paths']) == 2
cl = load('cache_list.json')
assert cl['total'] == 2 and all(e['used'] for e in cl['entries']), cl
cc = load('cache_check.json')
assert len(cc['entries']) == 2 and all(e['problem'] is None for e in cc['entries']) and cc['broken'] == [], cc
cdel = load('cache_delete.json')
assert sorted(cdel['removed']) == ['full_[c21.263.en].jpg', 'preview_[c21.263.en].jpg'] and cdel['total'] == 0
assert load('cache_after.json')['total'] == 0
im21 = load('images_m21.json')
assert im21['object'] == 'download_plan' and im21['status'] == 'blocked' and im21['network'] == 'disabled'
assert im21['total'] == 1 and im21['missing'][0]['number'] == '168' and im21['missing'][0]['edition'] == 'm21', im21
imc21 = load('images_c21.json')
assert imc21['total'] == 0 and imc21['status'] == 'blocked'

add = load('add.json')
assert add['object'] == 'card' and add['card']['name'] == 'Shock' and add['card']['file'] == '[m21.168.de](1).jpg', add
assert add['card']['folder'] == 'Binder' and add['card']['fsurl'].endswith('Binder/[m21.168.de](1).jpg')
moved = load('move.json')
assert moved['folder'] == 'Binder/Trade' and moved['file'] == '[m21.168.de](1).jpg'
assert moved['fsurl'].endswith('Binder/Trade/[m21.168.de](1).jpg')
assert load('delete.json')['deleted'] is True and not os.path.exists(moved['fsurl'])
assert load('mkdir.json')['created'] is True and os.path.isdir(os.path.join(smoke, 'coll', 'Binder', 'New'))
im = load('import_macaco.json')
assert im['object'] == 'text_import' and im['cards'] == 3 and im['folders'] == {'Binder': 2, '.': 1}, im
ids = load('import_deckstats.json')
assert ids['object'] == 'text_import' and ids['cards'] == 4 and ids['folders'] == {'Inbox': 2, 'Inbox/Sideboard': 1, 'Inbox/Maybeboard': 1}, ids
idv = load('import_delver.json')
assert idv['object'] == 'delver_import' and idv['cards'] == 2 and idv['folders'] == {'Trade-Binder': 2}, idv
final = load('collection_final.json')
assert final['total_cards'] == 16, (final['total_cards'], {k: len(v) for k, v in final['collection'].items()})
assert 'Binder/New' in final['collection'] and 'Inbox' in final['collection'] and 'Inbox/Maybeboard' in final['collection']
assert len(final['collection']['.']) == 3, final['collection']['.']
assert os.path.exists(os.path.join(smoke, 'coll', 'Trade-Binder', '[c21.263.en](1).jpg'))
assert os.path.exists(os.path.join(smoke, 'coll', 'Trade-Binder', '[c21.263.en](2).jpg'))

imp = load('imports.json')
assert imp['total'] >= 1 and imp['imports'][0]['kind'] == 'metadata'
provf = load('provenance_final.json')
sources = {r['source'] for r in provf['records']}
assert 'embedded:fixtures/metadata.json' in sources and 'fixture:sample-collection' in sources
assert any(s.startswith('file:') for s in sources)

gi = load('global_import.json')
assert gi['object'] == 'metadata_import' and gi['sets'] == 1 and gi['cards'] == 1 and gi['locales'] == 0, gi
gs = load('global_sets.json')
assert gs['total'] == 1 and gs['sets'][0]['edition'] == 'ZZZ' and gs['sets'][0]['name'] == 'ZZZ', gs
gsea = load('global_search.json')
assert gsea['total'] == 1 and gsea['cards'][0]['name'] == 'Test Card'
ge = load('global_export.json')
assert ge['object'] == 'export' and ge['metadata_printings'] == 1 and ge['bytes'] > 0
snap = json.load(open(os.path.join(smoke, 'state-export.json')))
assert snap['object'] == 'state_export' and snap['schema'] == 'port-p23-macaco.state.v1'
assert snap['metadata']['printings'] == 1 and len(snap['imports']['imports']) >= 1
gp = load('global_provenance.json')
assert any(r['source'] == 'file:' + os.path.join(smoke, 'custom-metadata.json') for r in gp['records'])

assert oct(os.stat(os.path.join(data, 'port.sqlite3')).st_mode & 0o777) == '0o600'
assert oct(os.stat(data).st_mode & 0o777) == '0o700'
con = sqlite3.connect(os.path.join(global_data, 'port.sqlite3'))
assert con.execute('select count(*) from imports').fetchone()[0] >= 2
assert con.execute('select count(*) from metadata_state').fetchone()[0] == 1
con.close()
print('CLI smoke PASS (fixture/scan/filter/duplicates/sets/search/card/stats/preview/settings, golden exports, cache+plan, add/move/delete/mkdir/text+delver imports, global import/export, provenance, exit codes)')
PY

echo "== HTTP smoke (actual release binary) =="
PORT="$(python3 - <<'PY'
import socket
s = socket.socket(); s.bind(('127.0.0.1', 0)); print(s.getsockname()[1]); s.close()
PY
)"
SERVER_DATA="$SMOKE_DIR/server-data"
"$BIN" --headless --data-dir "$SERVER_DATA" fixture "$SMOKE_DIR/server-coll" > "$SMOKE_DIR/server_fixture.json"
"$BIN" --data-dir "$SERVER_DATA" serve --addr "127.0.0.1:$PORT" > "$SMOKE_DIR/server.log" 2>&1 &
SERVER_PID=$!
python3 - "$PORT" "$SMOKE_DIR" "$META_SHA" "$MANIFEST_SHA" "$FIXTURE_JPEG" "$FIXTURE_MANIFEST" "$CRATE" <<'PY'
import base64, hashlib, json, os, sqlite3, sys, time, urllib.error, urllib.parse, urllib.request
port, smoke, meta_sha, manifest_sha, jpeg_path, manifest_path, crate = sys.argv[1:8]
base = f"http://127.0.0.1:{port}"
for _ in range(150):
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
        raise SystemExit(f"{path}: HTTP {status} expected {code}: {payload[:500]!r}")
    if raw:
        return payload, ctype
    value = json.loads(payload) if payload else None
    if code >= 400:
        assert value and value.get("object") == "error" and value.get("status") == code, (path, value)
    return value, ctype

coll_path = os.path.join(smoke, "server-coll")
jpeg = open(jpeg_path, "rb").read()

health, ct = req("/healthz")
assert health["status"] == "ok" and health["port"] == "p23-macaco" and health["runtime"] == "rust-single-binary", health
assert health["sets"] == 5 and health["metadata_cards"] == 7 and health["network"] == "disabled", health
assert health["routes"] == 34 and health["ui_assets"] >= 3, health
assert health["metadata_fixture_sha256"] == meta_sha and health["collection_folder"] is None, health

prov, _ = req("/provenance")
assert prov["embedded_fixture_sha256"] == meta_sha and prov["sample_manifest_sha256"] == manifest_sha
assert any(r["source"] == "embedded:fixtures/metadata.json" for r in prov["records"])
stats, _ = req("/api/stats")
assert stats["sets"] == 5 and stats["metadata_cards"] == 7 and stats["cache_entries"] == 0 and stats["network"] == "disabled"
assert stats["metadata_fixture_sha256"] == meta_sha

# Embedded UI and accessibility/theme contract.
html_bytes, html_ct = req("/", raw=True)
assert "text/html" in html_ct
html = html_bytes.decode()
assert "P23 macaco local port" in html and "<form" in html and "aria-label" in html
html_l = html.lower()
assert "theme" in html_l and "drag" in html_l and "drop" in html_l and "/app.js" in html and "/style.css" in html
assert "http://" not in html and "https://" not in html
js_bytes, js_ct = req("/app.js", raw=True)
assert "javascript" in js_ct
js = js_bytes.decode()
for needle in ["/api/collection/open", "/api/cards", "/api/search", "/api/cache/import", "/api/export", "/api/settings"]:
    assert needle in js, needle
assert "http://" not in js and "https://" not in js
css_bytes, css_ct = req("/style.css", raw=True)
assert b"@media" in css_bytes and b"#5a5a5a" in css_bytes and b"overflow-x: auto" in css_bytes
assert "text/css" in css_ct and b"focus-visible" in css_bytes
assert b"http://" not in css_bytes and b"https://" not in css_bytes
_, missing_ct = req("/nope.js", code=404, raw=True)

# Settings + themes.
s0, _ = req("/api/settings")
assert s0["language"] == "de" and s0["currency"] == "eur" and s0["theme"] == "rounded"
s1, _ = req("/api/settings", method="POST", body={"language": "en", "currency": "usd", "theme": "oled", "darkMode": "light", "uiLanguage": "en", "emptyFolders": False})
assert s1["rescan"] is True and s1["theme"] == "oled" and s1["themeResolved"] == "dark" and s1["emptyFolders"] is False, s1
s2, _ = req("/api/settings")
assert s2["language"] == "en" and s2["currency"] == "usd" and s2["theme"] == "oled"
themes, _ = req("/api/themes")
assert len(themes["themes"]) == 5
assert [t["name"] for t in themes["themes"]] == ["rounded", "legacy", "glass", "cupertino", "oled"]
assert themes["current"] == "oled" and themes["resolved"] == "dark"
assert any(t["selected"] and t["label"] == "OLED" and t["scheme"] == "dark" and "--surface-page" in t["tokens"]["dark"] for t in themes["themes"])

# Collection open/reload/query/variants.
empty, _ = req("/api/collection")
assert empty["total_cards"] == 0 and empty["collection"] == {}
req("/api/collection/open", code=400, method="POST", body={})
req("/api/collection/open", code=400, method="POST", body={"folder": os.path.join(smoke, "nope")})
opened, _ = req("/api/collection/open", method="POST", body={"folder": coll_path, "remember": True})
assert opened["total_cards"] == 7 and opened["folder_count"] == 5, opened
assert sorted(opened["collection"].keys()) == [".", "Binder", "Binder/Foil", "Binder/Trade", "Sideboard"]
reloaded, _ = req("/api/collection/reload", method="POST", body={})
assert reloaded["total_cards"] == 7
q, _ = req("/api/collection?q=" + urllib.parse.quote("rarity=common"))
assert q["view_count"] == 4 and q["filter"]["tags"]["rarity"] == ["common"]
vars_, _ = req("/api/collection/variants?edition=c21&number=263")
assert len(vars_["variants"]) == 2 and all(v["foil"] is False and v["language"] == "en" for v in vars_["variants"])
req("/api/collection/variants", code=400)
req("/api/collection?folder=" + urllib.parse.quote(os.path.join(smoke, "nope")), code=404)

# Metadata browsing/search.
sets, _ = req("/api/sets")
assert sets["total"] == 5 and sets["sets"][0]["owned"] == 1
sc, _ = req("/api/sets/C21/cards")
assert len(sc["cards"]) == 1 and sc["cards"][0]["owned"] is True and sc["cards"][0]["cached"] is False
assert sc["cards"][0]["metadata"]["price"] == 1.25 and sc["cards"][0]["metadata"]["name"] == "Sol Ring", sc["cards"][0]
cd, _ = req("/api/sets/C21/cards/263")
assert cd["name"] == "Sol Ring" and cd["owned"] is True and cd["price"] == 1.25 and len(cd["variants"]) == 2
req("/api/sets/ZZZ/cards", code=404)
req("/api/sets/C21/cards/999", code=404)
sea, _ = req("/api/search?q=kultivieren")
assert sea["total"] == 1 and sea["cards"][0]["name"] == "Cultivate"
sea, _ = req("/api/search?q=eldraine&limit=10")
assert sea["total"] == 2
sea, _ = req("/api/search?q=")
assert sea["total"] == 0
dup, _ = req("/api/duplicates")
assert dup["total_cards"] == 7 and dup["duplicate_groups"] == 1 and dup["duplicate_printings"] == 2
stat, _ = req("/api/statistics")
assert stat["cards"] == 7 and stat["price"]["min"] == 0.1 and stat["price"]["max"] == 1.25, stat

# Cache + image endpoints (offline policy).
cache, _ = req("/api/cache")
assert cache["total"] == 0
chk, _ = req("/api/cache/check", method="POST", body={})
assert chk["entries"] == [] and chk["broken"] == []
img, _ = req("/api/image/c21/263/en", code=404)
assert "network_disabled" in img["details"]
req("/api/image/c21/999/en", code=404)
req("/api/cache/import", code=400, method="POST", body={"edition":"c21","number":"263","language":"en","image_base64":"!!!!"})
req("/api/cache/import", code=400, method="POST", body={"edition":"c21","number":"263","language":"en","image_base64":base64.b64encode(b"not jpeg").decode()})
req("/api/cache/import", code=400, method="POST", body={"edition":"c21","number":"263","language":"en","image_base64":base64.b64encode(jpeg).decode(),"variant":"bogus"})
ci, _ = req("/api/cache/import", method="POST", body={"edition":"c21","number":"263","language":"en","image_base64":base64.b64encode(jpeg).decode(),"variant":"both"})
assert ci["object"] == "cache_import" and ci["identifier"] == "c21.263.en" and ci["bytes"] == len(jpeg) and len(ci["paths"]) == 2
cache, _ = req("/api/cache")
assert cache["total"] == 2 and all(e["used"] is True for e in cache["entries"])
assert {e["kind"] for e in cache["entries"]} == {"full", "preview"}
img_bytes, img_ct = req("/api/image/c21/263/en", raw=True)
assert "image/jpeg" in img_ct and img_bytes == jpeg
img_bytes, img_ct = req("/api/image/c21/263/en?preview=1", raw=True)
assert img_bytes == jpeg
chk, _ = req("/api/cache/check", method="POST", body={})
assert len(chk["entries"]) == 2 and all(e["problem"] is None for e in chk["entries"]) and chk["broken"] == []
preview_name = next(e["name"] for e in cache["entries"] if e["kind"] == "preview")
cdel, _ = req("/api/cache/delete", method="POST", body={"names": [preview_name, "../port.sqlite3"]})
assert cdel["removed"] == [preview_name] and cdel["total"] == 1
req("/api/cache/delete", code=400, method="POST", body={"names": []})
req("/api/cache/delete", code=400, method="POST", body={})

# Cards add/move/delete, folders, imports.
img_b64 = base64.b64encode(jpeg).decode()
added, _ = req("/api/cards", method="POST", body={"edition":"mid","number":"19","language":"de","folder":"Binder","image_base64":img_b64})
assert added["card"]["name"] == "Cathar Commando" and added["card"]["file"] == "[mid.19.de](1).jpg", added["card"]
assert open(added["card"]["fsurl"], "rb").read() == jpeg
fallback, _ = req("/api/cards", method="POST", body={"edition":"eld","number":"331","language":"de","folder":"."})
assert fallback["card"]["name"] == "Arcane Signet" and fallback["card"]["file"] == "[eld.331.de](1).jpg"
assert open(fallback["card"]["fsurl"], "rb").read()[:3] == b"\xff\xd8\xff"
assert fallback["preview"]["preview"]["source"] == "backside"
req("/api/cards", code=400, method="POST", body={"edition":"mid","number":"19","language":"de","folder":"Binder","image_base64":base64.b64encode(b"nope").decode()})
req("/api/cards", code=400, method="POST", body={"edition":"mid","number":"19"})
req("/api/cards", code=400, method="POST", body={"edition":"mid","number":"19","language":"de","folder":"../escape"})
old_move = os.path.join(coll_path, "Sideboard", "[mid.19.en].jpg")
old_move_bytes = open(old_move, "rb").read()
moved, _ = req("/api/cards/move", method="POST", body={"fsurl": old_move, "folder": "Binder/Trade"})
assert moved["card"]["file"] == "[mid.19.en](1).jpg" and moved["card"]["folder"] == "Binder/Trade"
assert open(moved["card"]["fsurl"], "rb").read() == old_move_bytes and not os.path.exists(old_move)
req("/api/cards/move", code=404, method="POST", body={"fsurl": os.path.join(coll_path, "missing.jpg"), "folder": "Binder"})
req("/api/cards/move", code=400, method="POST", body={"fsurl": moved["card"]["fsurl"], "folder": "../escape"})
deleted, _ = req("/api/cards/delete", method="POST", body={"fsurl": moved["card"]["fsurl"]})
assert deleted["deleted"] is True and not os.path.exists(moved["card"]["fsurl"])
deleted2, _ = req("/api/cards/delete", method="POST", body={"fsurl": moved["card"]["fsurl"]})
assert deleted2["deleted"] is False
folder, _ = req("/api/folders", method="POST", body={"folder": "Binder/New"})
assert folder["created"] is True and os.path.isdir(os.path.join(coll_path, "Binder", "New"))
req("/api/folders", code=400, method="POST", body={"folder": "../escape"})
text_mac = open(os.path.join(crate, "fixtures/import-macaco.txt")).read()
itxt, _ = req("/api/import-text", method="POST", body={"text": text_mac, "folder": "Inbox"})
assert itxt["cards"] == 3 and itxt["folders"] == {"Binder": 2, ".": 1}, itxt
text_dec = open(os.path.join(crate, "fixtures/import-deckstats.dec")).read()
itxt2, _ = req("/api/import-text", method="POST", body={"text": text_dec, "folder": "Inbox", "format": "auto"})
assert itxt2['cards'] == 4 and itxt2['folders'] == {"Inbox": 2, "Inbox/Sideboard": 1, "Inbox/Maybeboard": 1}, itxt2
req("/api/import-text", code=400, method="POST", body={"text": "//empty\n", "folder": "Inbox"})
req("/api/import-text", code=400, method="POST", body={"text": text_mac, "folder": "../bad"})
req("/api/import-text", code=400, method="POST", body={"text": text_mac, "format": "bogus"})

# Delver DBs for API import.
mapping = os.path.join(smoke, "http-mapping.sqlite")
backup = os.path.join(smoke, "http-delver.sqlite")
m = sqlite3.connect(mapping)
m.executescript("CREATE TABLE editions (_id INTEGER PRIMARY KEY, tl_abb TEXT); CREATE TABLE cards (_id INTEGER PRIMARY KEY, number TEXT, edition INTEGER);")
m.execute("INSERT INTO editions VALUES (1,'C21')")
m.execute("INSERT INTO cards VALUES (10,'263',1)")
m.commit(); m.close()
b = sqlite3.connect(backup)
b.executescript("CREATE TABLE lists (_id INTEGER PRIMARY KEY, name TEXT); CREATE TABLE cards (_id INTEGER PRIMARY KEY, list INTEGER, card INTEGER, foil INTEGER, language TEXT, quantity INTEGER, image BLOB);")
b.execute("INSERT INTO lists VALUES (1,'Trade/Binder')")
b.execute("INSERT INTO cards VALUES (1,1,10,0,'English',2,?)", (jpeg,))
b.commit(); b.close()
idv, _ = req("/api/import-delver", method="POST", body={"file": backup, "mapping": mapping, "folder": ".", "source": "api:delver"})
assert idv["cards"] == 2 and idv["folders"] == {"Trade-Binder": 2}, idv
req("/api/import-delver", code=400, method="POST", body={"file": backup, "mapping": os.path.join(smoke, "nope.sqlite"), "folder": "."})

# Export before replacing metadata.
ex, _ = req("/api/export?format=macaco")
assert ex["object"] == "export" and ex["format"] == "macaco" and ex["bytes"] > 0
assert ex["sha256"] == hashlib.sha256(ex["text"].encode()).hexdigest()
ex2, _ = req("/api/export?format=deckstats&folder=.&file=deckstats.txt")
assert ex2["format"] == "deckstats" and ex2["text"].startswith("//Main\r\n")
req("/api/export?format=csv", code=400)
plan, _ = req("/api/images/plan", method="POST", body={"edition":"M21"})
assert plan["status"] == "blocked" and plan["network"] == "disabled" and plan["total"] == 1, plan
assert plan["missing"][0]["edition"] == "m21" and plan["missing"][0]["number"] == "168"
req("/api/images/plan", code=400, method="POST", body={})

# Sample manifest and imports/stats.
sample, sample_ct = req("/api/sample-collection", raw=True)
assert sample == open(manifest_path, "rb").read(), "sample collection manifest not byte-identical"
assert "application/json" in sample_ct
imps, _ = req("/api/imports")
assert imps["total"] >= 3 and any(i["kind"] == "text" for i in imps["imports"])
health2, _ = req("/healthz")
assert health2["cache_entries"] == 1 and health2["imports"] >= 3 and health2["collection_folder"] == coll_path, health2

# Metadata import validation + replacement.
req("/api/import-metadata", code=400, method="POST", body={"data": {}})
req("/api/import-metadata", code=400, method="POST", body={"data": {"C21": {}}})
req("/api/import-metadata", code=400, method="POST", body={"data": {"C21": {"263": {"rarity":"rare"}}}})
sets_after_bad, _ = req("/api/sets")
assert sets_after_bad["total"] == 5
mi, _ = req("/api/import-metadata", method="POST", body={"ZZZ": {"9": {"name": "Test Card", "rarity": "rare", "prices": [1.0, 2.0, 3.0, 4.0]}}})
assert mi["object"] == "metadata_import" and mi["sets"] == 1 and mi["cards"] == 1 and mi["locales"] == 0, mi
sets_new, _ = req("/api/sets")
assert sets_new["total"] == 1 and sets_new["sets"][0]["edition"] == "ZZZ" and sets_new["sets"][0]["owned"] == 0
sea2, _ = req("/api/search?q=test%20card")
assert sea2["total"] == 1 and sea2["cards"][0]["name"] == "Test Card"
prov2, _ = req("/provenance")
assert any(r["source"] == "api:import-metadata" for r in prov2["records"])
health3, _ = req("/healthz")
assert health3["sets"] == 1 and health3["metadata_cards"] == 1
req("/api/unknown-route", code=404)
req("/api/cards", code=400, method="POST", body=b"{not json", headers={"Content-Type":"application/json"})
collection_final, _ = req("/api/collection")
final_total = collection_final["total_cards"]
assert final_total == 17, (final_total, {k: len(v) for k, v in collection_final["collection"].items()})
print("HTTP smoke PASS (health/provenance/stats, embedded UI assets, settings/themes, collection/meta/search/duplicates/statistics, cache/image offline policy, cards/move/delete/folders, text+Delver import, exports/plans, metadata replace, imports, errors)")
open(os.path.join(smoke, "http_final_total.txt"), "w").write(str(final_total))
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
python3 - "$PORT2" "$SMOKE_DIR" <<'PY'
import json, os, sys, time, urllib.request
port, smoke = sys.argv[1], sys.argv[2]
base = f"http://127.0.0.1:{port}"
for _ in range(150):
    try:
        urllib.request.urlopen(base + "/healthz", timeout=1).read(); break
    except Exception:
        time.sleep(0.1)
else:
    raise SystemExit("server did not restart")
def get(path):
    return json.loads(urllib.request.urlopen(base + path, timeout=8).read())
health = get("/healthz")
assert health["sets"] == 1 and health["metadata_cards"] == 1 and health["imports"] >= 4, health
assert health["cache_entries"] == 1 and health["collection_folder"] and health["collection_folder"].endswith("server-coll")
s = get("/api/settings")
assert s["language"] == "en" and s["currency"] == "usd" and s["theme"] == "oled"
coll = get("/api/collection")
expected_total = int(open(os.path.join(smoke, "http_final_total.txt")).read())
assert coll["total_cards"] == expected_total, (coll["total_cards"], expected_total)
assert len(get("/api/imports")["imports"]) >= 4
assert len(get("/api/cache")["entries"]) == 1
print("HTTP restart persistence PASS")
PY
kill "$SERVER_PID" 2>/dev/null || true
wait "$SERVER_PID" 2>/dev/null || true
SERVER_PID=""

echo "== mutation battery =="
bash "$ROOT/scripts/mutate-p23-macaco.sh"

echo "P23 gate: PASS"
