#!/usr/bin/env bash
# P37 gate — clean-room combined mana + mtg-font + react-mana suite port.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
FIXTURE_SHA="befd3f89ea614b7dc215135399981992b4842387944014d57a642b657f123c88"

echo "== parity matrix =="
python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P37-mana-suite.csv')
rows = list(csv.DictReader(p.open(newline='')))
required = ['id', 'upstream', 'surface', 'behavior', 'test', 'status', 'evidence']
if not rows:
    sys.exit('empty parity file')
if list(rows[0].keys()) != required:
    sys.exit(f'bad columns: {list(rows[0].keys())}')
allowed = {'pass', 'blocked', 'out-of-scope'}
for r in rows:
    for k in required:
        if not (r.get(k) or '').strip():
            sys.exit(f'empty {k} in {r.get("id")}')
    if r['status'] not in allowed:
        sys.exit(f'bad status in {r["id"]}: {r["status"]}')
    if r['status'] == 'pass' and ('todo' in r['test'].lower() or 'todo' in r['evidence'].lower()):
        sys.exit(f'todo marker in pass row {r["id"]}')
ids = [r['id'] for r in rows]
expected = ([f'P37A-{i:02d}' for i in range(1, 9)]
            + [f'P37B-{i:02d}' for i in range(1, 9)]
            + [f'P37C-{i:02d}' for i in range(1, 10)])
if ids != expected:
    sys.exit(f'expected 25 combined inventory rows P37A-01..08/P37B-01..08/P37C-01..09, got {ids}')
if len(ids) != len(set(ids)):
    sys.exit('duplicate parity ids')
must = {}
for r in rows:
    if r['id'] in {'P37A-01', 'P37A-07', 'P37A-08', 'P37B-05', 'P37B-08'}:
        must[r['id']] = 'out-of-scope'
    elif r['id'] in {'P37B-01', 'P37B-06'}:
        must[r['id']] = 'out-of-scope'
    else:
        must[r['id']] = 'pass'
for rid, status in must.items():
    got = next(r['status'] for r in rows if r['id'] == rid)
    if got != status:
        sys.exit(f'{rid} expected status {status}, got {got}')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out={sum(r["status"]=="out-of-scope" for r in rows)}')
for r in rows:
    if r['status'] != 'pass':
        print(f'  {r["status"]}: {r["id"]} -> {r["evidence"][:150]}')
PY

echo "== fixture hashes =="
sha256sum \
  crates/port-p37-mana-suite/fixtures/symbols.json \
  crates/port-p37-mana-suite/migrations/0001_init.sql \
  crates/port-p37-mana-suite/assets/glyphs/mana/w.svg \
  crates/port-p37-mana-suite/assets/glyphs/mtg-font/tap.svg
python3 - <<'PY'
import hashlib
raw = open('crates/port-p37-mana-suite/fixtures/symbols.json', 'rb').read()
got = hashlib.sha256(raw).hexdigest()
want = 'befd3f89ea614b7dc215135399981992b4842387944014d57a642b657f123c88'
if got != want:
    raise SystemExit(f'fixture sha256 changed: {got} != {want}')
print('fixture symbols.json sha256 matches pinned metadata hash')
PY

echo "== unit tests =="
cargo test -p port-p37-mana-suite --quiet

echo "== release build =="
cargo build --release -p port-p37-mana-suite
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p37-mana-suite"
test -x "$BIN"

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p37-smoke.XXXXXX")"
SERVER_PID=""
cleanup() {
  rm -rf "$SMOKE_DIR"
  if [ -n "$SERVER_PID" ]; then kill "$SERVER_PID" 2>/dev/null || true; wait "$SERVER_PID" 2>/dev/null || true; fi
}
trap cleanup EXIT

ASSET_DIR="$ROOT/crates/port-p37-mana-suite/assets"

echo "== CLI smoke (actual release binary) =="
"$BIN" --version | grep -q '^port-p37-mana-suite '
DATA="$SMOKE_DIR/data"

