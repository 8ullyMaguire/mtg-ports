#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="$ROOT/target"

python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P39-decker.csv')
rows = list(csv.DictReader(p.open()))
required = ['id','upstream','surface','behavior','test','status','evidence']
if not rows:
    sys.exit('empty parity file')
if list(rows[0].keys()) != required:
    sys.exit(f'bad columns: {list(rows[0].keys())}')
allowed = {'pass','blocked','out-of-scope'}
for r in rows:
    if None in r or None in r.values():
        sys.exit(f'extra columns or missing columns in {r.get("id")}: {r}')
    for k in required:
        if not (r.get(k) or '').strip():
            sys.exit(f'empty {k} in {r.get("id")}')
    if r['status'] not in allowed:
        sys.exit(f'bad status in {r["id"]}: {r["status"]}')
    if 'todo' in r.values():
        sys.exit(f'todo row remains: {r["id"]}')
if len(rows) != 11:
    sys.exit(f'expected 11 P39 inventory rows, got {len(rows)}')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out={sum(r["status"]=="out-of-scope" for r in rows)}')
PY

echo "fixture hashes:"
sha256sum crates/port-p39-decker/fixtures/decks/sample_magic.deck \
  crates/port-p39-decker/fixtures/tts/expected_sample.json \
  crates/port-p39-decker/assets/*

cargo test -p port-p39-decker --quiet
cargo build --release -p port-p39-decker
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p39-decker"
test -x "$BIN"

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p39-smoke.XXXXXX")"
cleanup() { rm -rf "$SMOKE_DIR"; }
trap cleanup EXIT

python3 - "$BIN" "$SMOKE_DIR" <<'PY'
import copy, hashlib, json, os, socket, stat, subprocess, sys, time, urllib.error, urllib.parse, urllib.request

bin_path, smoke = sys.argv[1], sys.argv[2]
root = os.getcwd()
crate = os.path.join(root, 'crates', 'port-p39-decker')
fixture_deck = os.path.join(crate, 'fixtures', 'decks', 'sample_magic.deck')
fixture_tts = os.path.join(crate, 'fixtures', 'tts', 'expected_sample.json')
deck_bytes = open(fixture_deck, 'rb').read()
tts_bytes = open(fixture_tts, 'rb').read()
deck_sha = hashlib.sha256(deck_bytes).hexdigest()
tts_sha = hashlib.sha256(tts_bytes).hexdigest()
assert deck_sha == 'e547442adb29e603347e9d60608fda0e99df14880551930ef11ce640ae08db54', deck_sha
assert tts_sha == '421250b7d4f20f959006ee3932fbd8ad746d99470f9b6f76e487f6ca4cf31bf3', tts_sha
tts_fixture = json.loads(tts_bytes)
data = os.path.join(smoke, 'data')

def cli(*args, expect=0, raw=False, data_dir=None):
    cmd = [bin_path, '--headless', '--data-dir', data_dir or data, *args]
    proc = subprocess.run(cmd, capture_output=True, text=True)
    if proc.returncode != expect:
        raise SystemExit(f'CLI failed {cmd}: rc={proc.returncode} stdout={proc.stdout!r} stderr={proc.stderr!r}')
    if expect != 0:
        return proc
    if raw:
        return proc.stdout
    return json.loads(proc.stdout) if proc.stdout.strip() else None

# --- CLI walk (release binary, fresh --data-dir) ---
st = cli('status')
assert st['port'] == 'p39-decker' and st['version'] == '0.1.0' and st['runtime'] == 'rust-single-binary', st
assert st['decks'] == 1 and st['cards'] == 23 and len(st['fixtures']) == 2, st
assert st['upstream'] == 'Splizard/decker', st
pol = st['source_policy']
assert pol['network'] is False and pol['scraping'] is False and pol['external_tts_runtime'] is False
assert pol['image_magick'] is False and pol['bundled_card_art'] is False and pol['clean_room'] is True

# Upstream positional CLI + identify (use a separate data dir so the seed DB stays one deck).
assert cli('identify', fixture_deck, raw=True).strip() == 'magic'
assert cli('-I', fixture_deck, raw=True).strip() == 'magic'
pos_data = os.path.join(smoke, 'pos-data')
pos_out = os.path.join(smoke, 'positional.json')
pos = cli(fixture_deck, '-o', pos_out, data_dir=pos_data)
assert pos['exported'] is True and pos['format'] == 'tts' and pos['deck'] == 'sample_magic', pos
assert pos['total_cards'] == 23 and pos['distinct_cards'] == 5 and pos['game'] == 'magic', pos
pos_obj = json.load(open(pos_out))
pos_dc = pos_obj['ObjectStates'][0]
assert pos_dc['Name'] == 'DeckCustom'
assert pos_dc['Nickname'] == '', 'classic upstream DeckCustom Nickname is empty'
assert pos_dc['DeckIDs'] == list(range(100, 123))
assert len(pos_dc['ContainedObjects']) == 23
assert [c['CardID'] for c in pos_dc['ContainedObjects']] == list(range(100, 123))
assert all(c['Name'] == 'Card' and c['Description'] == '' and 'CustomDeck' not in c for c in pos_dc['ContainedObjects'])
assert len(pos_dc['CustomDeck']) == 1, pos_dc['CustomDeck']
assert pos_dc['CustomDeck']['1'] == {'FaceURL': 'http://localhost:20002/sample_magic.deck.jpg', 'BackURL': ''}, pos_dc['CustomDeck']
assert 'BackIsHidden' not in pos_dc['CustomDeck']['1'] and 'NumWidth' not in pos_dc['CustomDeck']['1']
pos_counts = {}
for c in pos_dc['ContainedObjects']:
    pos_counts[c['Nickname']] = pos_counts.get(c['Nickname'], 0) + 1
assert pos_counts == {'Goblin Guide': 3, 'Lightning Bolt': 4, 'Lightning Strike': 2, 'Mountain': 13, 'Shivan Dragon': 1}, pos_counts
pos_out2 = os.path.join(smoke, 'positional_back.json')
pos2 = cli(fixture_deck, '-o', pos_out2, '--back-url', 'https://example.invalid/cardback.jpg', '--game', 'magic', data_dir=pos_data)
assert pos2['exported'] is True
pos2_obj = json.load(open(pos_out2))
assert len(pos2_obj['ObjectStates'][0]['CustomDeck']) == 1
assert pos2_obj['ObjectStates'][0]['CustomDeck']['1']['BackURL'] == 'https://example.invalid/cardback.jpg'
# Upstream `-d` card download is recognised but blocked offline (no network / no card art).
proc_d = cli('-d', 'Lightning Bolt', '--game', 'magic', expect=1)
assert 'blocked' in proc_d.stderr and 'offline' in proc_d.stderr, proc_d.stderr

# Parser / show / stats / list.
parsed = cli('parse', fixture_deck)
assert parsed['header'] == 'Magic: The Gathering' and parsed['game'] == 'magic', parsed
assert parsed['total_cards'] == 23 and parsed['distinct_cards'] == 5, parsed
assert parsed['copies']['Goblin Guide'] == 3 and parsed['copies']['Lightning Bolt'] == 4, parsed
assert parsed['copies']['Lightning Strike'] == 2 and parsed['copies']['Mountain'] == 13, parsed
assert [c['name'] for c in parsed['cards']] == ['Goblin Guide','Lightning Bolt','Lightning Strike','Mountain','Shivan Dragon']
show = cli('show', '1')
assert show['name'] == 'Sample Magic' and show['game'] == 'magic' and show['total_cards'] == 23, show
assert show['distinct_cards'] == 5 and len(show['cards']) == 5, show
assert show['header'] == 'Magic: The Gathering' and show['origin'] == 'embedded', show
assert show['stats']['copies']['Mountain'] == 13 and show['stats']['max_stack'] == 13, show['stats']
assert show['stats']['average_stack'] == 4.6, show['stats']
assert cli('show', 'Sample Magic')['id'] == 1
stats = cli('stats', '1')
assert stats['total_cards'] == 23 and stats['distinct_cards'] == 5, stats
assert len(stats['stacks']) == 5 and stats['card_names'][4] == 'Shivan Dragon', stats
assert cli('list')['total'] == 1
assert cli('list', '--q', 'Sample')['total'] == 1
assert cli('list', '--q', 'zzz')['total'] == 0
assert cli('list', '--game', 'magic')['total'] == 1
assert cli('list', '--game', 'text')['total'] == 0
proc = cli('list', '--limit', 'abc', expect=2)
assert '--limit' in proc.stderr, proc.stderr
assert cli('list', '--offset=-1', expect=1).stderr.find('bad_query') >= 0

# TTS export: byte-for-byte fixture + bare/face/back options.
tts_out = os.path.join(smoke, 'sample.json')
exp = cli('export', '1', '--format', 'tts', '--out', tts_out)
assert exp['exported'] is True and exp['format'] == 'tts' and exp['sha256'] == tts_sha, exp
assert exp['bytes'] == len(tts_bytes)
assert open(tts_out, 'rb').read() == tts_bytes
assert cli('export', '1', '--format', 'tts', raw=True).encode() == tts_bytes
bare = json.loads(cli('export', '1', '--format', 'tts', '--shape', 'bare', raw=True))
assert bare['Name'] == 'DeckCustom' and 'ObjectStates' not in bare, bare.keys()
assert bare['Nickname'] == '' and bare['DeckIDs'] == list(range(100, 123))
custom = json.loads(cli('export', '1', '--format', 'tts', '--face-base', 'http://example.invalid/cards',
                        '--back-url', 'https://example.invalid/back.jpg', raw=True))
cust_obj = custom['ObjectStates'][0]
assert len(cust_obj['DeckIDs']) == 23 and len(cust_obj['ContainedObjects']) == 23 and len(cust_obj['CustomDeck']) == 1
assert cust_obj['DeckIDs'] == list(range(100, 123))
entry = cust_obj['CustomDeck']['1']
assert entry['FaceURL'] == 'http://example.invalid/cards/Sample%20Magic.jpg', entry
assert entry['BackURL'] == 'https://example.invalid/back.jpg', entry
assert set(entry.keys()) == {'FaceURL', 'BackURL'}, entry

# TTS load / validation and tts_mismatch.
loaded = cli('validate-tts', fixture_tts)
assert loaded['name'] == 'Sample Magic' and loaded['total'] == 23 and loaded['distinct'] == 5, loaded
assert loaded['custom_decks'] == 1 and loaded['back_is_hidden'] is False and loaded['shape'] == 'save', loaded
gg = next(c for c in loaded['cards'] if c['name'] == 'Goblin Guide')
assert gg['copies'] == 3 and gg['card_id'] == 100 and gg['face_url'] == 'http://localhost:20002/Sample%20Magic.jpg', gg
# Upstream 0.9.6 saves contain trailing commas; the local loader tolerates them.
lenient_file = os.path.join(smoke, 'tts_lenient.json')
open(lenient_file, 'w').write('{"Name": "DeckCustom", "Nickname": "", "CustomDeck": {"1": {"FaceURL": "http://localhost:20002/l.jpg", "BackURL": "",}}, "DeckIDs": [100, 101,], "ContainedObjects": [{"Name": "Card", "Nickname": "A", "CardID": 100,}, {"Name": "Card", "Nickname": "B", "CardID": 101,},],}')
lenient = cli('validate-tts', lenient_file)
assert lenient['name'] == 'l' and lenient['total'] == 2 and lenient['shape'] == 'bare', lenient
bad = copy.deepcopy(tts_fixture)
bad['ObjectStates'][0]['DeckIDs'].pop()
bad_file = os.path.join(smoke, 'tts_bad_decks.json')
json.dump(bad, open(bad_file, 'w'))
proc = cli('validate-tts', bad_file, expect=1)
assert 'tts_mismatch' in proc.stderr, proc.stderr
proc = cli('load', bad_file, expect=1)
assert 'tts_mismatch' in proc.stderr, proc.stderr
bad2 = copy.deepcopy(tts_fixture)
bad2['ObjectStates'][0]['ContainedObjects'][0]['CardID'] = 999
bad2_file = os.path.join(smoke, 'tts_bad_cardid.json')
json.dump(bad2, open(bad2_file, 'w'))
proc = cli('validate-tts', bad2_file, expect=1)
assert 'tts_mismatch' in proc.stderr, proc.stderr

# Deck JSON save/load round-trip (row 4).
deckjson_file = os.path.join(smoke, 'sample.deck.json')
saved = cli('save', '1', '--out', deckjson_file)
assert saved['exported'] is True and saved['format'] == 'deckjson', saved
dj = json.load(open(deckjson_file))
assert dj['format'] == 'decker-deck-v1' and dj['name'] == 'Sample Magic', dj
assert dj['header'] == 'Magic: The Gathering' and dj['game'] == 'magic', dj
assert dj['total_cards'] == 23 and dj['distinct_cards'] == 5 and len(dj['cards']) == 5, dj
assert next(c for c in dj['cards'] if c['name'] == 'Goblin Guide')['copies'] == 3
assert cli('export', '1', '--format', 'deckjson', raw=True).encode() == open(deckjson_file, 'rb').read()
vonly = cli('load', deckjson_file, '--validate-only')
assert vonly['kind'] == 'deckjson' and vonly['valid'] is True and vonly['count'] == 1, vonly
data2 = os.path.join(smoke, 'data2')
ld = cli('load', deckjson_file, data_dir=data2)
assert ld['imported'] == 1 and ld['inserted'] == 0 and ld['updated'] == 1 and ld['kind'] == 'deckjson', ld
assert ld['provenance_recorded'] is True
s2 = cli('show', 'Sample Magic', data_dir=data2)
assert s2['total_cards'] == 23 and s2['distinct_cards'] == 5 and s2['origin'] == 'import', s2
dj_new = copy.deepcopy(dj)
dj_new['name'] = 'Loaded Deck'
new_deck_file = os.path.join(smoke, 'loaded.deck.json')
json.dump(dj_new, open(new_deck_file, 'w'))
ld_new = cli('load', new_deck_file, data_dir=data2)
assert ld_new['imported'] == 1 and ld_new['inserted'] == 1 and ld_new['updated'] == 0, ld_new
assert cli('show', 'Loaded Deck', data_dir=data2)['total_cards'] == 23
ld_tts = cli('load', fixture_tts, data_dir=data2)
assert ld_tts['kind'] == 'tts' and ld_tts['imported'] == 1 and ld_tts['updated'] == 1, ld_tts
assert cli('show', 'Sample Magic', data_dir=data2)['total_cards'] == 23

# Editor CLI: create/add/remove/delete.
created = cli('create', 'Edited Deck', '--header', 'Magic: The Gathering')
eid = created['id']
assert created['name'] == 'Edited Deck' and created['total_cards'] == 0, created
dup = cli('create', 'Edited Deck', expect=1)
assert 'conflict' in dup.stderr, dup.stderr
added = cli('add-card', 'Edited Deck', '4', 'Lightning Bolt')
assert added['total_cards'] == 4 and added['stats']['copies']['Lightning Bolt'] == 4, added
added = cli('add-card', str(eid), '2', 'lightning bolt')
assert added['stats']['copies']['Lightning Bolt'] == 6, added
added = cli('add-card', 'Edited Deck', '3', 'Mountain')
assert added['distinct_cards'] == 2 and added['total_cards'] == 9, added
removed = cli('remove-card', 'Edited Deck', 'Lightning Bolt', '--copies', '2')
assert removed['stats']['copies']['Lightning Bolt'] == 4, removed
removed = cli('remove-card', 'Edited Deck', 'Mountain')
assert removed['distinct_cards'] == 1 and removed['total_cards'] == 4, removed
edited_tts = json.loads(cli('export', 'Edited Deck', '--format', 'tts', raw=True))
assert edited_tts['ObjectStates'][0]['Nickname'] == ''
assert edited_tts['ObjectStates'][0]['CustomDeck']['1']['FaceURL'] == 'http://localhost:20002/Edited%20Deck.jpg'
assert edited_tts['ObjectStates'][0]['DeckIDs'] == [100, 101, 102, 103]
assert cli('remove-card', 'Edited Deck', 'Nothing', expect=1).stderr.find('not_found') >= 0
deleted = cli('delete', 'Edited Deck')
assert deleted['deleted'] is True and deleted['name'] == 'Edited Deck', deleted
assert cli('show', 'Edited Deck', expect=1).stderr.find('not_found') >= 0

# Import deck JSON array + global --import/--export.
payload = [
    {"format": "decker-deck-v1", "name": "Imported A", "header": "Magic: The Gathering", "cards": [{"name": "Island", "copies": 2}]},
    {"format": "decker-deck-v1", "name": "Imported B", "header": "Text", "cards": [{"name": "Baz", "copies": 1, "image_name": "baz"}]},
]
json_file = os.path.join(smoke, 'decks.json')
json.dump(payload, open(json_file, 'w'))
imp = cli('import', json_file)
assert imp['imported'] == 2 and imp['inserted'] == 2 and imp['updated'] == 0 and imp['kind'] == 'deckjson', imp
assert cli('list', '--q', 'Imported')['total'] == 2
all_out = os.path.join(smoke, 'all_decks.json')
all_exp = cli('export-all', '--format', 'deckjson', '--out', all_out)
assert all_exp['exported'] is True and all_exp['decks'] >= 3, all_exp
all_dj = json.load(open(all_out))
assert isinstance(all_dj, list) and any(d['name'] == 'Imported B' for d in all_dj)
all_tts = cli('export-all', '--format', 'tts', raw=True)
all_tts_json = json.loads(all_tts)
assert isinstance(all_tts_json, list) and any(d['name'] == 'Sample Magic' for d in all_tts_json)
data3 = os.path.join(smoke, 'data3')
gimp = cli('--import', json_file, data_dir=data3)
assert gimp['imported'] == 2 and gimp['inserted'] == 2, gimp
gexp = cli('--export', '-', data_dir=data3)
assert isinstance(gexp, list) and len(gexp) == 3 and any(d['name'] == 'Imported A' for d in gexp), gexp
gexp_file = os.path.join(smoke, 'global_export.json')
gsum = cli('--export', gexp_file, data_dir=data3)
assert gsum['decks'] == 3 and len(json.load(open(gexp_file))) == 3, gsum
bad_json_file = os.path.join(smoke, 'bad.json')
open(bad_json_file, 'w').write('{"foo": 1}')
proc = cli('import', bad_json_file, expect=1)
assert 'bad_json' in proc.stderr, proc.stderr
bad_deck_file = os.path.join(smoke, 'bad.deck')
open(bad_deck_file, 'w').write('Magic: The Gathering\nonly comments\n')
proc = cli('parse', bad_deck_file, expect=1)
assert 'bad_deck' in proc.stderr, proc.stderr

# Permissions + provenance (seed once, imports recorded).
assert stat.S_IMODE(os.stat(data).st_mode) == 0o700
assert stat.S_IMODE(os.stat(os.path.join(data, 'port.sqlite3')).st_mode) == 0o600
prov = open(os.path.join(data, 'provenance.jsonl')).read()
assert prov.count('embedded:fixtures/decks/sample_magic.deck') == 1, prov
assert prov.count('embedded:fixtures/tts/expected_sample.json') == 1, prov
assert deck_sha in prov and tts_sha in prov
assert 'import:cli:' in prov, prov
prov2 = open(os.path.join(data2, 'provenance.jsonl')).read()
assert 'import:cli:' in prov2
print('CLI walk PASS (status, positional CLI/-I/-g/-o, parse/show/stats/list, TTS export byte fixture/bare/face/back, tts_mismatch, deckjson save/load, editor, import/export, provenance, permissions)')

# --- HTTP walk ---
def http_raw(method, path, body=None, headers=None, base_port=None):
    url = f'http://127.0.0.1:{base_port or port}{path}'
    if isinstance(body, (bytes, bytearray)):
        data_bytes = bytes(body)
        hdr = {'Content-Type': 'text/plain; charset=utf-8'}
    elif body is not None:
        data_bytes = json.dumps(body).encode()
        hdr = {'Content-Type': 'application/json'}
    else:
        data_bytes = None
        hdr = {}
    if headers:
        hdr.update(headers)
    req = urllib.request.Request(url, data=data_bytes, headers=hdr, method=method)
    try:
        resp = urllib.request.urlopen(req, timeout=8)
        return resp.status, resp.read(), resp.headers
    except urllib.error.HTTPError as e:
        return e.code, e.read(), e.headers

def http(method, path, body=None, headers=None, expect=200, base_port=None):
    status, raw_body, resp_headers = http_raw(method, path, body, headers, base_port)
    if status != expect:
        raise SystemExit(f'HTTP {method} {path}: expected {expect} got {status}: {raw_body[:500]!r}')
    if raw_body and raw_body[:1] in (b'{', b'['):
        return json.loads(raw_body)
    return raw_body

def wait_health(base_port):
    for _ in range(120):
        try:
            status, raw_body, _ = http_raw('GET', '/healthz', base_port=base_port)
            if status == 200:
                h = json.loads(raw_body)
                if h.get('status') == 'ok':
                    return h
        except Exception:
            pass
        time.sleep(0.1)
    raise SystemExit('server did not start')

def free_port():
    s = socket.socket(); s.bind(('127.0.0.1', 0)); p = s.getsockname()[1]; s.close(); return p

server_data = os.path.join(smoke, 'server-data')
port = free_port()
server = subprocess.Popen([bin_path, '--data-dir', server_data, 'serve', '--addr', f'127.0.0.1:{port}'],
                          stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
try:
    health = wait_health(port)
    assert health['port'] == 'p39-decker' and health['status'] == 'ok', health
    assert health['runtime'] == 'rust-single-binary' and health['version'] == '0.1.0', health
    assert health['decks'] == 1 and health['cards'] == 23 and health['fixtures'] == 2, health
    assert health['api'] == '/api' and health['ui_assets'] >= 4, health
    q = urllib.parse.quote
    status = http('GET', '/api/status')
    assert status['decks'] == 1 and status['cards'] == 23, status
    assert status['source_policy']['network'] is False and status['source_policy']['external_tts_runtime'] is False
    assert status['source_policy']['runtime'] == 'rust-single-binary' and status['source_policy']['clean_room'] is True
    decks = http('GET', '/api/decks')
    assert decks['total'] == 1 and decks['count'] == 1 and decks['decks'][0]['name'] == 'Sample Magic', decks
    assert http('GET', '/api/decks?q=Sample')['total'] == 1
    assert http('GET', '/api/decks?q=zzz')['total'] == 0
    assert http('GET', '/api/decks?game=magic')['total'] == 1
    assert http('GET', '/api/decks?game=text')['total'] == 0
    assert http('GET', '/api/decks?limit=abc', expect=400)['error'] == 'bad_query'
    assert http('GET', '/api/decks?offset=-1', expect=400)['error'] == 'bad_query'
    detail = http('GET', '/api/decks/1')
    assert detail['name'] == 'Sample Magic' and detail['total_cards'] == 23 and detail['distinct_cards'] == 5, detail
    assert len(detail['cards']) == 5 and detail['stats']['copies']['Mountain'] == 13, detail
    assert http('GET', '/api/decks/Sample%20Magic')['id'] == 1
    assert http('GET', '/api/decks/999', expect=404)['error'] == 'not_found'
    stats_h = http('GET', '/api/decks/1/stats')
    assert stats_h['total_cards'] == 23 and stats_h['max_stack'] == 13 and len(stats_h['stacks']) == 5, stats_h
    # TTS export via HTTP matches fixture parsed JSON and options.
    tts_h = http('GET', '/api/decks/1/tts')
    assert tts_h == tts_fixture, 'HTTP TTS JSON differs from committed fixture'
    tts_opt = http('GET', '/api/decks/1/tts?face_base=' + q('http://example.invalid/cards', safe='') +
                   '&back_url=' + q('https://example.invalid/back.jpg', safe='') + '&shape=bare')
    assert tts_opt['Name'] == 'DeckCustom' and 'ObjectStates' not in tts_opt
    assert tts_opt['Nickname'] == '' and tts_opt['DeckIDs'] == list(range(100, 123))
    assert list(tts_opt['CustomDeck'].keys()) == ['1']
    tts_entry = tts_opt['CustomDeck']['1']
    assert tts_entry['FaceURL'] == 'http://example.invalid/cards/Sample%20Magic.jpg', tts_entry
    assert tts_entry['BackURL'] == 'https://example.invalid/back.jpg' and 'BackIsHidden' not in tts_entry
    assert http('GET', '/api/decks/1/tts?shape=bogus', expect=400)['error'] == 'bad_query'
    dj_h = http('GET', '/api/decks/1/json')
    assert dj_h['format'] == 'decker-deck-v1' and dj_h['name'] == 'Sample Magic' and len(dj_h['cards']) == 5, dj_h
    assert http('GET', '/api/decks/1/deckjson')['name'] == 'Sample Magic'
    # Identify / parse.
    assert http('GET', '/api/identify?header=MTG')['game'] == 'magic'
    assert http('POST', '/api/identify', b'Text\n4 Baz\n')['game'] == 'text'
    assert http('GET', '/api/identify', expect=400)['error'] == 'bad_query'
    parsed_h = http('POST', '/api/parse', deck_bytes)
    assert parsed_h['total_cards'] == 23 and parsed_h['game'] == 'magic' and len(parsed_h['cards']) == 5, parsed_h
    assert http('POST', '/api/parse', b'not a deck', expect=400)['error'] == 'bad_request'
    # TTS validate/load and tts_mismatch over HTTP.
    val = http('POST', '/api/tts/validate', tts_bytes)
    assert val['valid'] is True and val['deck']['total'] == 23 and val['deck']['back_is_hidden'] is False, val
    assert val['deck']['name'] == 'Sample Magic' and val['deck']['custom_decks'] == 1, val
    lenient_h = http('POST', '/api/tts/validate', open(lenient_file, 'rb').read())
    assert lenient_h['valid'] is True and lenient_h['deck']['total'] == 2, lenient_h
    bad_http = copy.deepcopy(tts_fixture)
    bad_http['ObjectStates'][0]['DeckIDs'].pop()
    err = http('POST', '/api/tts/validate', json.dumps(bad_http).encode(), expect=400)
    assert err['error'] == 'tts_mismatch', err
    bad2_http = copy.deepcopy(tts_fixture)
    bad2_http['ObjectStates'][0]['DeckIDs'][0] = 102
    err = http('POST', '/api/tts/validate', json.dumps(bad2_http).encode(), expect=400)
    assert err['error'] == 'tts_mismatch', err
    assert http('POST', '/api/tts/validate', b'{bad', expect=400)['error'] == 'bad_json'
    loadv = http('POST', '/api/tts/load?save=1&source=smoke:tts', tts_bytes)
    assert loadv['valid'] is True and loadv['saved'] is True and loadv['import']['imported'] == 1, loadv
    assert loadv['import']['updated'] == 1 and loadv['import']['inserted'] == 0
    # Editor + import/export HTTP.
    created_h = http('POST', '/api/decks', {"name": "HTTP Deck", "header": "Magic: The Gathering"})
    hid = created_h['id']
    assert created_h['total_cards'] == 0 and created_h['game'] == 'magic', created_h
    assert http('POST', '/api/decks', {"name": "HTTP Deck", "header": "MTG"}, expect=409)['error'] == 'conflict'
    added_h = http('POST', f'/api/decks/{hid}/cards', {"name": "Island", "copies": 2})
    assert added_h['total_cards'] == 2 and added_h['stats']['copies']['Island'] == 2, added_h
    added_h = http('POST', f'/api/decks/{hid}/cards', {"name": "island", "copies": 1})
    assert added_h['stats']['copies']['Island'] == 3, added_h
    rem_h = http('DELETE', f'/api/decks/{hid}/cards/Island?copies=1')
    assert rem_h['stats']['copies']['Island'] == 2, rem_h
    rem_h = http('DELETE', f'/api/decks/{hid}/cards/Island')
    assert rem_h['total_cards'] == 0 and rem_h['distinct_cards'] == 0, rem_h
    assert http('DELETE', f'/api/decks/{hid}/cards/Nope', expect=404)['error'] == 'not_found'
    assert http('DELETE', f'/api/decks/{hid}')['deleted'] is True
    assert http('GET', f'/api/decks/{hid}', expect=404)['error'] == 'not_found'
    imp_h = http('POST', '/api/import?source=smoke:rest', payload)
    assert imp_h['imported'] == 2 and imp_h['inserted'] == 2 and imp_h['provenance_recorded'] is True, imp_h
    assert http('POST', '/api/import?source=smoke:bad', b'{bad', expect=400)['error'] == 'bad_json'
    assert http('POST', '/api/import?source=smoke:bad', b'{}', expect=400)['error'] == 'bad_json'
    assert http('POST', '/api/import?source=smoke:bad', b'not a deck', expect=400)['error'] == 'bad_request'
    exp_h = http('GET', '/api/export?format=deckjson')
    assert isinstance(exp_h, list) and any(d['name'] == 'Imported B' for d in exp_h), exp_h
    exp_tts_h = http('GET', '/api/export?format=tts')
    assert isinstance(exp_tts_h, list) and any(d['name'] == 'Sample Magic' for d in exp_tts_h)
    assert http('GET', '/api/export?format=bogus', expect=400)['error'] == 'bad_query'
    # UI + embedded assets.
    ui = http('GET', '/').decode()
    assert 'P39 decker local port' in ui and 'Sample Magic' in ui and '/decks/1' in ui, ui[:500]
    assert '<form' in ui and 'label for="q"' in ui and 'label for="game"' in ui
    assert 'label for="newName"' in ui and 'label for="importJson"' in ui and 'importBtn' in ui
    assert 'createForm' in ui and 'deckRows' in ui
    assert 'Skip to content' in ui and '<main id="main"' in ui
    assert '<caption>Local deck library</caption>' in ui and 'scope="col"' in ui
    assert '<h1>P39 decker local port</h1>' in ui and 'aria-label="Primary"' in ui
    assert '|' not in ui, 'stray template pipe in rendered index'
    filtered = http('GET', '/?q=Sample').decode()
    assert 'Sample Magic' in filtered
    filtered_none = http('GET', '/?q=zzz').decode()
    assert 'Sample Magic' not in filtered_none
    detail_html = http('GET', '/decks/1').decode()
    assert 'Sample Magic' in detail_html and 'Mountain' in detail_html and '13' in detail_html, detail_html[:800]
    assert 'Add card' in detail_html and 'label for="addCardName"' in detail_html
    assert 'removeCardBtn' in detail_html and '/api/decks/1/tts' in detail_html and '/api/decks/1/json' in detail_html
    assert 'Classic TTS deck-sheet FaceURL' in detail_html and 'http://localhost:20002/Sample%20Magic.jpg' in detail_html
    assert 'Image name' in detail_html and 'scope="col"' in detail_html
    assert '|' not in detail_html, 'stray template pipe in rendered detail'
    assert b'P39 decker local port' in http('GET', '/assets/index.html')
    assert b'<form' in http('GET', '/assets/index.html')
    p39css = http('GET', '/assets/app.css')
    assert b':root' in p39css and b'@media' in p39css and b'overflow-wrap' in p39css
    assert b':focus-visible' in p39css and b'.skip-link' in p39css and b'--focus' in p39css
    assert b'fetch("/api/decks' in http('GET', '/assets/app.js')
    assert b'Static assets for mtg-ports are embedded' in http('GET', '/assets/README.txt')
    notfound = http('GET', '/no-such-page', expect=404)
    assert b'404 not found' in notfound
    assert http('GET', '/api/nope', expect=404)['error'] == 'not_found'
    prov_after = open(os.path.join(server_data, 'provenance.jsonl')).read()
    assert 'smoke:rest' in prov_after and 'smoke:tts' in prov_after, prov_after
    assert prov_after.count('embedded:fixtures/decks/sample_magic.deck') == 1, prov_after
    assert stat.S_IMODE(os.stat(server_data).st_mode) == 0o700
    assert stat.S_IMODE(os.stat(os.path.join(server_data, 'port.sqlite3')).st_mode) == 0o600
    print('HTTP walk PASS (healthz, status, decks list/search/stats, TTS fixture JSON/options, tts_mismatch, deckjson, identify/parse, editor, import/export, UI pages, embedded assets)')

    # Restart persistence without duplicate seeding/provenance.
    server.terminate(); server.wait(timeout=10)
    port2 = free_port()
    server = subprocess.Popen([bin_path, '--data-dir', server_data, 'serve', '--addr', f'127.0.0.1:{port2}'],
                              stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
    health2 = wait_health(port2)
    assert health2['decks'] == 3, health2
    assert http('GET', '/api/decks/1', base_port=port2)['name'] == 'Sample Magic'
    assert len(open(os.path.join(server_data, 'provenance.jsonl')).read().splitlines()) == len(prov_after.splitlines())
    print('restart persistence PASS')
finally:
    if server.poll() is None:
        server.terminate()
        try:
            server.wait(timeout=10)
        except Exception:
            server.kill()

print('smoke walk: p39-decker CLI + HTTP + /healthz + UI + assets + restart restore PASS')
PY

bash "$ROOT/scripts/mutate-p39-decker.sh"
echo "P39 gate: PASS"
