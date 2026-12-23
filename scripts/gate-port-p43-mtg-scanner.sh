#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P43-mtg-scanner.csv')
rows = list(csv.DictReader(p.open(newline='')))
required = ['id','upstream','surface','behavior','test','status','evidence']
if not rows:
    sys.exit('empty parity file')
if list(rows[0].keys()) != required:
    sys.exit(f'bad columns: {list(rows[0].keys())}')
allowed = {'pass','blocked','out-of-scope'}
ids = set()
for r in rows:
    if None in r or None in r.values():
        sys.exit(f'extra/missing columns in {r.get("id")}: {r}')
    for k in required:
        if not (r.get(k) or '').strip():
            sys.exit(f'empty {k} in {r.get("id")}')
    if r['status'] not in allowed:
        sys.exit(f'bad status in {r["id"]}: {r["status"]}')
    if 'todo' in [v.strip().lower() for v in r.values()]:
        sys.exit(f'todo row remains: {r["id"]}')
    if r['id'] in ids:
        sys.exit(f'duplicate id: {r["id"]}')
    ids.add(r['id'])
inventory_ids = {f'P43-{i:02d}' for i in range(1, 10)}
if not inventory_ids.issubset(ids):
    sys.exit(f'missing inventory rows: {sorted(inventory_ids - ids)}')
if len(rows) != 25:
    sys.exit(f'expected 25 P43 rows, got {len(rows)}')
counts = {s: sum(r['status'] == s for r in rows) for s in ['pass','blocked','out-of-scope']}
print(f"parity rows: {len(rows)}; pass={counts['pass']} blocked={counts['blocked']} out={counts['out-of-scope']}")
PY