"$BIN" --headless --data-dir "$DATA" status > "$SMOKE_DIR/status0.json"
"$BIN" --headless --data-dir "$DATA" symbols --source mana --limit 5 > "$SMOKE_DIR/symbols5.json"
"$BIN" --headless --data-dir "$DATA" symbols --source mana --search AMASS > "$SMOKE_DIR/amass.json"
"$BIN" --headless --data-dir "$DATA" symbol w > "$SMOKE_DIR/symbol-w.json"
"$BIN" --headless --data-dir "$DATA" symbol tap --source mtg-font > "$SMOKE_DIR/symbol-tap.json"
"$BIN" --headless --data-dir "$DATA" categories > "$SMOKE_DIR/categories.json"
"$BIN" --headless --data-dir "$DATA" react > "$SMOKE_DIR/react.json"
"$BIN" --headless --data-dir "$DATA" css --source mana > "$SMOKE_DIR/mana.css"
"$BIN" --headless --data-dir "$DATA" css --source mtg-font > "$SMOKE_DIR/mtg-font.css"
"$BIN" --headless --data-dir "$DATA" svg --source mana w > "$SMOKE_DIR/mana-w.svg"
"$BIN" --headless --data-dir "$DATA" svg --source mana ability-amass > "$SMOKE_DIR/ability-amass.svg"
"$BIN" --headless --data-dir "$DATA" svg --source mtg-font w > "$SMOKE_DIR/mtg-font-w.svg"
"$BIN" --headless --data-dir "$DATA" render --symbol w --size 2x --cost --fixed > "$SMOKE_DIR/render.html"
"$BIN" --headless --data-dir "$DATA" render --symbol g --size 2x --cost --shadow --half --fixed --class-name custom > "$SMOKE_DIR/render-custom.html"
"$BIN" --headless --data-dir "$DATA" render --symbol INVALID > "$SMOKE_DIR/render-invalid.html"
"$BIN" --headless --data-dir "$DATA" parse-cost '{W}{U}' > "$SMOKE_DIR/parse-cost.json"
"$BIN" --headless --data-dir "$DATA" parse-cost '{W/U/P}' > "$SMOKE_DIR/parse-cost-hybrid.json"
"$BIN" --headless --data-dir "$DATA" render-cost '{W}{U}' > "$SMOKE_DIR/render-cost.html"
"$BIN" --headless --data-dir "$DATA" export "$SMOKE_DIR/export.json" > "$SMOKE_DIR/export-summary.json"
"$BIN" --headless --data-dir "$DATA" import "$SMOKE_DIR/export.json" --version smoke-import > "$SMOKE_DIR/import-summary.json"
"$BIN" --headless --data-dir "$DATA" snapshots > "$SMOKE_DIR/snapshots2.json"
"$BIN" --headless --data-dir "$DATA" provenance > "$SMOKE_DIR/provenance2.json"

python3 - "$SMOKE_DIR" "$ASSET_DIR" <<'PY'
import hashlib, json, os, sys
smoke, assets = sys.argv[1:3]
j = lambda name: json.load(open(os.path.join(smoke, name)))
status = j('status0.json')
assert status['port'] == 'p37-mana-suite'
assert status['runtime'] == 'rust-single-binary' and status['node_required'] is False
assert status['mana_symbols'] == 560 and status['mtg_font_symbols'] == 50
assert status['react_symbols'] == 108 and status['symbols_total'] == 610
assert status['snapshots'] == 1 and status['routes'] == 22
assert len(status['sources']) == 3 and len(status['fixture_hashes']) == 2
assert status['fixture_hashes'][0]['sha256'] == 'befd3f89ea614b7dc215135399981992b4842387944014d57a642b657f123c88'

