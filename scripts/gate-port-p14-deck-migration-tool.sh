#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="$ROOT/target"

python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P14-deck-migration-tool.csv')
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
if len(rows) != 13:
    sys.exit(f'expected 13 P14 inventory rows, got {len(rows)}')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out={sum(r["status"]=="out-of-scope" for r in rows)}')
PY

echo "fixture hashes:"
sha256sum crates/port-p14-deck-migration-tool/fixtures/* crates/port-p14-deck-migration-tool/assets/*

cargo test -p port-p14-deck-migration-tool --quiet
cargo build --release -p port-p14-deck-migration-tool
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p14-deck-migration-tool"
test -x "$BIN"

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p14-smoke.XXXXXX")"
cleanup() { rm -rf "$SMOKE_DIR"; }
trap cleanup EXIT

python3 - "$BIN" "$SMOKE_DIR" <<'PY'
import copy, hashlib, json, os, socket, subprocess, sys, time, urllib.error, urllib.parse, urllib.request

bin_path, smoke = sys.argv[1], sys.argv[2]
root = os.getcwd()
crate = os.path.join(root, 'crates', 'port-p14-deck-migration-tool')
m21 = json.load(open(os.path.join(crate, 'fixtures', 'precons_m21.json')))
extra = json.load(open(os.path.join(crate, 'fixtures', 'precons_extra.json')))
golden = open(os.path.join(crate, 'fixtures', 'golden_hare_raising.dck'), 'rb').read()
golden_sha = hashlib.sha256(golden).hexdigest()
assert golden_sha == '5eb638e7414de7b5e1b7117a554afa4770791a0d7eee501ffda3fca53905b588', golden_sha
hare = next(d for d in m21['decks'] if d['name'] == 'Hare Raising')
call = next(d for d in extra['decks'] if d['name'] == 'Call of the Kor - Advanced Deck')
ench = next(d for d in extra['decks'] if d['name'] == 'Enchantress Rubinia')
data = os.path.join(smoke, 'data')

def cli(*args, expect=0, raw=False):
    cmd = [bin_path, '--headless', '--data-dir', data, *args]
    proc = subprocess.run(cmd, capture_output=True, text=True)
    if proc.returncode != expect:
        raise SystemExit(f'CLI failed {cmd}: rc={proc.returncode} stdout={proc.stdout!r} stderr={proc.stderr!r}')
    if expect != 0:
        return proc
    if raw:
        return proc.stdout
    return json.loads(proc.stdout) if proc.stdout.strip() else None

version = subprocess.run([bin_path, '--version'], capture_output=True, text=True, check=True).stdout
assert 'port-p14-deck-migration-tool' in version and '0.1.0' in version, version
print('CLI version ok:', version.strip())

# --- CLI walk: status, browse/search, show, dck, export, pool, migrate, parse-dck ---
status = cli('status')
assert status['port'] == 'p14-deck-migration-tool' and status['decks'] == 6, status
assert len(status['fixtures']) == 3 and status['source_policy']['scraping'] is False, status
assert status['source_policy']['network'] is False and status['source_policy']['runtime'] == 'rust-single-binary', status
assert status['decks_folder'] == 'Preconstructed Decks'

listing = cli('list')
assert listing['total'] == 6 and listing['count'] == 6, listing
assert cli('search', 'Hare')['total'] == 1
assert cli('list', '--type', 'starter kit')['total'] == 3
assert cli('list', '--set', 'blb')['total'] == 1
assert cli('list', '--format', 'commander')['total'] == 1
assert cli('list', '--category', 'guide')['total'] == 1
assert cli('list', '--q', 'zzz-no-match')['total'] == 0
page = cli('list', '--limit', '2', '--offset', '1')
assert page['total'] == 6 and page['count'] == 2 and page['decks'][0]['id'] == 2, page

hare_show = cli('show', 'Hare Raising')
assert hare_show['main_count'] == 60 and len(hare_show['cards']) == 22, hare_show
assert hare_show['set_code'] == 'blb' and hare_show['set_code_upper'] == 'BLB', hare_show
assert hare_show['set_name'] == 'Bloomburrow' and hare_show['release_date'] == '2024-08-02', hare_show
assert hare_show['dck_path'] == 'Preconstructed Decks/Starter Kit/BLB/hare_raising.dck', hare_show
hare_id = hare_show['id']
assert cli('show', str(hare_id))['name'] == 'Hare Raising'

ench_show = cli('show', 'Enchantress Rubinia')
assert len(ench_show['commander']) == 1 and ench_show['commander'][0]['name'] == 'Rubinia Soulsinger', ench_show
assert ench_show['main_count'] == 99 and ench_show['commander_count'] == 1 and ench_show['sideboard_count'] == 0, ench_show
assert ench_show['dck_path'] == 'Preconstructed Decks/MTGO Commander Deck/TD0/enchantress_rubinia.dck', ench_show
ench_id = ench_show['id']

call_show = cli('show', 'Call of the Kor - Advanced Deck')
assert call_show['main_count'] == 60 and call_show['sideboard_count'] == 15, call_show
assert len(call_show['cards']) == 14 and len(call_show['sideboard']) == 10, call_show
assert call_show['set_name'] == 'Stronghold' and call_show['set_code_upper'] == 'STH', call_show
assert call_show['dck_path'] == 'Preconstructed Decks/Advanced Deck/STH/call_of_the_kor___advanced_deck.dck', call_show
for key in ['name','type','category','format','set_code','set_name','release_date','cards','sideboard']:
    assert call_show[key] == call[key], f'fixture mismatch {key}'

# Raw .dck CLI output equals the golden fixture byte-for-byte.
proc = subprocess.run([bin_path, '--headless', '--data-dir', data, 'dck', 'Hare Raising'], capture_output=True)
assert proc.returncode == 0 and proc.stdout == golden, (proc.returncode, proc.stderr[:200], len(proc.stdout))

out_dck = os.path.join(smoke, 'hare.dck')
exp = cli('export', 'Hare Raising', '--format', 'dck', '--out', out_dck)
assert exp['sha256'] == golden_sha and exp['bytes'] == len(golden), exp
assert open(out_dck, 'rb').read() == golden

out_json = os.path.join(smoke, 'hare.json')
expj = cli('export', 'Hare Raising', '--format', 'json', '--out', out_json)
assert expj['format'] == 'json' and os.path.exists(out_json), expj
hare_json = json.load(open(out_json))
for key in ['name','type','category','format','set_code','set_name','release_date','cards','sideboard']:
    assert hare_json[key] == hare[key], f'hare json mismatch {key}'
assert hare_json['commander'] == []

export_dck_dir = os.path.join(smoke, 'exported_dck')
all_dck = cli('export-all', '--format', 'dck', '--out', export_dck_dir)
assert all_dck['decks'] == 6 and len(all_dck['files']) == 6, all_dck
assert 'Preconstructed Decks/Starter Kit/BLB/hare_raising.dck' in all_dck['files']
assert 'Preconstructed Decks/Advanced Deck/STH/call_of_the_kor___advanced_deck.dck' in all_dck['files']
assert open(os.path.join(export_dck_dir, 'Preconstructed Decks/Starter Kit/BLB/hare_raising.dck'), 'rb').read() == golden
assert os.path.exists(os.path.join(export_dck_dir, 'Preconstructed Decks/MTGO Commander Deck/TD0/enchantress_rubinia.dck'))

all_json_file = os.path.join(smoke, 'all_decks.json')
all_exp = cli('export-all', '--format', 'json', '--out', all_json_file)
assert all_exp['decks'] == 6, all_exp
all_decks = json.load(open(all_json_file))
assert isinstance(all_decks, list) and len(all_decks) == 6
exported_call = next(d for d in all_decks if d['name'] == 'Call of the Kor - Advanced Deck')
assert exported_call['commander'] == [] and len(exported_call['sideboard']) == 10
exported_ench = next(d for d in all_decks if d['name'] == 'Enchantress Rubinia')
assert exported_ench['commander'][0]['name'] == 'Rubinia Soulsinger'

# Fresh data dir import via CLI + global --import/--export.
data2 = os.path.join(smoke, 'data2')
imp = json.loads(subprocess.run([bin_path, '--headless', '--data-dir', data2, 'import', all_json_file], capture_output=True, text=True, check=True).stdout)
assert imp['total'] == 6 and imp['imported'] == 6 and imp['skipped'] == 0 and imp['provenance_recorded'] is True, imp
assert imp['updated'] == 6 and imp['inserted'] == 0, imp
assert json.loads(subprocess.run([bin_path, '--headless', '--data-dir', data2, 'status'], capture_output=True, text=True, check=True).stdout)['decks'] == 6
g_imp = json.loads(subprocess.run([bin_path, '--headless', '--data-dir', data2, '--import', all_json_file], capture_output=True, text=True, check=True).stdout)
assert g_imp['imported'] == 6 and g_imp['provenance_recorded'] is True, g_imp
g_exp = json.loads(subprocess.run([bin_path, '--headless', '--data-dir', data2, '--export', '-'], capture_output=True, text=True, check=True).stdout)
assert isinstance(g_exp, list) and len(g_exp) == 6
g_exp_file = os.path.join(smoke, 'global_export.json')
g_exp_summary = json.loads(subprocess.run([bin_path, '--headless', '--data-dir', data2, '--export', g_exp_file], capture_output=True, text=True, check=True).stdout)
assert g_exp_summary['decks'] == 6 and len(json.load(open(g_exp_file))) == 6
prov2 = open(os.path.join(data2, 'provenance.jsonl')).read()
assert 'import:cli:import:' in prov2 and 'import:cli:--import:' in prov2, prov2

# Pool CLI.
pool_all = cli('pool')
assert pool_all['precon_only'] is True and pool_all['total'] >= 190, pool_all
pool_plains = cli('pool', '--q', 'plains')
assert pool_plains['count'] >= 4, pool_plains
assert all('plains' in c['name'].lower() for c in pool_plains['cards'])
pool_cmd = cli('pool', '--q', 'Rubinia', '--board', 'commander')
assert pool_cmd['count'] == 1 and pool_cmd['cards'][0]['name'] == 'Rubinia Soulsinger', pool_cmd
pool_side = cli('pool', '--deck', 'Call of the Kor - Advanced Deck', '--board', 'sideboard')
assert pool_side['count'] == 10, pool_side
pool_forest = cli('pool', '--q', 'Forest', '--deck', 'Enchantress Rubinia')
assert pool_forest['count'] == 1 and pool_forest['cards'][0]['count'] == 10, pool_forest

# Migration CLI with error decks.
migrate_input = os.path.join(smoke, 'migrate_input.json')
broken_date = copy.deepcopy(hare)
broken_date['name'] = 'Broken Missing Date'
del broken_date['release_date']
broken_card = copy.deepcopy(hare)
broken_card['name'] = 'Broken Card Count'
del broken_card['cards'][0]['count']
payload = [call, broken_date, broken_card, hare]
raw = json.dumps(payload)
open(migrate_input, 'w').write(raw)
migrate_out = os.path.join(smoke, 'migrated')
err_file = os.path.join(smoke, 'errors_out.json')
mig = cli('migrate', migrate_input, '--out', migrate_out, '--error-file', err_file)
assert mig['total'] == 4 and mig['migrated'] == 2 and mig['errors'] == 2, mig
assert mig['error_file'] == err_file and mig['imported_to_db'] is True, mig
assert mig['import']['imported'] == 2 and mig['import']['updated'] == 2, mig
assert mig['error_details'][0]['name'] == 'Broken Missing Date' and mig['error_details'][0]['errors'] == ['release_date'], mig
assert mig['error_details'][1]['name'] == 'Broken Card Count' and mig['error_details'][1]['errors'] == ['cards[0].count'], mig
mig_hare = os.path.join(migrate_out, 'Preconstructed Decks/Starter Kit/BLB/hare_raising.dck')
mig_call = os.path.join(migrate_out, 'Preconstructed Decks/Advanced Deck/STH/call_of_the_kor___advanced_deck.dck')
assert open(mig_hare, 'rb').read() == golden
assert open(mig_call).read().startswith('// call_of_the_kor___advanced_deck\n// Set: Stronghold (STH)\n// Release Date: 1998-03-02\n\n')
err_doc = json.load(open(err_file))
assert len(err_doc) == 2 and err_doc[0]['name'] == 'Broken Missing Date' and err_doc[1]['name'] == 'Broken Card Count', err_doc
prov = open(os.path.join(data, 'provenance.jsonl')).read()
assert 'import:cli:migrate:' in prov, prov
assert hashlib.sha256(raw.encode()).hexdigest() in prov, prov
for fname in ['precons_m21.json', 'precons_extra.json', 'golden_hare_raising.dck']:
    h = hashlib.sha256(open(os.path.join(crate, 'fixtures', fname), 'rb').read()).hexdigest()
    assert h in prov, f'missing embedded provenance {fname}'
assert cli('status')['decks'] == 6

# parse-dck mapping.
parsed_call = cli('parse-dck', mig_call)
assert parsed_call['name'] == 'call_of_the_kor___advanced_deck' and parsed_call['set_name'] == 'Stronghold', parsed_call
assert parsed_call['set_code'] == 'STH' and parsed_call['release_date'] == '1998-03-02', parsed_call
assert len(parsed_call['cards']) == 14 and len(parsed_call['sideboard']) == 10, parsed_call
parsed_hare = cli('parse-dck', mig_hare)
assert parsed_hare['name'] == 'hare_raising' and len(parsed_hare['cards']) == 22 and parsed_hare['sideboard'] == []

# migrate --no-import notes provenance without DB import.
ok_input = os.path.join(smoke, 'ok_input.json')
open(ok_input, 'w').write(json.dumps([hare]))
noimp = cli('migrate', ok_input, '--out', os.path.join(smoke, 'migrated_noimport'), '--no-import')
assert noimp['migrated'] == 1 and noimp['errors'] == 0 and noimp['imported_to_db'] is False and noimp['import'] is None, noimp
assert 'migrate:cli:migrate:' in open(os.path.join(data, 'provenance.jsonl')).read()

# Observed upstream format_deck_name drops pre-existing underscores.
under = copy.deepcopy(hare)
under['name'] = 'Hare_Raising'
under_input = os.path.join(smoke, 'under_input.json')
open(under_input, 'w').write(json.dumps([under]))
under_out = os.path.join(smoke, 'migrated_under')
under_res = cli('migrate', under_input, '--out', under_out, '--no-import')
assert under_res['migrated'] == 1 and under_res['errors'] == 0, under_res
under_dck = os.path.join(under_out, 'Preconstructed Decks/Starter Kit/BLB/hareraising.dck')
assert os.path.exists(under_dck), under_res
under_text = open(under_dck).read()
assert under_text.startswith('// hareraising\n// Set: Bloomburrow (BLB)\n'), under_text[:120]

# Pool CLI pagination.
pool_page = cli('pool', '--limit', '5', '--offset', '5')
assert pool_page['count'] == 5 and pool_page['offset'] == 5 and pool_page['total'] >= 190, pool_page
bad_file = os.path.join(smoke, 'bad.json')
open(bad_file, 'w').write('{"foo": 1}')
proc = subprocess.run([bin_path, '--headless', '--data-dir', data, 'import', bad_file], capture_output=True, text=True)
assert proc.returncode == 1 and 'bad_request' in proc.stderr, (proc.returncode, proc.stderr)
print('CLI walk PASS (status, browse/search, show, dck, export, export-all, import, pool, migrate, no-import, parse-dck, provenance)')

# --- HTTP walk ---
def http_raw(method, path, body=None, headers=None, expect=200, base_port=None):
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
    status, raw_body, resp_headers = http_raw(method, path, body, headers, expect, base_port)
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

port_probe = socket.socket(); port_probe.bind(('127.0.0.1', 0)); port = port_probe.getsockname()[1]; port_probe.close()
prov_lines_before = len(open(os.path.join(data, 'provenance.jsonl')).read().splitlines())
server = subprocess.Popen([bin_path, '--data-dir', data, 'serve', '--addr', f'127.0.0.1:{port}'],
                          stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
try:
    health = wait_health(port)
    assert health['port'] == 'p14-deck-migration-tool' and health['status'] == 'ok', health
    assert health['runtime'] == 'rust-single-binary' and health['decks'] == 6, health
    assert health['cards'] >= 190 and health['api'] == '/api' and health['ui_assets'] >= 3, health
    q = urllib.parse.quote
    assert http('GET', '/api/status')['decks'] == 6
    assert http('GET', '/api/decks')['total'] == 6
    assert http('GET', '/api/decks?q=hare')['total'] == 1
    assert http('GET', '/api/decks?type=Starter%20Kit')['total'] == 3
    assert http('GET', '/api/decks?set=blb')['total'] == 1
    assert http('GET', '/api/decks?format=commander')['total'] == 1
    pg = http('GET', '/api/decks?limit=2&offset=1')
    assert pg['total'] == 6 and pg['count'] == 2 and pg['decks'][0]['id'] == 2, pg
    assert http('GET', '/api/decks?limit=abc', expect=400)['error'] == 'bad_query'
    assert http('GET', '/api/decks?offset=-1', expect=400)['error'] == 'bad_query'
    detail = http('GET', f'/api/decks/{hare_id}')
    assert detail['name'] == 'Hare Raising' and detail['main_count'] == 60, detail
    assert http('GET', '/api/decks/Hare%20Raising')['id'] == hare_id
    assert http('GET', '/api/decks/9999', expect=404)['error'] == 'not_found'
    assert http('GET', '/api/decks?q=', expect=200)['total'] == 6
    assert http('GET', '/api/nope', expect=404)['error'] == 'not_found'
    st, raw_dck, hdr = http_raw('GET', f'/api/decks/{hare_id}/dck')
    assert st == 200 and raw_dck == golden, (st, len(raw_dck))
    assert hdr.get('Content-Type', '').startswith('text/plain'), hdr
    assert 'hare_raising.dck' in hdr.get('Content-Disposition', ''), hdr
    deck_json = http('GET', f'/api/decks/{hare_id}/json')
    assert deck_json['name'] == 'Hare Raising' and len(deck_json['cards']) == 22 and deck_json['commander'] == []
    assert len(http('GET', f'/api/decks/{ench_id}/json')['commander']) == 1
    rub = http('GET', '/api/pool?q=Rubinia&board=commander')
    assert rub['count'] == 1 and rub['cards'][0]['board'] == 'commander'
    side = http('GET', f'/api/pool?deck={q("Call of the Kor - Advanced Deck")}&board=sideboard')
    assert side['count'] == 10, side
    assert http('GET', '/api/pool?board=bogus', expect=400)['error'] == 'bad_query'
    assert http('GET', '/api/pool?limit=abc', expect=400)['error'] == 'bad_query'
    exp_json = http('GET', '/api/export?format=json')
    assert isinstance(exp_json, list) and len(exp_json) == 6
    exp_dck = http('GET', '/api/export?format=dck')
    assert exp_dck['format'] == 'dck' and exp_dck['count'] == 6 and len(exp_dck['files']) == 6, exp_dck
    assert http('GET', '/api/export?format=txt', expect=400)['error'] == 'bad_query'
    # REST import + migrate + parse-dck.
    imp_res = http('POST', '/api/import?source=smoke:rest', all_decks)
    assert imp_res['imported'] == 6 and imp_res['skipped'] == 0 and imp_res['provenance_recorded'] is True, imp_res
    assert http('POST', '/api/import?source=smoke:bad', 'not json', expect=400)['error'] == 'bad_request'
    assert http('POST', '/api/import', {'foo': 1}, expect=400)['error'] == 'bad_request'
    mig_res = http('POST', '/api/migrate', [hare, broken_date])
    assert mig_res['migrated'] == 1 and mig_res['errors'] == 1, mig_res
    assert mig_res['files'][0]['path'] == 'Preconstructed Decks/Starter Kit/BLB/hare_raising.dck', mig_res
    assert mig_res['files'][0]['content'].encode() == golden
    assert mig_res['error_details'][0]['errors'] == ['release_date'], mig_res
    under_http = http('POST', '/api/migrate', [under])
    assert under_http['files'][0]['path'] == 'Preconstructed Decks/Starter Kit/BLB/hareraising.dck', under_http
    assert http('POST', '/api/migrate', 'not json', expect=400)['error'] == 'bad_request'
    st, raw_parsed, _ = http_raw('POST', '/api/parse-dck', golden)
    assert st == 200, (st, raw_parsed[:300])
    parsed = json.loads(raw_parsed)
    assert parsed['name'] == 'hare_raising' and len(parsed['cards']) == 22, parsed
    st, raw_bad, _ = http_raw('POST', '/api/parse-dck', b'not a dck')
    assert st == 400 and json.loads(raw_bad)['error'] == 'bad_request', (st, raw_bad)
    # UI + assets.
    ui = http('GET', '/').decode()
    assert 'P14 Deck Migration Tool local port' in ui and '<form' in ui and 'label for="q"' in ui, ui[:500]
    assert 'Hare Raising' in ui and f'/decks/{hare_id}' in ui and 'importJson' in ui and 'migrateBtn' in ui
    assert 'id="deckSummary"' in ui and 'id="deckRows"' in ui and 'class="responsive"' in ui, ui[:500]
    assert 'data-label="Category"' in ui and '<th scope="col">Category</th>' in ui, ui[:500]
    empty_ui = http('GET', '/?q=zzz-no-match').decode()
    assert 'No precon decks match the current filters.' in empty_ui, empty_ui[:500]
    paged_ui = http('GET', '/?limit=2').decode()
    assert 'Entries 1–2 of 6' in paged_ui and 'rel="prev"' not in paged_ui and 'rel="next"' in paged_ui, paged_ui[:800]
    paged_last = http('GET', '/?limit=2&offset=4').decode()
    assert 'Entries 5–6 of 6' in paged_last and 'rel="prev"' in paged_last and 'rel="next"' not in paged_last, paged_last[:800]
    filtered = http('GET', '/?q=Hare').decode()
    assert 'Hare Raising' in filtered and 'Blue-Black' not in filtered
    detail_html = http('GET', f'/decks/{hare_id}').decode()
    assert 'Hare Raising' in detail_html and 'Main deck' in detail_html and 'Sideboard' in detail_html, detail_html[:500]
    assert 'Download .dck' in detail_html and 'Bloomburrow' in detail_html
    assert 'class="responsive"' in detail_html and 'data-label="Card"' in detail_html
    cmd_html = http('GET', f'/decks/{ench_id}').decode()
    assert 'Commander' in cmd_html and 'Rubinia Soulsinger' in cmd_html and 'MTGO Commander Deck' in cmd_html
    pool_html = http('GET', '/pool').decode()
    assert 'Precon-only card pool' in pool_html and 'label for="board"' in pool_html and 'label for="q"' in pool_html
    assert 'class="responsive"' in pool_html and 'data-label="Card"' in pool_html
    assert 'precon_only' in http('GET', '/api/pool?limit=5&offset=5')
    page_pool = http('GET', '/api/pool?limit=5&offset=5')
    assert page_pool['count'] == 5 and page_pool['offset'] == 5, page_pool
    assert http('GET', '/api/pool?offset=-1', expect=400)['error'] == 'bad_query'
    pool_paged_ui = http('GET', '/pool?limit=5&offset=5').decode()
    assert 'Entries 6–10 of' in pool_paged_ui and 'rel="prev"' in pool_paged_ui and 'rel="next"' in pool_paged_ui, pool_paged_ui[:800]
    assert b'P14 Deck Migration Tool local port' in http('GET', '/assets/index.html')
    assert b'<form' in http('GET', '/assets/index.html')
    p14css = http('GET', '/assets/app.css')
    assert b':root' in p14css and b'@media' in p14css and b'overflow-wrap' in p14css
    p14js = http('GET', '/assets/app.js')
    assert b'fetch("/api/decks' in p14js
    assert b'data-label=\"Category\"' in p14js and b'No precon decks match' in p14js
    assert b'Static assets for mtg-ports are embedded' in http('GET', '/assets/README.txt')
    notfound = http('GET', '/no-such-page', expect=404)
    assert b'404 not found' in notfound and b'<nav>' in notfound and b'<main>' in notfound, notfound[:300]
    prov_after_http = open(os.path.join(data, 'provenance.jsonl')).read()
    assert 'import:smoke:rest' in prov_after_http, prov_after_http
    print('HTTP walk PASS (API reads/writes/errors, dck headers, pool, export, migrate, parse-dck, UI pages, embedded assets)')

    # Restart and verify persistence under --data-dir without duplicate seeding/provenance.
    server.terminate(); server.wait(timeout=10)
    probe = socket.socket(); probe.bind(('127.0.0.1', 0)); port2 = probe.getsockname()[1]; probe.close()
    server = subprocess.Popen([bin_path, '--data-dir', data, 'serve', '--addr', f'127.0.0.1:{port2}'],
                              stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
    health2 = wait_health(port2)
    assert health2['decks'] == 6, health2
    assert http('GET', '/api/decks/Hare%20Raising', base_port=port2)['id'] == hare_id
    assert len(open(os.path.join(data, 'provenance.jsonl')).read().splitlines()) == len(prov_after_http.splitlines())
    print('restart persistence PASS')
finally:
    if server.poll() is None:
        server.terminate()
        try:
            server.wait(timeout=10)
        except Exception:
            server.kill()

print('smoke walk: p14-deck-migration-tool CLI + HTTP + /healthz + UI + assets + restart restore PASS')
PY

bash "$ROOT/scripts/mutate-p14-deck-migration-tool.sh"
echo "P14 gate: PASS"
