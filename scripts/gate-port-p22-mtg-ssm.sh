#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

echo "=== parity matrix ==="
python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P22-mtg-ssm.csv')
with p.open(newline='') as fh:
    reader = csv.DictReader(fh)
    required = ['id','upstream','surface','behavior','test','status','evidence']
    if reader.fieldnames != required:
        sys.exit(f'bad columns: {reader.fieldnames}')
    rows = list(reader)
if len(rows) != 12:
    sys.exit(f'expected 12 P22 inventory rows, got {len(rows)}')
expected_ids = [f'P22-{i:02d}' for i in range(1, 13)]
ids = [r['id'] for r in rows]
if ids != expected_ids:
    sys.exit(f'bad row ids: {ids}')
allowed = {'pass','blocked','out-of-scope'}
for r in rows:
    if None in r or None in r.values():
        sys.exit(f'extra columns in {r.get("id")}: {r}')
    for k in required:
        if not (r.get(k) or '').strip():
            sys.exit(f'empty {k} in {r.get("id")}')
    if r['status'] not in allowed:
        sys.exit(f'bad status in {r["id"]}: {r["status"]}')
    if r['status'] == 'blocked' and not r['evidence'].startswith('EXACT MISSING INPUT:'):
        sys.exit(f'blocked row missing exact blocker: {r["id"]}')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out-of-scope={sum(r["status"]=="out-of-scope" for r in rows)}')
PY

echo "=== fixture hashes ==="
sha256sum \
  crates/port-p22-mtg-ssm/fixtures/sets.json \
  crates/port-p22-mtg-ssm/fixtures/cards.jsonl \
  crates/port-p22-mtg-ssm/fixtures/migrations.json \
  crates/port-p22-mtg-ssm/fixtures/legacy_collection.csv \
  crates/port-p22-mtg-ssm/fixtures/expected_create.csv \
  crates/port-p22-mtg-ssm/fixtures/compressed_sample.xlsx \
  crates/port-p22-mtg-ssm/assets/index.html \
  crates/port-p22-mtg-ssm/assets/app.css \
  crates/port-p22-mtg-ssm/assets/app.js \
  crates/port-p22-mtg-ssm/migrations/0001_init.sql

python3 - <<'PY'
import hashlib
from pathlib import Path
expected = {
  'crates/port-p22-mtg-ssm/fixtures/sets.json': '0dc7eb591fc09070fdbfafe01235dd89c85ac038fb419535c62c1e5f9aa1ec7e',
  'crates/port-p22-mtg-ssm/fixtures/cards.jsonl': '3ac0dd30aa99770cdc03c42035fa6e0bdeb5f62f053ae9275a3dee3c9d33b45d',
  'crates/port-p22-mtg-ssm/fixtures/migrations.json': 'b92292991ec6a52f4a1836fcb56b1d12b5decc6686c28f8e35d1ccb699761945',
  'crates/port-p22-mtg-ssm/fixtures/legacy_collection.csv': '63c7d3f467129481effbb6ffffdecfa94689f19fbd2447e043d3c128f3c1975c',
  'crates/port-p22-mtg-ssm/fixtures/expected_create.csv': '148f21da10e7bcc876cce3cbba236f0db36c745c8abe91646dbb6bf10308760e',
  'crates/port-p22-mtg-ssm/fixtures/compressed_sample.xlsx': 'bb7d2e775ad9bac0c9b1e222a68ec786faf79c230570788e4a1099b15c8416f6',
  'crates/port-p22-mtg-ssm/assets/index.html': 'c22a984c1da35dd0319d7070600acc75e1b34ce011735806d71cd4d42650ef2e',
  'crates/port-p22-mtg-ssm/assets/app.css': '0beb1e82579cb158cf3a8974d12d1e3fb9a01fec8daccf260d4b404b2b5de893',
  'crates/port-p22-mtg-ssm/assets/app.js': '6b56d1ec30fb7dfcf2d80fdb98cfd44d828ceb925ff42f296b6cc90a24219009',
  'crates/port-p22-mtg-ssm/migrations/0001_init.sql': '46472750949c33435ecdbe8b11edf0f3981dc6ee5f67c8acbf64594f43379aee',
}
for path, want in expected.items():
    got = hashlib.sha256(Path(path).read_bytes()).hexdigest()
    if got != want:
        raise SystemExit(f'fixture hash drift: {path}: {got} != {want}')