s5 = j('symbols5.json')
assert s5['total'] == 560 and s5['count'] == 5 and len(s5['symbols']) == 5
amass = j('amass.json')
assert amass['total'] == 3 and all('amass' in r['class'] for r in amass['symbols'])
w = j('symbol-w.json')
assert w['label'] == 'White' and w['content'] == '\\e600' and w['css_class'] == 'ms-w'
assert w['css_selector'] == '.ms-w::before' and w['svg_url'] == '/svg/mana/w.svg'
tap = j('symbol-tap.json')
assert tap['css_class'] == 'mi-tap' and tap['content'] == '\\e008' and tap['label'] == 'Tap'
assert j('categories.json')['count'] > 10
react = j('react.json')
assert react['count'] == 108 and react['icons']['w'] == 'White'
assert react['icons']['loyalty-start'] == 'Loyalty Start'
assert react['categories']['Basic Mana']['u'] == 'Blue'
assert react['sizes'] == ['2x', '3x', '4x', '5x', '6x']

css = open(os.path.join(smoke, 'mana.css')).read()
assert css.count('::before { content:') == 560
assert '.ms-w::before { content: "\\e600"; }' in css
assert '.ms-ability-toxic::before { content: "\\e9bf"; }' in css
assert '.ms-cost.ms-shadow {' in css and '.ms-half {' in css and '.ms-split {' in css
assert '.ms-loyalty-up.ms-loyalty-3::after { content: "+3"; }' in css
mtg = open(os.path.join(smoke, 'mtg-font.css')).read()
assert mtg.count(':before { content:') == 50
assert '.mi-w:before { content: "\\e000"; }' in mtg
assert '.mi-mana, .mi-mana-w' in mtg and '.mi-split {' in mtg and '.mi-shadow {' in mtg
assert '.mi-rotate-90 {' in mtg

assert open(os.path.join(smoke, 'mana-w.svg'), 'rb').read() == open(os.path.join(assets, 'glyphs/mana/w.svg'), 'rb').read()
amass_svg = open(os.path.join(smoke, 'ability-amass.svg')).read()
assert amass_svg.startswith('<svg ') and 'data-origin="clean-room-p37"' in amass_svg
assert 'data-symbol="ability-amass"' in amass_svg
assert open(os.path.join(smoke, 'mtg-font-w.svg'), 'rb').read() == open(os.path.join(assets, 'glyphs/mtg-font/w.svg'), 'rb').read()

render = open(os.path.join(smoke, 'render.html')).read()
assert render == '<i title="White" alt="White" class="ms ms-w ms-2x ms-cost ms-fw" aria-hidden="true"></i>', render
custom = open(os.path.join(smoke, 'render-custom.html')).read()
assert custom == '<i title="Green" alt="Green" class="custom ms ms-g ms-2x ms-cost ms-shadow ms-half ms-fw" aria-hidden="true"></i>', custom
invalid = open(os.path.join(smoke, 'render-invalid.html')).read()
assert invalid == '<i class="ms" aria-hidden="true"></i>', invalid

pc = j('parse-cost.json')
assert pc['count'] == 2 and [t['class'] for t in pc['tokens']] == ['w', 'u']
assert pc['tokens'][0]['raw'] == '{W}' and pc['tokens'][0]['label'] == 'White'
pch = j('parse-cost-hybrid.json')
assert pch['tokens'][0]['class'] == 'wup'
rc = open(os.path.join(smoke, 'render-cost.html')).read()
assert rc == '<i title="White" alt="White" class="ms ms-w ms-cost" aria-hidden="true"></i><i title="Blue" alt="Blue" class="ms ms-u ms-cost" aria-hidden="true"></i>', rc

exp = j('export.json')
assert exp['schema'] == 'port-p37-mana-suite.export.v1'
assert exp['counts'] == {'mana_symbols': 560, 'mtg_font_symbols': 50, 'react_symbols': 108}
assert exp['active_snapshot']['raw_json'] == open('crates/port-p37-mana-suite/fixtures/symbols.json').read()
imp = j('import-summary.json')
assert imp['imported'] is True and imp['kind'] == 'export-snapshot' and imp['snapshot_id'] == 2
assert imp['mana_symbols'] == 560 and imp['mtg_font_symbols'] == 50 and imp['react_symbols'] == 108
assert imp['sha256'] == 'befd3f89ea614b7dc215135399981992b4842387944014d57a642b657f123c88'
snaps = j('snapshots2.json')
assert snaps['count'] == 2 and snaps['active_id'] == 2
assert snaps['snapshots'][0]['active'] is False and snaps['snapshots'][1]['active'] is True
prov = j('provenance2.json')
assert prov['count'] == 2
assert prov['entries'][0]['source'] == 'embedded:fixtures/symbols.json'
assert prov['entries'][1]['source'] == f'file:{smoke}/export.json'
assert prov['entries'][1]['sha256'] == 'befd3f89ea614b7dc215135399981992b4842387944014d57a642b657f123c88'