echo "fixture hashes:"
sha256sum crates/port-p43-mtg-scanner/fixtures/sets.json \
  crates/port-p43-mtg-scanner/fixtures/font_5x7.json \
  crates/port-p43-mtg-scanner/fixtures/regression/manifest.json \
  crates/port-p43-mtg-scanner/fixtures/images/*.bmp \
  crates/port-p43-mtg-scanner/assets/* \
  crates/port-p43-mtg-scanner/migrations/*.sql

cargo test -p port-p43-mtg-scanner --quiet
cargo build --release -p port-p43-mtg-scanner
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p43-mtg-scanner"
test -x "$BIN"

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p43-smoke.XXXXXX")"
cleanup() { rm -rf "$SMOKE_DIR"; }
trap cleanup EXIT

python3 - "$BIN" "$SMOKE_DIR" "$ROOT" <<'PY'
import base64, hashlib, json, os, socket, sqlite3, subprocess, sys, time, urllib.error, urllib.parse, urllib.request

BIN, SMOKE, ROOT = sys.argv[1], sys.argv[2], os.path.abspath(sys.argv[3])
crate = os.path.join(ROOT, 'crates', 'port-p43-mtg-scanner')
img_dir = os.path.join(crate, 'fixtures', 'images')
home = os.path.join(SMOKE, 'home'); os.makedirs(home, exist_ok=True)
env = os.environ.copy(); env['HOME'] = home
for key in ['MTG_PORTS_DATA_DIR']:
    env.pop(key, None)

cli_data = os.path.join(SMOKE, 'cli_data')
reg_data = os.path.join(SMOKE, 'reg_data')
imp_data = os.path.join(SMOKE, 'imp_data')
http_data = os.path.join(SMOKE, 'http_data')

def fixture(name):
    return os.path.join(img_dir, name)

def run(args, expect=0, data_dir=None, parse=True):
    cmd = [BIN, '--data-dir', data_dir or cli_data] + args
    proc = subprocess.run(cmd, capture_output=True, text=True, env=env)
    if proc.returncode != expect:
        raise SystemExit(f'CLI failed {cmd}: rc={proc.returncode} expect={expect}\nstdout={proc.stdout!r}\nstderr={proc.stderr!r}')
    if expect == 0 and parse:
        try:
            return json.loads(proc.stdout)
        except json.JSONDecodeError:
            raise SystemExit(f'CLI output not JSON {cmd}: {proc.stdout!r}')
    return proc

# --- fixture integrity -----------------------------------------------------
sets_sha = hashlib.sha256(open(os.path.join(crate, 'fixtures', 'sets.json'), 'rb').read()).hexdigest()
assert sets_sha == 'c1efafe7f9b32712efde00636de7f6dc74ca9e6a3016681dcd5f336584c25b09', sets_sha
m20_bytes = open(fixture('m20_common.bmp'), 'rb').read()
m20_sha = hashlib.sha256(m20_bytes).hexdigest()
assert m20_sha == 'a7b40f4dd6cc3ab0ae6b7ef04d590fd5ee50e88884e2344c04971b07208598bf', m20_sha
manifest = json.load(open(os.path.join(crate, 'fixtures', 'regression', 'manifest.json')))
assert manifest['schema'] == 'p43-regression-manifest-v1' and len(manifest['fixtures']) == 6

# --- --version and bare-path shorthand ------------------------------------
ver = subprocess.run([BIN, '--version'], capture_output=True, text=True, env=env)
assert ver.returncode == 0 and 'port-p43-mtg-scanner' in ver.stdout, ver.stdout

# --- scan from path (bare path shorthand) ---------------------------------
rep = run([fixture('m20_common.bmp')])
assert rep['schema'] == 'p43-scan-v1'
assert rep['source'] == f'path:{fixture("m20_common.bmp")}'
assert rep['filename'] == 'm20_common.bmp'
assert rep['sha256'] == m20_sha and rep['bytes'] == len(m20_bytes)
assert rep['image'] == {'format': 'bmp', 'width': 360, 'height': 120, 'bits_per_pixel': 1}, rep['image']
assert rep['ocr']['text'] == 'M20 EN 032/269 C'
assert rep['ocr']['bands'][0]['text'] == 'M20 EN 032/269 C'
assert rep['ocr']['confidence'] > 0.95
assert rep['card'] == {'number': '032', 'extention': 'M20', 'lang': 'EN', 'type': 'C'}, rep['card']
assert rep['filter']['bin'] == 'end_of_line' and rep['status'] == 'unassigned'
assert rep['duration_ms'] == 2000
assert [s['state'] for s in rep['workflow']] == ['ROLL', 'IMAGE_PROCESSING', 'FILTER', 'DROP']
assert abs(sum(s['seconds'] for s in rep['workflow']) - 2.0) < 1e-9
assert rep['id'] == 1

# embedded fixture source (no filesystem image needed)
emb = run(['scan', 'fixture:images/znr_land.bmp'])
assert emb['card']['type'] == 'L' and emb['filter']['bin'] == '0' and emb['filter']['label'] == 'Lands only'
assert emb['status'] == 'routed'

tok = run(['scan', 'fixture:images/m19_token.bmp'])
assert tok['filter']['bin'] == '1' and tok['filter']['label'] == 'Tokens only'

unr = run(['scan', fixture('unreadable.bmp')])
assert unr['status'] == 'unreadable' and unr['filter']['bin'] == '2'
assert unr['ocr']['text'] == 'NO CARD'

fr = run(['scan', fixture('grn_uncommon_fr.bmp')])
assert fr['card'] == {'number': '045', 'extention': 'GRN', 'lang': 'FR', 'type': 'U'}

# --- bad image handling ----------------------------------------------------
fake = os.path.join(SMOKE, 'fake.bmp')
open(fake, 'wb').write(b'not an image at all')
bad = run(['scan', fake, '--format', 'json'], expect=1, parse=False)
assert 'expected a BMP' in bad.stderr, bad.stderr
missing = run(['scan', os.path.join(SMOKE, 'nope.bmp')], expect=1, parse=False)
assert 'does not exist' in missing.stderr, missing.stderr

# --- OCR text parse -------------------------------------------------------
parsed = run(['parse', 'GRN FR 045/259 U'])
assert parsed['schema'] == 'p43-parse-v1'
assert parsed['card'] == {'number': '045', 'extention': 'GRN', 'lang': 'FR', 'type': 'U'}
assert parsed['filter']['bin'] == 'end_of_line'
ptext = run(['parse', 'M20 EN 270/280 L', '--format', 'text'], parse=False).stdout.strip()
assert ptext == '0', ptext

# --- filters config --------------------------------------------------------
fl = run(['filters', 'list'])
assert fl['count'] == 0 and fl['angle'] == -10.0 and fl['filters'] == {}
set3 = run(['filters', 'set', '--index', '3', '--type', 'c', '--ext', 'm20'])
assert set3['updated'] is True and set3['rule'] == {'type': 'C', 'ext': 'M20'}
run(['filters', 'set', '--index', '5', '--ext', 'DOM'])
fl = run(['filters', 'list'])
assert fl['count'] == 2 and fl['filters']['3']['type'] == 'C' and fl['filters']['5']['ext'] == 'DOM'
routed = run(['scan', fixture('m20_common.bmp')])
assert routed['filter']['bin'] == '3' and routed['filter']['label'] == 'type=C ext=M20' and routed['status'] == 'routed'
dom = run(['scan', 'fixture:images/dom_mythic.bmp'])
assert dom['filter']['bin'] == '5' and dom['status'] == 'routed'
run(['filters', 'set', '--index', '2', '--type', 'C'], expect=1, parse=False)
run(['filters', 'set', '--index', '16', '--type', 'C'], expect=1, parse=False)
run(['filters', 'set', '--index', '4'], expect=1, parse=False)
run(['filters', 'set', '--index', '4', '--ext', 'XYZ'], expect=1, parse=False)
clr = run(['filters', 'clear', '--index', '3'])
assert clr['cleared'] is True and clr['index'] == 3
run(['filters', 'clear', '--index', '3'], expect=1, parse=False)
fl = run(['filters', 'list'])
assert fl['count'] == 1

# --- config angle ----------------------------------------------------------
cfg = run(['config', 'list'])
assert cfg['angle']['value'] == -10.0 and cfg['angle']['source'] == 'default'
run(['config', 'set', 'angle', '12.5'])
assert float(run(['config', 'get', 'angle'], parse=False).stdout.strip()) == 12.5
run(['config', 'set', 'angle', '500'], expect=1, parse=False)
run(['config', 'set', 'other', '1'], expect=1, parse=False)
run(['config', 'set', 'angle', '-10'])

# --- regression on a fresh data dir ---------------------------------------
reg = run(['regression'], data_dir=reg_data)
assert reg['schema'] == 'p43-regression-v1'
assert reg['total'] == 6 and reg['passed'] == 6 and reg['failed'] == 0, reg
reg_text = run(['regression', '--format', 'text'], data_dir=reg_data, parse=False).stdout
assert 'Regression: 6/6 passed' in reg_text

# --- workflow / sets -------------------------------------------------------
wf = run(['workflow'])
assert wf['workflow']['seconds_per_card'] == 2.0
assert wf['workflow']['camera_settle_seconds'] == 0.9
assert wf['states'] == ['ROLL', 'IMAGE_PROCESSING', 'FILTER', 'DROP']
sets = run(['sets', '--query', 'm20'])
assert sets['count'] >= 1 and any(s['code'] == 'M20' and s['name'] == 'Core Set 2020' for s in sets['sets'])
all_sets = run(['sets'])
assert all_sets['count'] >= 150, all_sets['count']

# --- batch queue + results file -------------------------------------------
bdir = os.path.join(SMOKE, 'batch_dir'); os.makedirs(bdir)
for name in ['m20_common', 'znr_land', 'unreadable']:
    open(os.path.join(bdir, name + '.bmp'), 'wb').write(open(fixture(name + '.bmp'), 'rb').read())
open(os.path.join(bdir, 'notes.txt'), 'w').write('ignored')
# clear filters so bins are deterministic: only bin 5 ext=DOM remains, none of these match
out_file = os.path.join(SMOKE, 'results.json')
bat = run(['batch', bdir, '--out', out_file])
assert bat['schema'] == 'p43-batch-v1' and bat['kind'] == 'dir'
assert bat['total'] == 3 and bat['processed'] == 3 and bat['errors'] == 0, bat
assert bat['ok'] == 1 and bat['unreadable'] == 1, bat
assert bat['seconds_per_card'] == 2.0 and bat['estimated_seconds'] == 6.0
assert bat['results_file'] == out_file
arr = json.load(open(out_file))
assert isinstance(arr, list) and len(arr) == 3, arr
assert list(arr[0].keys()) == ['number', 'extention', 'lang', 'type'], arr[0]
assert arr[0] == {'number': '032', 'extention': 'M20', 'lang': 'EN', 'type': 'C'}
assert arr[1] == {'number': '', 'extention': '', 'lang': '', 'type': ''}
assert arr[2] == {'number': '270', 'extention': 'ZNR', 'lang': 'EN', 'type': 'L'}
qlist = run(['queue', 'list'])
assert qlist['count'] == 1 and qlist['batches'][0]['total'] == 3 and qlist['batches'][0]['processed'] == 3
run(['queue', 'batch', bdir], parse=False)
run(['batch', os.path.join(SMOKE, 'no_such_dir')], expect=1, parse=False)

scans = run(['scans', 'list', '--limit', '3'])
assert scans['count'] == 3 and all(s['batch_id'] for s in scans['scans'])
one = run(['scans', 'get', str(scans['scans'][0]['id'])])
assert one['id'] == scans['scans'][0]['id'] and one['status'] == scans['scans'][0]['status']
run(['scans', 'get', '99999'], expect=1, parse=False)

try:
    db = sqlite3.connect(os.path.join(cli_data, 'port.sqlite3'))
    assert db.execute('SELECT COUNT(*) FROM queue').fetchone()[0] == 6
    statuses = [r[0] for r in db.execute('SELECT status FROM queue ORDER BY position')]
    assert statuses == ['done'] * 6, statuses
    assert db.execute('SELECT COUNT(*) FROM sets').fetchone()[0] >= 150
    db.close()
except sqlite3.Error as exc:
    raise SystemExit(f'sqlite check failed: {exc}')

# --- provenance / export / import -----------------------------------------
prov = run(['provenance'])
assert prov['count'] >= 5 and len(prov['fixture_hashes']) == 12
assert any(e['sha256'] == m20_sha for e in prov['entries'])
state_file = os.path.join(SMOKE, 'state.json')
exp = run(['export', state_file])
assert exp['exported'] is True
state = json.load(open(state_file))
assert state['schema'] == 'p43-state-v1'
assert state['filters']['5']['ext'] == 'DOM'
assert len(state['scans']) >= 8 and len(state['batches']) == 2
imp = run(['import', state_file], data_dir=imp_data)
assert imp['imported'] is True and imp['filters'] == 1 and imp['scans'] == len(state['scans']), imp
assert run(['filters', 'list'], data_dir=imp_data)['count'] == 1
assert run(['scans', 'list', '--limit', '100'], data_dir=imp_data)['count'] == len(state['scans'])

# --- HTTP serve walk -------------------------------------------------------
sock = socket.socket(); sock.bind(('127.0.0.1', 0)); port = sock.getsockname()[1]; sock.close()
addr = f'127.0.0.1:{port}'
server = subprocess.Popen(
    [BIN, '--data-dir', http_data, 'serve', '--addr', addr],
    stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env=env,
)
base = f'http://{addr}'

def http_request(method, path, body=None, expect=200):
    data = None
    headers = {}
    if body is not None:
        data = json.dumps(body).encode() if isinstance(body, (dict, list)) else body.encode()
        headers['content-type'] = 'application/json'
    req = urllib.request.Request(base + path, data=data, headers=headers, method=method)
    try:
        with urllib.request.urlopen(req, timeout=5) as resp:
            raw = resp.read().decode(); status = resp.status
    except urllib.error.HTTPError as exc:
        raw = exc.read().decode(); status = exc.code
    if status != expect:
        raise SystemExit(f'HTTP {method} {path}: status={status} expect={expect} body={raw!r}')
    try:
        return json.loads(raw), raw
    except json.JSONDecodeError:
        return None, raw

try:
    health = None
    for _ in range(100):
        if server.poll() is not None:
            out, err = server.communicate()
            raise SystemExit(f'server exited early rc={server.returncode} stderr={err!r}')
        try:
            health, _ = http_request('GET', '/healthz'); break
        except Exception:
            time.sleep(0.05)
    assert health is not None, 'server did not become healthy'
    assert health['status'] == 'ok' and health['port'] == 'p43-mtg-scanner'
    assert health['runtime'] == 'rust-single-binary'
    assert health['sets'] >= 150 and health['fixture_count'] == 12
    assert health['routes'] == 24 and health['ui_assets'] >= 3 and health['shared_ui_assets'] >= 1
    assert health['workflow']['seconds_per_card'] == 2.0

    _, html = http_request('GET', '/')
    _, js = http_request('GET', '/assets/app.js')
    _, css = http_request('GET', '/assets/style.css')
    _, js_alias = http_request('GET', '/app.js')
    assert js_alias == js
    assert '<meta name="viewport"' in html and 'MTG Scanner' in html
    assert 'aria-live' in html and 'role="status"' in html
    assert 'scanForm' in html and 'filterForm' in html and 'batchForm' in html
    assert 'angleForm' in html and 'setsForm' in html and 'regressionButton' in html
    assert 'exportButton' in html and 'importFile' in html and 'transferResult' in html
    assert 'batchesList' in html and '<caption>' in html and 'scope="col"' in html
    assert 'skip-link' in html
    assert 'rawDetails' in js and 'summary' in js and 'details' in js
    assert '/api/scan' in js and 'image_base64' in js and 'FileReader' in js
    assert '/api/queue/batch' in js and '/api/filters/set' in js
    assert '/api/config/set' in js and '/api/sets' in js and '/api/regression' in js
    assert '/api/export' in js and '/api/import' in js and '/api/batches' in js
    assert 'body.detail' in js and 'Raw JSON response' in js
    assert 'prefers-reduced-motion' in css and 'focus-visible' in css
    assert 'overflow-x: auto' in css and '(max-width: 720px)' in css
    assert '--accent-strong: #2f5fb8' in css and '--accent-fg: #ffffff' in css
    for asset in (html, js, css):
        assert 'http://' not in asset and 'https://' not in asset, 'external URL in UI asset'

    st, _ = http_request('GET', '/api/status')
    assert st['port'] == 'p43-mtg-scanner' and st['counts']['scans'] == 0 and st['counts']['sets'] >= 150
    assert st['angle'] == -10.0 and st['fixture_count'] == 12

    flt, _ = http_request('GET', '/api/filters')
    assert flt['count'] == 0 and flt['angle'] == -10.0
    ps, _ = http_request('POST', '/api/parse', {'text': 'M20 EN 032/269 C'})
    assert ps['card']['extention'] == 'M20' and ps['card']['number'] == '032'
    http_request('POST', '/api/parse', {}, expect=400)
    http_request('POST', '/api/parse', 'not json', expect=400)

    # regression before any custom filter
    hreg, _ = http_request('GET', '/api/regression')
    assert hreg['total'] == 6 and hreg['passed'] == 6 and hreg['failed'] == 0

    scanned, _ = http_request('POST', '/api/scan', {'path': fixture('znr_land.bmp')})
    assert scanned['filter']['bin'] == '0' and scanned['status'] == 'routed' and scanned['id'] == 1
    upload, _ = http_request('POST', '/api/scan', {
        'filename': 'm20_common.bmp',
        'image_base64': 'data:image/bmp;base64,' + base64.b64encode(m20_bytes).decode(),
    })
    assert upload['source'] == 'upload:m20_common.bmp' and upload['sha256'] == m20_sha
    assert upload['filter']['bin'] == 'end_of_line'
    text_scan, _ = http_request('POST', '/api/scan', {'ocr_text': 'DOM EN 027/269 M'})
    assert text_scan['schema'] == 'p43-parse-v1' and text_scan['card']['extention'] == 'DOM'
    http_request('POST', '/api/scan', {'path': os.path.join(SMOKE, 'absent.bmp')}, expect=404)
    http_request('POST', '/api/scan', {}, expect=400)
    http_request('POST', '/api/scan', {'image_base64': '!!!'}, expect=400)

    fset, _ = http_request('POST', '/api/filters/set', {'index': 3, 'type': 'C', 'ext': 'M20'})
    assert fset['updated'] is True and fset['rule']['type'] == 'C'
    http_request('POST', '/api/filters/set', {'index': 2, 'type': 'C'}, expect=400)
    http_request('POST', '/api/filters/set', {'index': 4}, expect=400)
    http_request('POST', '/api/filters/set', {'index': 4, 'ext': 'XYZ'}, expect=400)
    routed, _ = http_request('POST', '/api/scan', {'path': fixture('m20_common.bmp')})
    assert routed['filter']['bin'] == '3' and routed['status'] == 'routed'
    flt2, _ = http_request('GET', '/api/filters')
    assert flt2['count'] == 1 and flt2['filters']['3']['ext'] == 'M20'
    fclr, _ = http_request('POST', '/api/filters/clear', {'index': 3})
    assert fclr['cleared'] is True
    http_request('POST', '/api/filters/clear', {'index': 3}, expect=404)
    http_request('POST', '/api/filters/clear', {}, expect=400)

    sc, _ = http_request('GET', '/api/scans?limit=2')
    assert sc['count'] == 2 and all('ocr_text' in s for s in sc['scans'])
    hb, _ = http_request('POST', '/api/queue/batch', {'dir': bdir})
    assert hb['total'] == 3 and hb['processed'] == 3 and hb['ok'] == 1 and hb['unreadable'] == 1, hb
    http_request('POST', '/api/queue/batch', {}, expect=400)
    http_request('POST', '/api/queue/batch', {'dir': os.path.join(SMOKE, 'nope')}, expect=400)
    batches, _ = http_request('GET', '/api/batches')
    assert batches['count'] == 1 and batches['batches'][0]['total'] == 3

    hwf, _ = http_request('GET', '/api/workflow')
    assert hwf['workflow']['seconds_per_card'] == 2.0
    hsets, _ = http_request('GET', '/api/sets?q=dom')
    assert hsets['count'] >= 1 and any(s['code'] == 'DOM' for s in hsets['sets'])

    hcfg, _ = http_request('GET', '/api/config')
    assert hcfg['config']['angle']['value'] == -10.0
    hcset, _ = http_request('POST', '/api/config/set', {'key': 'angle', 'value': 15})
    assert hcset['updated'] is True and hcset['value'] == 15.0
    http_request('POST', '/api/config/set', {'key': 'angle', 'value': 999}, expect=400)
    http_request('POST', '/api/config/set', {'key': 'unknown', 'value': 1}, expect=400)
    hcfg2, _ = http_request('GET', '/api/config')
    assert hcfg2['config']['angle']['value'] == 15.0 and hcfg2['config']['angle']['source'] == 'db'

    hprov, _ = http_request('GET', '/api/provenance')
    assert hprov['count'] >= 3 and len(hprov['fixture_hashes']) == 12
    hexp, _ = http_request('GET', '/api/export')
    assert hexp['schema'] == 'p43-state-v1' and len(hexp['scans']) >= 5
    http_request('GET', '/api/does-not-exist', expect=404)
    http_request('GET', '/nope', expect=404)

    post_imp, _ = http_request('POST', '/api/import', hexp)
    assert post_imp['imported'] is True and post_imp['filters'] == 0
    final, _ = http_request('GET', '/healthz')
    assert final['status'] == 'ok' and final['scans'] >= 9 and final['batches'] == 1
finally:
    server.terminate()
    try:
        server.wait(timeout=5)
    except subprocess.TimeoutExpired:
        server.kill()
    server.wait()

print('smoke walk: CLI + HTTP + UI + provenance PASSED')
PY

echo "mutation battery:"
bash scripts/mutate-p43-mtg-scanner.sh

echo "PASS"