print(f'fixture hashes verified: {len(expected)}')
PY

echo "=== unit tests ==="
cargo test -p port-p22-mtg-ssm --quiet

echo "=== release build ==="
cargo build --release -p port-p22-mtg-ssm
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p22-mtg-ssm"
test -x "$BIN"

PORT="$(python3 - <<'PY'
import socket
s = socket.socket(); s.bind(('127.0.0.1', 0)); print(s.getsockname()[1]); s.close()
PY
)"
SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p22-smoke.XXXXXX")"
SERVER_PID=""
cleanup() {
  if [ -n "$SERVER_PID" ]; then
    kill "$SERVER_PID" 2>/dev/null || true
    wait "$SERVER_PID" 2>/dev/null || true
  fi
  rm -rf "$SMOKE_DIR"
}
trap cleanup EXIT

echo "=== actual-binary CLI + HTTP smoke ==="
python3 - "$BIN" "$PORT" "$SMOKE_DIR" "$ROOT" <<'PY'
import csv, hashlib, io, json, os, re, socket, subprocess, sys, time, urllib.error, urllib.parse, urllib.request, zipfile

bin_path, port, smoke, root = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
data = os.path.join(smoke, 'data')
data2 = os.path.join(smoke, 'data2')
data3 = os.path.join(smoke, 'data3')
fix = os.path.join(root, 'crates/port-p22-mtg-ssm/fixtures')
SHOCK = '00000000-0000-4000-8000-000000000005'
LLANOWAR = '00000000-0000-4000-8000-000000000006'
EMA_BOLT = '00000000-0000-4000-8000-000000000014'

def cli(*args, data_dir=data, expect=0, env=None):
    cmd = [bin_path, '--headless', '--data-dir', data_dir, *args]
    proc = subprocess.run(cmd, capture_output=True, text=True, env=env)
    if proc.returncode != expect:
        raise SystemExit(f'CLI failed {cmd}: rc={proc.returncode} stdout={proc.stdout!r} stderr={proc.stderr!r}')
    return proc

def cli_json(*args, data_dir=data, expect=0, env=None):
    proc = cli(*args, data_dir=data_dir, expect=expect, env=env)
    return json.loads(proc.stdout) if proc.stdout.strip().startswith('{') else proc.stdout

def sha(path):
    return hashlib.sha256(open(path, 'rb').read()).hexdigest()

def parse_csv_file(path):
    with open(path, newline='') as fh:
        return list(csv.DictReader(fh))

# --- version + single-binary run without external runtime PATH ---
version = subprocess.run([bin_path, '--version'], capture_output=True, text=True, check=True).stdout
assert version.strip() == 'port-p22-mtg-ssm 0.1.0', version
print('CLI version ok:', version.strip())
help_text = subprocess.run([bin_path, '--help'], capture_output=True, text=True, check=True).stdout
for needle in [
    'Magic collection Spreadsheet Manager',
    'create', 'update', 'merge', 'diff',
    '--include-digital', '--include-foreign-only', '--separate-promos',
    '--exclude-set-types', '--exclude-card-layouts',
    '-d, --dialect <EXTENSION> <DIALECT>',
    'Mapping of file extensions to serializer dialects',
    'csv      terse', 'xlsx     xlsx',
]:
    assert needle in help_text, (needle, help_text)
bare = subprocess.run([bin_path], capture_output=True, text=True)
assert bare.returncode == 2 and 'the following arguments are required: action' in bare.stderr, (bare.returncode, bare.stderr)
for bad in ['bogus', '--exclude-card-layouts normal,bogus create z.csv']:
    args = [bin_path] + bad.split()
    res = subprocess.run(args, capture_output=True, text=True)
    assert res.returncode == 2, (args, res.returncode, res.stderr)
    if bad == 'bogus':
        assert 'unrecognized subcommand' in res.stderr or 'invalid choice' in res.stderr, res.stderr
    else:
        assert 'not a valid layout_type' in res.stderr, res.stderr