assert os.stat(f'{smoke}/data').st_mode & 0o777 == 0o700
assert os.stat(f'{smoke}/data/port.sqlite3').st_mode & 0o777 == 0o600
assert os.stat(f'{smoke}/data/provenance.jsonl').st_mode & 0o777 == 0o600
print('CLI smoke PASS (catalog, metadata, CSS, SVG, render, cost, export/import, provenance, perms)')
PY

# Negative CLI checks.
if "$BIN" --headless --data-dir "$DATA" symbol nope > "$SMOKE_DIR/neg.out" 2> "$SMOKE_DIR/neg.err"; then
  echo "expected symbol nope to fail" >&2; exit 1
fi
grep -q 'symbol_not_found' "$SMOKE_DIR/neg.err"
if "$BIN" --headless --data-dir "$DATA" parse-cost '{FOO}' > "$SMOKE_DIR/neg2.out" 2> "$SMOKE_DIR/neg2.err"; then
  echo "expected parse-cost {FOO} to fail" >&2; exit 1
fi
grep -q 'bad_query' "$SMOKE_DIR/neg2.err"
if "$BIN" --headless --data-dir "$DATA" svg --source mana nope > "$SMOKE_DIR/neg3.out" 2> "$SMOKE_DIR/neg3.err"; then
  echo "expected svg nope to fail" >&2; exit 1
fi
grep -q 'symbol_not_found' "$SMOKE_DIR/neg3.err"
echo "CLI negative checks PASS"

echo "== HTTP smoke (actual release binary) =="
free_port() {
python3 - <<'PY'
import socket
s = socket.socket(); s.bind(('127.0.0.1', 0)); print(s.getsockname()[1]); s.close()
PY
}
SERVER_DATA="$SMOKE_DIR/server-data"
PORT="$(free_port)"
"$BIN" --data-dir "$SERVER_DATA" serve --addr "127.0.0.1:$PORT" > "$SMOKE_DIR/server.log" 2>&1 &
SERVER_PID=$!

python3 - "$PORT" "$SMOKE_DIR" "$ASSET_DIR" "$FIXTURE_SHA" <<'PY'
import json, os, sys, time, urllib.error, urllib.parse, urllib.request
port, smoke, assets, fixture_sha = sys.argv[1:5]
base = f"http://127.0.0.1:{port}"
def raw(path, method="GET", body=None):
    req = urllib.request.Request(base + path, data=body, method=method)
    with urllib.request.urlopen(req, timeout=8) as r:
        return r.status, r.read(), dict(r.headers)
def jreq(path, method="GET", body=None):
    status, data, _ = raw(path, method, body)
    assert status == 200, (path, status, data[:300])
    return json.loads(data)
def err_req(path, want_status, want_error, method="GET", body=None):
    try:
        raw(path, method, body)
    except urllib.error.HTTPError as e:
        data = e.read()
        assert e.code == want_status, (path, e.code, data[:300])
        doc = json.loads(data)
        assert doc['error'] == want_error, doc
        assert doc['code'] == want_status and doc['detail'], doc
        return doc
    raise AssertionError(f'{path} unexpectedly succeeded')
def q(params):
    return urllib.parse.urlencode(params)
def ctype(headers):
    return (headers.get("Content-Type") or headers.get("content-type") or "").lower()

for _ in range(150):
    try:
        raw("/healthz")
        break
    except Exception:
        time.sleep(0.1)
else:
    raise SystemExit("server did not start: " + open(f"{smoke}/server.log").read())

