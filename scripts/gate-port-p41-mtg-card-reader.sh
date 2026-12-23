#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="$ROOT/target"

python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P41-mtg-card-reader.csv')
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
expected = [f'P41a-{i:02d}' for i in range(1, 10)] + [f'P41b-{i:02d}' for i in range(1, 9)]
got = [r['id'] for r in rows]
if got != expected:
    sys.exit(f'expected ids {expected}, got {got}')
if len(rows) != 17:
    sys.exit(f'expected 17 P41 inventory rows (9 P41a + 8 P41b), got {len(rows)}')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out={sum(r["status"]=="out-of-scope" for r in rows)}')
PY

echo "fixture hashes:"
sha256sum crates/port-p41-mtg-card-reader/fixtures/cards.json \
  crates/port-p41-mtg-card-reader/fixtures/sets.json \
  crates/port-p41-mtg-card-reader/fixtures/images/*.png \
  crates/port-p41-mtg-card-reader/assets/*

cargo test -p port-p41-mtg-card-reader --quiet
cargo build --release -p port-p41-mtg-card-reader
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p41-mtg-card-reader"
test -x "$BIN"

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p41-smoke.XXXXXX")"
cleanup() { rm -rf "$SMOKE_DIR"; }
trap cleanup EXIT

python3 - "$BIN" "$SMOKE_DIR" <<'PY'
import base64, json, os, shutil, socket, stat, struct, subprocess, sys, time, urllib.error, urllib.parse, urllib.request, zlib

bin_path, smoke = sys.argv[1], sys.argv[2]
root = os.getcwd()
crate = os.path.join(root, 'crates', 'port-p41-mtg-card-reader')
fix_dir = os.path.join(crate, 'fixtures')
img_dir = os.path.join(fix_dir, 'images')
alpha_path = os.path.join(img_dir, 'fixture_alpha.png')
beta_path = os.path.join(img_dir, 'fixture_beta.png')
gamma_path = os.path.join(img_dir, 'fixture_gamma.png')
delta_path = os.path.join(img_dir, 'fixture_delta.png')
and_images = {
    'fixture_alpha.png': open(alpha_path, 'rb').read(),
    'fixture_beta.png': open(beta_path, 'rb').read(),
    'fixture_gamma.png': open(gamma_path, 'rb').read(),
    'fixture_delta.png': open(delta_path, 'rb').read(),
}
alpha_bytes = and_images['fixture_alpha.png']
beta_bytes = and_images['fixture_beta.png']

def data_uri(name, mime='image/png'):
    return 'data:%s;base64,%s' % (mime, base64.b64encode(and_images[name]).decode())

blank_pgm = b'P5\n32 40\n255\n' + bytes([128]) * (32 * 40)
blank_pgm_path = os.path.join(smoke, 'blank.pgm')
open(blank_pgm_path, 'wb').write(blank_pgm)
blank_uri = 'data:image/x-portable-graymap;base64,' + base64.b64encode(blank_pgm).decode()

data = os.path.join(smoke, 'data')
checks = 0

def ok(cond, msg):
    global checks
    if not cond:
        raise AssertionError(msg)
    checks += 1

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

# --- Version + CLI walk ----------------------------------------------------
ver = subprocess.run([bin_path, '--version'], capture_output=True, text=True)
ok(ver.returncode == 0 and ver.stdout.strip() == 'port-p41-mtg-card-reader 0.1.0', f'bad version: {ver.stdout!r}')

status = cli('status')
ok(status['port'] == 'p41-mtg-card-reader', 'status port')
ok(status['cards'] == 4 and status['sets'] == 2 and status['scans'] == 0, f'status counts: {status}')
ok(status['source_policy']['python_runtime'] is False, 'python runtime policy')
ok(status['source_policy']['opencv_runtime'] is False, 'opencv runtime policy')
ok(status['source_policy']['node_runtime'] is False, 'node runtime policy')
ok(status['source_policy']['scraping'] is False and status['source_policy']['network'] is False, 'no scraping/network')
ok(len(status['fixtures']) == 6, 'fixture hashes count')
ok(any(f['name'] == 'fixtures/images/fixture_alpha.png' and f['sha256'] == '4ccd4e96342f6bd02e310be6f61ad83eb891e94e19894061195eca926ea514f2' for f in status['fixtures']), 'fixture alpha hash')
prov_path = os.path.join(data, 'provenance.jsonl')
prov_lines = open(prov_path).read().strip().splitlines()
ok(len(prov_lines) == 6, f'seed provenance lines {len(prov_lines)}')
ok(stat.S_IMODE(os.stat(data).st_mode) == 0o700, 'data dir 0700')
ok(stat.S_IMODE(os.stat(os.path.join(data, 'port.sqlite3')).st_mode) == 0o600, 'sqlite 0600')
ok(stat.S_IMODE(os.stat(prov_path).st_mode) == 0o600, 'provenance 0600')

sets = cli('sets')
ok(sets['count'] == 2 and sets['sets'][0]['code'] == 'fix' and sets['sets'][0]['name'] == 'Clean-Room Fixture Set', f'sets: {sets}')
set_fix = cli('set', 'fix')
ok(set_fix['set']['name'] == 'Clean-Room Fixture Set' and set_fix['total'] == 3, f'set fix: {set_fix}')
cards_q = cli('cards', '--q', 'alpha')
ok(cards_q['total'] == 1 and cards_q['cards'][0]['name'] == 'Fixture Alpha', f'card q: {cards_q}')
cards_set = cli('cards', '--set', 'tst')
ok(cards_set['total'] == 1 and cards_set['cards'][0]['name'] == 'Fixture Delta', 'cards set tst')
card1 = cli('card', 'fix:001')
ok(card1['name'] == 'Fixture Alpha' and card1['collector_number'] == '001' and card1['has_image'] is True and card1['keypoints'] >= 20, f'card detail {card1}')
missing = cli('card', 'nope', expect=1)
ok('not_found' in missing.stderr, f'cli missing card stderr {missing.stderr!r}')

scan_alpha = cli('scan', alpha_path)
ok(scan_alpha['status'] == 'recognized' and scan_alpha['card']['name'] == 'Fixture Alpha', f'scan alpha {scan_alpha}')
ok(scan_alpha['card']['set_code'] == 'fix' and scan_alpha['card']['collector_number'] == '001', 'scan alpha fields')
ok(scan_alpha['confidence'] > 0.5 and scan_alpha['match_count'] >= 8, 'scan alpha confidence')
ok(scan_alpha['bbox'] == {'x': 6, 'y': 6, 'width': 84, 'height': 116}, f"scan bbox {scan_alpha['bbox']}")
ok(scan_alpha['image_sha256'] == '4ccd4e96342f6bd02e310be6f61ad83eb891e94e19894061195eca926ea514f2', 'scan image sha')
ok(scan_alpha['mode'] == 'image' and scan_alpha['scan_id'] >= 1, 'scan id/mode')

scan_delta = cli('scan', delta_path, '--set', 'tst')
ok(scan_delta['status'] == 'recognized' and scan_delta['card']['name'] == 'Fixture Delta', 'scan delta tst')
scan_wrong = cli('scan', delta_path, '--set', 'fix')
ok(scan_wrong['status'] == 'refused' and scan_wrong['card'] is None, f'wrong set refusal {scan_wrong}')
ok(scan_wrong['reason'] == 'low_confidence' and scan_wrong['candidates'][0]['name'] == 'Fixture Gamma' and all(c['set_code'] == 'fix' for c in scan_wrong['candidates']), f'wrong set reason {scan_wrong}')
scan_blank = cli('scan', blank_pgm_path)
ok(scan_blank['status'] == 'refused' and scan_blank['reason'] == 'no_keypoints' and scan_blank['confidence'] == 0.0 and scan_blank['card'] is None, f'blank scan {scan_blank}')
scan_high = cli('scan', alpha_path, '--min-matches', '999', '--threshold', '0.9')
ok(scan_high['status'] == 'refused' and scan_high['reason'] == 'low_confidence' and scan_high['candidates'][0]['name'] == 'Fixture Alpha', 'high threshold refusal')
ocr_ok = cli('ocr', 'Fixture Alpha 001 fix')
ok(ocr_ok['status'] == 'recognized' and ocr_ok['mode'] == 'ocr_fixture' and ocr_ok['card']['name'] == 'Fixture Alpha', f'ocr {ocr_ok}')
ocr_bad = cli('ocr', 'nothing relevant here')
ok(ocr_bad['status'] == 'refused' and ocr_bad['reason'] == 'no_match', 'ocr refusal')

batch = cli('batch', img_dir)
ok(batch['count'] == 4 and batch['recognized'] == 4 and batch['refused'] == 0, f'batch {batch}')
ok([r['card']['name'] for r in batch['results']] == ['Fixture Alpha', 'Fixture Beta', 'Fixture Delta', 'Fixture Gamma'], 'batch order')
scans = cli('scans', '--limit', '5', '--status', 'recognized')
ok(scans['count'] <= 5 and scans['total'] >= 6 and all(s['status'] == 'recognized' for s in scans['scans']), f'scans list {scans}')
first_scan = scan_alpha['scan_id']
show = cli('scan-show', str(first_scan))
ok(show['id'] == first_scan and show['recognized_name'] == 'Fixture Alpha' and show['has_image'] is True, 'scan-show')
missing_scan = cli('scan-show', '99999', expect=1)
ok('not_found' in missing_scan.stderr, 'scan-show missing')

# Collection workflow parity (add 1/4/10, remove 1/4/10/all, sideboard divider, export).
a = cli('collection-add', 'fixture alpha', '--count', '4')
ok(a['quantity'] == 4 and a['board'] == 'main', f'collection add alpha {a}')
a = cli('collection-add', 'fix:001', '--count', '1')
ok(a['quantity'] == 5 and a['decklist_text'] == '5 Fixture Alpha', f'collection add second {a}')
s = cli('collection-add', 'fix:002', '--count', '2', '--board', 'sideboard')
ok(s['quantity'] == 2 and s['board'] == 'sideboard', 'collection sideboard add')
summary = cli('collection')
ok(summary['count'] == 2 and summary['total_copies'] == 7 and summary['main_copies'] == 5 and summary['sideboard_copies'] == 2, f'collection summary {summary}')
ok(summary['decklist_text'] == '5 Fixture Alpha\n\nSideboard:\n2 Fixture Beta', f"decklist text {summary['decklist_text']!r}")
txt_out = os.path.join(smoke, 'decklist.txt')
exp = cli('collection-export', '--format', 'txt', '--out', txt_out)
ok(exp['exported'] is True and open(txt_out).read() == '5 Fixture Alpha\n\nSideboard:\n2 Fixture Beta', f'collection txt export {exp}')
r1 = cli('collection-remove', 'fix:001', '--count', '4')
ok(r1['quantity'] == 1 and r1['removed'] == 4, 'collection remove 4')
r2 = cli('collection-remove', 'fix:001', '--all')
ok(r2['quantity'] == 0 and r2['removed_all'] is True, 'collection remove all')
r3 = cli('collection-remove', 'fix:002', '--count', '10', '--board', 'sideboard')
ok(r3['quantity'] == 0, 'collection remove over quantity')
cli('collection-add', 'fix:003', '--count', '3')
g = cli('collection')
ok(g['decklist_text'] == '3 Fixture Gamma', f'gamma decklist {g}')
clr = cli('collection-clear')
ok(clr['cleared_copies'] == 3 and clr['total_copies'] == 0, 'collection clear')

# Import / export (global and subcommand).
import_payload = {
    'sets': {'usr': 'User Set'},
    'cards': [{
        'name': 'Imported One', 'set_code': 'usr', 'set_name': 'User Set',
        'collector_number': '7', 'sfid': 'usr-7',
        'ocr_tokens': ['imported one', 'usr', '7'],
    }],
}
import_path = os.path.join(smoke, 'import.json')
open(import_path, 'w').write(json.dumps(import_payload))
imp = cli('--import', import_path)
ok(imp['imported'] == 1 and imp['total'] == 1, f'global import {imp}')
ok(cli('cards')['total'] == 5, 'cards after global import')
imp2 = cli('import', import_path, '--source', 'cli:import:test')
ok(imp2['imported'] == 0 and imp2['updated'] == 1, f'idempotent import {imp2}')
ok(cli('cards')['total'] == 5, 'cards not duplicated after reimport')
prov_after_import = len(open(prov_path).read().strip().splitlines())
ok(prov_after_import == 8, f'provenance lines after imports {prov_after_import}')
global_export = os.path.join(smoke, 'global_export.json')
gex = cli('--export', global_export)
ok(gex['exported'] is True and os.path.exists(global_export), f'global export {gex}')
export_path = os.path.join(smoke, 'export.json')
ex = cli('export', '--out', export_path)
ok(ex['exported'] is True and ex['cards'] == 5, f'export cli {ex}')
export_doc = json.load(open(export_path))
ok(export_doc['port'] == 'p41-mtg-card-reader' and len(export_doc['cards']) == 5 and len(export_doc['fixture_hashes']) == 6, 'export doc shape')
ok(any(c['sfid'] == 'usr-7' for c in export_doc['cards']), 'export contains imported card')

# --- HTTP server walk ------------------------------------------------------
def free_port():
    s = socket.socket()
    s.bind(('127.0.0.1', 0))
    p = s.getsockname()[1]
    s.close()
    return p

def start_server(port):
    proc = subprocess.Popen(
        [bin_path, '--data-dir', data, 'serve', '--addr', f'127.0.0.1:{port}'],
        stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
    )
    base = f'http://127.0.0.1:{port}'
    deadline = time.time() + 15
    last_err = None
    while time.time() < deadline:
        if proc.poll() is not None:
            out, err = proc.communicate()
            raise SystemExit(f'server exited early rc={proc.returncode}: {out} {err}')
        try:
            with urllib.request.urlopen(base + '/healthz', timeout=1) as r:
                if r.status == 200:
                    return proc, base
        except Exception as e:
            last_err = e
            time.sleep(0.1)
    proc.kill()
    raise SystemExit(f'server did not become ready: {last_err}')

def stop_server(proc):
    if proc.poll() is None:
        proc.terminate()
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()

def request(base, method, path, body=None, headers=None):
    hdrs = dict(headers or {})
    data = body
    if isinstance(body, dict):
        data = json.dumps(body).encode()
        hdrs.setdefault('Content-Type', 'application/json')
    elif isinstance(body, str):
        data = body.encode()
    req = urllib.request.Request(base + path, data=data, method=method, headers=hdrs)
    try:
        with urllib.request.urlopen(req, timeout=10) as r:
            return r.status, {k.lower(): v for k, v in r.headers.items()}, r.read()
    except urllib.error.HTTPError as e:
        return e.code, {k.lower(): v for k, v in e.headers.items()}, e.read()

def jreq(base, method, path, body=None, headers=None):
    st, h, raw = request(base, method, path, body, headers)
    return st, h, json.loads(raw.decode()) if raw else None

def post_form(base, path, fields):
    body = urllib.parse.urlencode(fields)
    return request(base, 'POST', path, body, {'Content-Type': 'application/x-www-form-urlencoded'})

def post_multipart(base, path, fields, boundary='----p41smoke'):
    chunks = []
    for k, v in fields.items():
        chunks.append(f'--{boundary}\r\nContent-Disposition: form-data; name="{k}"\r\n\r\n{v}\r\n')
    chunks.append(f'--{boundary}--\r\n')
    body = ''.join(chunks).encode()
    return request(base, 'POST', path, body, {'Content-Type': f'multipart/form-data; boundary={boundary}'})

port = free_port()
proc = None
try:
    proc, base = start_server(port)
    st, _, hz = jreq(base, 'GET', '/healthz')
    ok(st == 200 and hz['status'] == 'ok' and hz['port'] == 'p41-mtg-card-reader' and hz['runtime'] == 'rust-single-binary', f'healthz {hz}')
    ok(hz['cards'] == 5 and hz['sets'] == 3 and hz['scans'] >= 7 and hz['ui_assets'] >= 4 and hz['ocr_model'] == 'absent-fixture-tokens-only', f'healthz counts {hz}')

    st, _, status_api = jreq(base, 'GET', '/api/status')
    ok(st == 200 and status_api['cards'] == 5 and status_api['sets'] == 3, 'api status')
    ok(status_api['source_policy']['python_runtime'] is False and status_api['source_policy']['network'] is False, 'api source policy')

    st, _, sets_api = jreq(base, 'GET', '/api/sets')
    ok(st == 200 and sets_api['count'] == 3 and [s['code'] for s in sets_api['sets']] == ['fix', 'tst', 'usr'], f'api sets {sets_api}')
    st, _, set_api = jreq(base, 'GET', '/api/sets/fix')
    ok(st == 200 and set_api['set']['code'] == 'fix' and set_api['total'] == 3, 'api set detail')
    st, _, err = jreq(base, 'GET', '/api/sets/nope')
    ok(st == 404 and err['error'] == 'not_found', f'api set missing {err}')

    st, _, cards_api = jreq(base, 'GET', '/api/cards?q=Fixture')
    ok(st == 200 and cards_api['total'] == 4 and cards_api['count'] == 4, f'api cards q {cards_api}')
    st, _, cards_set = jreq(base, 'GET', '/api/cards?set=tst')
    ok(st == 200 and cards_set['total'] == 1 and cards_set['cards'][0]['name'] == 'Fixture Delta', 'api cards set')
    st, _, err = jreq(base, 'GET', '/api/cards?limit=abc')
    ok(st == 400 and err['error'] == 'bad_query', f'api cards bad limit {err}')
    st, _, err = jreq(base, 'GET', '/api/cards?limit=0')
    ok(st == 400 and err['error'] == 'bad_query', 'api cards limit zero')
    st, _, err = jreq(base, 'GET', '/api/cards?offset=-1')
    ok(st == 400 and err['error'] == 'bad_query', 'api cards negative offset')
    st, _, card_api = jreq(base, 'GET', '/api/cards/fix:001')
    ok(st == 200 and card_api['name'] == 'Fixture Alpha' and card_api['image_url'] == '/api/cards/1/image', f'api card {card_api}')
    st, _, err = jreq(base, 'GET', '/api/cards/nope')
    ok(st == 404 and err['error'] == 'not_found', 'api card missing')
    st, h, img_raw = request(base, 'GET', '/api/cards/1/image')
    ok(st == 200 and img_raw == alpha_bytes and h.get('content-type') == 'image/png', 'api card image bytes')

    # Collection API.
    st, _, col = jreq(base, 'POST', '/api/collection/add', {'card': 'p41-fixture-alpha-0001', 'quantity': 4})
    ok(st == 200 and col['quantity'] == 4 and col['decklist_text'] == '4 Fixture Alpha', f'api collection add {col}')
    st, _, col = jreq(base, 'POST', '/api/collection/add', {'card': 'fix:002', 'quantity': 2, 'board': 'sideboard'})
    ok(st == 200 and col['board'] == 'sideboard' and col['quantity'] == 2, 'api collection sideboard add')
    st, _, csum = jreq(base, 'GET', '/api/collection')
    ok(st == 200 and csum['total_copies'] == 6 and csum['main_copies'] == 4 and csum['sideboard_copies'] == 2, f'api collection summary {csum}')
    st, _, col = jreq(base, 'POST', '/api/collection/remove', {'card': 'fix:002', 'quantity': 1, 'board': 'sideboard'})
    ok(st == 200 and col['quantity'] == 1, 'api collection remove 1')
    st, _, col = jreq(base, 'POST', '/api/collection/remove', {'set_code': 'fix', 'collector_number': '002', 'board': 'sideboard', 'all': True})
    ok(st == 200 and col['quantity'] == 0 and col['removed_all'] is True, 'api collection remove all by set+number')
    st, _, err = jreq(base, 'POST', '/api/collection/remove', {'card': 'fix:002', 'board': 'sideboard'})
    ok(st == 404 and err['error'] == 'not_found', 'api collection remove missing')
    st, _, err = jreq(base, 'POST', '/api/collection/add', {'quantity': 1})
    ok(st == 400 and err['error'] == 'bad_request', f'api collection add no selector {err}')
    st, _, err = jreq(base, 'POST', '/api/collection/add', {'card': 'fix:001', 'quantity': 0})
    ok(st == 400 and err['error'] == 'bad_query', 'api collection add bad qty')
    st, _, cexp = jreq(base, 'GET', '/api/collection/export?format=txt')
    ok(st == 200 and cexp['format'] == 'txt' and cexp['text'] == '4 Fixture Alpha', f'api collection export txt {cexp}')
    st, _, err = jreq(base, 'GET', '/api/collection/export?format=xml')
    ok(st == 400 and err['error'] == 'bad_query', 'api collection export bad format')
    st, _, clr = jreq(base, 'POST', '/api/collection/clear', {})
    ok(st == 200 and clr['total_copies'] == 0, 'api collection clear')
    st, _, _ = jreq(base, 'POST', '/api/collection/add', {'card': 'fix:003', 'quantity': 2})
    ok(st == 200, 'api collection add gamma for UI')

    # Identify JSON API + history/result/preview.
    st, _, ident = jreq(base, 'POST', '/api/identify', {
        'image': data_uri('fixture_alpha.png'), 'setcode': 'fix', 'filename': 'http-alpha.png',
    })
    ok(st == 200 and ident['status'] == 'recognized' and ident['card']['name'] == 'Fixture Alpha', f'api identify {ident}')
    ok(ident['confidence'] == 1.0 and ident['match_count'] == 48 and ident['mode'] == 'image', 'api identify confidence/mode')
    ok(ident['bbox'] == {'x': 6, 'y': 6, 'width': 84, 'height': 116}, 'api identify bbox')
    http_scan_id = ident['scan_id']
    st, _, detail = jreq(base, 'GET', f'/api/scans/{http_scan_id}')
    ok(st == 200 and detail['status'] == 'recognized' and detail['filename'] == 'http-alpha.png' and detail['has_image'] is True, f'api scan detail {detail}')
    st, h, scan_img = request(base, 'GET', f'/api/scans/{http_scan_id}/image')
    ok(st == 200 and scan_img == alpha_bytes and h.get('content-type') == 'image/png', 'api scan image bytes')
    st, _, slist = jreq(base, 'GET', '/api/scans?limit=5&status=recognized')
    ok(st == 200 and slist['count'] <= 5 and slist['total'] >= 8 and all(s['status'] == 'recognized' for s in slist['scans']), f'api scans {slist["total"]}')
    st, _, err = jreq(base, 'GET', '/api/scans?status=bogus')
    ok(st == 400 and err['error'] == 'bad_query', 'api scans bad status')
    st, _, err = jreq(base, 'GET', '/api/scans?limit=abc')
    ok(st == 400 and err['error'] == 'bad_query', 'api scans bad limit')

    st, _, blank_res = jreq(base, 'POST', '/api/identify', {'image': blank_uri})
    ok(st == 200 and blank_res['status'] == 'refused' and blank_res['reason'] == 'no_keypoints' and blank_res['confidence'] == 0.0 and blank_res['card'] is None, f'api identify blank {blank_res}')
    blank_scan_id = blank_res['scan_id']
    st, _, sdetail = jreq(base, 'GET', f'/api/scans/{blank_scan_id}')
    ok(sdetail['image_mime'] == 'image/x-portable-graymap' and sdetail['has_image'] is True, 'blank scan stores PGM image')
    st, _, err = jreq(base, 'POST', '/api/identify', {'image': 'data:image/png;base64,AAAA'})
    ok(st == 400 and err['error'] == 'bad_request', f'api identify invalid image {err}')
    st, _, ocr_api = jreq(base, 'POST', '/api/identify', {'ocr_text': 'Fixture Delta 001 tst'})
    ok(st == 200 and ocr_api['status'] == 'recognized' and ocr_api['mode'] == 'ocr_fixture' and ocr_api['card']['name'] == 'Fixture Delta', f'api identify ocr {ocr_api}')
    st, _, ocr_scan = jreq(base, 'GET', f"/api/scans/{ocr_api['scan_id']}")
    ok(ocr_scan['has_image'] is False, 'ocr scan has no image')
    st, _, hi = jreq(base, 'POST', '/api/identify', {'image': data_uri('fixture_alpha.png'), 'min_matches': 999})
    ok(st == 200 and hi['status'] == 'refused' and hi['reason'] == 'low_confidence' and hi['candidates'][0]['name'] == 'Fixture Alpha', f'api high threshold {hi}')
    st, _, batch = jreq(base, 'POST', '/api/identify/batch', {
        'setcode': 'fix',
        'images': [data_uri('fixture_alpha.png'), {'image': data_uri('fixture_beta.png'), 'filename': 'b.png'}],
    })
    ok(st == 200 and batch['count'] == 2 and batch['recognized'] == 2 and batch['refused'] == 0 and batch['errors'] == 0, f'api batch {batch}')
    ok([r['card']['name'] for r in batch['results']] == ['Fixture Alpha', 'Fixture Beta'], 'api batch order')

    # Upstream-compatible /identify_card form route.
    st, h, raw = post_form(base, '/identify_card', {'image': data_uri('fixture_alpha.png'), 'setcode': 'fix'})
    ok(st == 200 and raw.decode() == 'p41-fixture-alpha-0001' and h.get('content-type', '').startswith('text/plain'), f'identify_card form {st} {raw!r}')
    st, h, raw = post_multipart(base, '/identify_card', {'image': data_uri('fixture_beta.png'), 'setcode': 'fix'})
    ok(st == 200 and raw.decode() == 'p41-fixture-beta-0002', f'identify_card multipart {st} {raw!r}')
    st, _, raw = post_form(base, '/identify_card', {'image': 'data:image/png;base64,AAAA', 'setcode': 'fix'})
    ok(st == 400 and raw.decode() == 'Failed to parse data into valid image.', f'identify_card bad image {st} {raw!r}')
    st, _, raw = post_form(base, '/identify_card', {'setcode': 'fix'})
    ok(st == 400 and raw.decode() == 'Failed to parse data into valid image.', 'identify_card missing image')
    st, _, raw = post_form(base, '/identify_card', {'image': blank_uri, 'setcode': 'fix'})
    ok(st == 404 and raw.decode() == 'No card match found.', f'identify_card refusal {st} {raw!r}')
    st, _, raw = post_form(base, '/identify_card', {'image': data_uri('fixture_delta.png'), 'setcode': 'fix'})
    ok(st == 404 and raw.decode() == 'No card match found.', 'identify_card wrong set refusal')

    # Import/export/provenance APIs.
    st, _, imp = jreq(base, 'POST', '/api/import?source=http:test', {
        'cards': [{'name': 'Imported Two', 'set_code': 'usr', 'set_name': 'User Set', 'collector_number': '8', 'sfid': 'usr-8'}],
    })
    ok(st == 200 and imp['imported'] == 1 and imp['total'] == 1, f'api import {imp}')
    st, _, imp2 = jreq(base, 'POST', '/api/import?source=http:test2', {
        'cards': [{'name': 'Imported Two', 'set_code': 'usr', 'set_name': 'User Set', 'collector_number': '8', 'sfid': 'usr-8'}],
    })
    ok(st == 200 and imp2['imported'] == 0 and imp2['updated'] == 1, f'api reimport {imp2}')
    st, _, err = jreq(base, 'POST', '/api/import', '{"not json')
    ok(st == 400 and err['error'] == 'bad_request', f'api import invalid {err}')
    st, _, exp_api = jreq(base, 'GET', '/api/export')
    ok(st == 200 and exp_api['port'] == 'p41-mtg-card-reader' and len(exp_api['cards']) == 6 and len(exp_api['fixture_hashes']) == 6, 'api export shape')
    ok(any(c['sfid'] == 'usr-8' for c in exp_api['cards']), 'api export imported two')
    st, _, prov = jreq(base, 'GET', '/api/provenance')
    ok(st == 200 and prov['count'] >= 10 and any(e['source'] == 'http:test' for e in prov['entries']), f'api provenance {prov["count"]}')

    # UI pages + embedded static assets.
    st, h, raw = request(base, 'GET', '/')
    html = raw.decode()
    ok(st == 200 and h.get('content-type', '').startswith('text/html'), 'ui root status')
    for needle in ['cameraSelect', 'webcamFeed', 'imageFile', 'cropX', 'cropY', 'cropW', 'cropH',
                   'captureCropButton', 'setcode', 'identifyButton', 'add1', 'add4', 'add10',
                   'rem1', 'rem4', 'rem10', 'remall', 'sideboardButton', 'saveButton',
                   'clearButton', 'cardList', 'cardImage', 'cardback.svg',
                   'Clean-Room Fixture Set (fix)', 'Second Fixture Archive (tst)', 'User Set (usr)',
                   'Identify', 'Start Sideboard', 'Save to File', 'Clear All',
                   'id="infoModal"', 'role="dialog"', 'aria-modal="true"', 'id="infoButton"',
                   'open-modal', 'Information', 'Instructions', 'Tools', 'Please Select a Set',
                   'id="notification"', 'id="testNotification"', 'class="crop-grid"',
                   'class="brand-sub"', 'Save to File &#128190;', 'Clear All &#128163;']:
        ok(needle in html, f'ui html missing {needle}')
    ok('All sets</option>' not in html, 'old All sets placeholder still rendered')
    st, h, js = request(base, 'GET', '/assets/app.js')
    js_text = js.decode()
    ok(st == 200 and h.get('content-type', '').startswith('application/javascript'), 'app.js content type')
    for needle in ['getUserMedia', 'enumerateDevices', 'canvas', 'cropCanvas', 'captureAndCropDataUrl',
                   'toDataURL', 'FormData', '/identify_card', 'FileReader', 'saveDecklist',
                   '/api/collection/add', '/api/collection/remove', 'showModal', 'close-modal',
                   'testNotification', 'closeNotification', 'No camera detected', 'cardback.svg']:
        ok(needle in js_text, f'app.js missing {needle}')
    st, _, js2 = request(base, 'GET', '/static/app.js')
    ok(st == 200 and js2 == js, '/static app.js equals /assets app.js')
    st, _, css = request(base, 'GET', '/assets/app.css')
    for needle in [b'.webcam_feed', b'.card-overlay', b'.table-wrap', b'pre:empty', b'.crop-grid',
                   b'button:focus-visible']:
        ok(needle in css, f'app.css missing {needle!r}')
    st, h, svg = request(base, 'GET', '/assets/cardback.svg')
    ok(st == 200 and h.get('content-type') == 'image/svg+xml' and b'<svg' in svg, 'cardback svg')
    st, _, idx_asset = request(base, 'GET', '/assets/index.html')
    ok(st == 200 and b'P41 MTG Card Reader' in idx_asset, 'assets index.html')
    st, _, err = jreq(base, 'GET', '/static/missing-file')
    ok(st == 404 and err['error'] == 'not_found', 'static missing asset')

    st, _, sets_json = jreq(base, 'GET', '/static/sets.json')
    ok(st == 200 and sets_json == {'fix': 'Clean-Room Fixture Set', 'tst': 'Second Fixture Archive', 'usr': 'User Set'}, f'static sets.json {sets_json}')
    st, _, card_data = jreq(base, 'GET', '/static/cardData.json')
    ok(st == 200 and sorted(card_data.keys()) == ['fix', 'tst', 'usr'], 'static cardData sets')
    ok(card_data['fix']['setCode'] == 'fix' and card_data['fix']['name'] == 'Clean-Room Fixture Set', 'static cardData shape')
    ok(card_data['fix']['mtgCards']['p41-fixture-alpha-0001']['name'] == 'Fixture Alpha', 'static cardData card')

    st, _, hist_raw = request(base, 'GET', '/history')
    hist = hist_raw.decode()
    ok(st == 200 and 'Scan history' in hist and 'Fixture Alpha' in hist and '/scan/' in hist and 'class="table-wrap"' in hist, 'history page')
    st, _, col_raw = request(base, 'GET', '/collection')
    col_html = col_raw.decode()
    ok(st == 200 and 'Collection / deck list' in col_html and 'Fixture Gamma' in col_html and '2 Fixture Gamma' in col_html and 'class="table-wrap"' in col_html, 'collection page')
    st, _, result_raw = request(base, 'GET', f'/scan/{http_scan_id}')
    result_html = result_raw.decode()
    ok(st == 200 and 'scanPreview' in result_html and 'cardOverlay' in result_html and 'class="table-wrap"' in result_html, 'result preview/overlay')
    for needle in ['data-x="6"', 'data-y="6"', 'data-width="84"', 'data-height="116"', 'Fixture Alpha', 'Confidence', f'/api/scans/{http_scan_id}/image']:
        ok(needle in result_html, f'result page missing {needle}')
    st, _, blank_html_raw = request(base, 'GET', f'/scan/{blank_scan_id}')
    blank_html = blank_html_raw.decode()
    ok(st == 200 and 'No match' in blank_html and 'no_keypoints' in blank_html, 'refused result page')
    st, _, err = jreq(base, 'GET', '/scan/99999')
    ok(st == 404 and err['error'] == 'not_found', 'missing scan page')
    st, _, err = jreq(base, 'GET', '/api/does-not-exist')
    ok(st == 404 and err['error'] == 'not_found', 'api fallback 404 json')
    st, _, page404 = request(base, 'GET', '/no-such-page')
    ok(st == 404 and b'404 not found' in page404, 'ui fallback 404 html')

    # Restart persistence + no duplicate provenance.
    pre_restart_scan_count = jreq(base, 'GET', '/api/status')[2]['scans']
    pre_restart_prov = len(open(prov_path).read().strip().splitlines())
    stop_server(proc)
    proc = None
    port2 = free_port()
    proc, base2 = start_server(port2)
    st, _, hz2 = jreq(base2, 'GET', '/healthz')
    ok(st == 200 and hz2['cards'] == 6 and hz2['sets'] == 3, f'restarted healthz {hz2}')
    st, _, status2 = jreq(base2, 'GET', '/api/status')
    ok(status2['scans'] == pre_restart_scan_count and status2['cards'] == 6, 'restart preserves scans/cards')
    st, _, detail2 = jreq(base2, 'GET', f'/api/scans/{http_scan_id}')
    ok(st == 200 and detail2['recognized_name'] == 'Fixture Alpha', 'restart preserves scan detail')
    st, _, col2 = jreq(base2, 'GET', '/api/collection')
    ok(st == 200 and col2['total_copies'] == 2, 'restart preserves collection')
    post_restart_prov = len(open(prov_path).read().strip().splitlines())
    ok(post_restart_prov == pre_restart_prov, f'provenance not duplicated on restart {post_restart_prov} vs {pre_restart_prov}')
    ok(stat.S_IMODE(os.stat(data).st_mode) == 0o700 and stat.S_IMODE(os.stat(os.path.join(data, 'port.sqlite3')).st_mode) == 0o600, 'permissions after restart')
finally:
    if proc is not None:
        stop_server(proc)

print(f'smoke: {checks} checks passed; CLI + HTTP + UI + restart OK')
PY

bash scripts/mutate-p41-mtg-card-reader.sh

echo "PASS"