alias_out = os.path.join(smoke, 'alias.csv')
cli('c', alias_out)
assert open(alias_out, 'rb').read() == open(os.path.join(fix, 'expected_create.csv'), 'rb').read()
print('CLI help/flags/aliases/no-action errors ok')
status = cli_json('status', env={'PATH': '/nonexistent'})
assert status['success'] is True and status['port'] == 'p22-mtg-ssm', status
assert status['runtime'] == 'rust-single-binary' and status['version'] == '0.1.0', status
assert status['sets'] == 12 and status['cards'] == 21 and status['migrations'] == 2, status
assert status['ui_shared_assets'] == 1, status
print('single binary without external runtime PATH ok')

# --- provenance seeded fixture hashes ---
prov = cli_json('provenance')
assert prov['count'] == 3 and len(prov['imports']) == 3, prov
rec_by_source = {r['source']: r for r in prov['records']}
assert rec_by_source['embedded:fixtures/sets.json']['sha256'] == sha(os.path.join(fix, 'sets.json'))
assert rec_by_source['embedded:fixtures/cards.jsonl']['sha256'] == sha(os.path.join(fix, 'cards.jsonl'))
assert rec_by_source['embedded:fixtures/migrations.json']['sha256'] == sha(os.path.join(fix, 'migrations.json'))
print('provenance seed hashes ok')

# --- create CSV byte-for-byte against expected fixture ---
coll = os.path.join(smoke, 'collection.csv')
proc = cli('create', coll)
assert 'Writing to temporary file:' in proc.stdout and 'Writing collection:' in proc.stdout, proc.stdout
assert open(coll, 'rb').read() == open(os.path.join(fix, 'expected_create.csv'), 'rb').read()
print('create CSV byte equality ok')

# --- terse empty dialect ---
terse = os.path.join(smoke, 'terse.csv')
cli('-d', 'csv', 'terse', 'create', terse)
assert open(terse, 'rb').read() == b'set,name,collector_number,scryfall_id,nonfoil,foil\r\n'
print('terse create dialect ok')

# --- merge legacy collection into existing target with backup ---
legacy = os.path.join(fix, 'legacy_collection.csv')
proc = cli('merge', coll, legacy)
assert 'Reading counts from ' + coll in proc.stdout, proc.stdout
assert 'Merging counts from ' + legacy in proc.stdout, proc.stdout
assert 'Searching => Set: m21; Name: Shock; Number: 159; MVID: 2001' in proc.stdout, proc.stdout
assert 'Found ==> Set: m21; Name: Shock; Number: 159; MVIDs: [2001]' in proc.stdout, proc.stdout
assert 'Searching => Set: ; Name: Lightning Bolt; Number: None; MVID: -1' in proc.stdout, proc.stdout
assert 'Found ==> Set: ema; Name: Lightning Bolt; Number: 141; MVIDs: [5001]' in proc.stdout, proc.stdout
assert 'Backing up existing file to:' in proc.stdout, proc.stdout
backups = [f for f in os.listdir(smoke) if re.match(r'^collection\.\d{8}_\d{6}\.csv$', f)]
assert len(backups) == 1, backups
backup_path = os.path.join(smoke, backups[0])
assert open(backup_path, 'rb').read() == open(os.path.join(fix, 'expected_create.csv'), 'rb').read()
rows = parse_csv_file(coll)
assert len(rows) == 13, len(rows)
shock = next(r for r in rows if r['scryfall_id'] == SHOCK)
assert shock['set'] == 'M21' and shock['name'] == 'Shock' and shock['nonfoil'] == '3' and shock['foil'] == '1', shock
ema = next(r for r in rows if r['scryfall_id'] == EMA_BOLT)
assert ema['set'] == 'EMA' and ema['nonfoil'] == '1' and ema['foil'] == '', ema
print('legacy CSV merge + backup ok')

# --- update partial file preserves counts + backup ---
partial = os.path.join(smoke, 'partial.csv')
partial_original = f'scryfall_id,nonfoil,foil\n{SHOCK},4,9\n'
open(partial, 'w').write(partial_original)
proc = cli('update', partial)
assert 'Reading counts from ' + partial in proc.stdout, proc.stdout
updated = parse_csv_file(partial)
assert len(updated) == 13
shock = next(r for r in updated if r['scryfall_id'] == SHOCK)
assert shock['nonfoil'] == '4' and shock['foil'] == '9', shock
pbackups = [f for f in os.listdir(smoke) if re.match(r'^partial\.\d{8}_\d{6}\.csv$', f)]
assert len(pbackups) == 1, pbackups
assert open(os.path.join(smoke, pbackups[0])).read() == partial_original
print('update CSV backup + counts ok')