health = jreq("/healthz")
assert health['status'] == 'ok' and health['port'] == 'p37-mana-suite'
assert health['runtime'] == 'rust-single-binary' and health['version']
assert health['mana_symbols'] == 560 and health['mtg_font_symbols'] == 50 and health['react_symbols'] == 108
assert health['snapshots'] == 1 and health['routes'] == 22
assert health['ui_assets'] >= 25 and health['shared_ui_assets'] >= 1
assert health['fixture_hashes'][0]['sha256'] == fixture_sha

status = jreq("/api/status")
assert status['mana_symbols'] == 560 and status['mtg_font_symbols'] == 50 and status['react_symbols'] == 108
assert status['node_required'] is False and status['snapshots'] == 1
assert len(status['sources']) == 3

s5 = jreq("/api/symbols?" + q({'source': 'mana', 'limit': 5}))
assert s5['total'] == 560 and s5['count'] == 5 and len(s5['symbols']) == 5
amass = jreq("/api/symbols?" + q({'source': 'mana', 'search': 'AMASS'}))
assert amass['total'] == 3 and all('amass' in r['class'] for r in amass['symbols'])
catsym = jreq("/api/symbols?" + q({'source': 'mana', 'category': 'Card Types'}))
assert catsym['total'] >= 10
err_req("/api/symbols?" + q({'source': 'bogus'}), 400, 'bad_query')
err_req("/api/symbols?" + q({'limit': 'nope'}), 400, 'bad_query')

w = jreq("/api/symbols/mana/w")
assert w['label'] == 'White' and w['content'] == '\\e600' and w['css_class'] == 'ms-w'
assert w['svg_url'] == '/svg/mana/w.svg'
assert jreq("/api/symbols/w")['label'] == 'White'
tap = jreq("/api/symbols/mtg-font/tap")
assert tap['css_class'] == 'mi-tap' and tap['content'] == '\\e008'
err_req("/api/symbols/mana/nope", 404, 'symbol_not_found')
err_req("/api/symbols/bogus/w", 400, 'bad_query')
assert jreq("/api/categories")['count'] > 10

react = jreq("/api/react")
assert react['count'] == 108 and react['icons']['w'] == 'White'
assert react['icons']['loyalty-start'] == 'Loyalty Start'
assert react['categories']['Hybrid Mana']['wu'] == 'White/Blue'
assert react['sizes'] == ['2x', '3x', '4x', '5x', '6x']

mana_css_bytes = open(f"{smoke}/mana.css", "rb").read()
mtg_css_bytes = open(f"{smoke}/mtg-font.css", "rb").read()
for path in ("/api/css/mana.css", "/static/mana.css"):
    st, data, headers = raw(path + "?smoke=css")
    assert st == 200 and data == mana_css_bytes, path
    assert ctype(headers).startswith('text/css'), headers
for path in ("/api/css/mtg-font.css", "/static/mtg-font.css"):
    st, data, headers = raw(path + "?smoke=css")
    assert st == 200 and data == mtg_css_bytes, path
    assert ctype(headers).startswith('text/css'), headers

render = raw("/api/render?" + q({'symbol': 'w', 'size': '2x', 'cost': '1', 'fixed': '1'}))[1].decode()
assert render == '<i title="White" alt="White" class="ms ms-w ms-2x ms-cost ms-fw" aria-hidden="true"></i>', render
shadow = raw("/api/render?" + q({'symbol': 'g', 'shadow': '1'}))[1].decode()
assert shadow == '<i title="Green" alt="Green" class="ms ms-g ms-cost ms-shadow" aria-hidden="true"></i>', shadow
half = raw("/api/render?" + q({'symbol': 'r', 'half': '1'}))[1].decode()
assert half == '<i title="Red" alt="Red" class="ms ms-r ms-cost ms-half" aria-hidden="true"></i>', half
loy = raw("/api/render?" + q({'symbol': 'loyalty-up', 'loyalty': '3'}))[1].decode()
assert loy == '<i title="Loyalty Up" alt="Loyalty Up" class="ms ms-loyalty-up ms-loyalty-3" aria-hidden="true"></i>', loy
loy25 = raw("/api/render?" + q({'symbol': 'loyalty-up', 'loyalty': '25'}))[1].decode()
assert loy25 == '<i title="Loyalty Up" alt="Loyalty Up" class="ms ms-loyalty-up" aria-hidden="true"></i>', loy25
invalid = raw("/api/render?" + q({'symbol': 'INVALID SYMBOL', 'size': '1x'}))[1].decode()
assert invalid == '<i class="ms" aria-hidden="true"></i>', invalid
custom = raw("/api/render?" + q({'symbol': 'w', 'className': 'custom'}))[1].decode()
assert custom == '<i title="White" alt="White" class="custom ms ms-w" aria-hidden="true"></i>', custom

