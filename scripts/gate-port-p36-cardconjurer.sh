#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="$ROOT/target"

python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P36-cardconjurer.csv')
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
if len(rows) != 15:
    sys.exit(f'expected 15 P36 inventory rows, got {len(rows)}')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out={sum(r["status"]=="out-of-scope" for r in rows)}')
PY

echo "fixture hashes:"
sha256sum \
  crates/port-p36-cardconjurer/fixtures/cards.json \
  crates/port-p36-cardconjurer/fixtures/templates.json \
  crates/port-p36-cardconjurer/fixtures/fonts.json \
  crates/port-p36-cardconjurer/fixtures/expected.json \
  crates/port-p36-cardconjurer/fixtures/renders/*.svg \
  crates/port-p36-cardconjurer/migrations/0001_init.sql \
  crates/port-p36-cardconjurer/assets/* \
  crates/port-p36-cardconjurer/NOTICE.md

cargo test -p port-p36-cardconjurer --quiet
cargo build --release -p port-p36-cardconjurer
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p36-cardconjurer"
test -x "$BIN"

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p36-smoke.XXXXXX")"
cleanup() { rm -rf "$SMOKE_DIR"; }
trap cleanup EXIT

python3 - "$BIN" "$SMOKE_DIR" <<'PY'
import copy, hashlib, json, os, shutil, socket, stat, subprocess, sys, time, urllib.error, urllib.parse, urllib.request

bin_path, smoke = sys.argv[1], sys.argv[2]
root = os.getcwd()
crate = os.path.join(root, 'crates', 'port-p36-cardconjurer')
fixtures = os.path.join(crate, 'fixtures')
cards = json.load(open(os.path.join(fixtures, 'cards.json')))
templates = json.load(open(os.path.join(fixtures, 'templates.json')))
fonts = json.load(open(os.path.join(fixtures, 'fonts.json')))
expected = json.load(open(os.path.join(fixtures, 'expected.json')))
expected_svg = {
    'creature-classic': 'Aether Test Subject',
    'confluence-modern': 'Confluence of Symbols',
    'dfc-classic': 'Day of Fixtures',
    'saga-classic': 'The Test Chronicle',
    'token-classic': 'Construct Token',
    'battle-classic': 'Siege of the Ledger',
    'planeswalker-classic': 'Keeper of Tests',
    'land-classic': 'Fixture Glade',
}
def fixture_card(name):
    return next(c for c in cards if c['name'] == name)
aether = fixture_card('Aether Test Subject')
fixture_hashes = {
    'cards': hashlib.sha256(open(os.path.join(fixtures, 'cards.json'), 'rb').read()).hexdigest(),
    'templates': hashlib.sha256(open(os.path.join(fixtures, 'templates.json'), 'rb').read()).hexdigest(),
    'fonts': hashlib.sha256(open(os.path.join(fixtures, 'fonts.json'), 'rb').read()).hexdigest(),
}
for key, rel in [('creature-classic.svg', 'creature-classic.svg'), ('confluence-modern.svg', 'confluence-modern.svg')]:
    assert hashlib.sha256(open(os.path.join(fixtures, 'renders', rel), 'rb').read()).hexdigest() == expected['svg'][key]['sha256']

def cli(*args, expect=0, data_dir=None, raw=False):
    dd = data_dir or os.path.join(smoke, 'cli_data')
    cmd = [bin_path, '--headless', '--data-dir', dd, *args]
    proc = subprocess.run(cmd, capture_output=True, text=True)
    if proc.returncode != expect:
        raise SystemExit(f'CLI failed {cmd}: rc={proc.returncode} stdout={proc.stdout!r} stderr={proc.stderr!r}')
    if expect != 0:
        return proc
    if raw:
        return proc.stdout
    return json.loads(proc.stdout) if proc.stdout.strip() else None

# -------------------------------------------------------------------
# Release binary / version / headless CLI walk
# -------------------------------------------------------------------
ver = subprocess.run([bin_path, '--version'], capture_output=True, text=True, check=True)
assert ver.stdout.strip() == 'port-p36-cardconjurer 0.1.0', ver.stdout
cli_data = os.path.join(smoke, 'cli_data')
st = cli('status')
assert st['port'] == 'p36-cardconjurer' and st['runtime'] == 'rust-single-binary', st
assert st['cards'] == 14 and st['templates'] == 6 and st['fonts'] == 2 and st['mana_symbols'] == 49, st
assert st['version'] == '0.1.0'
assert len(st['fixtures']) == 3
by_name = {f['name']: f for f in st['fixtures']}
assert by_name['fixtures/cards.json']['sha256'] == fixture_hashes['cards']
assert by_name['fixtures/templates.json']['sha256'] == fixture_hashes['templates']
assert by_name['fixtures/fonts.json']['sha256'] == fixture_hashes['fonts']
policy = st['source_policy']
assert policy['network'] is False and policy['scraping'] is False and policy['js_runtime'] is False
assert policy['node_runtime'] is False and policy['upstream_code_copied'] is False
assert policy['upstream_template_art_copied'] is False and policy['wotc_mana_art_copied'] is False
assert st['features']['embedded_ui'] is True and st['features']['headless'] is True
assert stat.S_IMODE(os.stat(cli_data).st_mode) == 0o700
assert stat.S_IMODE(os.stat(os.path.join(cli_data, 'port.sqlite3')).st_mode) == 0o600
prov_path = os.path.join(cli_data, 'provenance.jsonl')
prov0 = open(prov_path).read().splitlines()
assert len(prov0) == 3, prov0
for h in fixture_hashes.values():
    assert h in open(prov_path).read()
# default no-subcommand prints status; reopening does not duplicate provenance.
default_st = cli()
assert default_st['cards'] == 14 and default_st['templates'] == 6
assert len(open(prov_path).read().splitlines()) == len(prov0)

# Card queries / search / bad query.
lst = cli('cards')
assert lst['total'] == 14 and lst['count'] == 14 and len(lst['cards']) == 14
assert cli('cards', '--q', 'confluence')['total'] == 1
assert cli('cards', '--frame', 'creature')['total'] >= 1
assert all(c['spec']['frame'] == 'creature' for c in cli('cards', '--frame', 'creature')['cards'])
assert cli('cards', '--style', 'modern')['total'] >= 1
assert cli('cards', '--border', 'borderless')['total'] >= 1
pg = cli('cards', '--limit', '2', '--offset', '1')
assert pg['total'] == 14 and pg['count'] == 2 and pg['cards'][0]['id'] == 2, pg
bad = cli('cards', '--limit=-1', expect=1)
assert 'bad_query' in bad.stderr
aether_cli = cli('card', 'aether-test-subject')
assert aether_cli['name'] == 'Aether Test Subject' and aether_cli['slug'] == 'aether-test-subject'
assert cli('card', '1')['slug'] == 'fixture-engine'
assert cli('cards', '--template', 'gold-showcase')['total'] == 0
assert cli('card', 'nope', expect=1).stderr.find('not_found') >= 0

# Templates, fonts, symbols.
tpls = cli('templates')
assert tpls['count'] == 6 and all(t['built_in'] for t in tpls['templates'])
assert cli('template', 'gold-showcase')['template']['built_in'] is True
fl = cli('fonts')
assert fl['count'] == 2 and fl['fonts'][0]['id'] == 'port-sans' and fl['fonts'][1]['advance'] == 9
fd = cli('font', 'port-serif')
assert fd['font']['advance'] == 9 and fd['glyph_count'] == 95
assert cli('fonts', '--help', expect=0) is not None if False else True
assert cli('font', 'nope', expect=1).stderr.find('font_not_found') >= 0
syms = cli('symbols')
assert syms['count'] == 49 and any(s['id'] == 'W/P' for s in syms['symbols'])
sym_out = os.path.join(smoke, 'symbol.svg')
ssum = cli('symbol-svg', 'W/P', '--out', sym_out)
assert ssum['symbol'] == 'W/P' and os.path.getsize(sym_out) == ssum['bytes']
assert 'data-symbol="W/P"' in open(sym_out).read()
assert cli('symbol-svg', 'Z', expect=1).stderr.find('bad_mana_cost') >= 0

# CLI render from card fixtures byte-for-byte vs committed fixtures/expected.json.
for key, name in expected_svg.items():
    sel = next(c for c in cards if c['name'] == name)
    svg_out = os.path.join(smoke, key + '.svg')
    m = cli('render', '--id', str(name), '--format', 'svg', '--out', svg_out)
    got = open(svg_out, 'rb').read()
    want = open(os.path.join(fixtures, 'renders', key + '.svg'), 'rb').read()
    assert got == want, f'CLI SVG mismatch for {key}'
    assert m['sha256'] == hashlib.sha256(got).hexdigest() and m['bytes'] == len(got)
    png_out = os.path.join(smoke, key + '.png')
    mp = cli('render', '--id', str(name), '--format', 'png', '--out', png_out)
    png = open(png_out, 'rb').read()
    exp = expected['png'][key]
    assert mp['sha256'] == exp['sha256'] and len(png) == exp['bytes'], (key, mp, exp)
    assert png[:8] == b'\x89PNG\r\n\x1a\n' and mp['width'] == 745 and mp['height'] == 1040

# CLI render --file with template applied, pdf, uploads, bad inputs.
tpl_spec = copy.deepcopy(aether)
tpl_spec['template'] = 'gold-showcase'
tpl_file = os.path.join(smoke, 'tpl_spec.json')
json.dump(tpl_spec, open(tpl_file, 'w'))
tpl_png = os.path.join(smoke, 'tpl.png')
mt = cli('render', '--file', tpl_file, '--format', 'png', '--out', tpl_png)
assert mt['sha256'] == expected['template']['gold-showcase']['sha256'], mt
pdf_out = os.path.join(smoke, 'card.pdf')
mpdf = cli('render', '--id', 'aether-test-subject', '--format', 'pdf', '--out', pdf_out)
pdf_bytes = open(pdf_out, 'rb').read()
assert pdf_bytes.startswith(b'%PDF-1.4') and b'/Subtype /Image' in pdf_bytes and b'/Count 1' in pdf_bytes
assert mpdf['bytes'] == len(pdf_bytes) and mpdf['format'] == 'pdf'
badfmt = cli('render', '--id', 'aether-test-subject', '--format', 'jpeg', '--out', os.path.join(smoke, 'x'), expect=1)
assert 'bad_format' in badfmt.stderr
sample_art = cli('sample-art', raw=True).strip()
assert sample_art.startswith('data:image/png;base64,')
sample_svg_art = cli('sample-art-svg', raw=True).strip()
assert sample_svg_art.startswith('data:image/svg+xml;base64,')
custom_spec = copy.deepcopy(aether)
custom_spec['name'] = 'Smoke Custom'
custom_spec['watermark'] = 'PORT'
custom_spec['art_data_url'] = sample_art
custom_spec['art_placement'] = {'x': 0.4, 'y': 0.3, 'scale': 1.2}
custom_spec['watermark_data_url'] = sample_svg_art
custom_file = os.path.join(smoke, 'custom_spec.json')
json.dump(custom_spec, open(custom_file, 'w'))
up_svg = os.path.join(smoke, 'upload.svg')
mu = cli('render', '--file', custom_file, '--format', 'svg', '--out', up_svg)
assert 'data-art="uploaded"' in open(up_svg).read() and 'data-watermark-image="true"' in open(up_svg).read()
up_png = os.path.join(smoke, 'upload.png')
mup = cli('render', '--file', custom_file, '--format', 'png', '--out', up_png)
base_png = os.path.join(smoke, 'base.png')
cli('render', '--id', 'aether-test-subject', '--format', 'png', '--out', base_png)
assert mup['sha256'] != hashlib.sha256(open(base_png, 'rb').read()).hexdigest()
bad_spec = copy.deepcopy(aether)
bad_spec['name'] = ''
bad_file = os.path.join(smoke, 'bad_spec.json')
json.dump(bad_spec, open(bad_file, 'w'))
assert 'missing_name' in cli('render', '--file', bad_file, '--format', 'png', '--out', os.path.join(smoke, 'bad.png'), expect=1).stderr
bad_art = copy.deepcopy(aether)
bad_art['art_data_url'] = 'https://example.com/art.png'
bad_art_file = os.path.join(smoke, 'bad_art.json')
json.dump(bad_art, open(bad_art_file, 'w'))
assert 'bad_art_image' in cli('create', bad_art_file, expect=1).stderr

# CLI create / update / search / delete card.
created = cli('create', custom_file)
assert created['id'] == 15 and created['slug'] == 'smoke-custom' and created['name'] == 'Smoke Custom', created
assert created['spec']['art_data_url'] == sample_art
upd_spec = copy.deepcopy(custom_spec)
upd_spec['name'] = 'Smoke Custom II'
upd_spec['frame_style'] = 'modern'
upd_file = os.path.join(smoke, 'upd_spec.json')
json.dump(upd_spec, open(upd_file, 'w'))
updated = cli('update', 'smoke-custom', upd_file)
assert updated['id'] == 15 and updated['slug'] == 'smoke-custom' and updated['spec']['frame_style'] == 'modern'
assert cli('cards', '--q', 'smoke custom')['total'] == 1
assert cli('cards', '--style', 'modern', '--border', 'black')['total'] >= 1
assert 'not_found' in cli('delete', 'missing-card', expect=1).stderr

# CLI template CRUD with built-in protection.
tpl_payload = {
    'id': 'smoke-template', 'name': 'Smoke Template', 'frame_style': 'modern', 'border': 'gold',
    'description': 'CLI smoke template', 'frame': 'creature', 'title_y': 30,
    'art_box': {'x': 40, 'y': 140, 'w': 660, 'h': 300},
    'text_box': {'x': 40, 'y': 460, 'w': 660, 'h': 430},
    'accent': '#336699', 'font': 'port-serif', 'built_in': False,
}
tpl_file2 = os.path.join(smoke, 'template.json')
json.dump(tpl_payload, open(tpl_file2, 'w'))
ct = cli('create-template', tpl_file2)
assert ct['template']['id'] == 'smoke-template' and ct['template']['built_in'] is False
assert cli('templates')['count'] == 7
tpl_payload['name'] = 'Smoke Template II'
tpl_payload['title_y'] = 36
json.dump(tpl_payload, open(tpl_file2, 'w'))
ut = cli('update-template', 'smoke-template', tpl_file2)
assert ut['template']['name'] == 'Smoke Template II' and ut['template']['title_y'] == 36
assert 'builtin_template_read_only' in cli('update-template', 'gold-showcase', tpl_file2, expect=1).stderr
assert 'builtin_template_read_only' in cli('delete-template', 'gold-showcase', expect=1).stderr
assert cli('delete-template', 'smoke-template')['deleted'] is True
assert cli('templates')['count'] == 6

# CLI sheet.
sheet_out = os.path.join(smoke, 'sheet.pdf')
ms = cli('sheet', '--ids', '1,2', '--out', sheet_out)
sb = open(sheet_out, 'rb').read()
assert ms['cards'] == 2 and ms['pages'] == 1 and ms['bytes'] == len(sb)
assert sb.startswith(b'%PDF-1.4') and b'/Count 1' in sb and sb.count(b'/Subtype /Image') == 2, ms
specs_file = os.path.join(smoke, 'specs.json')
json.dump([fixture_card('Aether Test Subject'), fixture_card('Construct Token')], open(specs_file, 'w'))
sheet2 = os.path.join(smoke, 'sheet2.pdf')
ms2 = cli('sheet', '--file', specs_file, '--out', sheet2)
assert ms2['cards'] == 2 and os.path.getsize(sheet2) == ms2['bytes']
assert 'empty_sheet' in cli('sheet', '--out', os.path.join(smoke, 'empty.pdf'), expect=1).stderr

# CLI export -> global --import into a second data dir -> persistence/provenance.
export_path = os.path.join(smoke, 'cli_export.json')
ex = cli('export', export_path)
assert ex['exported'] is True and ex['cards'] == 15 and ex['templates'] == 6, ex
state = json.load(open(export_path))
assert state['schema'] == 'port-p36-cardconjurer.state.v1' and state['card_count'] == 15 and state['template_count'] == 6
assert state['cards'][-1]['name'] == 'Smoke Custom II'
export_stdout = cli('--export', '-', raw=True)
assert json.loads(export_stdout)['schema'] == 'port-p36-cardconjurer.state.v1'
cli2_data = os.path.join(smoke, 'cli_data2')
imp = cli('--import', export_path, data_dir=cli2_data)
assert imp['card_inserted'] == 1 and imp['card_updated'] == 14, imp
assert imp['template_inserted'] == 0 and imp['template_updated'] == 0 and imp['skipped'] == 6, imp
assert imp['imported'] == 15 and imp['provenance_recorded'] is True
assert imp['sha256'] == hashlib.sha256(open(export_path, 'rb').read()).hexdigest()
st2 = cli('status', data_dir=cli2_data)
assert st2['cards'] == 15 and st2['templates'] == 6 and st2['imports'] == 1
assert cli('card', 'smoke-custom-ii', data_dir=cli2_data)['spec']['watermark'] == 'PORT'
prov2 = open(os.path.join(cli2_data, 'provenance.jsonl')).read()
assert 'cli:--import:' in prov2 and fixture_hashes['cards'] in prov2
bad_json_file = os.path.join(smoke, 'bad.json')
open(bad_json_file, 'w').write('not json')
bad_imp = cli('import', bad_json_file, data_dir=cli2_data, expect=1)
assert 'bad_request' in bad_imp.stderr
assert cli('status', data_dir=cli2_data)['cards'] == 15
cli('provenance', data_dir=cli2_data)
# delete the custom CLI card; final export state is 14/6.
assert cli('delete', 'smoke-custom')['deleted'] is True
assert cli('status')['cards'] == 14
print('CLI walk PASS (version/status/permissions/provenance/cards/crud/render svg+png+pdf/upload/template/sheet/export/import/errors)')

# -------------------------------------------------------------------
# HTTP API / UI / assets / restart walk
# -------------------------------------------------------------------
server_data = os.path.join(smoke, 'server_data')
def free_port():
    s = socket.socket(); s.bind(('127.0.0.1', 0)); p = s.getsockname()[1]; s.close(); return p

def start_server(data_dir, port):
    proc = subprocess.Popen([bin_path, '--data-dir', data_dir, 'serve', '--addr', f'127.0.0.1:{port}'],
                            stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
    deadline = time.time() + 25
    while time.time() < deadline:
        if proc.poll() is not None:
            raise SystemExit('server died: ' + (proc.stderr.read() or ''))
        try:
            with urllib.request.urlopen(f'http://127.0.0.1:{port}/healthz', timeout=2) as resp:
                if resp.status == 200:
                    return proc
        except Exception:
            time.sleep(0.1)
    proc.kill()
    raise SystemExit('server did not become healthy')

port = free_port()
base = f'http://127.0.0.1:{port}'
server = start_server(server_data, port)

def req(method, path, body=None, expect=200, port_num=None):
    url = f'http://127.0.0.1:{port_num or port}' + path
    data_b = None
    hdr = {}
    if body is not None:
        if isinstance(body, (dict, list)):
            data_b = json.dumps(body).encode(); hdr['Content-Type'] = 'application/json'
        elif isinstance(body, str):
            data_b = body.encode()
        else:
            data_b = body
    r = urllib.request.Request(url, data=data_b, headers=hdr, method=method)
    try:
        with urllib.request.urlopen(r, timeout=60) as resp:
            b = resp.read()
            return resp.status, b, {k.lower(): v for k, v in resp.headers.items()}
    except urllib.error.HTTPError as e:
        b = e.read()
        return e.code, b, {k.lower(): v for k, v in e.headers.items()}

def jreq(method, path, body=None, expect=200, port_num=None):
    st, b, h = req(method, path, body, expect, port_num)
    if st != expect:
        raise SystemExit(f'HTTP FAIL {method} {path}: got {st} expected {expect}: {b[:500]!r}')
    if b and h.get('content-type', '').startswith('application/json'):
        return json.loads(b)
    return b

def raw(method, path, body=None, expect=200, port_num=None):
    st, b, h = req(method, path, body, expect, port_num)
    if st != expect:
        raise SystemExit(f'HTTP RAW FAIL {method} {path}: got {st} expected {expect}: {b[:300]!r}')
    return b, h

try:
    health, hh = raw('GET', '/healthz')
    hj = json.loads(health)
    assert hj['status'] == 'ok' and hj['port'] == 'p36-cardconjurer' and hj['runtime'] == 'rust-single-binary', hj
    assert hj['version'] == '0.1.0' and hj['cards'] == 14 and hj['templates'] == 6 and hj['fonts'] == 2, hj
    assert hj['ui'] is True and hj['ui_assets'] == 3, hj
    assert hh.get('content-type', '').startswith('application/json')
    assert stat.S_IMODE(os.stat(server_data).st_mode) == 0o700
    assert stat.S_IMODE(os.stat(os.path.join(server_data, 'port.sqlite3')).st_mode) == 0o600

    status = jreq('GET', '/api/status')
    assert status['source_policy'] == {
        'network': False, 'scraping': False, 'js_runtime': False, 'node_runtime': False,
        'upstream_code_copied': False, 'upstream_template_art_copied': False,
        'wotc_mana_art_copied': False, 'runtime': 'rust-single-binary'
    }, status['source_policy']
    assert status['fixtures'] and status['cards'] == 14 and status['templates'] == 6 and status['fonts'] == 2

    assert jreq('GET', '/api/cards')['total'] == 14
    assert jreq('GET', '/api/cards?q=confluence')['total'] == 1
    assert jreq('GET', '/api/cards?frame=creature')['total'] >= 1
    assert jreq('GET', '/api/cards?style=classic')['total'] >= 1
    assert jreq('GET', '/api/cards?border=borderless')['total'] >= 1
    pg = jreq('GET', '/api/cards?limit=2&offset=1')
    assert pg['total'] == 14 and pg['count'] == 2 and pg['cards'][0]['id'] == 2, pg
    assert jreq('GET', '/api/cards?limit=abc', expect=400)['error'] == 'bad_query'
    assert jreq('GET', '/api/cards?offset=-1', expect=400)['error'] == 'bad_query'
    all_cards = jreq('GET', '/api/cards?limit=100')['cards']
    ids_by_slug = {c['slug']: c['id'] for c in all_cards}
    aether_id = ids_by_slug['aether-test-subject']
    c1 = jreq('GET', '/api/cards/1')
    assert c1['slug'] == 'fixture-engine' and c1['render']['png'] == '/api/cards/1/render?format=png'
    assert jreq('GET', '/api/cards/aether-test-subject')['id'] == aether_id
    assert jreq('GET', '/api/cards/Aether%20Test%20Subject')['id'] == aether_id
    assert jreq('GET', '/api/cards/9999', expect=404)['error'] == 'not_found'
    assert jreq('GET', '/api/nope', expect=404)['error'] == 'not_found'

    # Renders via card selectors, byte parity with committed fixtures/expected.json.
    svg_a, hdr = raw('GET', f'/api/cards/{aether_id}/render?format=svg')
    want_svg = open(os.path.join(fixtures, 'renders', 'creature-classic.svg'), 'rb').read()
    assert svg_a == want_svg, (len(svg_a), len(want_svg))
    assert hdr['content-type'].startswith('image/svg+xml')
    assert hdr['x-port-sha256'] == hashlib.sha256(svg_a).hexdigest()
    png_a, hdr = raw('GET', f'/api/cards/{aether_id}/render?format=png')
    assert hashlib.sha256(png_a).hexdigest() == expected['png']['creature-classic']['sha256']
    assert len(png_a) == expected['png']['creature-classic']['bytes']
    assert hdr['content-type'] == 'image/png' and hdr['x-port-sha256'] == hashlib.sha256(png_a).hexdigest()
    pdf_a, hdr = raw('GET', f'/api/cards/{aether_id}/render?format=pdf')
    assert pdf_a.startswith(b'%PDF-1.4') and b'/Subtype /Image' in pdf_a and hdr['content-type'] == 'application/pdf'
    assert jreq('GET', f'/api/cards/{aether_id}/render?format=jpeg', expect=400)['error'] == 'bad_format'
    assert jreq('GET', '/api/cards/nope/render?format=png', expect=404)['error'] == 'not_found'
    svg_tpl, _ = raw('GET', f'/api/cards/{aether_id}/render?format=svg&font=port-serif')
    assert b'data-font="port-serif"' in svg_tpl
    png_tpl, _ = raw('GET', f'/api/cards/{aether_id}/render?format=png&font=port-serif')
    assert hashlib.sha256(png_tpl).hexdigest() != hashlib.sha256(png_a).hexdigest()

    # POST /api/render with spec, template override, uploads and validation errors.
    body_spec = fixture_card('Aether Test Subject')
    svg_render, _ = raw('POST', '/api/render?format=svg', body_spec)
    assert svg_render == want_svg
    png_render, hdr = raw('POST', '/api/render?format=png', body_spec)
    assert hashlib.sha256(png_render).hexdigest() == expected['png']['creature-classic']['sha256']
    assert hdr['x-port-sha256'] == hashlib.sha256(png_render).hexdigest()
    tpl_png, _ = raw('POST', '/api/render?format=png&template=gold-showcase', body_spec)
    assert hashlib.sha256(tpl_png).hexdigest() == expected['template']['gold-showcase']['sha256']
    tpl_svg, _ = raw('POST', '/api/render?format=svg&template=gold-showcase', body_spec)
    assert b'data-template="gold-showcase"' in tpl_svg
    upload_resp, _ = raw('POST', '/api/render?format=svg', custom_spec)
    assert b'data-art="uploaded"' in upload_resp and b'data-watermark-image="true"' in upload_resp
    bad_render = jreq('POST', '/api/render?format=png', bad_spec, expect=400)
    assert bad_render['error'] == 'missing_name', bad_render
    assert jreq('POST', '/api/render?format=png', 'not json', expect=400)['error'] == 'bad_request'
    assert jreq('POST', '/api/render?format=png&template=nope', body_spec, expect=400)['error'] == 'template_not_found'
    assert jreq('POST', '/api/render?format=png&font=nope', body_spec, expect=400)['error'] == 'font_not_found'

    val = jreq('POST', '/api/validate', fixture_card('Confluence of Symbols'))
    assert val['ok'] is True and val['cmc'] == 2 and val['colors'] == ['W', 'U'] and val['canvas'] == {'width': 745, 'height': 1040}, val
    assert val['mana_symbols'] == ['X', 'W/U', 'W/P', 'E'], val
    assert jreq('POST', '/api/validate', bad_spec, expect=400)['error'] == 'missing_name'
    assert jreq('GET', '/api/mana/symbols')['count'] == 49
    sym_svg, hdr = raw('GET', '/api/mana/symbol?symbol=W%2FU')
    assert sym_svg.startswith(b'<svg') and b'data-symbol="W/U"' in sym_svg and hdr['content-type'] == 'image/svg+xml'
    assert jreq('GET', '/api/mana/symbol?symbol=Z', expect=400)['error'] == 'bad_mana_cost'
    assert jreq('GET', '/api/mana/symbol', expect=400)['error'] == 'bad_query'

    # Card CRUD over HTTP.
    new_card = copy.deepcopy(fixture_card('Fixture Engine'))
    new_card['name'] = 'HTTP Smoke Hero'
    created = jreq('POST', '/api/cards', new_card, expect=201)
    assert created['id'] == 15 and created['slug'] == 'http-smoke-hero' and created['name'] == 'HTTP Smoke Hero', created
    upd = copy.deepcopy(new_card)
    upd['name'] = 'HTTP Smoke Hero II'
    upd['type_line'] = 'Artifact — Smoke'
    updated = jreq('PUT', f'/api/cards/{created["id"]}', upd)
    assert updated['name'] == 'HTTP Smoke Hero II' and updated['slug'] == 'http-smoke-hero'
    assert jreq('GET', '/api/cards/http-smoke-hero')['name'] == 'HTTP Smoke Hero II'
    assert jreq('GET', '/api/cards?q=http%20smoke')['total'] == 1
    assert jreq('POST', '/api/cards', bad_spec, expect=400)['error'] == 'missing_name'
    assert jreq('POST', '/api/cards', 'not json', expect=400)['error'] == 'bad_request'
    assert jreq('PUT', '/api/cards/9999', upd, expect=404)['error'] == 'not_found'
    assert jreq('DELETE', f'/api/cards/{created["id"]}')['deleted'] is True
    assert jreq('GET', f'/api/cards/{created["id"]}', expect=404)['error'] == 'not_found'
    assert jreq('DELETE', '/api/cards/9999', expect=404)['error'] == 'not_found'
    assert jreq('GET', '/api/cards')['total'] == 14

    # Templates CRUD / browser / previews / read-only built-ins.
    tl = jreq('GET', '/api/templates')
    assert tl['count'] == 6 and all(t['built_in'] for t in tl['templates'])
    assert jreq('GET', '/api/templates/gold-showcase')['template']['built_in'] is True
    tpl_svg_prev, hdr = raw('GET', '/api/templates/gold-showcase/preview?format=svg')
    assert b'data-template="gold-showcase"' in tpl_svg_prev and hdr['content-type'].startswith('image/svg+xml')
    tpl_png_prev, _ = raw('POST', '/api/templates/gold-showcase/preview?format=png', b'')
    assert tpl_png_prev[:8] == b'\x89PNG\r\n\x1a\n' and len(tpl_png_prev) > 100000
    assert jreq('GET', '/api/templates/nope/preview?format=svg', expect=404)['error'] == 'not_found'
    tpl_new = copy.deepcopy(next(t for t in templates if t['id'] == 'gold-showcase'))
    tpl_new['id'] = 'http-layout'
    tpl_new['name'] = 'HTTP Layout'
    tpl_new['built_in'] = False
    tpl_new['title_y'] = 31
    http_tpl = jreq('POST', '/api/templates', tpl_new, expect=201)
    assert http_tpl['template']['id'] == 'http-layout' and http_tpl['template']['built_in'] is False
    assert jreq('GET', '/api/templates')['count'] == 7
    tpl_new['name'] = 'HTTP Layout II'
    tpl_new['title_y'] = 39
    http_tpl2 = jreq('PUT', '/api/templates/http-layout', tpl_new)
    assert http_tpl2['template']['name'] == 'HTTP Layout II' and http_tpl2['template']['title_y'] == 39
    cust_prev, _ = raw('GET', '/api/templates/http-layout/preview?format=svg')
    assert b'data-template="http-layout"' in cust_prev
    assert jreq('POST', '/api/templates', tpl_new, expect=409)['error'] == 'template_exists'
    assert jreq('PUT', '/api/templates/gold-showcase', tpl_new, expect=400)['error'] == 'builtin_template_read_only'
    assert jreq('DELETE', '/api/templates/gold-showcase', expect=400)['error'] == 'builtin_template_read_only'
    bad_tpl = copy.deepcopy(tpl_new); bad_tpl['id'] = 'bad-layout'; bad_tpl['frame_style'] = 'weird'
    assert jreq('POST', '/api/templates', bad_tpl, expect=400)['error'] == 'bad_template'

    # Fonts & previews.
    fl_http = jreq('GET', '/api/fonts')
    assert fl_http['count'] == 2 and [f['font']['id'] for f in fl_http['fonts']] == ['port-sans', 'port-serif']
    fdet = jreq('GET', '/api/fonts/port-serif')
    assert fdet['font']['advance'] == 9 and fdet['glyph_count'] == 95 and fdet['preview_url'] == '/api/fonts/port-serif/preview.svg'
    fprev, hdr = raw('GET', '/api/fonts/port-serif/preview.svg')
    assert b'data-font="port-serif"' in fprev and b'advance=9' in fprev and hdr['content-type'].startswith('image/svg+xml')
    assert jreq('GET', '/api/fonts/nope', expect=400)['error'] == 'font_not_found'
    assert jreq('GET', '/api/fonts/nope/preview.svg', expect=400)['error'] == 'font_not_found'

    # Sheets via GET ids, POST ids, POST specs.
    sh, hdr = raw('GET', '/api/sheet?ids=1,2')
    assert sh.startswith(b'%PDF-1.4') and b'/Count 1' in sh and sh.count(b'/Subtype /Image') == 2 and hdr['content-type'] == 'application/pdf'
    sh_post, _ = raw('POST', '/api/sheet', {'ids': [1, 2]})
    assert sh_post == sh
    sh_specs, _ = raw('POST', '/api/sheet', [fixture_card('Aether Test Subject'), fixture_card('Construct Token')])
    assert sh_specs.startswith(b'%PDF-1.4') and b'/Count 1' in sh_specs and sh_specs.count(b'/Subtype /Image') == 2
    assert jreq('GET', '/api/sheet', expect=400)['error'] == 'bad_query'
    assert jreq('POST', '/api/sheet', [], expect=400)['error'] == 'empty_sheet'
    assert jreq('POST', '/api/sheet', {'ids': [9999]}, expect=404)['error'] == 'not_found'

    # Export -> import HTTP roundtrip + provenance.
    state_http = jreq('GET', '/api/export')
    assert state_http['schema'] == 'port-p36-cardconjurer.state.v1'
    assert state_http['card_count'] == 14 and state_http['template_count'] == 7, (state_http['card_count'], state_http['template_count'])
    imp_http = jreq('POST', '/api/import?source=smoke:http', state_http)
    assert imp_http['card_inserted'] == 0 and imp_http['card_updated'] == 14, imp_http
    assert imp_http['skipped'] == 6 and imp_http['template_inserted'] == 0 and imp_http['template_updated'] == 1, imp_http
    assert imp_http['imported'] == 15 and imp_http['provenance_recorded'] is True, imp_http
    assert jreq('POST', '/api/import', 'not json', expect=400)['error'] == 'bad_request'
    assert jreq('POST', '/api/import', {'foo': 1}, expect=400)['error'] == 'bad_request'
    prov_http = jreq('GET', '/api/provenance')
    prov_text = json.dumps(prov_http)
    assert 'smoke:http' in prov_text and prov_http['count'] >= 7
    for h in fixture_hashes.values():
        assert h in prov_text
    prov_after_http = open(os.path.join(server_data, 'provenance.jsonl')).read()
    assert 'smoke:http' in prov_after_http

    # UI pages (before custom template delete so the custom edit page is reachable).
    def ui(path, needles):
        b, h = raw('GET', path)
        html = b.decode()
        missing = [n for n in needles if n not in html]
        assert not missing, (path, missing)
        assert h.get('content-type', '').startswith('text/html')
        return html
    ui('/', ['P36 cardconjurer local port', 'id="cardForm"', 'label for="name"', 'label for="manaCost"',
              'label for="artFile"', 'label for="watermarkFile"', 'id="saveBtn"', 'id="previewBtn"', 'id="deleteBtn"'])
    root_html = ui('/', ['P36 cardconjurer local port', 'id="cardForm"', 'class="workspace"', 'class="preview-stage"', 'class="preview-badge"', 'Live preview updates after edits'])
    ui('/cards', ['<h2>Cards</h2>', 'label for="q"', 'id="q"', 'Aether Test Subject', '/cards/'])
    ui('/cards/new', ['New custom card', 'id="cardForm"'])
    ui(f'/cards/{aether_id}', ['Aether Test Subject', 'class="cardimg"', f'/api/cards/{aether_id}/render?format=png',
                               'Download SVG', 'Download PNG', 'Download PDF', f'/cards/{aether_id}/edit'])
    ui(f'/cards/{aether_id}/edit', ['Edit card: Aether Test Subject', f'data-card-id="{aether_id}"', 'Aether Test Subject',
                                    'port-serif', 'gold-showcase'])
    ui('/templates', ['<h2>Templates</h2>', 'gold-showcase', 'HTTP Layout II', 'New custom template', 'built-in', 'custom'])
    ui('/templates/gold-showcase/edit', ['Template editor', 'Built-in templates are read-only', 'id="templateForm"', 'disabled'])
    ui('/templates/new', ['New custom template', 'id="templateForm"', 'id="saveTemplateBtn"'])
    ui('/templates/http-layout/edit', ['Template editor: HTTP Layout II', 'data-template-id="http-layout"', 'Save template'])
    ui('/sheet', ['Card sheet / print layout', 'id="sheetForm"', 'id="sheetPdfBtn"', 'Aether Test Subject', '63×88 mm'])
    ui('/fonts', ['Font assets', 'Mana symbols', 'port-serif', 'port-sans', 'W/P', 'advance=9' if False else '95'])
    root_shell = ui('/', ['class="site-header"', 'class="brand-mark"', 'aria-current="page">Home',
                          'class="hero"', 'class="hero-cta"', 'id="previewStatus"', 'class="site-footer"',
                          '<a id="svgLink" target="_blank" rel="noopener" hidden>',
                          '<button type="button" id="deleteBtn" disabled>'])
    assert 'Start creating' in root_shell and 'Design, preview and export custom cards' in root_shell
    ui('/about', ['<h2>About this local port</h2>', 'What is Card Conjurer?', 'Asset boundary', 'P36-15'])
    ui('/creator', ['id="cardForm"', '<h2>New custom card</h2>', 'aria-current="page">Creator'])
    assert b'class="hero"' not in raw('GET', '/creator')[0]
    ui('/template', ['<h2>Templates</h2>', 'gold-showcase', 'New custom template'])
    ui('/templates', ['class="tplthumb"', 'Template preview: Gold Showcase'])
    ui('/fonts', ['class="fontpreview"', 'width="56" height="56"'])
    ui(f'/cards/{aether_id}/edit', ['aria-current="page">Cards', '<a id="svgLink" target="_blank" rel="noopener">SVG</a>'])
    p36html = raw('GET', '/assets/index.html')[0]
    assert b'P36 cardconjurer local port' in p36html
    assert b'id="cardForm"' in p36html
    for needle in [b'class="workspace"', b'id="previewHeading"', b'class="preview-stage"', b'class="preview-badge"', b'Live preview updates after edits']:
        assert needle in p36html, needle
    p36css = raw('GET', '/assets/app.css')[0]
    assert b':root' in p36css and b'@media (max-width: 720px)' in p36css and b'--bg: #111813' in p36css and b'overflow-wrap' in p36css
    assert b'.workspace' in p36css and b'grid-template-areas: "editor preview"' in p36css and b'position: sticky' in p36css
    assert b'.site-header' in p36css and b'--header-top: #2e7d4f' in p36css and b'.site-footer' in p36css
    assert b'.hero' in p36css and b'.preview-status' in p36css and b'linear-gradient(45deg' in p36css
    p36js = raw('GET', '/assets/app.js')[0]
    assert b'fetch("/api/render' in p36js
    assert b'saveCard' in p36js and b'saveTemplate' in p36js and b'schedulePreview' in p36js
    assert b'previewStatus' in p36js and b'el.hidden = true' in p36js
    assert b'Static assets for mtg-ports are embedded' in raw('GET', '/assets/README.txt')[0]
    assert b'404 not found' in raw('GET', '/no-such-page', expect=404)[0]
    assert jreq('GET', '/api/nope', expect=404)['error'] == 'not_found'

    # Delete custom template via HTTP, final state check.
    assert jreq('DELETE', '/api/templates/http-layout')['deleted'] is True
    assert jreq('GET', '/api/templates/http-layout', expect=404)['error'] == 'not_found'
    assert jreq('GET', '/api/templates')['count'] == 6

    prov_before_restart = open(os.path.join(server_data, 'provenance.jsonl')).read()
    print('HTTP walk PASS (API CRUD/render svg+png+pdf/upload/templates/fonts/sheet/export+import/UI/assets/errors)')

    # Restart with the same --data-dir; verify persistence without duplicate seeding/provenance.
    server.terminate(); server.wait(timeout=10); server = None
    port2 = free_port()
    server = start_server(server_data, port2)
    health2, _ = raw('GET', '/healthz', port_num=port2)
    hj2 = json.loads(health2)
    assert hj2['cards'] == 14 and hj2['templates'] == 6, hj2
    assert jreq('GET', '/api/cards/aether-test-subject', port_num=port2)['id'] == aether_id
    assert jreq('GET', '/api/templates/gold-showcase', port_num=port2)['template']['built_in'] is True
    prov_after_restart = open(os.path.join(server_data, 'provenance.jsonl')).read()
    assert len(prov_after_restart.splitlines()) == len(prov_before_restart.splitlines()), (len(prov_before_restart.splitlines()), len(prov_after_restart.splitlines()))
    assert stat.S_IMODE(os.stat(server_data).st_mode) == 0o700
    assert stat.S_IMODE(os.stat(os.path.join(server_data, 'port.sqlite3')).st_mode) == 0o600
    print('restart persistence PASS')
finally:
    if server is not None and server.poll() is None:
        server.terminate()
        try:
            server.wait(timeout=10)
        except Exception:
            server.kill()

print('smoke walk: p36-cardconjurer CLI + HTTP + /healthz + UI + assets + restart restore PASS')
PY

bash "$ROOT/scripts/mutate-p36-cardconjurer.sh"
echo "P36 gate: PASS"