# --- diff ---
left = os.path.join(smoke, 'left.csv')
right = os.path.join(smoke, 'right.csv')
out = os.path.join(smoke, 'out.csv')
open(left, 'w').write(f'scryfall_id,nonfoil,foil\n{SHOCK},8,\n')
open(right, 'w').write(f'scryfall_id,nonfoil,foil\n{SHOCK},1,3\n{LLANOWAR},4,\n')
proc = cli('diff', left, right, out)
assert f'Diffing counts between {left} and {right}' in proc.stdout, proc.stdout
drows = {r['scryfall_id']: r for r in parse_csv_file(out)}
assert drows[SHOCK]['nonfoil'] == '7' and drows[SHOCK]['foil'] == '-3', drows
assert drows[LLANOWAR]['nonfoil'] == '-4' and drows[LLANOWAR]['foil'] == '', drows
print('diff CSV ok')

# --- xlsx create / merge / update / value ---
xlsx = os.path.join(smoke, 'collection.xlsx')
cli('create', xlsx)
assert open(xlsx, 'rb').read(4) == b'PK\x03\x04'
with zipfile.ZipFile(xlsx) as z:
    assert z.testzip() is None
    names = z.namelist()
    assert 'xl/workbook.xml' in names and 'xl/worksheets/sheet3.xml' in names, names
    assert 'xl/styles.xml' in names, names
    styles = z.read('xl/styles.xml').decode()
    assert 'formatCode="&quot;$&quot;#,##0.00"' in styles and 'formatCode="yyyy-mm-dd"' in styles, styles
    all_sets_xml = z.read('xl/worksheets/sheet1.xml').decode()
    assert '<pane xSplit="2" ySplit="2" topLeftCell="C3" activePane="bottomRight" state="frozen"/>' in all_sets_xml
    assert '<col min="1" max="1" width="8" customWidth="1"/>' in all_sets_xml
    assert '<col min="3" max="3" width="12" hidden="1" customWidth="1"/>' in all_sets_xml
    assert '<col min="13" max="13" width="10" style="1" customWidth="1"/>' in all_sets_xml
    all_cards_xml = z.read('xl/worksheets/sheet2.xml').decode()
    assert '<pane ySplit="1" topLeftCell="A2" activePane="bottomLeft" state="frozen"/>' in all_cards_xml
    m21_xml = z.read('xl/worksheets/sheet7.xml').decode()
    assert '<pane xSplit="4" ySplit="1" topLeftCell="E2" activePane="bottomRight" state="frozen"/>' in m21_xml
    assert '<col min="7" max="7" width="9" style="1" hidden="1" customWidth="1"/>' in m21_xml
    wb = z.read('xl/workbook.xml').decode()
    for sheet in ['All Sets', 'All Cards', 'LEA', 'MBS', 'EMA', 'PLST', 'M21', 'MH2']:
        assert sheet in wb, (sheet, wb)
proc = cli('merge', xlsx, legacy)
assert 'Backing up existing file to:' in proc.stdout
xbackups = [f for f in os.listdir(smoke) if re.match(r'^collection\.\d{8}_\d{6}\.xlsx$', f)]
assert len(xbackups) == 1, xbackups
with zipfile.ZipFile(xlsx) as z:
    assert z.testzip() is None
cli('update', xlsx)
with zipfile.ZipFile(xlsx) as z:
    assert z.testzip() is None
xval = cli_json('value', xlsx)
assert xval['cards'] == 2 and abs(xval['value_usd'] - 5.8) < 1e-9, xval
xitem = next(i for i in xval['items'] if i['scryfall_id'] == SHOCK)
assert xitem['nonfoil'] == 3 and xitem['foil'] == 1 and abs(xitem['value_usd'] - 2.3) < 1e-9, xitem
print('xlsx create/merge/update/zip/values ok')