cost = raw("/api/cost?" + q({'cost': '{W}{U}'}))[1].decode()
assert cost == open(f"{smoke}/render-cost.html").read(), cost
assert cost.count('ms-cost') == 2
assert raw("/api/cost?" + q({'cost': '{W/P}'}))[1].decode().count('ms-wp ms-cost') == 1
pc = jreq("/api/parse-cost?" + q({'cost': '{W}{U}'}))
assert pc['count'] == 2 and [t['class'] for t in pc['tokens']] == ['w', 'u']
pch = jreq("/api/parse-cost?" + q({'cost': '{W/U/P}'}))
assert pch['tokens'][0]['class'] == 'wup'
err_req("/api/cost?" + q({'cost': '{FOO}'}), 400, 'bad_query')
err_req("/api/cost", 400, 'bad_query')
err_req("/api/parse-cost?" + q({'cost': '{W'}), 400, 'bad_query')

st, svg, headers = raw("/svg/mana/w.svg")
assert st == 200 and ctype(headers).startswith('image/svg+xml'), headers
assert svg == open(f"{assets}/glyphs/mana/w.svg", "rb").read()
assert raw("/svg/mana/w.svg")[1] == open(f"{smoke}/mana-w.svg", "rb").read()
st, svg, headers = raw("/svg/mtg-font/w.svg")
assert svg == open(f"{assets}/glyphs/mtg-font/w.svg", "rb").read()
svg_amass = raw("/svg/ability-amass.svg")[1].decode()
assert svg_amass.startswith('<svg ') and 'data-origin="clean-room-p37"' in svg_amass
assert 'data-symbol="ability-amass"' in svg_amass
err_req("/svg/mana/nope.svg", 404, 'symbol_not_found')
err_req("/svg/bogus/w.svg", 404, 'symbol_not_found')

st, html, headers = raw("/")
assert st == 200 and ctype(headers).startswith('text/html'), headers
assert b'<html' in html and b'Mana Suite' in html and b'/static/app.js' in html
about = raw("/about")[1]
assert about == html
app_js = raw("/static/app.js")[1].decode()
assert 'loadSymbols' in app_js and 'cost-preview' in app_js
element_js = raw("/static/mana-element.js")[1].decode()
assert "customElements.define('mana-symbol'" in element_js or 'customElements.define("mana-symbol"' in element_js
assert 'loyalty' in element_js and 'ms-cost' in element_js
style = raw("/static/style.css")[1].decode()
assert '.panel' in style and '.sym-card' in style
# UI parity surfaces: parity CSS links, glyph-painting override, four views,
# full catalog, attributes examples and cheatsheet table.
html_text = html.decode()
for needle in ['</html>', '/static/mana.css', '/static/mtg-font.css',
               'id="view-home"', 'id="view-icons"', 'id="view-attributes"',
               'id="view-cheatsheet"', 'href="#icons"', 'href="#attributes"',
               'href="#cheatsheet"', 'id="cheat-body"', 'Skip to main content',
               'class="example"', 'aria-label="Primary"']:
    assert needle in html_text, f'index.html missing {needle}'
for needle in ['installGlyphCss', 'background-image', 'renderCatalog',
               'renderCheatsheet', 'setView', 'limit: "1000"', 'mi-',
               'history.replaceState']:
    assert needle in app_js, f'app.js missing {needle}'
for needle in ['.cat-heading', '.example', '.topbar', '.hero', '.cheatsheet']:
    assert needle in style, f'style.css missing {needle}'
