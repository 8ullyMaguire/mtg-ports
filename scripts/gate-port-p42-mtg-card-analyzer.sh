#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P42-mtg-card-analyzer.csv')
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
        sys.exit(f'extra columns or missing columns in {r.get("id")}: {r}')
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
inventory_ids = {f'P42-{i:02d}' for i in range(1, 9)}
if not inventory_ids.issubset(ids):
    sys.exit(f'missing inventory rows: {sorted(inventory_ids - ids)}')
if len(rows) != 25:
    sys.exit(f'expected 25 P42 rows, got {len(rows)}')
counts = {s: sum(r['status'] == s for r in rows) for s in ['pass','blocked','out-of-scope']}
print(f"parity rows: {len(rows)}; pass={counts['pass']} blocked={counts['blocked']} out={counts['out-of-scope']}")
PY

echo "fixture hashes:"
sha256sum crates/port-p42-mtg-card-analyzer/fixtures/cards.json \
  crates/port-p42-mtg-card-analyzer/fixtures/font_5x7.json \
  crates/port-p42-mtg-card-analyzer/fixtures/regression/manifest.json \
  crates/port-p42-mtg-card-analyzer/fixtures/images/*.bmp \
  crates/port-p42-mtg-card-analyzer/assets/* \
  crates/port-p42-mtg-card-analyzer/migrations/*.sql

cargo test -p port-p42-mtg-card-analyzer --quiet
cargo build --release -p port-p42-mtg-card-analyzer
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p42-mtg-card-analyzer"
test -x "$BIN"

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p42-smoke.XXXXXX")"
cleanup() { rm -rf "$SMOKE_DIR"; }
trap cleanup EXIT

python3 - "$BIN" "$SMOKE_DIR" "$ROOT" <<'PY'
import base64, hashlib, json, os, socket, sqlite3, struct, subprocess, sys, time, urllib.error, urllib.parse, urllib.request

BIN, SMOKE, ROOT = sys.argv[1], sys.argv[2], os.path.abspath(sys.argv[3])
crate = os.path.join(ROOT, 'crates', 'port-p42-mtg-card-analyzer')
img_dir = os.path.join(crate, 'fixtures', 'images')
home = os.path.join(SMOKE, 'home')
os.makedirs(home, exist_ok=True)
env = os.environ.copy()
env['HOME'] = home
for key in ['MTG_CONFIG_PATH', 'STORAGE_ADAPTER', 'CARD_NAMES_DB_PATH', 'CARD_HASH_DB_PATH',
            'LOCAL_CACHE_ENABLED', 'COLLECTION_ENABLED', 'QUERYING_ENABLED',
            'PRETTY_LOGGING', 'DEBUG_LOGGING', 'MTG_PORTS_DATA_DIR']:
    env.pop(key, None)

cli_data = os.path.join(SMOKE, 'cli_data')
http_data = os.path.join(SMOKE, 'http_data')
cfg_cli = os.path.join(SMOKE, 'cli.config.json')
cfg_http = os.path.join(SMOKE, 'http.config.json')
cfg_test = os.path.join(SMOKE, 'test.config.json')

def fixture(name):
    return os.path.join(img_dir, name)

def run(args, expect=0, data_dir=None, config=None, env_extra=None, parse=True):
    cmd = [BIN, '--data-dir', data_dir or cli_data]
    if config:
        cmd += ['--config', config]
    cmd += args
    e = env.copy()
    if env_extra:
        e.update(env_extra)
    proc = subprocess.run(cmd, capture_output=True, text=True, env=e)
    if proc.returncode != expect:
        raise SystemExit(f'CLI failed {cmd}: rc={proc.returncode} expect={expect}\nstdout={proc.stdout!r}\nstderr={proc.stderr!r}')
    if expect == 0 and parse:
        try:
            return json.loads(proc.stdout)
        except json.JSONDecodeError:
            raise SystemExit(f'CLI output not JSON {cmd}: {proc.stdout!r}')
    return proc

# --- fixture integrity -----------------------------------------------------
cards_bytes = open(os.path.join(crate, 'fixtures', 'cards.json'), 'rb').read()
cards_sha = hashlib.sha256(cards_bytes).hexdigest()
assert cards_sha == '212f50b9c6d9308d8e6a47e978c9156cc6bbe21dddfd22550e08476ed7e4639e', cards_sha
pac_bytes = open(fixture('pacifism_m20.bmp'), 'rb').read()
pac_sha = hashlib.sha256(pac_bytes).hexdigest()
assert pac_sha == 'ffe30cfe7c6d2db719abc4badcf6e50c42dccfb0abbb9c689d1974d05f62dc41', pac_sha
assert len(pac_bytes) == 31422
manifest = json.load(open(os.path.join(crate, 'fixtures', 'regression', 'manifest.json')))
assert manifest['schema'] == 'p42-regression-manifest-v1'
assert len(manifest['fixtures']) == 10

# --- --version and bare-path shorthand ------------------------------------
ver = subprocess.run([BIN, '--version'], capture_output=True, text=True, env=env)
assert ver.returncode == 0 and 'port-p42-mtg-card-analyzer' in ver.stdout, ver.stdout

pretty = run([fixture('pacifism_m20.bmp')], parse=False).stdout
assert pretty.startswith('Scan results\n\n1. Pacifism'), pretty
assert 'Sets: Core Set 2020, Magic 2010' in pretty, pretty
assert 'M20 #32 (verified)' in pretty, pretty
assert 'Mana: {1}{W} (MV 2)' in pretty, pretty

# --- scan JSON + extraction + analysis -------------------------------------
rep = run(['scan', fixture('pacifism_m20.bmp'), '--format', 'json'])
assert rep['schema'] == 'p42-report-v1'
assert rep['decision'] == 'matched' and rep['matched_name'] == 'Pacifism'
assert rep['verified_printing'] is True
assert rep['sha256'] == pac_sha
assert rep['image'] == {'format': 'BMP', 'width': 420, 'height': 560, 'bytes': 31422}, rep['image']
assert rep['extracted']['title_text'] == 'PACIFISM'
assert rep['extracted']['type_line'] == 'ENCHANTMENT'
assert rep['extracted']['set_code'] == 'M20'
assert rep['extracted']['collector_number'] == '32'
assert rep['extracted']['rarity'] == 'common'
assert rep['extracted']['ocr_confidence'] > 0.95
assert rep['extracted']['bands'] == ['PACIFISM', 'ENCHANTMENT', 'M20 32 C']
assert rep['printing']['set_name'] == 'Core Set 2020'
assert len(rep['fingerprint']['value']) == 16
assert rep['card']['mana_analysis']['mana_value'] == 2.0
assert rep['card']['color_analysis']['classification'] == 'monocolor'
assert 'enchantment' in rep['card']['text_analysis']['themes']
assert rep['card']['text_analysis']['word_count'] == 8
assert rep['persistence']['collection_written'] is False

platinum = run(['scan', fixture('platinum_angel.bmp'), '--format', 'json'])
assert platinum['matched_name'] == 'Platinum Angel' and platinum['verified_printing'] is True
assert platinum['card']['color_analysis']['classification'] == 'colorless'
assert platinum['card']['curve']['bucket'] == '7+'
assert 'Flying' in platinum['card']['text_analysis']['keywords']

# --- names seed / list / stats --------------------------------------------
seed1 = run(['names', 'seed'])
assert seed1['ok'] is True and seed1['totalRows'] == 10
assert seed1['uniqueNames'] == 9 and seed1['validRows'] == 10
assert seed1['invalidRows'] == 0 and seed1['duplicateRows'] == 1
seed2 = run(['names', 'seed'])
assert seed2['uniqueNames'] == 9 and seed2['duplicateRows'] == 1
names = run(['names', 'list'])
assert names['count'] == 9 and 'Pacifism' in names['names']
stats = run(['names', 'stats'])
assert stats == {'totalRows': 9, 'validRows': 9, 'uniqueNames': 9, 'invalidRows': 0, 'duplicateRows': 0}, stats

# --- error scans + log -----------------------------------------------------
fake = os.path.join(SMOKE, 'fake.png')
open(fake, 'wb').write(b'II*\x00 definitely not an image')
err = run(['scan', fake, '--format', 'json'], expect=1, parse=False)
assert 'bad_image' in err.stderr, err.stderr
valid_png = os.path.join(SMOKE, 'header.png')
open(valid_png, 'wb').write(
    b'\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR' + struct.pack('>II', 640, 480) + bytes([8, 2, 0, 0, 0])
)
err2 = run(['scan', valid_png, '--format', 'json'], expect=1, parse=False)
assert 'unsupported_decode' in err2.stderr, err2.stderr

log = run(['log', 'dump', '--format', 'json', '--limit', '10'])
assert log['count'] >= 4, log
assert any(e['decision'] == 'error' and e['error'] for e in log['entries']), log
table = run(['log', 'dump', '--limit', '2', '--format', 'table'], parse=False).stdout
assert table.startswith('SEQ'), table
lstats = run(['log', 'stats'])
assert lstats['total'] >= 4 and lstats['errorCount'] >= 2 and lstats['avgTopConfidence'] is not None, lstats
assert lstats['byDecision'].get('matched', 0) >= 2 and lstats['byDecision'].get('error', 0) >= 2
assert 'ERROR' in table and 'bad_image' in table, table

# --- collection opt-in, update, remove, export/import ----------------------
json.dump({'queryingEnabled': True, 'collectionEnabled': True}, open(cfg_cli, 'w'))
c1 = run(['scan', fixture('pacifism_m20.bmp'), '--format', 'json'], config=cfg_cli)
assert c1['persistence']['collection_written'] is True
assert c1['persistence']['collection_entry']['quantity'] == 1
assert c1['persistence']['collection_entry']['estimated_value'] == 0.25
c2 = run(['scan', fixture('pacifism_m20.bmp'), '--format', 'json'], config=cfg_cli)
assert c2['persistence']['collection_entry']['quantity'] == 2
assert c2['persistence']['collection_entry']['estimated_value'] == 0.5
coll = run(['collection', 'list'])
assert coll['count'] == 1 and coll['entries'][0]['card_name'] == 'Pacifism'
assert coll['entries'][0]['quantity'] == 2
upd = run(['collection', 'update', 'Pacifism', 'M20', '--quantity', '3'])
assert upd['quantity'] == 3 and upd['estimated_value'] == 0.75
state_file = os.path.join(SMOKE, 'state.json')
exp = run(['export', state_file])
assert exp['exported'] is True and exp['bytes'] > 100
state = json.load(open(state_file))
assert state['schema'] == 'p42-state-v1'
assert len(state['printings']) == 10 and len(state['collection']) == 1
rem = run(['collection', 'remove', 'Pacifism', 'M20'])
assert rem['removed'] is True
assert run(['collection', 'list'])['count'] == 0
missing = run(['collection', 'remove', 'Pacifism', 'M20'], expect=1, parse=False)
assert 'not_found' in missing.stderr, missing.stderr
imp = run(['import', state_file])
assert imp['imported'] == 10 and imp['collection_imported'] == 1, imp
restored = run(['collection', 'list'])
assert restored['count'] == 1 and restored['entries'][0]['quantity'] == 3
assert restored['entries'][0]['estimated_value'] == 0.75
run(['collection', 'remove', 'Pacifism', 'M20'])

# --- config list/get/set strict validation + env precedence ----------------
json.dump({'queryingEnabled': False, 'collectionEnabled': False}, open(cfg_test, 'w'))
clist = run(['config', 'list'], config=cfg_test)
assert clist['config']['storageAdapter']['value'] == 'nedb'
assert clist['config']['queryingEnabled']['value'] is False
assert clist['config']['queryingEnabled']['source'] == 'file'
assert clist['config']['prettyLogging']['source'] == 'default'
set1 = run(['config', 'set', 'queryingEnabled', 'true'], config=cfg_test)
set2 = run(['config', 'set', 'collectionEnabled', 'true'], config=cfg_test)
cfg_doc = json.load(open(cfg_test))
assert set1['updated'] is True and cfg_doc['queryingEnabled'] is True and cfg_doc['collectionEnabled'] is True
getv = run(['config', 'get', 'queryingEnabled'], config=cfg_test, parse=False).stdout.strip()
assert getv == 'true', getv
bad_bool = run(['config', 'set', 'queryingEnabled', 'yes'], config=cfg_test, expect=1, parse=False)
assert 'expects true or false' in bad_bool.stderr, bad_bool.stderr
bad_adapter = run(['config', 'set', 'storageAdapter', 'mysql'], config=cfg_test, expect=1, parse=False)
assert 'must be one of' in bad_adapter.stderr, bad_adapter.stderr
env_list = run(['config', 'list'], config=cfg_test, env_extra={'QUERYING_ENABLED': '0', 'STORAGE_ADAPTER': 'rds'})
assert env_list['config']['queryingEnabled']['value'] is False
assert env_list['config']['queryingEnabled']['source'] == 'env'
assert env_list['config']['storageAdapter']['value'] == 'rds'
assert env_list['config']['storageAdapter']['source'] == 'env'

# --- provenance + diagnostics ----------------------------------------------
prov = run(['provenance'])
assert prov['count'] >= 1 and len(prov['fixture_hashes']) == 13
assert any(e['sha256'] == cards_sha for e in prov['entries']), prov
diag = run(['diagnostics', '--limit', '5', '--with-mysql'])
assert diag['runtime'] == 'rust-single-binary'
assert diag['name_index']['uniqueNames'] == 9
assert isinstance(diag['operations'], list) and len(diag['operations']) <= 5
assert diag['mysql']['ok'] is False and 'warning' in diag['mysql']
assert any(c['name'] == 'name_index' and c['ok'] for c in diag['environment_checks'])

empty_data = os.path.join(SMOKE, 'empty_names')
run(['names', 'list'], data_dir=empty_data)
db = sqlite3.connect(os.path.join(empty_data, 'port.sqlite3'))
db.execute('DELETE FROM names')
db.execute("INSERT INTO names(name, normalized, source, sha256) VALUES('', '', 'test', 'x')")
db.commit(); db.close()
bad_diag = run(['diagnostics', '--limit', '1'], data_dir=empty_data, expect=1, parse=False)
assert 'required name index is empty' in bad_diag.stderr, bad_diag.stderr

# --- analyze / batch / report / regression ---------------------------------
an = run(['analyze', '--name', 'Pacifism'])
assert an['mana_analysis']['mana_value'] == 2.0
assert an['mana_analysis']['colored_pips']['W'] == 1
assert an['color_analysis']['classification'] == 'monocolor'
assert an['curve']['bucket'] == '2'
assert 'enchantment' in an['synergy']['themes']
assert len(an['available_printings']) == 2
an_missing = run(['analyze', '--name', 'Nonexistent Card'], expect=1, parse=False)
assert 'not_found' in an_missing.stderr, an_missing.stderr

batch_file = os.path.join(SMOKE, 'batch.json')
bat = run(['batch', img_dir, '--out', batch_file])
assert bat['written'] is True and bat['count'] == 10 and bat['matched'] == 10, bat
bdoc = json.load(open(batch_file))
assert bdoc['schema'] == 'p42-batch-report-v1' and bdoc['count'] == 10 and bdoc['matched'] == 10
assert len(bdoc['reports']) == 10 and bdoc['errors'] == 0
assert bdoc['summary']['card_count'] == 10
assert bdoc['summary']['mana_curve']['average_mana_value'] == 3.2
assert bdoc['summary']['mana_curve']['buckets']['7+'] == 2
assert len(bdoc['summary']['synergy_pairs']) > 0

multi = run(['scan', fixture('pacifism_m20.bmp'), fixture('shivan_dragon.bmp'), '--format', 'json'])
assert multi['schema'] == 'p42-batch-report-v1' and multi['count'] == 2
assert all(r['decision'] == 'matched' for r in multi['reports'])

md_file = os.path.join(SMOKE, 'report.md')
rep_out = run(['report', fixture('pacifism_m20.bmp'), '--out', md_file, '--format', 'md'])
assert rep_out['written'] is True and rep_out['decision'] == 'matched'
md = open(md_file).read()
assert md.startswith('# P42 MTG Card Analyzer Report')
assert '## Card Analysis' in md and 'Pacifism' in md and 'Mana cost: {1}{W}' in md
assert 'Collector number: `32`' in md

reg_text = run(['regression', '--format', 'text'], parse=False).stdout
assert 'Regression: 10/10 passed (100.0%)' in reg_text, reg_text
reg_json = run(['regression'])
assert reg_json['schema'] == 'p42-regression-report-v1'
assert reg_json['total'] == 10 and reg_json['passed'] == 10 and reg_json['failed'] == 0
assert all(c['passed'] for c in reg_json['cases'])

mig1 = run(['migrate', '--to', 'rds', '--dry-run'], expect=1, parse=False)
assert 'unsupported_adapter' in mig1.stderr, mig1.stderr
mig2 = run(['migrate', '--to', 'mysql'], expect=1, parse=False)
assert 'bad_request' in mig2.stderr, mig2.stderr

# --- HTTP serve walk -------------------------------------------------------
json.dump({'queryingEnabled': True, 'collectionEnabled': True}, open(cfg_http, 'w'))
sock = socket.socket(); sock.bind(('127.0.0.1', 0)); port = sock.getsockname()[1]; sock.close()
addr = f'127.0.0.1:{port}'
server = subprocess.Popen(
    [BIN, '--data-dir', http_data, '--config', cfg_http, 'serve', '--addr', addr],
    stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env=env,
)
base = f'http://{addr}'

def http_request(method, path, body=None, expect=200):
    data = None
    headers = {}
    if body is not None:
        if isinstance(body, (dict, list)):
            data = json.dumps(body).encode()
        elif isinstance(body, str):
            data = body.encode()
        else:
            data = body
        headers['content-type'] = 'application/json'
    req = urllib.request.Request(base + path, data=data, headers=headers, method=method)
    try:
        with urllib.request.urlopen(req, timeout=5) as resp:
            raw = resp.read().decode()
            status = resp.status
    except urllib.error.HTTPError as exc:
        raw = exc.read().decode()
        status = exc.code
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
            health, _ = http_request('GET', '/healthz')
            break
        except Exception:
            time.sleep(0.05)
    assert health is not None, 'server did not become healthy'
    assert health['status'] == 'ok' and health['port'] == 'p42-mtg-card-analyzer'
    assert health['runtime'] == 'rust-single-binary'
    assert health['names'] == 9 and health['printings'] == 10
    assert len(health['fixture_hashes']) == 13
    assert health['routes'] == 25 and health['ui_assets'] >= 3 and health['shared_ui_assets'] >= 1

    _, html = http_request('GET', '/')
    _, js = http_request('GET', '/app.js')
    _, css = http_request('GET', '/style.css')
    assert '<meta name="viewport"' in html and 'MTG Card Analyzer' in html
    assert 'aria-live' in html and 'role="status"' in html
    assert 'scan-form' in html and 'analyze-form' in html and 'collection-form' in html
    assert 'class="skip-link"' in html and '<main id="main">' in html
    assert 'accept=".bmp,.png,.jpg,.jpeg,.gif"' in html and 'image/*' not in html
    assert 'id="scan-summary"' in html and 'id="analyze-summary"' in html
    assert 'id="scan-raw-wrap"' in html and 'id="analyze-raw-wrap"' in html
    assert 'id="scan-query"' in html and 'id="scan-collection"' in html and 'id="scan-debug"' in html
    assert 'id="log-stats"' in html and 'id="prov-summary"' in html
    assert '"/api/scan"' in js and 'data_base64' in js and 'btoa' in js
    assert '/api/analyze' in js and '/api/collection/update' in js
    assert '/api/log/stats' in js and '/api/provenance' in js and 'method: "DELETE"' in js
    assert 'innerHTML' not in js, 'app.js must render untrusted data via textContent/DOM APIs'
    assert 'query: $("scan-query").checked' in js and 'enable_collection: $("scan-collection").checked' in js
    assert 'btn-danger' in js and 'Remove ${entry.card_name}' in js
    assert '720px' in css and 'prefers-reduced-motion' in css and 'focus-visible' in css
    assert 'prefers-color-scheme' in css and '--accent-strong' in css
    for asset in (html, js, css):
        assert 'http://' not in asset and 'https://' not in asset, 'external URL in UI asset'

    status, _ = http_request('GET', '/api/status')
    assert status['port'] == 'p42-mtg-card-analyzer' and status['counts']['names'] == 9
    assert status['config']['storageAdapter'] == 'nedb' and status['fixture_count'] == 13

    nm, _ = http_request('GET', '/api/names')
    assert nm['count'] == 9 and 'Pacifism' in nm['names']
    cards, _ = http_request('GET', '/api/cards?q=pacifism')
    assert cards['count'] == 2
    an_http, _ = http_request('GET', '/api/analyze?name=Pacifism')
    assert an_http['name'] == 'Pacifism' and an_http['mana_analysis']['mana_value'] == 2.0
    assert an_http['color_analysis']['classification'] == 'monocolor'
    http_request('GET', '/api/analyze?name=No+Such+Card', expect=404)
    http_request('GET', '/api/analyze', expect=400)

    scanned, _ = http_request('POST', '/api/scan', {'path': fixture('pacifism_m20.bmp')})
    assert scanned['decision'] == 'matched' and scanned['verified_printing'] is True
    assert scanned['persistence']['collection_written'] is True
    upload, _ = http_request('POST', '/api/scan', {
        'filename': 'pacifism_m20.bmp',
        'data_base64': base64.b64encode(pac_bytes).decode(),
    })
    assert upload['file'] == 'upload:pacifism_m20.bmp'
    assert upload['decision'] == 'matched' and upload['sha256'] == pac_sha
    assert upload['persistence']['collection_entry']['quantity'] == 2
    http_request('POST', '/api/scan', {'data_base64': '!!!'}, expect=400)
    http_request('POST', '/api/scan', {}, expect=400)

    # Per-scan JSON overrides mirror --query / --enable-collection / --debug / --no-local-cache.
    suppressed, _ = http_request('POST', '/api/scan', {
        'filename': 'pacifism_m20.bmp',
        'data_base64': base64.b64encode(pac_bytes).decode(),
        'query': False,
        'enable_collection': True,
    })
    assert suppressed['decision'] == 'matched'
    assert suppressed['persistence']['collection_written'] is False
    assert suppressed['persistence']['collection_requested'] is False
    http_request('POST', '/api/scan', {
        'filename': 'pacifism_m20.bmp',
        'data_base64': base64.b64encode(pac_bytes).decode(),
        'query': 'yes',
    }, expect=400)
    no_cache, _ = http_request('POST', '/api/scan', {
        'filename': 'pacifism_m20.bmp',
        'data_base64': base64.b64encode(pac_bytes).decode(),
        'no_local_cache': True,
        'query': False,
        'enable_collection': True,
    })
    assert no_cache['persistence']['local_cache_enabled'] is False

    coll_http, _ = http_request('GET', '/api/collection')
    assert coll_http['count'] == 1 and coll_http['entries'][0]['quantity'] == 2
    upd_http, _ = http_request('POST', '/api/collection/update', {
        'card_name': 'Pacifism', 'set': 'M20', 'quantity': 3,
    })
    assert upd_http['quantity'] == 3 and upd_http['estimated_value'] == 0.75
    http_request('POST', '/api/collection/update', {
        'card_name': 'Pacifism', 'set': 'M20', 'quantity': -1,
    }, expect=400)
    http_request('POST', '/api/collection/update', {
        'card_name': 'Missing', 'set': 'M20', 'quantity': 1,
    }, expect=404)
    delim = http_request('DELETE', '/api/collection?' + urllib.parse.urlencode({
        'card_name': 'Pacifism', 'set': 'M20',
    }))
    assert delim[0]['removed'] is True
    http_request('DELETE', '/api/collection?' + urllib.parse.urlencode({
        'card_name': 'Pacifism', 'set': 'M20',
    }), expect=404)

    lg, _ = http_request('GET', '/api/log?limit=3')
    assert 1 <= lg['count'] <= 3 and all('seq' in e for e in lg['entries'])
    ls, _ = http_request('GET', '/api/log/stats')
    assert ls['total'] >= 2 and ls['errorCount'] >= 0

    http_cfg, _ = http_request('GET', '/api/config')
    assert http_cfg['config']['queryingEnabled']['value'] is True
    cfg_set, _ = http_request('POST', '/api/config/set', {'key': 'debugLogging', 'value': True})
    assert cfg_set['updated'] is True and cfg_set['value'] is True
    cfg_doc = json.load(open(cfg_http))
    assert cfg_doc['debugLogging'] is True and cfg_doc['queryingEnabled'] is True
    cfg_after, _ = http_request('GET', '/api/config')
    assert cfg_after['config']['debugLogging']['value'] is True
    assert cfg_after['config']['debugLogging']['source'] == 'file'
    http_request('POST', '/api/config/set', {'key': 'storageAdapter', 'value': 'mysql'}, expect=400)

    hdiag, _ = http_request('GET', '/api/diagnostics?limit=3&with_mysql=1')
    assert hdiag['runtime'] == 'rust-single-binary'
    assert hdiag['name_index']['uniqueNames'] == 9 and hdiag['mysql']['ok'] is False

    hreg, _ = http_request('GET', '/api/regression')
    assert hreg['total'] == 10 and hreg['passed'] == 10 and hreg['failed'] == 0

    hprov, _ = http_request('GET', '/api/provenance')
    assert hprov['count'] >= 1 and len(hprov['fixture_hashes']) == 13
    hexp, _ = http_request('GET', '/api/export')
    assert hexp['schema'] == 'p42-state-v1' and len(hexp['printings']) == 10

    hbatch, _ = http_request('POST', '/api/batch', {'dir': img_dir})
    assert hbatch['schema'] == 'p42-batch-report-v1'
    assert hbatch['count'] == 10 and hbatch['matched'] == 10 and hbatch['errors'] == 0
    assert hbatch['summary']['card_count'] == 10
    http_request('POST', '/api/batch', {}, expect=400)

    reseed, _ = http_request('POST', '/api/names/seed', {})
    assert reseed['ok'] is True and reseed['uniqueNames'] == 9
    new_card = {
        'name': 'Fixture Probe', 'set_code': 'TST', 'set_name': 'Test Set',
        'collector_number': '1', 'rarity': 'common', 'mana_cost': '{1}',
        'mana_value': 1.0, 'colors': [], 'color_identity': [],
        'type_line': 'Artifact', 'oracle_text': 'Test fixture card.',
        'keywords': [], 'price_usd': 0.1,
    }
    himp, _ = http_request('POST', '/api/import', {'cards': [new_card]})
    assert himp['imported'] == 1 and himp['ok'] is True
    after_import, _ = http_request('GET', '/api/names')
    assert after_import['count'] == 10

    http_request('GET', '/api/does-not-exist', expect=404)
    http_request('GET', '/nope', expect=404)
    # /healthz remains live after the whole walk.
    final_health, _ = http_request('GET', '/healthz')
    assert final_health['status'] == 'ok' and final_health['scans'] >= 4
finally:
    server.terminate()
    try:
        server.wait(timeout=5)
    except subprocess.TimeoutExpired:
        server.kill()
    server.wait()

# --- default-config server: browser opt-ins enable per-scan collection writes ---
default_data = os.path.join(SMOKE, 'http_default_data')
sock = socket.socket(); sock.bind(('127.0.0.1', 0)); port2 = sock.getsockname()[1]; sock.close()
addr2 = f'127.0.0.1:{port2}'
server2 = subprocess.Popen(
    [BIN, '--data-dir', default_data, '--headless', 'serve', '--addr', addr2],
    stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env=env,
)
base2 = f'http://{addr2}'

def http2_request(method, path, body=None, expect=200):
    data = None
    headers = {}
    if body is not None:
        data = json.dumps(body).encode()
        headers['content-type'] = 'application/json'
    req = urllib.request.Request(base2 + path, data=data, headers=headers, method=method)
    try:
        with urllib.request.urlopen(req, timeout=5) as resp:
            raw = resp.read().decode(); status = resp.status
    except urllib.error.HTTPError as exc:
        raw = exc.read().decode(); status = exc.code
    if status != expect:
        raise SystemExit(f'HTTP2 {method} {path}: status={status} expect={expect} body={raw!r}')
    try:
        return json.loads(raw), raw
    except json.JSONDecodeError:
        return None, raw

try:
    h2 = None
    for _ in range(100):
        if server2.poll() is not None:
            out, err = server2.communicate()
            raise SystemExit(f'default server exited early rc={server2.returncode} stderr={err!r}')
        try:
            h2, _ = http2_request('GET', '/healthz')
            break
        except Exception:
            time.sleep(0.05)
    assert h2 is not None and h2['status'] == 'ok'
    payload = {'filename': 'pacifism_m20.bmp', 'data_base64': base64.b64encode(pac_bytes).decode()}
    dry, _ = http2_request('POST', '/api/scan', payload)
    assert dry['persistence']['collection_written'] is False and dry['persistence']['collection_requested'] is False
    opt, _ = http2_request('POST', '/api/scan', dict(payload, query=True, enable_collection=True, debug=True))
    assert opt['persistence']['collection_requested'] is True
    assert opt['persistence']['collection_written'] is True
    assert opt['persistence']['collection_entry']['quantity'] == 1
    one_opt, _ = http2_request('POST', '/api/scan', dict(payload, query=True, enable_collection=False))
    assert one_opt['persistence']['collection_written'] is False
    two_opt, _ = http2_request('POST', '/api/scan', dict(payload, query=False, enable_collection=True))
    assert two_opt['persistence']['collection_written'] is False
    coll2, _ = http2_request('GET', '/api/collection')
    assert coll2['count'] == 1 and coll2['entries'][0]['quantity'] == 1, coll2
    http2_request('POST', '/api/scan', dict(payload, debug='nope'), expect=400)
    log2, _ = http2_request('GET', '/api/log?limit=10')
    assert log2['count'] >= 4 and any(e['decision'] == 'matched' for e in log2['entries'])
    stats2, _ = http2_request('GET', '/api/log/stats')
    assert stats2['total'] >= 4
finally:
    server2.terminate()
    try:
        server2.wait(timeout=5)
    except subprocess.TimeoutExpired:
        server2.kill()
    server2.wait()

print('smoke walk: CLI + HTTP + UI + provenance PASSED')
PY

echo "mutation battery:"
bash scripts/mutate-p42-mtg-card-analyzer.sh

echo "PASS"