# --- value summary CSV ---
cval = cli_json('value', coll)
assert cval['cards'] == 2 and cval['total_cards'] == 5 and abs(cval['value_usd'] - 5.8) < 1e-9, cval
assert cval['nonfoil'] == 4 and cval['foil'] == 1, cval
m21 = next(s for s in cval['by_set'] if s['code'] == 'M21')
assert m21['printed'] == 2 and m21['have'] == 4 and m21['playsets'] == 1 and abs(m21['value_usd'] - 2.3) < 1e-9, m21
print('value summary ok')

# --- query / filters / metadata ---
q = cli_json('query', 'bolt')
assert q['count'] == 3 and [c['set_code'] for c in q['cards']] == ['LEA', 'EMA', 'PLST'], q
q = cli_json('query', '--set', 'mbs')
assert q['count'] == 2 and [c['collector_number'] for c in q['cards']] == ['8', '8p'], q
q = cli_json('query', '--layout', 'saga')
assert q['count'] == 1 and q['cards'][0]['name'] == "Urza's Saga", q
q = cli_json('query', '--type', 'promo')
assert q['count'] == 1 and q['cards'][0]['set_code'] == 'PLST', q
q = cli_json('query', '--name', 'Shock')
assert q['count'] == 1, q
show = cli_json('show', 'Shock')
assert show['set_name'] == 'Core Set 2021' and show['prices']['usd'] == 0.35 and show['multiverse_ids'] == [2001], show
show_id = cli_json('show', SHOCK)
assert show_id['name'] == 'Shock', show_id
show_dfc = cli_json('show', 'Test DFC')
assert show_dfc['card_faces'] == ['Test DFC Front', 'Test DFC Back'], show_dfc
cli('show', 'Nope', expect=1)
print('query/show metadata ok')

# --- CLI errors / invalid args / dialect validation ---
proc = cli('--exclude-set-types', 'token,bogus', 'status', expect=2)
assert 'not a valid set_type' in proc.stderr, proc.stderr
proc = cli('create', os.path.join(smoke, 'bad.json'), expect=1)
assert 'not found in registry' in proc.stderr, proc.stderr
proc = cli('update', os.path.join(smoke, 'missing.csv'), expect=1)
print('CLI error/usage codes ok')

# --- import-scryfall + global export/import state ---
imp = cli_json('import-scryfall', '--sets', os.path.join(fix, 'sets.json'), '--cards', os.path.join(fix, 'cards.jsonl'), '--migrations', os.path.join(fix, 'migrations.json'))
assert imp['success'] is True and imp['sets'] == 12 and imp['cards'] == 21 and imp['migrations'] == 2, imp
prov2 = cli_json('provenance')
assert prov2['count'] == 6, prov2
assert any('import-scryfall' in r['source'] and r['sha256'] == sha(os.path.join(fix, 'sets.json')) for r in prov2['records']), prov2
state_file = os.path.join(smoke, 'state.json')
exp = cli('--export', state_file)
assert os.path.exists(state_file)
state = json.load(open(state_file))
assert state['object'] == 'p22_state' and len(state['sets']) == 12 and len(state['cards']) == 21, state.keys()
imp2 = cli_json('--import', state_file, data_dir=data2)
assert imp2['sets'] == 12 and imp2['cards'] == 21, imp2
status2 = cli_json('status', data_dir=data2)
assert status2['sets'] == 12 and status2['cards'] == 21, status2
print('import-scryfall + state export/import ok')