print("UI surface smoke PASS (mana/mtg-font CSS links, SVG glyph override, 4 views, full catalog, attributes, cheatsheet)")
st, glyph_static, headers = raw("/static/glyphs/mana/w.svg")
assert glyph_static == open(f"{assets}/glyphs/mana/w.svg", "rb").read()
assert raw("/assets/README.txt")[0] == 200
err_req("/static/nope.txt", 404, 'not_found')
err_req("/nope", 404, 'not_found')

prov = jreq("/api/provenance")
assert prov['count'] == 1 and prov['entries'][0]['source'] == 'embedded:fixtures/symbols.json'
exp = jreq("/api/export")
assert exp['schema'] == 'port-p37-mana-suite.export.v1'
assert exp['counts'] == {'mana_symbols': 560, 'mtg_font_symbols': 50, 'react_symbols': 108}
imp = jreq("/api/import", method="POST", body=json.dumps(exp).encode())
assert imp['imported'] is True and imp['kind'] == 'export-snapshot' and imp['snapshot_id'] == 2
assert imp['mana_symbols'] == 560 and imp['mtg_font_symbols'] == 50 and imp['react_symbols'] == 108
snaps = jreq("/api/snapshots")
assert snaps['count'] == 2 and snaps['active_id'] == 2
assert jreq("/api/snapshots/2")['active'] is True
assert jreq("/api/snapshots/1")['active'] is False
prov2 = jreq("/api/provenance")
assert prov2['count'] == 2 and prov2['entries'][1]['source'] == 'http:import'
err_req("/api/import", 400, 'bad_catalog', method="POST", body=b"{not json")
err_req("/api/import", 400, 'bad_catalog', method="POST", body=b"")
assert jreq("/api/symbols/mana/w")['label'] == 'White'
assert raw("/api/css/mana.css")[1] == mana_css_bytes
print("HTTP smoke PASS (health, catalog, metadata, CSS, SVG, render, cost, UI/assets, errors, import/export, provenance)")

assert os.stat(f"{smoke}/server-data").st_mode & 0o777 == 0o700
assert os.stat(f"{smoke}/server-data/port.sqlite3").st_mode & 0o777 == 0o600
assert os.stat(f"{smoke}/server-data/provenance.jsonl").st_mode & 0o777 == 0o600
print("server data-dir perms PASS")
PY

kill "$SERVER_PID" 2>/dev/null || true
wait "$SERVER_PID" 2>/dev/null || true
SERVER_PID=""

PORT2="$(free_port)"
"$BIN" --data-dir "$SERVER_DATA" serve --addr "127.0.0.1:$PORT2" > "$SMOKE_DIR/server2.log" 2>&1 &
SERVER_PID=$!
python3 - "$PORT2" "$SMOKE_DIR" <<'PY'
import json, sys, time, urllib.request
port, smoke = sys.argv[1:3]
base = f"http://127.0.0.1:{port}"
for _ in range(150):
    try:
        urllib.request.urlopen(base + "/healthz", timeout=1).read()
        break
    except Exception:
        time.sleep(0.1)
else:
    raise SystemExit("server did not restart: " + open(f"{smoke}/server2.log").read())
def jget(path):
    return json.loads(urllib.request.urlopen(base + path + "?smoke=restart", timeout=5).read())
health = jget("/healthz")
assert health['mana_symbols'] == 560 and health['snapshots'] == 2, health
snaps = jget("/api/snapshots")
assert snaps['count'] == 2 and snaps['active_id'] == 2
assert jget("/api/snapshots/2")['active'] is True
assert jget("/api/symbols/mana/w")['label'] == 'White'
assert jget("/api/provenance")['count'] == 2
print("HTTP restart persistence PASS")
PY
kill "$SERVER_PID" 2>/dev/null || true
wait "$SERVER_PID" 2>/dev/null || true
SERVER_PID=""

echo "== mutation battery =="
bash "$ROOT/scripts/mutate-p37-mana-suite.sh"

echo "P37 gate: PASS"
