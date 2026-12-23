#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="$ROOT/target"
CRATE="crates/port-p40-mtg-card-detector"

python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P40-mtg-card-detector.csv')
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
    sys.exit(f'expected 10 P40 inventory rows, got {len(rows)}')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out={sum(r["status"]=="out-of-scope" for r in rows)}')
PY

echo "fixture hashes:"
sha256sum "$CRATE"/fixtures/cards/*.png \
  "$CRATE"/fixtures/scenes/*.png \
  "$CRATE"/fixtures/index_manifest.json \
  "$CRATE"/fixtures/yolo_tiny.cfg \
  "$CRATE"/assets/* \
  "$CRATE"/migrations/*.sql \
  "$CRATE"/NOTICE.md

cargo test -p port-p40-mtg-card-detector --quiet
cargo build --release -p port-p40-mtg-card-detector
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p40-mtg-card-detector"
test -x "$BIN"

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p40-smoke.XXXXXX")"
cleanup() { rm -rf "$SMOKE_DIR"; }
trap cleanup EXIT

python3 - "$BIN" "$SMOKE_DIR" <<'PY'
import hashlib, json, os, shutil, socket, stat, struct, subprocess, sys, time, urllib.error, urllib.parse, urllib.request

bin_path, smoke = sys.argv[1], sys.argv[2]
root = os.getcwd()
crate = os.path.join(root, 'crates', 'port-p40-mtg-card-detector')
fx = lambda *p: os.path.join(crate, 'fixtures', *p)
sha = lambda path: hashlib.sha256(open(path, 'rb').read()).hexdigest()

expected_hashes = {
    'cards/card_a.png': 'f4adea3e5ddf29d4b09c76557daed56957ec63f05b72ceaf43ed0c87a6002281',
    'cards/card_b.png': '6e06b0870202f2aaed48e6886e164de3b6ccb85fd035b518db93c77fbe665636',
    'cards/card_c.png': '04293ac34ff6c3703c6a5331cb02a8748134393b0c91f6099820ddae1102445d',
    'cards/card_degraded.png': 'ab67bfb49fa36cde0c736c5a8703930027be2fe4844f337bbe4a6ba5aa83ee86',
    'cards/card_unknown.png': '91864ffeee45cdb1e659897b9575780780483b514ed3f0057db1d2b119f6b3c9',
    'scenes/scene_one.png': '07ac764a942575ff7154404ce32a7730fd4948f96fe451330df9b140d07c08fc',
    'scenes/scene_two.png': 'ac5856f358083a0c01b8413a3e2869a6ca7f9d4954bd30bdb57059e3ff5f2fd6',
    'scenes/scene_degraded.png': 'fd8b0a056aefddd03fdb903edc62a80803407664911f55eb0d537944f7364fcb',
    'scenes/scene_scaled.png': 'cb18588493106aa2ed46aa234b28f506104915640dc4c5f3eace7e3590c0fa79',
    'scenes/scene_unknown.png': '5c423993f4ddedc87623f7987f7d622b157de5160863a2f534341e636335176a',
    'scenes/non_card.png': '651017543a14ee1ca4d502deabb58337f55c747672775e35b5dc7e4f4246e9ff',
    'index_manifest.json': '743599f9a66cc41000a1255b474ef8b2cbda1462d75dcf00304e9e0d0e62aebc',
    'yolo_tiny.cfg': '6af1dfe1b541fb85023a608cfaeee60905f0624f1b5f905109e24dac8a46b4ed',
}
for rel, h in expected_hashes.items():
    assert sha(fx(rel)) == h, (rel, sha(fx(rel)))

card_a = open(fx('cards/card_a.png'), 'rb').read()
scene_one = open(fx('scenes/scene_one.png'), 'rb').read()
scene_two = open(fx('scenes/scene_two.png'), 'rb').read()
scene_degraded = open(fx('scenes/scene_degraded.png'), 'rb').read()
scene_scaled = open(fx('scenes/scene_scaled.png'), 'rb').read()
scene_unknown = open(fx('scenes/scene_unknown.png'), 'rb').read()
non_card = open(fx('scenes/non_card.png'), 'rb').read()
missing_weights = 'weights/second_general/tiny_yolo_final.weights'
data = os.path.join(smoke, 'data')

def run_raw(*args, data_dir=None, expect=0):
    cmd = [bin_path, '--headless', '--data-dir', data_dir or data, *args]
    proc = subprocess.run(cmd, capture_output=True, text=True)
    if proc.returncode != expect:
        raise SystemExit(f'CLI failed {cmd}: rc={proc.returncode} stdout={proc.stdout!r} stderr={proc.stderr!r}')
    return proc

def cli(*args, expect=0, raw=False, data_dir=None):
    proc = run_raw(*args, data_dir=data_dir, expect=expect)
    if expect != 0:
        return proc
    if raw:
        return proc.stdout
    return json.loads(proc.stdout) if proc.stdout.strip() else None

# --- CLI walk (release binary, fresh --data-dir) ---
version = subprocess.run([bin_path, '--version'], capture_output=True, text=True)
assert version.returncode == 0 and version.stdout.strip() == 'port-p40-mtg-card-detector 0.1.0', version

st = cli('status')
assert st['port'] == 'p40-mtg-card-detector' and st['version'] == '0.1.0', st
assert st['runtime'] == 'rust-single-binary' and st['cards'] == 3 and st['index_entries'] == 3, st
assert len(st['fixtures']) == 13, st['fixtures']
sp = st['source_policy']
assert sp['runtime'] == 'rust-single-binary' and sp['python_runtime'] is False and sp['tensorflow_runtime'] is False
assert sp['opencv_runtime'] is False and sp['network'] is False and sp['scraping'] is False
assert sp['copied_models'] is False and sp['synthetic_fixtures'] is True, sp
assert st['dataset']['cards'] == 3 and st['dataset']['network'] is False
assert st['dataset']['scryfall_live_fetch']['available'] is False and st['dataset']['import_manifest'] is True
assert st['yolo']['available'] is False and st['yolo']['asset'] is None and st['yolo']['missing'] == missing_weights, st['yolo']
assert st['yolo_config']['net'] == {'width': 416, 'height': 416, 'channels': 3, 'batch': 1}
assert st['yolo_config']['filters'] == [16, 18] and st['yolo_config']['blocks'] == 5
assert st['limitations']['count'] == 5 and st['provenance']['file'] == 'provenance.jsonl'

idx = cli('index')
assert idx['total'] == 3 and idx['count'] == 3
assert [c['name'] for c in idx['cards']] == ['Fixture Card A', 'Fixture Card B', 'Fixture Card C']
assert cli('index', '--q', 'card b')['total'] == 1
assert cli('index', '--q', 'card b')['cards'][0]['name'] == 'Fixture Card B'
assert cli('index', '--q', 'p40')['total'] == 3
assert cli('index', '--q', 'zzz')['total'] == 0

d1 = cli('detect', fx('scenes/scene_one.png'))
assert d1['count'] == 1 and d1['detections'][0]['box'] == {'x': 40, 'y': 32, 'width': 126, 'height': 176}, d1
assert d1['detections'][0]['fill_ratio'] == 1.0 and d1['detections'][0]['detection_confidence'] == 1.0, d1
d2 = cli('detect', fx('scenes/scene_two.png'))
assert d2['count'] == 2 and d2['detections'][0]['box']['x'] == 30 and d2['detections'][1]['box']['x'] == 220
dsc = cli('detect', fx('scenes/scene_scaled.png'))
assert dsc['count'] == 1 and dsc['detections'][0]['box'] == {'x': 130, 'y': 50, 'width': 100, 'height': 140}, dsc
assert cli('detect', fx('scenes/non_card.png'))['count'] == 0

i1 = cli('identify', fx('scenes/scene_one.png'))
r1 = i1['detections'][0]['result']
assert i1['status'] == 'matched' and i1['matches'] == 1 and i1['refusals'] == 0
assert r1['card']['name'] == 'Fixture Card A' and r1['confidence'] == 1.0
assert r1['combined_distance'] == 0 and r1['dhash_distance'] == 0 and r1['ahash_distance'] == 0 and r1['color_delta'] == 0
assert i1['detections'][0]['fingerprint']['dhash'] and len(i1['detections'][0]['fingerprint']['color']) == 48
i2 = cli('identify', fx('scenes/scene_two.png'))
assert i2['status'] == 'matched' and i2['matches'] == 2
assert [x['result']['card']['name'] for x in i2['detections']] == ['Fixture Card A', 'Fixture Card B']
ideg = cli('identify', fx('scenes/scene_degraded.png'))
assert ideg['status'] == 'matched' and ideg['detections'][0]['result']['card']['name'] == 'Fixture Card C'
assert ideg['detections'][0]['result']['combined_distance'] == 18 and ideg['detections'][0]['result']['confidence'] == 0.85, ideg
isc = cli('identify', fx('scenes/scene_scaled.png'))
assert isc['status'] == 'matched' and isc['detections'][0]['result']['card']['name'] == 'Fixture Card C'
assert isc['detections'][0]['result']['combined_distance'] == 4 and isc['detections'][0]['result']['confidence'] == 0.9667, isc
iunk = cli('identify', fx('scenes/scene_unknown.png'))
assert iunk['status'] == 'refused' and iunk['detections'][0]['result']['reason'] == 'unknown_card', iunk
assert 'card' not in iunk['detections'][0]['result'] and 'confidence' not in iunk['detections'][0]['result']
inon = cli('identify', fx('scenes/non_card.png'))
assert inon['status'] == 'refused' and inon['reason'] == 'not_card' and inon['detections'] == [], inon
assert 'aspect' in inon['detail']

lim = cli('limitations')
assert lim['count'] == 5
assert [x['id'] for x in lim['limitations']] == ['obscured_cards', 'lighting_glare', 'skewed_cards', 'overlapping_cards', 'yolo_model']
assert lim['documented_in'] == 'crates/port-p40-mtg-card-detector/NOTICE.md#limitations'
yc = cli('yolo-config')
assert yc['config']['blocks'] == 5 and yc['config']['net']['width'] == 416
assert yc['config']['filters'] == [16, 18] and yc['config']['region'] == {'classes': 1, 'num': 5, 'coords': 4, 'anchors': [1.08,1.19,3.42,4.41,6.63,11.38,9.42,5.11,16.62,10.52]}
assert yc['weights']['available'] is False and yc['weights']['asset'] is None and yc['weights']['missing'] == missing_weights
proc = cli('yolo-infer', fx('scenes/scene_one.png'), expect=1)
assert 'blocked_missing_weights' in proc.stderr and missing_weights in proc.stderr, proc.stderr
ds = cli('dataset')
assert ds['cards'] == 3 and ds['network'] is False and ds['import_manifest'] is True and ds['export_manifest'] is True
assert ds['scryfall_live_fetch']['available'] is False

# transform-data: deterministic scenes + labels + detection/identify of generated PNG
tout1 = os.path.join(smoke, 'transform1')
tout2 = os.path.join(smoke, 'transform2')
t1 = cli('transform-data', '--out', tout1, '--seed', '40')
t2 = cli('transform-data', '--out', tout2, '--seed', '40')
t3 = cli('transform-data', '--out', os.path.join(smoke, 'transform3'), '--seed', '41')
assert t1['ok'] is True and t1['written'] is True and t1['images'] == 2 and t1['source_cards'] == 3
assert t1['labels']['train_cards'] == 2 and t1['labels']['test_cards'] == 1
assert t1['files'] == t2['files'] and t1['labels']['labels_sha256'] == t2['labels']['labels_sha256']
assert t1['files'] != t3['files']
file_map = {f['path']: f for f in t1['files']}
assert set(file_map) == {'images/train_001.png', 'images/test_001.png', 'labels.json', 'train.txt', 'test.txt'}, file_map
for rel, meta in file_map.items():
    b = open(os.path.join(tout1, rel), 'rb').read()
    assert len(b) == meta['bytes'] and hashlib.sha256(b).hexdigest() == meta['sha256'], rel
    assert b == open(os.path.join(tout2, rel), 'rb').read(), rel
labels = json.load(open(os.path.join(tout1, 'labels.json')))
assert labels['images'][0]['file'] == 'images/train_001.png' and labels['images'][0]['width'] == 416
lc = labels['images'][0]['cards']
assert [c['name'] for c in lc] == ['Fixture Card A', 'Fixture Card B']
assert lc[0]['bbox'] == [38, 64, 126, 176] and lc[1]['bbox'] == [230, 96, 126, 176], lc
assert labels['images'][1]['cards'][0]['name'] == 'Fixture Card C'
assert labels['images'][1]['cards'][0]['bbox'] == [134, 120, 126, 176]
assert open(os.path.join(tout1, 'train.txt')).read() == 'images/train_001.png\n'
assert open(os.path.join(tout1, 'test.txt')).read() == 'images/test_001.png\n'
gen_detect = cli('detect', os.path.join(tout1, 'images/train_001.png'))
assert gen_detect['count'] == 2 and gen_detect['detections'][0]['box']['x'] == 38 and gen_detect['detections'][1]['box']['x'] == 230
gen_ident = cli('identify', os.path.join(tout1, 'images/train_001.png'))
assert gen_ident['status'] == 'matched' and gen_ident['matches'] == 2

# card image extraction
ci_out = os.path.join(smoke, 'card1.png')
ci = cli('card-image', '1', '--out', ci_out)
assert ci['bytes'] == len(card_a) and ci['sha256'] == expected_hashes['cards/card_a.png']
assert open(ci_out, 'rb').read() == card_a

# annotated output parity (upstream-style green boxes + green name bands)
ann1_out = os.path.join(smoke, 'annotated_one.png')
ann1 = cli('identify', fx('scenes/scene_one.png'), '--out', ann1_out)
assert ann1['status'] == 'matched' and ann1['annotated']['mode'] == 'identify', ann1['annotated']
assert ann1['annotated']['width'] == 360 and ann1['annotated']['height'] == 240
assert ann1['annotated']['boxes'] == 1 and ann1['annotated']['format'] == 'png'
ann1_bytes = open(ann1_out, 'rb').read()
assert ann1_bytes[:8] == b'\x89PNG\r\n\x1a\n' and len(ann1_bytes) == ann1['annotated']['bytes']
assert ann1['annotated']['out'] == ann1_out
assert ann1['annotated']['sha256'] == hashlib.sha256(ann1_bytes).hexdigest()
assert ann1_bytes != scene_one
ann2_out = os.path.join(smoke, 'annotated_two_detect.png')
ann2 = cli('detect', fx('scenes/scene_two.png'), '--out', ann2_out)
assert ann2['count'] == 2 and ann2['annotated']['mode'] == 'detect' and ann2['annotated']['boxes'] == 2
assert ann2['annotated']['width'] == 460 and ann2['annotated']['height'] == 280
ann2_bytes = open(ann2_out, 'rb').read()
assert ann2_bytes[:8] == b'\x89PNG\r\n\x1a\n'
assert ann2['annotated']['sha256'] == hashlib.sha256(ann2_bytes).hexdigest()
ann_non_out = os.path.join(smoke, 'annotated_non_card.png')
ann_non = cli('identify', fx('scenes/non_card.png'), '--out', ann_non_out)
assert ann_non['status'] == 'refused' and ann_non['annotated']['boxes'] == 0
assert open(ann_non_out, 'rb').read()[:8] == b'\x89PNG\r\n\x1a\n'

# import/export round-trip and provenance (fresh data2)
data2 = os.path.join(smoke, 'data2')
g_imp = cli('--import', fx('index_manifest.json'), data_dir=data2)
assert g_imp['cards'] == 3 and g_imp['updated'] == 3 and g_imp['inserted'] == 0, g_imp
assert g_imp['provenance_recorded'] is True and g_imp['manifest_sha256'] == expected_hashes['index_manifest.json']
assert cli('status', data_dir=data2)['cards'] == 3
exp_stdout = cli('export', '--format', 'json', data_dir=data2)
assert exp_stdout['count'] == 3 and len(exp_stdout['cards']) == 3
assert exp_stdout['cards'][0]['name'] == 'Fixture Card A' and exp_stdout['cards'][0]['image_png_base64']
exp_file = os.path.join(smoke, 'exported.json')
exp_sum = cli('export', '--format', 'json', '--out', exp_file, data_dir=data2)
assert exp_sum['exported'] is True and exp_sum['cards'] == 3 and exp_sum['bytes'] == os.path.getsize(exp_file)
assert json.load(open(exp_file))['cards'] == exp_stdout['cards']
reimp = cli('import', exp_file, data_dir=data2)
assert reimp['updated'] == 3 and reimp['inserted'] == 0 and reimp['cards'] == 3, reimp
exp_dir = os.path.join(smoke, 'export_dir')
exd = cli('export', '--format', 'dir', '--out', exp_dir, data_dir=data2)
assert exd['exported'] is True and exd['format'] == 'dir' and exd['cards'] == 3
assert any(f['path'] == 'manifest.json' for f in exd['files'])
assert any(f['path'] == 'images/card_1.png' for f in exd['files'])
assert open(os.path.join(exp_dir, 'images', 'card_1.png'), 'rb').read() == card_a
data3 = os.path.join(smoke, 'data3')
imp_dir = cli('import', os.path.join(exp_dir, 'manifest.json'), data_dir=data3)
assert imp_dir['updated'] == 3 and imp_dir['inserted'] == 0 and imp_dir['provenance_recorded'] is True
g_exp_stdout = cli('--export', '-', data_dir=data2)
assert g_exp_stdout['count'] == 3 and g_exp_stdout['cards'] == exp_stdout['cards']
g_exp_file = os.path.join(smoke, 'global_export.json')
g_sum = cli('--export', g_exp_file, data_dir=data2)
assert g_sum['exported'] is True and g_sum['cards'] == 3 and json.load(open(g_exp_file))['count'] == 3

# user extra card (path manifest) -> insert, provenance, ambiguous duplicate match
extra_manifest = os.path.join(smoke, 'extra_manifest.json')
json.dump({'cards': [{'name': 'Imported Card A2', 'set_code': 'imp', 'collector_number': '9', 'image': fx('cards/card_a.png')}]}, open(extra_manifest, 'w'))
ex_imp = cli('import', extra_manifest, data_dir=data2)
assert ex_imp['inserted'] == 1 and ex_imp['updated'] == 0 and ex_imp['images'] == 1, ex_imp
assert cli('index', '--q', 'imported', data_dir=data2)['total'] == 1
assert cli('status', data_dir=data2)['cards'] == 4
amb = cli('identify', fx('scenes/scene_one.png'), data_dir=data2)
assert amb['status'] == 'refused' and amb['detections'][0]['result']['reason'] == 'ambiguous_match', amb
prov2 = open(os.path.join(data2, 'provenance.jsonl')).read()
assert expected_hashes['index_manifest.json'] in prov2 and 'cli:--import:' in prov2
assert 'image:Imported Card A2' in prov2 and expected_hashes['cards/card_a.png'] in prov2
assert 'cli:import:' in prov2 and 'import:cli:import' not in prov2

# error paths
bad_json_file = os.path.join(smoke, 'bad_manifest.json')
open(bad_json_file, 'w').write('{"cards": [')
proc = cli('import', bad_json_file, expect=1, data_dir=data2)
assert 'bad_request' in proc.stderr, proc.stderr
bad_b64_file = os.path.join(smoke, 'bad_b64.json')
json.dump({'cards': [{'name': 'Bad', 'image_png_base64': '!!!'}]}, open(bad_b64_file, 'w'))
proc = cli('import', bad_b64_file, expect=1, data_dir=data2)
assert 'bad_request' in proc.stderr, proc.stderr
bad_png_file = os.path.join(smoke, 'bad.png')
open(bad_png_file, 'wb').write(b'not a png at all')
proc = cli('identify', bad_png_file, expect=1)
assert 'bad_png' in proc.stderr, proc.stderr
assert cli('dataset')['cards'] == 3

# permissions + embedded fixture provenance
assert stat.S_IMODE(os.stat(data).st_mode) == 0o700
assert stat.S_IMODE(os.stat(os.path.join(data, 'port.sqlite3')).st_mode) == 0o600
prov = open(os.path.join(data, 'provenance.jsonl')).read()
lines = prov.splitlines()
assert len(lines) == 13, len(lines)
for rel, h in expected_hashes.items():
    assert h in prov, f'missing embedded provenance {rel}'
    assert f'embedded:fixtures/{rel}' in prov, f'missing fixture source {rel}'
print('CLI walk PASS (version/status/index/detect/identify/degraded/scaled/refusals/limitations/yolo/dataset/transform/card-image/import-export/provenance/errors/permissions)')

# --- HTTP walk ---
def http_raw(method, path, body=None, headers=None, base_port=None):
    url = f'http://127.0.0.1:{base_port or port}{path}'
    if isinstance(body, (bytes, bytearray)):
        data_bytes = bytes(body)
        hdr = {'Content-Type': 'image/png'}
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
    assert health['port'] == 'p40-mtg-card-detector' and health['status'] == 'ok', health
    assert health['version'] == '0.1.0' and health['runtime'] == 'rust-single-binary', health
    assert health['cards'] == 3 and health['index_entries'] == 3 and health['fixtures'] == 13, health
    assert health['yolo_weights_available'] is False and health['limitations'] == 5, health
    assert health['api'] == '/api' and health['ui_assets'] >= 4, health
    st_http = http('GET', '/api/status')
    assert st_http['source_policy']['python_runtime'] is False and st_http['source_policy']['network'] is False
    assert st_http['yolo']['missing'] == missing_weights and st_http['yolo']['asset'] is None
    assert st_http['yolo_config']['net']['width'] == 416 and st_http['yolo_config']['filters'] == [16, 18]
    assert http('GET', '/api/index')['total'] == 3
    q = urllib.parse.quote
    assert http('GET', '/api/index?q=card%20b')['total'] == 1
    assert http('GET', '/api/index?q=card%20b')['cards'][0]['name'] == 'Fixture Card B'
    assert http('GET', '/api/index/2')['name'] == 'Fixture Card B'
    assert http('GET', '/api/cards/1')['name'] == 'Fixture Card A'
    assert http('GET', '/api/index/999', expect=404)['error'] == 'not_found'
    assert http('GET', '/api/index/abc', expect=400)['error'] == 'bad_query'
    st_code, raw_img, hdr = http_raw('GET', '/api/cards/1/image')
    assert st_code == 200 and raw_img == card_a, (st_code, len(raw_img))
    assert hdr.get('Content-Type', '').startswith('image/png') and 'card-1.png' in hdr.get('Content-Disposition', '')
    assert http('GET', '/api/cards/1/image?x=1', expect=200) is not None

    # demo fixture catalog + safe static fixture lookup
    fx_cat = http('GET', '/api/fixtures')
    assert fx_cat['scene_count'] == 6 and fx_cat['card_count'] == 5, fx_cat
    assert [s['name'] for s in fx_cat['scenes']] == [
        'scene_one.png', 'scene_two.png', 'scene_degraded.png', 'scene_scaled.png',
        'scene_unknown.png', 'non_card.png']
    assert any(c['name'] == 'card_a.png' for c in fx_cat['cards'])
    assert fx_cat['scenes'][0]['url'] == '/api/fixtures/scenes/scene_one.png'
    assert fx_cat['scenes'][0]['sha256'] == expected_hashes['scenes/scene_one.png']
    fx_status, fx_scene_one, fx_hdr = http_raw('GET', '/api/fixtures/scenes/scene_one.png')
    assert fx_status == 200 and fx_scene_one == scene_one, (fx_status, len(fx_scene_one))
    assert fx_hdr.get('Content-Type', '').startswith('image/png')
    assert http('GET', '/api/fixtures/cards/card_a.png') == card_a
    assert http('GET', '/api/fixtures/index_manifest.json', expect=404)['error'] == 'not_found'
    assert http('GET', '/api/fixtures/scenes/nope.png', expect=404)['error'] == 'not_found'

    # annotated PNG endpoint mirrors the CLI --out image
    a_status, a_png, a_hdr = http_raw('POST', '/api/annotate?mode=identify', scene_one)
    assert a_status == 200 and a_hdr.get('Content-Type', '').startswith('image/png')
    assert a_png[:8] == b'\x89PNG\r\n\x1a\n' and a_png != scene_one
    assert struct.unpack('>II', a_png[16:24]) == (360, 240)
    assert len(a_png) == ann1['annotated']['bytes'], (len(a_png), ann1['annotated']['bytes'])
    a2_status, a2_png, a2_hdr = http_raw('POST', '/api/annotate?mode=detect', scene_two)
    assert a2_status == 200 and a2_hdr.get('Content-Type', '').startswith('image/png')
    assert struct.unpack('>II', a2_png[16:24]) == (460, 280)
    a_non = http('POST', '/api/annotate?mode=identify', non_card)
    assert a_non[:8] == b'\x89PNG\r\n\x1a\n' and struct.unpack('>II', a_non[16:24]) == (300, 300)
    assert http('POST', '/api/annotate?mode=bogus', scene_one, expect=400)['error'] == 'bad_query'
    assert http('POST', '/api/annotate', b'garbage', expect=400)['error'] == 'bad_png'

    hd = http('POST', '/api/detect', scene_one)
    assert hd['count'] == 1 and hd['detections'][0]['box'] == {'x': 40, 'y': 32, 'width': 126, 'height': 176}
    assert http('POST', '/api/detect', non_card)['count'] == 0
    hi1 = http('POST', '/api/identify', scene_one)
    assert hi1['status'] == 'matched' and hi1['detections'][0]['result']['card']['name'] == 'Fixture Card A'
    assert hi1['detections'][0]['result']['confidence'] == 1.0 and hi1['detections'][0]['result']['combined_distance'] == 0
    hi2 = http('POST', '/api/identify', scene_two)
    assert hi2['status'] == 'matched' and hi2['matches'] == 2
    assert [x['result']['card']['name'] for x in hi2['detections']] == ['Fixture Card A', 'Fixture Card B']
    hideg = http('POST', '/api/identify', scene_degraded)
    assert hideg['status'] == 'matched' and hideg['detections'][0]['result']['card']['name'] == 'Fixture Card C'
    assert hideg['detections'][0]['result']['combined_distance'] == 18
    hisc = http('POST', '/api/identify', scene_scaled)
    assert hisc['status'] == 'matched' and hisc['detections'][0]['result']['card']['name'] == 'Fixture Card C'
    hiunk = http('POST', '/api/identify', scene_unknown)
    assert hiunk['status'] == 'refused' and hiunk['detections'][0]['result']['reason'] == 'unknown_card'
    hinon = http('POST', '/api/identify', non_card)
    assert hinon['status'] == 'refused' and hinon['reason'] == 'not_card' and hinon['detections'] == []
    assert http('POST', '/api/identify', b'garbage', expect=400)['error'] == 'bad_png'
    assert http('POST', '/api/identify', b'', expect=400)['error'] == 'bad_png'
    assert http('POST', '/api/detect', b'nope', expect=400)['error'] == 'bad_png'

    lim_http = http('GET', '/api/limitations')
    assert lim_http['count'] == 5 and [x['id'] for x in lim_http['limitations']][0] == 'obscured_cards'
    ds_http = http('GET', '/api/dataset')
    assert ds_http['cards'] == 3 and ds_http['network'] is False and ds_http['scryfall_live_fetch']['available'] is False
    yolo_http = http('GET', '/api/yolo')
    assert yolo_http['weights']['available'] is False and yolo_http['weights']['missing'] == missing_weights
    assert yolo_http['config']['blocks'] == 5 and yolo_http['config']['filters'] == [16, 18]
    yo = http('POST', '/api/yolo/infer', scene_one, expect=501)
    assert yo['error'] == 'blocked_missing_weights' and missing_weights in yo['message'], yo

    tr = http('POST', '/api/transform?seed=40')
    assert tr['ok'] is True and tr['written'] is True and tr['images'] == 2 and tr['labels']['train_cards'] == 2
    assert tr['out_dir'].startswith(server_data + os.sep) and os.path.isdir(tr['out_dir'])
    assert os.path.exists(os.path.join(tr['out_dir'], 'images', 'train_001.png'))
    assert os.path.exists(os.path.join(tr['out_dir'], 'labels.json'))
    assert http('POST', '/api/transform?seed=abc', expect=400)['error'] == 'bad_query'

    exp_http = http('GET', '/api/export')
    assert exp_http['count'] == 3 and len(exp_http['cards']) == 3 and exp_http['cards'][0]['image_png_base64']
    assert exp_http['cards'] == exp_stdout['cards']
    imp_http = http('POST', '/api/import?source=smoke:rest', exp_http)
    assert imp_http['updated'] == 3 and imp_http['inserted'] == 0 and imp_http['provenance_recorded'] is True
    assert http('POST', '/api/import?source=smoke:bad', b'not json', expect=400)['error'] == 'bad_request'
    assert http('POST', '/api/import', {'cards': []}, expect=400)['error'] == 'bad_request'
    assert http('GET', '/api/nope', expect=404)['error'] == 'not_found'
    assert http('GET', '/api/export?x=1')['count'] == 3

    # import an extra entry over HTTP, observe ambiguity + persistence
    extra_doc = json.loads(json.dumps(exp_http))
    extra_card = dict(extra_doc['cards'][0])
    extra_card['name'] = 'HTTP Extra Card'
    extra_card['collector_number'] = '777'
    extra_doc['cards'].append(extra_card)
    imp_extra = http('POST', '/api/import?source=smoke:extra', extra_doc)
    assert imp_extra['inserted'] == 1 and imp_extra['updated'] == 3 and imp_extra['cards'] == 4, imp_extra
    assert http('GET', '/api/status')['cards'] == 4
    assert http('GET', f'/api/index?q={q("HTTP Extra")}')['total'] == 1
    amb_http = http('POST', '/api/identify', scene_one)
    assert amb_http['status'] == 'refused' and amb_http['detections'][0]['result']['reason'] == 'ambiguous_match'

    # UI + assets + 404
    ui_html = http('GET', '/').decode()
    for needle in ['P40 MTG card detector local port', '<form id="identifyForm"', 'label for="image"',
                   'label for="mode"', 'id="runBtn"', '/assets/app.js', 'Known upstream limitations',
                   'Local card index', 'No Python, OpenCV, TensorFlow', 'id="preview"', 'id="overlay"',
                   'id="downloadBtn"', 'id="samples"', 'aria-live="polite"', 'aria-label="Primary"']:
        assert needle in ui_html, f'UI missing {needle!r}'
    assert b'P40 MTG card detector local port' in http('GET', '/assets/index.html')
    assert b'<form' in http('GET', '/assets/index.html')
    p40css = http('GET', '/assets/app.css')
    assert b':root' in p40css and b'@media' in p40css and b'max-width: 720px' in p40css
    assert b'.stage' in p40css and b'.samples' in p40css and b'.hero-art' in p40css
    app_js = http('GET', '/assets/app.js')
    assert b"fetch('/api/index')" in app_js and b'fetch(`/api/${mode}`' in app_js and b'identifyForm' in app_js
    assert b"fetch('/api/fixtures')" in app_js and b"fetch('/api/limitations')" in app_js
    assert b'overlayFor' in app_js and b'downloadAnnotated' in app_js and b'renderResult' in app_js
    assert b'Static assets for mtg-ports are embedded' in http('GET', '/assets/README.txt')
    notfound = http('GET', '/no-such-page', expect=404)
    assert b'404 not found' in notfound and b'Back to card detector' in notfound
    assert http('GET', '/assets/nope.css', expect=404)['error'] == 'not_found'

    prov_http = open(os.path.join(server_data, 'provenance.jsonl')).read()
    assert 'smoke:rest' in prov_http and 'smoke:extra' in prov_http and 'HTTP Extra Card' in prov_http
    assert stat.S_IMODE(os.stat(server_data).st_mode) == 0o700
    assert stat.S_IMODE(os.stat(os.path.join(server_data, 'port.sqlite3')).st_mode) == 0o600
    print('HTTP walk PASS (healthz, status/index/card/image, detect/identify/refusals/errors, limitations/dataset/yolo, transform, export/import, ambiguity, UI/assets, 404, provenance)')

    # restart and verify persistence without duplicate seeding/provenance
    prov_lines = len(prov_http.splitlines())
    server.terminate(); server.wait(timeout=10)
    port2 = free_port()
    server = subprocess.Popen([bin_path, '--data-dir', server_data, 'serve', '--addr', f'127.0.0.1:{port2}'],
                              stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
    health2 = wait_health(port2)
    assert health2['cards'] == 4 and health2['index_entries'] == 4, health2
    assert http('GET', f'/api/index?q={q("HTTP Extra")}', base_port=port2)['total'] == 1
    sev = http('POST', '/api/identify', scene_degraded, base_port=port2)
    assert sev['status'] == 'matched' and sev['detections'][0]['result']['card']['name'] == 'Fixture Card C'
    two_after = http('POST', '/api/identify', scene_two, base_port=port2)
    assert two_after['status'] == 'partial' and two_after['matches'] == 1 and two_after['refusals'] == 1, two_after
    assert len(open(os.path.join(server_data, 'provenance.jsonl')).read().splitlines()) == prov_lines
    print('restart persistence PASS')
finally:
    if server.poll() is None:
        server.terminate()
        try:
            server.wait(timeout=10)
        except Exception:
            server.kill()

print('smoke walk: p40-mtg-card-detector CLI + HTTP + /healthz + UI + assets + restart restore PASS')
PY

bash "$ROOT/scripts/mutate-p40-mtg-card-detector.sh"
echo "P40 gate: PASS"