# --- HTTP serve walk ---
server = None
def start_server(data_dir, srv_port):
    p = subprocess.Popen([bin_path, '--data-dir', data_dir, 'serve', '--addr', f'127.0.0.1:{srv_port}'],
                         stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
    return p

def wait_health(srv_port, data_dir):
    url = f'http://127.0.0.1:{srv_port}/healthz'
    last = None
    for _ in range(150):
        try:
            with urllib.request.urlopen(url, timeout=1) as resp:
                body = resp.read().decode()
                if resp.status == 200:
                    return json.loads(body)
        except Exception as exc:
            last = exc
            time.sleep(0.1)
    raise SystemExit(f'healthz did not become ready: {last}')

def http(method, path, body=None, headers=None, base_port=port, expect=200, raw=False):
    url = f'http://127.0.0.1:{base_port}{path}'
    data_bytes = None
    hdrs = dict(headers or {})
    if body is not None:
        if isinstance(body, (dict, list)):
            data_bytes = json.dumps(body).encode()
            hdrs.setdefault('Content-Type', 'application/json')
        elif isinstance(body, str):
            data_bytes = body.encode()
        else:
            data_bytes = body
    req = urllib.request.Request(url, data=data_bytes, headers=hdrs, method=method)
    try:
        with urllib.request.urlopen(req, timeout=10) as resp:
            content = resp.read()
            if resp.status != expect:
                raise AssertionError(f'{method} {path}: expected {expect}, got {resp.status}')
            if raw:
                return content, dict(resp.headers), resp.status
            text = content.decode()
            return (json.loads(text) if text.strip().startswith('{') else text), dict(resp.headers), resp.status
    except urllib.error.HTTPError as err:
        content = err.read()
        if err.code != expect:
            raise AssertionError(f'{method} {path}: expected {expect}, got {err.code}: {content[:300]!r}')
        if raw:
            return content, dict(err.headers), err.code
        text = content.decode()
        return (json.loads(text) if text.strip().startswith('{') else text), dict(err.headers), err.code

def free_port():
    s = socket.socket(); s.bind(('127.0.0.1', 0)); p = s.getsockname()[1]; s.close(); return p

try:
    server = start_server(data, port)
    health = wait_health(port, data)
    assert health['status'] == 'ok' and health['port'] == 'p22-mtg-ssm', health
    assert health['version'] == '0.1.0' and health['runtime'] == 'rust-single-binary', health
    assert health['sets'] == 12 and health['cards'] == 21 and health['migrations'] == 2, health
    assert health['collections'] == 0 and health['provenance_records'] >= 6, health
    assert health['ui_shared_assets'] == 1, health

    # UI + assets
    page, hdrs, _ = http('GET', '/', raw=True)
    assert hdrs.get('Content-Type', hdrs.get('content-type', '')).startswith('text/html'), hdrs
    page_text = page.decode()
    for needle in ['Search cards', 'Collection CSV', 'Save collection', 'Value summary', 'Diff collections', 'aria-label="Primary"', '/assets/app.css']:
        assert needle in page_text, needle
    css, chdrs, _ = http('GET', '/assets/app.css', raw=True)
    assert ':root' in css.decode()
    js, _, _ = http('GET', '/assets/app.js', raw=True)
    assert 'loadStatus' in js.decode() and 'collection-j' not in js.decode()
    http('GET', '/assets/nope', expect=404, raw=True)

    # sets filters
    sets = http('GET', '/api/sets')[0]
    assert sets['count'] == 6 and sets['cards'] == 13, sets
    assert [s['code'] for s in sets['sets']] == ['LEA', 'MBS', 'EMA', 'PLST', 'M21', 'MH2'], sets
    sets_dig = http('GET', '/api/sets?include_digital=true')[0]
    assert sets_dig['count'] == 7 and 'VMA' in [s['code'] for s in sets_dig['sets']], sets_dig
    sets_for = http('GET', '/api/sets?include_foreign_only=true')[0]
    assert sets_for['count'] == 7 and 'REN' in [s['code'] for s in sets_for['sets']], sets_for
    sets_promo = http('GET', '/api/sets?separate_promos=true')[0]
    assert sets_promo['count'] == 7 and 'PMBS' in [s['code'] for s in sets_promo['sets']], sets_promo
    bad_filter = http('GET', '/api/sets?exclude_set_types=bogus', expect=400)[0]
    assert bad_filter['success'] is False and 'set_type' in bad_filter['error'], bad_filter

    # cards search/detail/errors
    cards = http('GET', '/api/cards?q=bolt')[0]
    assert cards['count'] == 3 and [c['set_code'] for c in cards['cards']] == ['LEA', 'EMA', 'PLST'], cards
    card = http('GET', '/api/cards/Shock')[0]
    assert card['name'] == 'Shock' and card['set_code'] == 'M21' and card['artist'] == 'Test Artist Beta', card
    card_id = http('GET', f'/api/cards/{SHOCK}')[0]
    assert card_id['name'] == 'Shock', card_id
    nf = http('GET', '/api/cards/Nope', expect=404)[0]
    assert nf['success'] is False and 'not_found' in nf['error'], nf
    qres = http('GET', '/api/query?q=hero&set=mbs')[0]
    assert qres['count'] == 2 and [c['collector_number'] for c in qres['cards']] == ['8', '8p'], qres

    # collections create/read/merge/export/query/value/diff/delete
    created = http('POST', '/api/collections', body={'name': 'HTTP Collection', 'csv': f'scryfall_id,nonfoil,foil\n{SHOCK},4,1\n'})[0]
    assert created['success'] is True and created['name'] == 'HTTP Collection', created
    assert created['total_cards'] == 5 and abs(created['value_usd'] - 2.65) < 1e-9, created
    coll_list = http('GET', '/api/collections')[0]
    assert coll_list['count'] == 1 and coll_list['collections'][0]['name'] == 'HTTP Collection', coll_list
    cget = http('GET', '/api/collections/HTTP%20Collection')[0]
    assert cget['total_cards'] == 5 and abs(cget['value_usd'] - 2.65) < 1e-9, cget

    merged = http('POST', '/api/collections/HTTP%20Collection/merge', body={'csv': f'scryfall_id,nonfoil,foil\n{EMA_BOLT},2,\n'})[0]
    assert merged['total_cards'] == 7 and merged['nonfoil'] == 6 and merged['foil'] == 1, merged
    assert abs(merged['value_usd'] - 9.65) < 1e-9, merged

    csv_bytes, chdr, _ = http('GET', '/api/collections/HTTP%20Collection/export?dialect=csv', raw=True)
    csv_text = csv_bytes.decode()
    assert f'M21,Shock,159,{SHOCK},4,1' in csv_text and f'EMA,Lightning Bolt,141,{EMA_BOLT},2,' in csv_text, csv_text
    assert 'Content-Disposition' in chdr or 'content-disposition' in chdr, chdr
    terse_bytes, _, _ = http('GET', '/api/collections/HTTP%20Collection/export?dialect=terse', raw=True)
    assert terse_bytes.decode().count('\r\n') == 3, terse_bytes
    xlsx_bytes, xhdr, _ = http('GET', '/api/collections/HTTP%20Collection/export?dialect=xlsx', raw=True)
    assert xlsx_bytes[:4] == b'PK\x03\x04'
    with zipfile.ZipFile(io.BytesIO(xlsx_bytes)) as z:
        assert z.testzip() is None
    http('GET', '/api/collections/HTTP%20Collection/export?dialect=nope', expect=400)

    qcoll = http('GET', '/api/query?collection=HTTP%20Collection&q=shock')[0]
    assert qcoll['count'] == 1 and qcoll['cards'][0]['have'] == 5, qcoll
    qcoll2 = http('GET', '/api/query?collection=HTTP%20Collection&q=bolt')[0]
    assert qcoll2['count'] == 1 and qcoll2['cards'][0]['have'] == 2, qcoll2
    qmissing = http('GET', '/api/query?collection=Nope', expect=404)[0]
    assert qmissing['success'] is False, qmissing

    v = http('POST', '/api/collection/value', body={'collection': 'HTTP Collection'})[0]
    assert v['total_cards'] == 7 and abs(v['value_usd'] - 9.65) < 1e-9, v
    v2 = http('POST', '/api/collection/value', body={'csv': f'scryfall_id,nonfoil,foil\n{SHOCK},1,\n'})[0]
    assert v2['total_cards'] == 1 and abs(v2['value_usd'] - 0.35) < 1e-9, v2
    d = http('POST', '/api/collection/diff', body={'left_csv': f'scryfall_id,nonfoil,foil\n{SHOCK},8,\n', 'right_csv': f'scryfall_id,nonfoil,foil\n{SHOCK},1,3\n'})[0]
    assert d['count'] == 1 and d['counts'][SHOCK] == {'nonfoil': 7, 'foil': -3}, d

    # named errors and state/provenance endpoints
    nf_api = http('GET', '/api/nope', expect=404)[0]
    assert nf_api['success'] is False and 'not_found' in nf_api['error'], nf_api
    nf_post = http('POST', '/api/nope', body={}, expect=404)[0]
    assert nf_post['success'] is False, nf_post
    nf_page, _, _ = http('GET', '/nope', expect=404, raw=True)
    assert b'404' in nf_page and b'not_found' in nf_page, nf_page
    nf_del = http('DELETE', '/api/collections/Nope', expect=404)[0]
    assert nf_del['success'] is False, nf_del
    bad_body = http('POST', '/api/collections', body={'csv': ''}, expect=400)[0]
    assert bad_body['success'] is False and 'name' in bad_body['error'], bad_body

    prov_http = http('GET', '/api/provenance')[0]
    assert prov_http['count'] >= 6, prov_http
    state_http = http('GET', '/api/export')[0]
    assert state_http['object'] == 'p22_state' and len(state_http['collections']) == 1, state_http.keys()

    # HTTP snapshot import adds new set/card and provenance
    imp_http = http('POST', '/api/import-scryfall', body={
        'sets': [{'id': 'aaaaaaaa-0000-4000-8000-000000000001', 'code': 'zzz', 'name': 'Zzz Set', 'set_type': 'core', 'released_at': '2025-01-01', 'card_count': 1, 'digital': False}],
        'cards': [{'id': 'bbbbbbbb-0000-4000-8000-000000000001', 'name': 'Zzz Card', 'set': 'zzz', 'collector_number': '1', 'layout': 'normal', 'lang': 'en', 'digital': False, 'prices': {'usd': 1.5, 'usd_foil': 3.0}, 'artist': 'Test Artist Zzz'}],
        'migrations': [],
    })[0]
    assert imp_http['sets'] == 1 and imp_http['cards'] == 1, imp_http
    health2 = http('GET', '/healthz')[0]
    assert health2['sets'] == 13 and health2['cards'] == 22, health2
    zcard = http('GET', '/api/cards/Zzz%20Card')[0]
    assert zcard['name'] == 'Zzz Card' and zcard['prices']['usd'] == 1.5, zcard
    print('HTTP walk PASS (healthz, UI/assets, sets/cards/query, collections/value/diff/export, import, errors)')

    # Restart persistence.
    server.terminate(); server.wait(timeout=10)
    port2 = free_port()
    server = start_server(data, port2)
    health3 = wait_health(port2, data)
    assert health3['sets'] == 13 and health3['cards'] == 22 and health3['collections'] == 1, health3
    restored = http('GET', '/api/collections/HTTP%20Collection', base_port=port2)[0]
    assert restored['total_cards'] == 7 and abs(restored['value_usd'] - 9.65) < 1e-9, restored
    zq = http('GET', '/api/cards?q=zzz', base_port=port2)[0]
    assert zq['count'] == 1 and zq['cards'][0]['name'] == 'Zzz Card', zq
    print('restart persistence PASS')
finally:
    if server is not None and server.poll() is None:
        server.terminate()
        try:
            server.wait(timeout=10)
        except Exception:
            server.kill()

# --- CLI saved collection queries + state roundtrip with collections ---
colls = cli_json('collections')
assert colls['count'] == 1 and colls['collections'][0]['name'] == 'HTTP Collection', colls
qc = cli_json('query', '--collection', 'HTTP Collection')
assert qc['count'] == 2 and qc['collection'] == 'HTTP Collection', qc
qc2 = cli_json('query', 'shock', '--collection', 'HTTP Collection')
assert qc2['count'] == 1 and qc2['cards'][0]['have'] == 5, qc2
state2 = os.path.join(smoke, 'state2.json')
cli('export', state2)
st2 = json.load(open(state2))
assert len(st2['collections']) == 1 and st2['collections'][0]['name'] == 'HTTP Collection', st2['collections']
imp3 = cli_json('import', state2, data_dir=data3)
assert imp3['collections'] == 1, imp3
colls3 = cli_json('collections', data_dir=data3)
assert colls3['count'] == 1 and colls3['collections'][0]['name'] == 'HTTP Collection', colls3
qc3 = cli_json('query', '--collection', 'HTTP Collection', data_dir=data3)
assert qc3['count'] == 2, qc3
print('saved collections CLI query + state collections import ok')

print('smoke walk: p22-mtg-ssm CLI create/update/merge/diff, CSV/XLSX, legacy coercion, query/show/value, import/export, serve /healthz + UI + API + restart PASS')
PY

echo "=== mutation battery ==="
bash "$ROOT/scripts/mutate-p22-mtg-ssm.sh"
echo "P22 gate: PASS"
