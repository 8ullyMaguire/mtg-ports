#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="$ROOT/target"

python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P35-mtg-printable-labels.csv')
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
    sys.exit(f'expected 11 P35 inventory rows, got {len(rows)}')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out={sum(r["status"]=="out-of-scope" for r in rows)}')
PY

echo "fixture hashes:"
sha256sum crates/port-p35-mtg-printable-labels/fixtures/sets.json \
  crates/port-p35-mtg-printable-labels/fixtures/upstream_reference.json \
  crates/port-p35-mtg-printable-labels/fixtures/golden/* \
  crates/port-p35-mtg-printable-labels/assets/* \
  crates/port-p35-mtg-printable-labels/migrations/*.sql

cargo test -p port-p35-mtg-printable-labels --quiet
cargo build --release -p port-p35-mtg-printable-labels
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p35-mtg-printable-labels"
test -x "$BIN"

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p35-smoke.XXXXXX")"
cleanup() { rm -rf "$SMOKE_DIR"; }
trap cleanup EXIT

python3 - "$BIN" "$SMOKE_DIR" <<'PY'
import hashlib, json, math, os, re, socket, stat, struct, subprocess, sys, time, urllib.error, urllib.parse, urllib.request, zlib

bin_path, smoke = sys.argv[1], sys.argv[2]
root = os.getcwd()
crate = os.path.join(root, 'crates', 'port-p35-mtg-printable-labels')
fixture_sets = json.load(open(os.path.join(crate, 'fixtures', 'sets.json')))
all_sets = fixture_sets['sets']
set_count = len(all_sets)
assert set_count == 51, set_count
codes = {s['code'] for s in all_sets}
assert {'uma', 'grn', 'blb', 'ftv', 'tmp'} <= codes or {'uma', 'grn', 'blb'} <= codes

golden = {}
golden_sha = {}
for fmt in ['svg', 'pdf', 'png']:
    b = open(os.path.join(crate, 'fixtures', 'golden', f'uma_divider.{fmt}'), 'rb').read()
    golden[fmt] = b
    golden_sha[fmt] = hashlib.sha256(b).hexdigest()
multi_svg = open(os.path.join(crate, 'fixtures', 'golden', 'multi_card.svg'), 'rb').read()
assert golden_sha['svg'] == '438d294b40afdf24cddef8db63eae16373c6578d82a72ff3b79ec7c243b3f888'
assert golden_sha['pdf'] == 'de43fb4c3c1bcd4faba41d64519002a479ee1833ae2a241d65377f03a0ad50f3'
assert golden_sha['png'] == 'fbf0bf7119883e56da7978e183847194dc03dd6af0276d9e1ea61674676191b9'
assert hashlib.sha256(multi_svg).hexdigest() == '702efae7a343066202fcd48076092a475616271df7c85faf6b7f63fab3be77c7'
fixture_file_hashes = {
    'fixtures/sets.json': hashlib.sha256(open(os.path.join(crate, 'fixtures', 'sets.json'), 'rb').read()).hexdigest(),
    'fixtures/upstream_reference.json': hashlib.sha256(open(os.path.join(crate, 'fixtures', 'upstream_reference.json'), 'rb').read()).hexdigest(),
    'fixtures/golden/uma_divider.svg': golden_sha['svg'],
    'fixtures/golden/uma_divider.pdf': golden_sha['pdf'],
    'fixtures/golden/uma_divider.png': golden_sha['png'],
    'fixtures/golden/multi_card.svg': hashlib.sha256(multi_svg).hexdigest(),
}
data = os.path.join(smoke, 'data')

def cli_run(*args, expect=0, data_dir=None):
    cmd = [bin_path, '--headless', '--data-dir', data_dir or data, *args]
    proc = subprocess.run(cmd, capture_output=True)
    if proc.returncode != expect:
        raise SystemExit(f'CLI failed {cmd}: rc={proc.returncode} stdout={proc.stdout[:500]!r} stderr={proc.stderr[:500]!r}')
    return proc

def cli_json(*args, expect=0, data_dir=None):
    proc = cli_run(*args, expect=expect, data_dir=data_dir)
    if expect != 0:
        return proc
    return json.loads(proc.stdout.decode()) if proc.stdout.strip() else None

def decode_png(raw):
    assert raw[:8] == b'\x89PNG\r\n\x1a\n'
    pos = 8
    ihdr = None
    idat = b''
    kinds = []
    while pos < len(raw):
        ln = struct.unpack('>I', raw[pos:pos+4])[0]
        typ = raw[pos+4:pos+8]
        data = raw[pos+8:pos+8+ln]
        crc = struct.unpack('>I', raw[pos+8+ln:pos+12+ln])[0]
        assert (zlib.crc32(typ + data) & 0xffffffff) == crc, f'bad PNG crc for {typ}'
        kinds.append(typ)
        if typ == b'IHDR':
            ihdr = struct.unpack('>IIBBBBB', data)
        if typ == b'IDAT':
            idat += data
        pos += 12 + ln
    assert kinds[0] == b'IHDR' and kinds[-1] == b'IEND', kinds
    w, h, bit_depth, color_type, comp, filt, interlace = ihdr
    assert (bit_depth, color_type, comp, filt, interlace) == (8, 2, 0, 0, 0), ihdr
    decoded = zlib.decompress(idat)
    stride = 1 + w * 3
    assert len(decoded) == h * stride, (len(decoded), h * stride)
    non_white = 0
    for y in range(h):
        row = decoded[y*stride+1:(y+1)*stride]
        for x in range(0, w*3, 3):
            if row[x:x+3] != b'\xff\xff\xff':
                non_white += 1
    return w, h, non_white

# --- CLI walk (release binary, fresh --data-dir) ---
ver = subprocess.run([bin_path, '--version'], capture_output=True, text=True, check=True)
assert ver.stdout.strip() == 'port-p35-mtg-printable-labels 0.1.0', ver.stdout

st = cli_json('status')
assert st['port'] == 'p35-mtg-printable-labels' and st['version'] == '0.1.0', st
assert st['sets_count'] == set_count and st['sheets'] == 0 and st['sheet_labels'] == 0 and st['imports'] == 0, st
assert len(st['fixtures']) == 6, st['fixtures']
assert st['layouts'] == ['divider', 'card', 'sheet'] and st['variants'] == ['default', 'uncommon', 'rare']
assert st['symbol_source']['available'] is False and st['symbol_source']['asset'] is None
assert 'Keyrune' in st['symbol_source']['note'] and 'not copied' in st['symbol_source']['note']
sp = st['source_policy']
assert sp['scraping'] is False and sp['network'] is False and sp['third_party_mirror'] is False
assert sp['external_font_cdn'] is False and sp['adobe_runtime'] is False
assert sp['runtime'] == 'rust-single-binary' and 'Keyrune' in sp['blocked_inputs']
assert st['upstream']['repo'].endswith('MTG-Printable-Labels') and st['upstream']['clean_room'] is True

sets = cli_json('sets')
assert sets['total'] == set_count and sets['count'] == set_count, sets
assert sets['symbol_source']['available'] is False and sets['symbol_source']['asset'] is None
q = cli_json('sets', '--q', 'ultimate')
assert q['total'] == 1 and q['sets'][0]['code'] == 'uma' and q['sets'][0]['name'] == 'Ultimate Masters'
ftv = cli_json('sets', '--group', 'ftv')
assert ftv['total'] == 9 and all(s['group'] == 'ftv' for s in ftv['sets']), ftv
dd = cli_json('sets', '--group', 'duel_deck')
assert dd['total'] == 5, dd
pg = cli_json('sets', '--limit', '2', '--offset', '1')
assert pg['total'] == set_count and pg['count'] == 2 and pg['sets'][0]['code'] == 'sth', pg
uma = cli_json('set', 'UMA')
assert uma['set']['code'] == 'uma' and uma['set']['name'] == 'Ultimate Masters'
assert uma['set']['group'] == 'masters' and uma['set']['release_date'] == '2018-12-07'
assert uma['label'] == {
    'code_line': 'UMA', 'name_line': 'Ultimate Masters',
    'detail_line': 'Masters - 2018-12-07', 'symbol_key': 'uma', 'symbol_available': False,
}, uma['label']
assert uma['symbol_source']['available'] is False and uma['symbol_source']['asset'] is None

lay = cli_json('layout', '--set', 'uma')
assert lay['layout'] == 'divider' and lay['variant'] == 'default' and lay['accent'] == '#111111'
assert lay['page_width_pt'] == 792.0 and lay['page_height_pt'] == 612.0
assert lay['margin_pt'] == 25.2 and lay['gutter_pt'] == 8.64
assert (lay['cols'], lay['rows'], lay['per_page'], lay['pages']) == (2, 5, 10, 1)
assert abs(lay['label_width_pt'] - 366.48) < 0.01 and abs(lay['label_height_pt'] - 105.408) < 0.01
assert lay['set_count'] == 1 and lay['labels_count'] == 1
assert lay['symbol_source']['available'] is False and lay['symbol_source']['asset'] is None
assert lay['external_font_cdn'] is False
l = lay['labels'][0]
assert l['code_line'] == 'UMA' and l['name_line'] == 'Ultimate Masters'
assert l['detail_line'] == 'Masters - 2018-12-07' and l['symbol_key'] == 'uma'
assert l['symbol_available'] is False and l['page'] == 1 and l['col'] == 0 and l['row'] == 0
assert l['x_pt'] == 25.2 and l['y_pt'] == 25.2

a4 = cli_json('layout', '--set', 'uma', '--page-size', 'a4', '--orientation', 'portrait',
              '--margin', '0.5', '--gutter', '0.25', '--cols', '1', '--rows', '2',
              '--label-width', '4', '--label-height', '1', '--variant', 'rare')
assert a4['page_width_pt'] == 595.28 and a4['page_height_pt'] == 841.89
assert a4['label_width_pt'] == 288.0 and a4['label_height_pt'] == 72.0
assert a4['accent'] == '#a48f4c' and a4['labels'][0]['x_pt'] == 36.0 and a4['labels'][0]['y_pt'] == 36.0
legal = cli_json('layout', '--set', 'uma', '--page-size', 'legal')
assert legal['page_width_pt'] == 1008.0 and legal['page_height_pt'] == 612.0

ordered = cli_json('layout', '--sets', 'uma,grn')
assert ordered['labels_count'] == 2
assert ordered['labels'][0]['code_line'] == 'GRN' and ordered['labels'][1]['code_line'] == 'UMA'
assert ordered['labels'][1]['col'] == 1
assert abs(ordered['labels'][1]['x_pt'] - (25.2 + 366.48 + 8.64)) < 0.01
dedup = cli_json('layout', '--sets', 'uma,uma,grn')
assert dedup['labels_count'] == 2
all_lay = cli_json('layout', '--all')
assert all_lay['labels_count'] == set_count
assert all_lay['pages'] == math.ceil(set_count / 10) == 6
assert all_lay['labels'][0]['code_line'] == 'TMP'
small7 = ','.join([s['code'] for s in all_sets[:7]])
card7 = cli_json('layout', '--sets', small7, '--layout', 'card')
assert card7['per_page'] == 6 and card7['pages'] == 2 and card7['labels'][6]['page'] == 2

# Compact 4x15 sheet layout matching the rendered upstream PDF grid arrangement.
sh = cli_json('layout', '--set', 'uma', '--layout', 'sheet')
assert (sh['cols'], sh['rows'], sh['per_page'], sh['pages']) == (4, 15, 60, 1), sh
assert abs(sh['label_width_pt'] - 178.92) < 0.01 and abs(sh['label_height_pt'] - 29.376) < 0.01
assert sh['labels'][0]['detail_line'] == 'UMA \u2022 December 2018', sh['labels'][0]
sh_all = cli_json('layout', '--all', '--layout', 'sheet')
assert sh_all['labels_count'] == set_count and sh_all['pages'] == 1, sh_all
assert sh['accent'] == '#111111'
sh_uncommon = cli_json('layout', '--set', 'uma', '--layout', 'sheet', '--variant', 'uncommon')
sh_rare = cli_json('layout', '--set', 'uma', '--layout', 'sheet', '--variant', 'rare')
assert sh_uncommon['accent'] == '#707883' and sh_rare['accent'] == '#a48f4c'

for args, token in [
    (('layout',), 'bad_query'),
    (('layout', '--set', 'uma', '--page-size', 'tabloid'), 'bad_query'),
    (('layout', '--set', 'uma', '--orientation', 'diagonal'), 'bad_query'),
    (('layout', '--set', 'uma', '--variant', 'mythic'), 'bad_query'),
    (('layout', '--set', 'uma', '--margin', '-1'), 'bad_query'),
    (('layout', '--set', 'uma', '--cols', '0'), 'bad_query'),
    (('layout', '--set', 'uma', '--cols', 'abc'), 'bad_query'),
    (('layout', '--set', 'uma', '--label-width', '10'), 'bad_query'),
    (('layout', '--set', 'zzz'), 'not_found'),
    (('set', 'zzz'), 'not_found'),
    (('generate', '--set', 'uma', '--format', 'gif', '--out', os.path.join(smoke, 'bad.gif')), 'bad_query'),
]:
    proc = cli_run(*args, expect=1)
    assert token.encode() in proc.stderr, (args, proc.stderr[:300])

# Golden CLI generation byte-for-byte in all three formats.
for fmt in ['svg', 'pdf', 'png']:
    out = os.path.join(smoke, f'uma_divider.{fmt}')
    summary = cli_json('generate', '--set', 'uma', '--format', fmt, '--out', out)
    assert summary['format'] == fmt and summary['layout'] == 'divider' and summary['variant'] == 'default'
    assert summary['pages'] == 1 and summary['labels'] == 1 and summary['sets'] == 1
    assert summary['bytes'] == len(golden[fmt]) and summary['sha256'] == golden_sha[fmt], summary
    assert summary['symbol_available'] is False and summary['provenance_recorded'] is True
    assert open(out, 'rb').read() == golden[fmt], f'CLI golden mismatch {fmt}'

stdout_proc = cli_run('generate', '--set', 'uma', '--format', 'svg', '--out', '-')
assert stdout_proc.stdout == golden['svg'], 'stdout raw svg mismatch'

multi_out = os.path.join(smoke, 'multi_card.svg')
multi_sum = cli_json('generate', '--sets', 'uma,grn,blb,ltr,fdn,one,thb,eld',
                     '--layout', 'card', '--variant', 'uncommon', '--format', 'svg', '--out', multi_out)
assert multi_sum['pages'] == 2 and multi_sum['labels'] == 8 and multi_sum['variant'] == 'uncommon', multi_sum
assert open(multi_out, 'rb').read() == multi_svg, 'multi card SVG golden mismatch'

multi_pdf_out = os.path.join(smoke, 'multi_card.pdf')
multi_pdf_sum = cli_json('generate', '--sets', 'uma,grn,blb,ltr,fdn,one,thb,eld',
                         '--layout', 'card', '--variant', 'uncommon', '--format', 'pdf', '--out', multi_pdf_out)
assert multi_pdf_sum['pages'] == 2 and multi_pdf_sum['labels'] == 8
mpdf = open(multi_pdf_out, 'rb').read()
assert mpdf.startswith(b'%PDF-1.4') and b'/Count 2' in mpdf and b'(GRN)' in mpdf and b'(Foundations)' in mpdf
m = re.search(rb'startxref\n(\d+)\n', mpdf)
assert m and mpdf[int(m.group(1)):int(m.group(1))+4] == b'xref'

svg_text = golden['svg'].decode()
assert svg_text.startswith('<?xml version="1.0"') and 'width="792pt" height="612pt"' in svg_text
assert 'font-family="Helvetica, Arial, sans-serif"' in svg_text
assert '>UMA</text>' in svg_text and '>Ultimate Masters</text>' in svg_text
assert '<script' not in svg_text and 'https://' not in svg_text and '@import' not in svg_text
pdf_text = golden['pdf'].decode('latin-1')
assert pdf_text.startswith('%PDF-1.4') and pdf_text.endswith('%%EOF\n')
assert '/Count 1' in pdf_text and '/MediaBox [0 0 792 612]' in pdf_text and '(UMA)' in pdf_text
m = re.search(rb'startxref\n(\d+)\n', golden['pdf'])
assert m and golden['pdf'][int(m.group(1)):int(m.group(1))+4] == b'xref'
w, h, non_white = decode_png(golden['png'])
assert (w, h) == (792, 612) and non_white > 1000, (w, h, non_white)

sheets = cli_json('sheets')
assert sheets['total'] == 6 and sheets['count'] == 6, sheets
sheet1 = cli_json('sheet', '1')
assert sheet1['format'] == 'svg' and sheet1['layout'] == 'divider' and sheet1['pages'] == 1
assert sheet1['labels'] == 1 and len(sheet1['label_rows']) == 1
assert sheet1['label_rows'][0]['set_code'] == 'uma' and sheet1['label_rows'][0]['code_line'] == 'UMA'
assert sheet1['label_rows'][0]['symbol_available'] is False
assert '"layout":"divider"' in sheet1['options']
multi_detail = cli_json('sheet', str(multi_sum['id']))
assert multi_detail['format'] == 'svg' and multi_detail['pages'] == 2 and len(multi_detail['label_rows']) == 8
assert multi_detail['label_rows'][6]['page'] == 2 and multi_detail['label_rows'][0]['set_code'] == 'grn'
proc = cli_run('sheet', '9999', expect=1)
assert b'not_found' in proc.stderr

# Compact sheet artifact checks: borderless labels, 42 cut ticks, bullet detail.
sheet_svg_out = os.path.join(smoke, 'uma_sheet.svg')
sheet_svg_sum = cli_json('generate', '--set', 'uma', '--layout', 'sheet', '--variant', 'rare',
                         '--format', 'svg', '--out', sheet_svg_out)
assert sheet_svg_sum['layout'] == 'sheet' and sheet_svg_sum['variant'] == 'rare', sheet_svg_sum
sheet_svg_text = open(sheet_svg_out).read()
assert 'data-layout="sheet"' in sheet_svg_text and 'UMA \u2022 December 2018' in sheet_svg_text
assert sheet_svg_text.count('<rect ') == 2, sheet_svg_text.count('<rect ')
assert sheet_svg_text.count('stroke-width="0.75"') == 42
assert 'stroke="#a48f4c"' in sheet_svg_text and 'fill="#a48f4c"' in sheet_svg_text
sheet_pdf_out = os.path.join(smoke, 'uma_sheet.pdf')
sheet_pdf_sum = cli_json('generate', '--set', 'uma', '--layout', 'sheet', '--format', 'pdf', '--out', sheet_pdf_out)
sheet_pdf_bytes = open(sheet_pdf_out, 'rb').read()
assert sheet_pdf_bytes.startswith(b'%PDF-1.4') and b'(UMA \\225 December 2018)' in sheet_pdf_bytes
sheet_png_out = os.path.join(smoke, 'uma_sheet.png')
cli_json('generate', '--set', 'uma', '--layout', 'sheet', '--format', 'png', '--out', sheet_png_out)
w, h, non_white = decode_png(open(sheet_png_out, 'rb').read())
assert (w, h) == (792, 612) and non_white > 100, (w, h, non_white)

# Export / import round-trip (sets JSON), provenance and error handling.
export_file = os.path.join(smoke, 'sets_export.json')
exp_sum = cli_json('--export', export_file)
assert exp_sum['exported'] is True and exp_sum['format'] == 'json' and exp_sum['sets'] == set_count, exp_sum
assert exp_sum['file'] == export_file and exp_sum['bytes'] > 0 and len(exp_sum['sha256']) == 64
exported = json.load(open(export_file))
assert isinstance(exported, list) and len(exported) == set_count
data2 = os.path.join(smoke, 'data2')
imp = cli_json('import', export_file, '--source', 'smoke:cli', data_dir=data2)
assert imp['total'] == set_count and imp['imported'] == set_count
assert imp['inserted'] == 0 and imp['updated'] == set_count and imp['skipped'] == 0, imp
assert imp['provenance_recorded'] is True and imp['sets_count'] == set_count
new_file = os.path.join(smoke, 'newset.json')
open(new_file, 'w').write(json.dumps([
    {"code": "zt1", "name": "Zed Test Set (Promo)", "group": "promo", "release_date": "2026-12-22"}
]))
new_imp = cli_json('import', new_file, '--source', 'smoke:new', data_dir=data2)
assert new_imp['inserted'] == 1 and new_imp['updated'] == 0 and new_imp['imported'] == 1, new_imp
detail_new = cli_json('set', 'ZT1', data_dir=data2)
assert detail_new['set']['name'] == 'Zed Test Set (Promo)' and detail_new['label']['detail_line'] == 'Promo - 2026-12-22'
new_pdf_out = os.path.join(smoke, 'zt1.pdf')
new_pdf_sum = cli_json('generate', '--set', 'zt1', '--format', 'pdf', '--out', new_pdf_out, data_dir=data2)
assert new_pdf_sum['labels'] == 1 and b'Zed Test Set \\(Promo\\)' in open(new_pdf_out, 'rb').read()
export2 = os.path.join(smoke, 'sets_export2.json')
cli_json('--export', export2, data_dir=data2)
doc2 = json.load(open(export2))
assert len(doc2) == set_count + 1 and any(s['code'] == 'zt1' and s['name'] == 'Zed Test Set (Promo)' for s in doc2)
g_imp = cli_json('--import', new_file, data_dir=data2)
assert g_imp['inserted'] == 0 and g_imp['updated'] == 1 and g_imp['provenance_recorded'] is True, g_imp
bad_file = os.path.join(smoke, 'bad.json')
open(bad_file, 'w').write('{"foo": 1}')
proc = cli_run('import', bad_file, expect=1)
assert b'bad_request' in proc.stderr, proc.stderr
bad_set = os.path.join(smoke, 'badset.json')
open(bad_set, 'w').write('[{"code":"x","name":"Bad"}]')
proc = cli_run('import', bad_set, expect=1)
assert b'bad_request' in proc.stderr, proc.stderr

# Permissions + provenance.
assert stat.S_IMODE(os.stat(data).st_mode) == 0o700
assert stat.S_IMODE(os.stat(os.path.join(data, 'port.sqlite3')).st_mode) == 0o600
assert stat.S_IMODE(os.stat(os.path.join(data, 'provenance.jsonl')).st_mode) == 0o600
prov = open(os.path.join(data, 'provenance.jsonl')).read()
for name, sha in fixture_file_hashes.items():
    assert sha in prov, f'missing embedded provenance {name}'
assert golden_sha['svg'] in prov and 'generate:svg:divider:default' in prov
assert 'generate:pdf:card:uncommon' in prov
prov2 = open(os.path.join(data2, 'provenance.jsonl')).read()
assert hashlib.sha256(open(new_file, 'rb').read()).hexdigest() in prov2
assert 'import:smoke:new' in prov2 and 'import:smoke:cli' in prov2
print('CLI walk PASS (status, sets, layout, page/margin controls, single/multi/all pagination, SVG/PDF/PNG golden bytes, PNG zlib decode, sheets, import/export, errors, provenance)')

# --- HTTP walk ---
def http_raw(method, path, body=None, headers=None, base_port=None):
    url = f'http://127.0.0.1:{base_port or port}{path}'
    if isinstance(body, (bytes, bytearray)):
        data_bytes = bytes(body)
        hdr = {'Content-Type': 'application/json'}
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
        resp = urllib.request.urlopen(req, timeout=10)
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
    for _ in range(150):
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
    assert health['port'] == 'p35-mtg-printable-labels' and health['status'] == 'ok', health
    assert health['runtime'] == 'rust-single-binary' and health['version'] == '0.1.0'
    assert health['sets'] == set_count and health['sheets'] == 0 and health['sheet_labels'] == 0, health
    assert health['layouts'] == 3 and health['variants'] == 3 and health['symbol_available'] is False
    assert health['api'] == '/api' and health['ui_assets'] >= 3, health

    status = http('GET', '/api/status')
    assert status['sets_count'] == set_count and len(status['fixtures']) == 6
    assert status['source_policy']['network'] is False and status['source_policy']['external_font_cdn'] is False
    assert status['symbol_source']['available'] is False and status['symbol_source']['asset'] is None
    assert status['upstream']['clean_room'] is True

    shttp = http('GET', '/api/sets')
    assert shttp['total'] == set_count and shttp['count'] == set_count
    assert http('GET', '/api/sets?q=ultimate')['total'] == 1
    assert http('GET', '/api/sets?group=ftv')['total'] == 9
    assert http('GET', '/api/sets?group=duel_deck')['total'] == 5
    pg = http('GET', '/api/sets?limit=2&offset=1')
    assert pg['total'] == set_count and pg['count'] == 2 and pg['sets'][0]['code'] == 'sth'
    assert http('GET', '/api/sets?limit=abc', expect=400)['error'] == 'bad_query'
    assert http('GET', '/api/sets?offset=-1', expect=400)['error'] == 'bad_query'
    assert http('GET', '/api/sets/UMA')['set']['name'] == 'Ultimate Masters'
    assert http('GET', '/api/sets/zzz', expect=404)['error'] == 'not_found'

    lhttp = http('GET', '/api/layout?set=uma')
    assert lhttp['page_width_pt'] == 792.0 and lhttp['page_height_pt'] == 612.0
    assert lhttp['labels'][0]['code_line'] == 'UMA' and lhttp['labels'][0]['symbol_available'] is False
    assert http('GET', '/api/layout?sets=uma,grn')['labels'][0]['code_line'] == 'GRN'
    assert http('GET', '/api/layout?all=1')['pages'] == 6
    lctrl = http('GET', '/api/layout?set=uma&page_size=a4&orientation=portrait&margin=0.5&cols=1&rows=2&label_width=4&label_height=1&variant=rare')
    assert lctrl['page_width_pt'] == 595.28 and lctrl['label_width_pt'] == 288.0 and lctrl['accent'] == '#a48f4c'
    lsheet = http('GET', '/api/layout?set=uma&layout=sheet&variant=uncommon')
    assert (lsheet['cols'], lsheet['rows'], lsheet['per_page']) == (4, 15, 60)
    assert lsheet['accent'] == '#707883' and lsheet['labels'][0]['detail_line'] == 'UMA \u2022 December 2018'
    assert http('GET', '/api/layout', expect=400)['error'] == 'bad_query'
    assert http('GET', '/api/layout?set=zzz', expect=404)['error'] == 'not_found'
    assert http('GET', '/api/layout?set=uma&margin=-1', expect=400)['error'] == 'bad_query'
    assert http('GET', '/api/layout?set=uma&cols=abc', expect=400)['error'] == 'bad_query'

    for fmt, mime in [('svg', 'image/svg+xml'), ('pdf', 'application/pdf'), ('png', 'image/png')]:
        st_code, raw_body, hdr = http_raw('GET', f'/api/sheet?set=uma&format={fmt}&cache=1')
        assert st_code == 200 and raw_body == golden[fmt], (fmt, st_code, len(raw_body))
        assert hdr.get('Content-Type', '').startswith(mime), (fmt, hdr.get('Content-Type'))
        assert 'attachment; filename="labels-divider-default-uma.' + fmt + '"' in hdr.get('Content-Disposition', ''), hdr
    assert http('GET', '/api/sheet?set=uma&format=gif', expect=400)['error'] == 'bad_query'
    assert http('GET', '/api/sheet?format=svg', expect=400)['error'] == 'bad_query'
    assert http('GET', '/api/sheet?set=zzz&format=svg', expect=404)['error'] == 'not_found'

    gen_sum = http('POST', '/api/generate?set=grn&format=pdf')
    assert gen_sum['format'] == 'pdf' and gen_sum['layout'] == 'divider' and gen_sum['labels'] == 1
    assert gen_sum['pages'] == 1 and gen_sum['provenance_recorded'] is True
    gen_path = os.path.join(server_data, 'generated', gen_sum['generated_file'])
    assert os.path.isfile(gen_path), gen_path
    gen_bytes = open(gen_path, 'rb').read()
    assert hashlib.sha256(gen_bytes).hexdigest() == gen_sum['sha256'] and len(gen_bytes) == gen_sum['bytes']
    sheets_http = http('GET', '/api/sheets')
    assert sheets_http['total'] == 1 and sheets_http['sheets'][0]['id'] == gen_sum['id']
    sd = http('GET', f'/api/sheets/{gen_sum["id"]}')
    assert sd['layout'] == 'divider' and len(sd['label_rows']) == 1 and sd['label_rows'][0]['set_code'] == 'grn'
    assert http('GET', '/api/sheets/9999', expect=404)['error'] == 'not_found'
    assert http('GET', '/api/sheets/abc', expect=400)['error'] == 'bad_query'
    dl_status, dl_body, dl_hdr = http_raw('GET', f'/sheets/{gen_sum["id"]}/download')
    assert dl_status == 200 and dl_body == gen_bytes
    assert dl_hdr.get('Content-Type', '').startswith('application/pdf')
    assert f'attachment; filename="sheet-{gen_sum["id"]}.pdf"' in dl_hdr.get('Content-Disposition', ''), dl_hdr
    assert http('GET', '/sheets/9999/download', expect=404)['error'] == 'not_found'

    exp_http = http('GET', '/api/export?format=json')
    assert isinstance(exp_http, list) and len(exp_http) == set_count
    assert http('GET', '/api/export?format=xml', expect=400)['error'] == 'bad_query'
    imp_http = http('POST', '/api/import?source=smoke:rest', exp_http)
    assert imp_http['imported'] == set_count and imp_http['inserted'] == 0 and imp_http['updated'] == set_count
    assert imp_http['provenance_recorded'] is True
    assert http('POST', '/api/import?source=smoke:bad', 'not json', expect=400)['error'] == 'bad_request'
    assert http('POST', '/api/import', {'foo': 1}, expect=400)['error'] == 'bad_request'
    assert http('POST', '/api/import?source=smoke:badset', [{"code": "x", "name": "Bad"}], expect=400)['error'] == 'bad_request'

    ui = http('GET', '/').decode()
    assert 'P35 mtg-printable-labels local port' in ui and '<form' in ui
    for needle in ['label for="sets"', 'label for="layout"', 'label for="page_size"', 'label for="orientation"',
                   'label for="margin"', 'label for="gutter"', 'label for="variant"', 'label for="importSets"',
                   'id="importSetsBtn"', 'Ultimate Masters', 'Download PDF', 'Download SVG', 'Download PNG',
                   'symbol slots reserved, glyphs not bundled', '<svg',
                   'label for="cols"', 'label for="rows"', 'label for="label_width"', 'label for="label_height"',
                   'id="generateForm"', 'id="generateBtn"', 'id="generateFormat"',
                   'aria-current="page"', 'Printing tips', '<option value="sheet"']:
        assert needle in ui, f'UI missing {needle}'
    filtered = http('GET', '/?sets=grn&layout=card&variant=rare').decode()
    assert 'Guilds of Ravnica' in filtered and 'data-layout="card"' in filtered
    assert '<option value="card" selected>' in filtered and '<option value="rare" selected>' in filtered
    sheet_filtered = http('GET', '/?sets=uma&all=0&layout=sheet&variant=uncommon').decode()
    assert 'data-layout="sheet"' in sheet_filtered and '<option value="sheet" selected>' in sheet_filtered
    assert '<option value="uncommon" selected>' in sheet_filtered and 'data-variant="uncommon"' in sheet_filtered
    sets_html = http('GET', '/sets').decode()
    assert 'Sets &amp; label text' in sets_html and 'Ultimate Masters' in sets_html
    assert 'Bloomburrow' in sets_html and 'not bundled' in sets_html and 'label for="q"' in sets_html
    assert 'label for="group"' in sets_html and '<select id="group"' in sets_html and 'Preview labels' in sets_html
    sets_filter = http('GET', '/sets?group=ftv').decode()
    assert 'From the Vault' in sets_filter and '<option value="ftv" selected>' in sets_filter
    sheets_html = http('GET', '/sheets').decode()
    assert 'Generated label sheets' in sheets_html and f'/sheets/{gen_sum["id"]}' in sheets_html
    assert f'/sheets/{gen_sum["id"]}/download' in sheets_html
    sheet_html = http('GET', f'/sheets/{gen_sum["id"]}').decode()
    assert f'Sheet #{gen_sum["id"]}' in sheet_html and 'Guilds of Ravnica' in sheet_html and 'GRN' in sheet_html
    assert f'/sheets/{gen_sum["id"]}/download' in sheet_html
    assert b'P35 mtg-printable-labels local port' in http('GET', '/assets/index.html')
    assert b'<form' in http('GET', '/assets/index.html') and b'label for="sets"' in http('GET', '/assets/index.html')
    assert b'<option value="sheet"' in http('GET', '/assets/index.html')
    p35css = http('GET', '/assets/app.css')
    assert b':root' in p35css and b'@media' in p35css and b'overflow-wrap' in p35css
    assert b'color-scheme: dark' in p35css and b'.skip-link' in p35css
    assert b'fetch("/api/layout?' in http('GET', '/assets/app.js')
    assert b'fetch("/api/import' in http('GET', '/assets/app.js')
    assert b'fetch("/api/generate' in http('GET', '/assets/app.js')
    assert b'Static assets for mtg-ports are embedded' in http('GET', '/assets/README.txt')
    assert http('GET', '/assets/missing.js', expect=404)['error'] == 'not_found'
    assert http('GET', '/api/nope', expect=404)['error'] == 'not_found'
    notfound = http('GET', '/no-such-page', expect=404)
    assert b'404 not found' in notfound
    prov_after_http = open(os.path.join(server_data, 'provenance.jsonl')).read()
    assert 'import:smoke:rest' in prov_after_http and gen_sum['sha256'] in prov_after_http
    assert stat.S_IMODE(os.stat(server_data).st_mode) == 0o700
    assert stat.S_IMODE(os.stat(os.path.join(server_data, 'port.sqlite3')).st_mode) == 0o600
    print('HTTP walk PASS (API reads/writes/errors, golden byte parity SVG/PDF/PNG, generate, sheets, import/export, UI pages, inline SVG preview, embedded assets)')

    # Restart and verify persistence under --data-dir without duplicate seeding/provenance.
    server.terminate(); server.wait(timeout=10)
    port2 = free_port()
    server = subprocess.Popen([bin_path, '--data-dir', server_data, 'serve', '--addr', f'127.0.0.1:{port2}'],
                              stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
    health2 = wait_health(port2)
    assert health2['sets'] == set_count and health2['sheets'] == 1, health2
    assert http('GET', '/api/sets/UMA', base_port=port2)['set']['name'] == 'Ultimate Masters'
    assert http('GET', '/api/sheets', base_port=port2)['total'] == 1
    assert len(open(os.path.join(server_data, 'provenance.jsonl')).read().splitlines()) == len(prov_after_http.splitlines())
    print('restart persistence PASS')
finally:
    if server.poll() is None:
        server.terminate()
        try:
            server.wait(timeout=10)
        except Exception:
            server.kill()

print('smoke walk: p35-mtg-printable-labels CLI + HTTP + /healthz + UI + SVG/PDF/PNG + restart restore PASS')
PY

bash "$ROOT/scripts/mutate-p35-mtg-printable-labels.sh"
echo "P35 gate: PASS"
