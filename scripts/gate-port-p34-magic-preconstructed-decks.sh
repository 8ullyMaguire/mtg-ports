#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="$ROOT/target"

python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P34-magic-preconstructed-decks.csv')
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
if len(rows) != 10:
    sys.exit(f'expected 10 P34 inventory rows, got {len(rows)}')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out={sum(r["status"]=="out-of-scope" for r in rows)}')
PY

echo "fixture hashes:"
sha256sum crates/port-p34-magic-preconstructed-decks/fixtures/precons_*.json \
  crates/port-p34-magic-preconstructed-decks/fixtures/decklists/*.txt \
  crates/port-p34-magic-preconstructed-decks/fixtures/sets.json \
  crates/port-p34-magic-preconstructed-decks/fixtures/deck_types.json \
  crates/port-p34-magic-preconstructed-decks/fixtures/valid_card_names.txt \
  crates/port-p34-magic-preconstructed-decks/assets/*

cargo test -p port-p34-magic-preconstructed-decks --quiet
cargo build --release -p port-p34-magic-preconstructed-decks
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p34-magic-preconstructed-decks"
test -x "$BIN"

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p34-smoke.XXXXXX")"
cleanup() { rm -rf "$SMOKE_DIR"; }
trap cleanup EXIT

python3 - "$BIN" "$SMOKE_DIR" <<'PY'
import copy, hashlib, json, os, shutil, socket, subprocess, sys, time, urllib.error, urllib.parse, urllib.request

bin_path, smoke = sys.argv[1], sys.argv[2]
root = os.getcwd()
crate = os.path.join(root, 'crates', 'port-p34-magic-preconstructed-decks')
fixture_m21 = os.path.join(crate, 'fixtures', 'precons_m21.json')
fixture_extra = os.path.join(crate, 'fixtures', 'precons_extra.json')
fixture_call = os.path.join(crate, 'fixtures', 'decklists', 'call_of_the_kor.txt')
fixture_ench = os.path.join(crate, 'fixtures', 'decklists', 'enchantress_rubinia.txt')
call_bytes = open(fixture_call, 'rb').read()
ench_bytes = open(fixture_ench, 'rb').read()
call_sha = hashlib.sha256(call_bytes).hexdigest()
ench_sha = hashlib.sha256(ench_bytes).hexdigest()
assert call_sha == '68b3299e9be4885b960c4c88020f9a17e3e60230abcdf1739a94a9e091ea0564', call_sha
assert ench_sha == 'd53b757c31f8a71b0084f97d10765388796ea3794b9624235a57a8539ef4acc2', ench_sha
m21 = json.load(open(fixture_m21))
extra = json.load(open(fixture_extra))
hare = next(d for d in m21['decks'] if d['name'] == 'Hare Raising')
call = next(d for d in extra['decks'] if d['name'] == 'Call of the Kor - Advanced Deck')
ench = next(d for d in extra['decks'] if d['name'] == 'Enchantress Rubinia')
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
assert st['port'] == 'p34-magic-preconstructed-decks' and st['version'] == '0.1.0', st
assert st['runtime'] if 'runtime' in st else True
assert st['decks'] == 6 and st['sets_count'] == 10 and st['annotations'] == 15, st
assert len(st['fixtures']) == 7, st['fixtures']
assert len(st['deck_types']) == 4, st['deck_types']
assert st['source_policy']['scraping'] is False and st['source_policy']['network'] is False
assert st['source_policy']['third_party_mirror'] is False and st['source_policy']['ruby_runtime'] is False
assert st['source_policy']['runtime'] == 'rust-single-binary', st['source_policy']
assert 'blocked' in st['source_policy']['unlicensed_upstream_datasets']

sets = cli('sets')
assert sets['count'] == 10 and sets['symbol_source']['available'] is False, sets
assert sets['symbol_source']['asset'] is None and 'No set symbol' in sets['symbol_source']['note']
blb = next(s for s in sets['sets'] if s['code'] == 'blb')
assert blb['name'] == 'Bloomburrow' and blb['annotations'] == 0 and blb['symbol']['available'] is False, blb
assert blb['symbol']['asset'] is None
set_blb = cli('set', 'BLB')
assert set_blb['set']['code'] == 'blb' and set_blb['set']['name'] == 'Bloomburrow', set_blb
assert set_blb['annotations'] == [], set_blb['annotations']
set_tmp = cli('set', 'tmp')
assert len(set_tmp['annotations']) == 1 and set_tmp['annotations'][0]['name'] == 'Plains', set_tmp
ann_tmp = cli('annotations', '--set', 'tmp')
assert ann_tmp['total'] == 1 and ann_tmp['annotations'][0]['set_code'] == 'tmp', ann_tmp
assert ann_tmp['annotations'][0]['number'] == '*' and ann_tmp['annotations'][0]['count'] == 18
ann_all = cli('annotations')
assert ann_all['total'] >= 15, ann_all

lst = cli('list')
assert lst['total'] == 6 and lst['count'] == 6, lst
assert cli('search', 'hare')['total'] == 1
assert cli('list', '--type', 'Starter Kit')['total'] == 3
assert cli('list', '--set', 'blb')['total'] == 1
assert cli('list', '--format', 'commander')['total'] == 1
assert cli('list', '--category', 'guide')['total'] == 1
page = cli('list', '--limit', '2', '--offset', '1')
assert page['total'] == 6 and page['count'] == 2 and page['decks'][0]['id'] == 2, page

call_detail = cli('show', 'Call of the Kor - Advanced Deck')
assert call_detail['name'] == 'Call of the Kor - Advanced Deck' and call_detail['format'] == 'standard', call_detail
assert call_detail['category'] == 'guide' and call_detail['set_code'] == 'sth' and call_detail['set_name'] == 'Stronghold', call_detail
assert call_detail['release_date'] == '1998-03-02' and call_detail['main_count'] == 60 and call_detail['sideboard_count'] == 15
assert len(call_detail['cards']) == 14 and len(call_detail['sideboard']) == 10 and call_detail['commander'] == []
assert call_detail['source'] == 'https://www.mtggoldfish.com/deck/5783379'
ench_detail = cli('show', 'Enchantress Rubinia')
assert ench_detail['format'] == 'commander' and ench_detail['set_code'] == 'td0' and ench_detail['main_count'] == 99
assert len(ench_detail['commander']) == 1 and ench_detail['commander'][0]['name'] == 'Rubinia Soulsinger'
assert len(ench_detail['cards']) == 76 and ench_detail['sideboard'] == []

# Export single decklists byte-for-byte (CLI file + stdout).
call_out = os.path.join(smoke, 'call.txt')
exp_call = cli('export', 'Call of the Kor - Advanced Deck', '--format', 'txt', '--out', call_out)
assert exp_call['format'] == 'txt' and exp_call['sha256'] == call_sha and exp_call['bytes'] == len(call_bytes), exp_call
assert open(call_out, 'rb').read() == call_bytes
assert cli('export', 'Call of the Kor - Advanced Deck', '--format', 'txt', raw=True).encode() == call_bytes
ench_out = os.path.join(smoke, 'ench.txt')
exp_ench = cli('export', 'Enchantress Rubinia', '--format', 'txt', '--out', ench_out)
assert exp_ench['sha256'] == ench_sha and open(ench_out, 'rb').read() == ench_bytes, exp_ench
exp_json = cli('export', 'Call of the Kor - Advanced Deck', '--format', 'json')
for key in ['name','type','category','format','set_code','set_name','release_date','cards','sideboard','commander']:
    assert exp_json[key] == call[key], key
assert exp_json['source'] == call['source']

all_json_file = os.path.join(smoke, 'all_decks.json')
all_exp = cli('export-all', '--format', 'json', '--out', all_json_file)
assert all_exp['decks'] == 6 and all_exp['exported'] is True, all_exp
all_decks = json.load(open(all_json_file))
assert isinstance(all_decks, list) and len(all_decks) == 6
assert cli('export-all', '--format', 'json', '--out', '-') == all_decks
export_txt_dir = os.path.join(smoke, 'txt_tree')
all_txt = cli('export-all', '--format', 'txt', '--out', export_txt_dir)
assert all_txt['decks'] == 6 and all_txt['format'] == 'txt', all_txt
assert 'data/advanced/sth/Call of the Kor - Advanced Deck.txt' in all_txt['files'], all_txt['files']
assert 'data/cmd-mtgo/td0/Enchantress Rubinia.txt' in all_txt['files']
assert open(os.path.join(export_txt_dir, 'data/advanced/sth/Call of the Kor - Advanced Deck.txt'), 'rb').read() == call_bytes
assert open(os.path.join(export_txt_dir, 'data/cmd-mtgo/td0/Enchantress Rubinia.txt'), 'rb').read() == ench_bytes

# Plain-text parsing, validation scripts and build_jsons.
parsed = cli('parse-decklist', fixture_call, '--type', 'advanced', '--set', 'sth')
assert parsed['name'] == 'Call of the Kor - Advanced Deck' and parsed['set_name'] == 'Stronghold', parsed
assert parsed['format'] == 'standard' and parsed['category'] == 'guide' and parsed['set_code'] == 'sth'
assert len(parsed['cards']) == 14 and len(parsed['sideboard']) == 10 and parsed['commander'] == []
assert parsed['sections']['parsed']['Main Deck'][0]['name'] == 'Infantry Veteran'
assert parsed['sections']['parsed']['Main Deck'][-1]['set'] == 'tmp'
vc = cli('validate-card-names')
assert vc['ok'] is True and vc['checked_decks'] == 2 and vc['valid_names'] == 173 and vc['errors'] == [], vc
vm = cli('validate-metadata')
assert vm['ok'] is True and vm['checked_decks'] == 2 and vm['errors'] == [], vm
built = cli('build-jsons')
assert built['ok'] is True and built['checked_decks'] == 2 and built['errors'] == [], built
assert len(built['decks']) == 2
bd0, bd1 = built['decks']
assert bd0['name'] == 'Call of the Kor - Advanced Deck' and bd0['type'] == 'Advanced Deck' and bd0['set_code'] == 'sth'
assert bd0['category'] == 'guide' and bd0['format'] == 'standard' and bd0['set_name'] == 'Stronghold'
assert bd0['release_date'] == '1998-03-02' and bd0['source'] == 'https://www.mtggoldfish.com/deck/5783379'
assert len(bd0['cards']['Main Deck']) == 14 and len(bd0['cards']['Sideboard']) == 10
plains = next(c for c in bd0['cards']['Main Deck'] if c['name'] == 'Plains')
assert plains['set'] == 'tmp' and plains['number'] == '*' and plains['count'] == 18, plains
assert bd1['name'] == 'Enchantress Rubinia' and bd1['type'] == 'MTGO Commander Deck' and bd1['set_code'] == 'td0'
assert bd1['format'] == 'commander' and bd1['set_name'] == 'Magic Online Theme Decks'
assert bd1['cards']['Commander'][0]['name'] == 'Rubinia Soulsinger'
assert sum(c['count'] for c in bd1['cards']['Main Deck']) == 99
build_file = os.path.join(smoke, 'built_decks.json')
built_out = cli('build-jsons', '--out', build_file)
assert built_out['written'] is True and built_out['decks'] == 2 and len(json.load(open(build_file))) == 2
# Local user decklist dir validation/build (no network).
user_dir = os.path.join(smoke, 'user_decklists')
os.makedirs(os.path.join(user_dir, 'advanced', 'sth'))
os.makedirs(os.path.join(user_dir, 'cmd-mtgo', 'td0'))
shutil.copyfile(fixture_call, os.path.join(user_dir, 'advanced', 'sth', 'Call of the Kor - Advanced Deck.txt'))
shutil.copyfile(fixture_ench, os.path.join(user_dir, 'cmd-mtgo', 'td0', 'Enchantress Rubinia.txt'))
ub = cli('build-jsons', '--dir', user_dir)
assert ub['ok'] is True and len(ub['decks']) == 2, ub
assert cli('validate-card-names', '--dir', user_dir)['ok'] is True
assert cli('validate-metadata', '--dir', user_dir)['ok'] is True
bad_dir = os.path.join(smoke, 'bad_decklists')
os.makedirs(os.path.join(bad_dir, 'advanced', 'sth'))
open(os.path.join(bad_dir, 'advanced', 'sth', 'Bad.txt'), 'w').write('// NAME: Bad\n// DATE: 1998-03-02\n60 Disenchnt\n')
badvc = cli('validate-card-names', '--dir', bad_dir, expect=1)
bad_json = json.loads(badvc.stdout)
assert bad_json['ok'] is False and any('Unknown card' in e for e in bad_json['errors']), bad_json
badmeta = cli('validate-metadata', '--dir', bad_dir, expect=1)
badmeta_json = json.loads(badmeta.stdout)
assert badmeta_json['ok'] is False and any('no source provided' in e for e in badmeta_json['errors']), badmeta_json

# Pool CLI.
pool_all = cli('pool')
assert pool_all['precon_only'] is True and pool_all['total'] >= 190, pool_all
pool_plains = cli('pool', '--q', 'plains')
assert pool_plains['count'] >= 4 and all('plains' in c['name'].lower() for c in pool_plains['cards'])
pool_cmd = cli('pool', '--q', 'Rubinia', '--board', 'commander')
assert pool_cmd['count'] == 1 and pool_cmd['cards'][0]['name'] == 'Rubinia Soulsinger', pool_cmd
pool_side = cli('pool', '--deck', 'Call of the Kor - Advanced Deck', '--board', 'sideboard')
assert pool_side['count'] == 10, pool_side
pool_forest = cli('pool', '--q', 'Forest', '--deck', 'Enchantress Rubinia')
assert pool_forest['count'] == 1 and pool_forest['cards'][0]['count'] == 10, pool_forest
pool_tmp = cli('pool', '--q', 'Plains', '--deck', 'Call of the Kor - Advanced Deck')
assert pool_tmp['count'] == 1 and pool_tmp['cards'][0]['annotated'] is True and pool_tmp['cards'][0]['set_code'] == 'tmp'

# Fresh data-dir import/export via CLI and global flags.
data2 = os.path.join(smoke, 'data2')
imp = cli('import', all_json_file, data_dir=data2)
assert imp['total'] == 6 and imp['imported'] == 6 and imp['updated'] == 6 and imp['inserted'] == 0, imp
assert imp['skipped'] == 0 and imp['provenance_recorded'] is True
assert cli('status', data_dir=data2)['decks'] == 6
g_imp = cli('--import', all_json_file, data_dir=data2)
assert g_imp['imported'] == 6 and g_imp['provenance_recorded'] is True, g_imp
g_exp = cli('--export', '-', data_dir=data2)
assert isinstance(g_exp, list) and len(g_exp) == 6
g_file = os.path.join(smoke, 'global_export.json')
g_sum = cli('--export', g_file, data_dir=data2)
assert g_sum['decks'] == 6 and len(json.load(open(g_file))) == 6
prov2 = open(os.path.join(data2, 'provenance.jsonl')).read()
assert 'import:cli:import:' in prov2 and 'import:cli:--import:' in prov2, prov2
bad_file = os.path.join(smoke, 'bad.json')
open(bad_file, 'w').write('{"foo": 1}')
proc = subprocess.run([bin_path, '--headless', '--data-dir', data, 'import', bad_file], capture_output=True, text=True)
assert proc.returncode == 1 and 'bad_request' in proc.stderr, (proc.returncode, proc.stderr)
bad_txt = os.path.join(smoke, 'bad_deck.txt')
open(bad_txt, 'w').write('not a decklist\n')
proc = subprocess.run([bin_path, '--headless', '--data-dir', data, 'parse-decklist', bad_txt, '--type', 'advanced', '--set', 'sth'], capture_output=True, text=True)
assert proc.returncode == 1 and 'bad_request' in proc.stderr, (proc.returncode, proc.stderr)

# Permissions + provenance.
import stat
assert stat.S_IMODE(os.stat(data).st_mode) == 0o700
assert stat.S_IMODE(os.stat(os.path.join(data, 'port.sqlite3')).st_mode) == 0o600
prov = open(os.path.join(data, 'provenance.jsonl')).read()
for fname in ['precons_m21.json','precons_extra.json','sets.json','deck_types.json','valid_card_names.txt']:
    h = hashlib.sha256(open(os.path.join(crate, 'fixtures', fname), 'rb').read()).hexdigest()
    assert h in prov, f'missing embedded provenance {fname}'
assert call_sha in prov and ench_sha in prov
print('CLI walk PASS (status, sets, annotations, browse/search/show, txt/json export, export-all, parse, validate, build-jsons, pool, import/provenance, errors)')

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
    assert health['port'] == 'p34-magic-preconstructed-decks' and health['status'] == 'ok', health
    assert health['runtime'] == 'rust-single-binary' and health['version'] == '0.1.0'
    assert health['decks'] == 6 and health['cards'] >= 190 and health['sets'] == 10, health
    assert health['annotations'] >= 15 and health['api'] == '/api' and health['ui_assets'] >= 3, health
    q = urllib.parse.quote
    status = http('GET', '/api/status')
    assert status['decks'] == 6 and status['sets_count'] == 10 and len(status['fixtures']) == 7, status
    assert status['source_policy']['ruby_runtime'] is False and status['source_policy']['runtime'] == 'rust-single-binary'
    assert status['source_policy']['scraping'] is False and status['source_policy']['network'] is False
    sets = http('GET', '/api/sets')
    assert sets['count'] == 10 and sets['symbol_source']['available'] is False and sets['symbol_source']['asset'] is None
    blb = next(s for s in sets['sets'] if s['code'] == 'blb')
    assert blb['name'] == 'Bloomburrow' and blb['symbol']['available'] is False and blb['symbol']['asset'] is None
    assert http('GET', '/api/sets/blb')['set']['code'] == 'blb'
    assert http('GET', '/api/sets/zzz', expect=404)['error'] == 'not_found'
    ann = http('GET', '/api/annotations?set=tmp')
    assert ann['total'] == 1 and ann['annotations'][0]['name'] == 'Plains' and ann['annotations'][0]['set_code'] == 'tmp'
    assert http('GET', '/api/annotations')['total'] >= 15
    assert http('GET', '/api/decks')['total'] == 6
    assert http('GET', '/api/decks?q=hare')['total'] == 1
    assert http('GET', '/api/decks?type=Starter%20Kit')['total'] == 3
    assert http('GET', '/api/decks?set=blb')['total'] == 1
    assert http('GET', '/api/decks?format=commander')['total'] == 1
    assert http('GET', '/api/decks?category=guide')['total'] == 1
    pg = http('GET', '/api/decks?limit=2&offset=1')
    assert pg['total'] == 6 and pg['count'] == 2 and pg['decks'][0]['id'] == 2, pg
    assert http('GET', '/api/decks?limit=abc', expect=400)['error'] == 'bad_query'
    assert http('GET', '/api/decks?offset=-1', expect=400)['error'] == 'bad_query'
    all_http = http('GET', '/api/decks')
    ids = {d['name']: d['id'] for d in all_http['decks']}
    hare_id, call_id, ench_id = ids['Hare Raising'], ids['Call of the Kor - Advanced Deck'], ids['Enchantress Rubinia']
    assert http('GET', f'/api/decks/{call_id}')['name'] == 'Call of the Kor - Advanced Deck'
    assert http('GET', '/api/decks/Hare%20Raising')['id'] == hare_id
    assert http('GET', '/api/decks/9999', expect=404)['error'] == 'not_found'
    assert http('GET', '/api/decks?q=', expect=200)['total'] == 6
    assert http('GET', '/api/nope', expect=404)['error'] == 'not_found'
    st_code, raw_txt, hdr = http_raw('GET', f'/api/decks/{call_id}/txt')
    assert st_code == 200 and raw_txt == call_bytes, (st_code, len(raw_txt))
    assert hdr.get('Content-Type', '').startswith('text/plain'), hdr
    assert 'Call of the Kor - Advanced Deck.txt' in hdr.get('Content-Disposition', ''), hdr
    st_code, raw_en, _ = http_raw('GET', f'/api/decks/{ench_id}/txt')
    assert st_code == 200 and raw_en == ench_bytes
    deck_json = http('GET', f'/api/decks/{call_id}/json')
    assert deck_json['name'] == 'Call of the Kor - Advanced Deck' and len(deck_json['cards']) == 14 and len(deck_json['sideboard']) == 10
    assert deck_json['commander'] == []
    assert len(http('GET', f'/api/decks/{ench_id}/json')['commander']) == 1
    assert http('GET', f'/api/decks/{call_id}/txt?x=1', expect=200) is not None
    rub = http('GET', '/api/pool?q=Rubinia&board=commander')
    assert rub['count'] == 1 and rub['cards'][0]['board'] == 'commander'
    side = http('GET', f'/api/pool?deck={q("Call of the Kor - Advanced Deck")}&board=sideboard')
    assert side['count'] == 10, side
    assert http('GET', '/api/pool?board=bogus', expect=400)['error'] == 'bad_query'
    assert http('GET', '/api/pool?limit=abc', expect=400)['error'] == 'bad_query'
    exp_json = http('GET', '/api/export?format=json')
    assert isinstance(exp_json, list) and len(exp_json) == 6
    exp_txt = http('GET', '/api/export?format=txt')
    assert exp_txt['format'] == 'txt' and exp_txt['count'] == 6 and len(exp_txt['files']) == 6, exp_txt
    assert http('GET', '/api/export?format=dck', expect=400)['error'] == 'bad_query'
    imp_res = http('POST', '/api/import?source=smoke:rest', exp_json)
    assert imp_res['imported'] == 6 and imp_res['skipped'] == 0 and imp_res['provenance_recorded'] is True, imp_res
    assert imp_res['updated'] == 6 and imp_res['inserted'] == 0
    assert http('POST', '/api/import?source=smoke:bad', 'not json', expect=400)['error'] == 'bad_request'
    assert http('POST', '/api/import', {'foo': 1}, expect=400)['error'] == 'bad_request'
    st_code, raw_parsed, _ = http_raw('POST', '/api/parse-decklist?type=advanced&set=sth', call_bytes)
    assert st_code == 200, (st_code, raw_parsed[:300])
    parsed = json.loads(raw_parsed)
    assert parsed['name'] == 'Call of the Kor - Advanced Deck' and len(parsed['cards']) == 14 and len(parsed['sideboard']) == 10
    assert parsed['set_name'] == 'Stronghold' and parsed['format'] == 'standard'
    st_code, raw_bad, _ = http_raw('POST', '/api/parse-decklist?type=advanced&set=sth', b'not a decklist')
    assert st_code == 400 and json.loads(raw_bad)['error'] == 'bad_request', (st_code, raw_bad)
    st_code, raw_err, _ = http_raw('POST', '/api/parse-decklist', call_bytes)
    assert st_code == 400 and json.loads(raw_err)['error'] == 'bad_query', (st_code, raw_err)
    vc_http = http('GET', '/api/validate/card-names')
    assert vc_http['ok'] is True and vc_http['checked_decks'] == 2 and vc_http['valid_names'] == 173
    vm_http = http('GET', '/api/validate/metadata')
    assert vm_http['ok'] is True and vm_http['checked_decks'] == 2
    bj_http = http('GET', '/api/build-jsons')
    assert bj_http['ok'] is True and len(bj_http['decks']) == 2 and bj_http['decks'][0]['name'] == 'Call of the Kor - Advanced Deck'
    st_code, raw_bj, _ = http_raw('POST', f'/api/build-jsons?type=advanced&set=sth&filename={q("Call of the Kor - Advanced Deck.txt")}', call_bytes)
    assert st_code == 200
    bj_one = json.loads(raw_bj)
    assert bj_one['ok'] is True and len(bj_one['decks']) == 1, bj_one
    assert len(bj_one['decks'][0]['cards']['Main Deck']) == 14 and len(bj_one['decks'][0]['cards']['Sideboard']) == 10
    st_code, raw_vcp, _ = http_raw('POST', f'/api/validate/card-names?type=advanced&set=sth&filename={q("Call of the Kor - Advanced Deck.txt")}', call_bytes)
    assert st_code == 200 and json.loads(raw_vcp)['ok'] is True
    st_code, raw_vmp, _ = http_raw('POST', f'/api/validate/metadata?type=advanced&set=sth&filename={q("Call of the Kor - Advanced Deck.txt")}', call_bytes)
    assert st_code == 200 and json.loads(raw_vmp)['ok'] is True
    st_code, raw_bjbad, _ = http_raw('POST', '/api/build-jsons?type=advanced&set=sth&filename=Bad.txt', b'// NAME: Bad\n// SOURCE: local\n60 Disenchnt\n')
    assert st_code == 200 and json.loads(raw_bjbad)['ok'] is False
    # UI + assets.
    ui = http('GET', '/').decode()
    assert 'P34 magic-preconstructed-decks local port' in ui and '<form' in ui and 'label for="q"' in ui, ui[:500]
    assert 'Hare Raising' in ui and f'/decks/{hare_id}' in ui and 'importJson' in ui and 'importBtn' in ui
    assert 'class="skip-link"' in ui and 'aria-current="page"' in ui and 'id="main"' in ui, 'shell landmarks'
    assert 'class="set-group"' in ui and '<h3 id="set-blb">' in ui and 'Bloomburrow' in ui, 'set-grouped browse'
    assert ui.count('class="set-group"') == 5, 'expected 5 set groups on home'
    assert 'data-label="Cards"' in ui and '60 cards' in ui and '100 cards' in ui, 'deck card counts'
    assert 'data-label="Category"' in ui and 'Clear filters' in ui and 'importFile' in ui, 'browse controls'
    assert 'class="site-footer"' in ui and 'class="tagline"' in ui, 'shell footer/tagline'
    filtered = http('GET', '/?q=Hare').decode()
    assert 'Hare Raising' in filtered and 'Blue-Black' not in filtered
    assert filtered.count('class="set-group"') == 1, 'filter narrows set groups'
    empty_html = http('GET', '/?q=zzzz').decode()
    assert 'No decks match these filters' in empty_html and 'class="set-group"' not in empty_html
    detail_html = http('GET', f'/decks/{call_id}').decode()
    assert 'Call of the Kor - Advanced Deck' in detail_html and 'Main deck' in detail_html and 'Sideboard' in detail_html
    assert 'Download decklist .txt' in detail_html and 'Stronghold' in detail_html
    assert 'class="meta-grid"' in detail_html and 'class="deck-headline"' in detail_html, 'detail metadata grid'
    assert 'Stronghold — Advanced Deck — Standard deck — 1998-03-02' in detail_html, 'detail headline'
    assert 'cross-set' in detail_html and 'data-label="Card"' in detail_html, 'cross-set card badge'
    assert 'No commander entries' not in detail_html and 'No sideboard entries' not in detail_html, 'empty sections omitted'
    assert 'card pool entries for this deck' in detail_html and f'/pool?deck={call_id}' in detail_html
    cmd_html = http('GET', f'/decks/{ench_id}').decode()
    assert 'Commander' in cmd_html and 'Rubinia Soulsinger' in cmd_html and 'MTGO Commander Deck' in cmd_html
    assert 'No commander entries' not in cmd_html and 'No sideboard entries' not in cmd_html
    pool_html = http('GET', '/pool').decode()
    assert 'Precon-only card pool' in pool_html and 'label for="board"' in pool_html and 'label for="q"' in pool_html
    assert 'list="deckList"' in pool_html and '<datalist id="deckList">' in pool_html and 'Hare Raising' in pool_html
    assert 'data-label="Annotated"' in pool_html and 'badge cross-set' in pool_html, 'pool badges'
    sets_html = http('GET', '/sets').decode()
    assert 'Sets &amp; card annotations' in sets_html and 'Bloomburrow' in sets_html and 'not provided upstream' in sets_html
    assert 'href="/?set=blb"' in sets_html and 'href="/api/sets/blb"' in sets_html, 'set links browse + API'
    assert 'Cross-set annotations' in sets_html and 'cross-set card annotations' in sets_html.lower(), 'annotations table'
    assert 'data-label="Flags"' in sets_html and 'class="stack"' in sets_html, 'annotations table rows'
    static_html = http('GET', '/assets/index.html')
    assert b'P34 magic-preconstructed-decks local port' in static_html
    assert b'<form' in static_html
    assert b'id="deckGroups"' in static_html and b'importFile' in static_html and b'class="skip-link"' in static_html
    p34css = http('GET', '/assets/app.css')
    assert b':root' in p34css and b'@media' in p34css and b'overflow-wrap' in p34css
    assert b'.stack' in p34css and b'data-label' in p34css and b':focus-visible' in p34css
    app_js = http('GET', '/assets/app.js')
    assert b'fetch("/api/decks' in app_js
    assert b'deckGroups' in app_js and b'importFile' in app_js and b'data-label' in app_js
    assert b'Static assets for mtg-ports are embedded' in http('GET', '/assets/README.txt')
    notfound = http('GET', '/no-such-page', expect=404)
    assert b'404 not found' in notfound
    prov_after_http = open(os.path.join(server_data, 'provenance.jsonl')).read()
    assert 'import:smoke:rest' in prov_after_http, prov_after_http
    assert stat.S_IMODE(os.stat(server_data).st_mode) == 0o700
    assert stat.S_IMODE(os.stat(os.path.join(server_data, 'port.sqlite3')).st_mode) == 0o600
    print('HTTP walk PASS (API reads/writes/errors, sets/annotations, txt byte parity, pool, export, import, parse/validate/build, UI pages, embedded assets)')

    # Restart and verify persistence under --data-dir without duplicate seeding/provenance.
    server.terminate(); server.wait(timeout=10)
    port2 = free_port()
    server = subprocess.Popen([bin_path, '--data-dir', server_data, 'serve', '--addr', f'127.0.0.1:{port2}'],
                              stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
    health2 = wait_health(port2)
    assert health2['decks'] == 6, health2
    assert http('GET', '/api/decks/Hare%20Raising', base_port=port2)['id'] == hare_id
    assert len(open(os.path.join(server_data, 'provenance.jsonl')).read().splitlines()) == len(prov_after_http.splitlines())
    print('restart persistence PASS')
finally:
    if server.poll() is None:
        server.terminate()
        try:
            server.wait(timeout=10)
        except Exception:
            server.kill()

print('smoke walk: p34-magic-preconstructed-decks CLI + HTTP + /healthz + UI + assets + restart restore PASS')
PY

bash "$ROOT/scripts/mutate-p34-magic-preconstructed-decks.sh"
echo "P34 gate: PASS"
