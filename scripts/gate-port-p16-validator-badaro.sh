#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P16-validator-badaro.csv')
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
    if r['status'] == 'blocked' and not r['evidence'].strip():
        sys.exit(f'blocked row {r["id"]} lacks exact missing input/permission')
if len(rows) != 10:
    sys.exit(f'expected 10 P16 inventory rows, got {len(rows)}')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out-of-scope={sum(r["status"]=="out-of-scope" for r in rows)}')
PY
echo "fixture hashes:"
sha256sum crates/port-p16-validator-badaro/fixtures/formats.json \
  crates/port-p16-validator-badaro/fixtures/cards.jsonl \
  crates/port-p16-validator-badaro/migrations/0001_init.sql \
  crates/port-p16-validator-badaro/assets/index.html \
  crates/port-p16-validator-badaro/assets/app.css \
  crates/port-p16-validator-badaro/assets/app.js \
  crates/port-p16-validator-badaro/NOTICE.md
cargo test -p port-p16-validator-badaro --quiet
cargo build --release -p port-p16-validator-badaro
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p16-validator-badaro"
test -x "$BIN"
SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p16-smoke.XXXXXX")"
cleanup() { rm -rf "$SMOKE_DIR"; }
trap cleanup EXIT
PORT="$(python3 - <<'PY'
import socket
s=socket.socket(); s.bind(('127.0.0.1',0)); print(s.getsockname()[1]); s.close()
PY
)"
python3 - "$BIN" "$PORT" "$SMOKE_DIR" "$ROOT" <<'PY'
import hashlib, json, os, socket, subprocess, sys, time, urllib.error, urllib.parse, urllib.request

bin_path, port, smoke, root = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
data = os.path.join(smoke, 'data')
formats_fixture_path = os.path.join(root, 'crates/port-p16-validator-badaro/fixtures/formats.json')
formats_fixture = json.load(open(formats_fixture_path))
fixture_hash = hashlib.sha256(open(formats_fixture_path, 'rb').read()).hexdigest()
fixture_pre = next(f for f in formats_fixture if f['id'] == 'premodern')
fixture_old = next(f for f in formats_fixture if f['id'] == 'oldschool')

VALID_DECK = """// Premodern 60-card smoke deck
Deck
4 Lightning Bolt
4 Swords to Plowshares
4 Wasteland
4 Counterspell
4 Birds of Paradise
4 Llanowar Elves
4 Dark Ritual
4 Wild Mongrel
4 Psychatog
4 Nimble Mongoose
20 Island
Sideboard
4 Duress
4 Fact or Fiction
4 Aquamoeba
3 Circular Logic
"""
BAD_DECK = """5 Lightning Bolt
1 Brainstorm
4 Liliana of the Veil
1 Mystery Card
25 Island
Sideboard
16 Plains
"""
deck_path = os.path.join(smoke, 'deck.txt')
bad_path = os.path.join(smoke, 'bad_deck.txt')
open(deck_path, 'w').write(VALID_DECK)
open(bad_path, 'w').write(BAD_DECK)

def cli(*args, expect=0):
    cmd = [bin_path, '--headless', '--data-dir', data, *args]
    proc = subprocess.run(cmd, capture_output=True, text=True)
    if proc.returncode != expect:
        raise SystemExit(f'CLI failed {cmd}: rc={proc.returncode} stdout={proc.stdout!r} stderr={proc.stderr!r}')
    return json.loads(proc.stdout) if proc.stdout.strip() else None

def reasons(card, name):
    c = next(c for c in card['cards'] if c['name'] == name)
    return c['reasons']

version = subprocess.run([bin_path, '--version'], capture_output=True, text=True, check=True).stdout
assert 'port-p16-validator-badaro' in version and '0.1.0' in version, version
print('CLI version ok:', version.strip())

# --- CLI walk: fixture formats, decklist parser/validation, card verdicts, imports, export, provenance ---
formats = cli('formats')
assert formats['count'] == 2 and [f['id'] for f in formats['formats']] == ['oldschool', 'premodern'], formats
pre = cli('format-show', 'premodern')
assert pre['sets_count'] == 29 and pre['banned_count'] == 33, pre
assert pre['sets'] == fixture_pre['sets'], 'premodern sets differ from fixture'
assert pre['banned'] == fixture_pre['banned'], 'premodern banned list differs from fixture'
assert json.dumps(pre['sets'], separators=(',', ':')) == json.dumps(fixture_pre['sets'], separators=(',', ':')), 'fixture set list byte comparison'
assert pre['sha256'] == fixture_hash and len(pre['sha256']) == 64, (pre['sha256'], fixture_hash)
old = cli('format-show', 'oldschool')
assert old['sets_count'] == 4 and old['sets'] == fixture_old['sets'] and old['banned'] == fixture_old['banned'], old
cards = cli('cards', '--q', 'bolt')
assert any(c['name'] == 'Lightning Bolt' for c in cards['cards']) and cards['count'] >= 2, cards

valid_cli = cli('validate', 'premodern', '--file', deck_path)
assert valid_cli['valid'] is True and valid_cli['parsed']['maindeck_count'] == 60 and valid_cli['parsed']['sideboard_count'] == 15, valid_cli
assert valid_cli['verdict_counts'] == {'cards': 15, 'legal': 15, 'illegal': 0}, valid_cli['verdict_counts']
assert valid_cli['errors'] == [], valid_cli['errors']
assert valid_cli['format_meta']['sha256'] == fixture_hash
bad = cli('validate', 'premodern', '--file', bad_path)
assert bad['valid'] is False
assert reasons(bad, 'Lightning Bolt') == ['too_many_copies'], reasons(bad, 'Lightning Bolt')
assert reasons(bad, 'Brainstorm') == ['banned'], reasons(bad, 'Brainstorm')
assert reasons(bad, 'Liliana of the Veil') == ['not_in_format'], reasons(bad, 'Liliana of the Veil')
assert reasons(bad, 'Mystery Card') == ['unknown_card'], reasons(bad, 'Mystery Card')
codes = {e['code'] for e in bad['errors']}
assert {'deck_too_small', 'sideboard_too_large'} <= codes, codes
bt = cli('card-check', 'premodern', 'Brainstorm')
assert bt['legal'] is False and bt['card']['reasons'] == ['banned'], bt
assert cli('card-check', 'premodern', 'Lightning Bolt')['legal'] is True
assert cli('card-check', 'premodern', 'Lightning Bolt', '--quantity', '5')['card']['reasons'] == ['too_many_copies']
assert cli('card-check', 'oldschool', 'Chaos Orb')['card']['reasons'] == ['banned']
assert cli('card-check', 'premodern', 'Sol Ring')['card']['reasons'] == ['not_in_format']

custom_path = os.path.join(smoke, 'smoke_formats.json')
open(custom_path, 'w').write(json.dumps([{
    'id': 'smoke-custom', 'name': 'Smoke Custom', 'sets': ['4ed'], 'banned': ['Dark Ritual'],
    'restricted': ['Lightning Bolt'],
    'rules': {'min_maindeck': 0, 'max_maindeck': 2000, 'max_copies': 4, 'max_sideboard': 2,
              'singleton': False, 'basic_land_exempt': True}
}]))
imp_fmt = cli('import-format', custom_path)
assert imp_fmt['imported'] == 1 and imp_fmt['provenance_recorded'] is True and len(imp_fmt['sha256']) == 64, imp_fmt
assert imp_fmt['format_ids'] == ['smoke-custom'] and imp_fmt['source'] == 'import-format:smoke_formats.json', imp_fmt
assert cli('format-show', 'smoke-custom')['rules']['max_sideboard'] == 2
custom_bad = cli('validate', 'smoke-custom', '--decklist', '2 Lightning Bolt\n1 Dark Ritual')
assert reasons(custom_bad, 'Lightning Bolt') == ['restricted'] and reasons(custom_bad, 'Dark Ritual') == ['banned'], custom_bad

extra_cards = os.path.join(smoke, 'extra_cards.jsonl')
open(extra_cards, 'w').write(json.dumps({'name': 'Smoke Imported Card', 'set': '4ED', 'rarity': 'common', 'type_line': 'Instant'}) + '\n')
imp_cards = cli('import-cards', extra_cards)
assert imp_cards['imported'] == 1 and imp_cards['provenance_recorded'] is True, imp_cards
assert cli('cards', '--q', 'Smoke Imported')['count'] == 1
assert cli('card-check', 'premodern', 'Smoke Imported Card')['legal'] is True

out_path = os.path.join(smoke, 'export.json')
exported = cli('export', '--out', out_path)
assert exported['formats'] == 3 and exported['cards'] == 51 and exported['bytes'] > 100, exported
snap = json.load(open(out_path))
assert snap['port'] == 'p16-validator-badaro' and len(snap['formats']) == 3 and len(snap['cards']) == 51, snap['counts']
prov = cli('provenance')
assert prov['count'] >= 4
srcs = ' '.join(r['source'] for r in prov['records'])
for needle in ['embedded:fixtures/formats.json', 'embedded:fixtures/cards.jsonl', 'import-format:smoke_formats.json', 'import-cards:extra_cards.jsonl']:
    assert needle in srcs, (needle, srcs)

# CLI error exit codes and clean stderr.
err = subprocess.run([bin_path, '--headless', '--data-dir', data, 'validate', 'nope', '--file', deck_path], capture_output=True, text=True)
assert err.returncode == 1 and 'format_not_found' in err.stderr, (err.returncode, err.stderr)
err2 = subprocess.run([bin_path, '--headless', '--data-dir', data, 'validate', 'premodern', '--decklist', 'oops'], capture_output=True, text=True)
assert err2.returncode == 1 and 'bad_decklist' in err2.stderr, (err2.returncode, err2.stderr)
print('CLI walk PASS (formats, fixture byte/sha check, parser shapes, valid/invalid verdicts, card checks, imports, export, provenance, error exits)')

# --- HTTP walk ---
def http(method, path, body=None, headers=None, expect=200):
    url = f'http://127.0.0.1:{port}{path}'
    payload = json.dumps(body).encode() if body is not None else None
    hdr = {'Content-Type': 'application/json'} if body is not None else {}
    if headers:
        hdr.update(headers)
    req = urllib.request.Request(url, data=payload, headers=hdr, method=method)
    try:
        resp = urllib.request.urlopen(req, timeout=8)
        status, raw, ctype = resp.status, resp.read(), resp.headers.get('Content-Type', '')
    except urllib.error.HTTPError as e:
        status, raw, ctype = e.code, e.read(), e.headers.get('Content-Type', '')
    if status != expect:
        raise AssertionError(f'{method} {path}: expected {expect}, got {status}: {raw[:400]!r}')
    return raw, ctype

def jget(path, method='GET', body=None, expect=200):
    raw, _ = http(method, path, body, expect=expect)
    return json.loads(raw)

def wait_health(p):
    deadline = time.time() + 12
    last = None
    while time.time() < deadline:
        try:
            with urllib.request.urlopen(f'http://127.0.0.1:{p}/healthz', timeout=1) as r:
                return json.loads(r.read())
        except Exception as e:
            last = e
            time.sleep(0.15)
    raise RuntimeError(f'healthz did not become ready: {last}')

server = subprocess.Popen([bin_path, '--data-dir', data, 'serve', '--addr', f'127.0.0.1:{port}'],
                          stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
try:
    health = wait_health(port)
    assert health['status'] == 'ok' and health['port'] == 'p16-validator-badaro', health
    assert health['formats'] == 3 and health['cards'] == 51, health
    assert health['provenance_records'] >= 4 and health['ui_assets'] == 3 and health['shared_ui_assets'] == 1, health
    assert health['runtime'] == 'rust-single-binary' and health['version'] == '0.1.0', health
    print('HTTP /healthz PASS:', json.dumps(health, sort_keys=True))

    fmts = jget('/api/formats')
    assert fmts['count'] == 3 and {f['id'] for f in fmts['formats']} == {'premodern', 'oldschool', 'smoke-custom'}, fmts
    pre_http = jget('/api/formats/premodern')
    assert pre_http['sets'] == fixture_pre['sets'] and pre_http['banned'] == fixture_pre['banned'], 'fixture list mismatch over HTTP'
    assert pre_http['sets_count'] == 29 and pre_http['banned_count'] == 33 and pre_http['sha256'] == fixture_hash, pre_http
    old_http = jget('/api/formats/oldschool')
    assert old_http['sets'] == fixture_old['sets'] and old_http['banned'] == fixture_old['banned'], 'oldschool fixture mismatch'

    http_valid = jget('/api/validate', method='POST', body={'format': 'premodern', 'decklist': VALID_DECK})
    assert http_valid == valid_cli, 'HTTP validation response differs from CLI validate output'
    http_bad = jget('/api/validate', method='POST', body={'format': 'premodern', 'decklist': BAD_DECK})
    assert http_bad['valid'] is False and reasons(http_bad, 'Brainstorm') == ['banned'], http_bad
    assert {'deck_too_small', 'sideboard_too_large'} <= {e['code'] for e in http_bad['errors']}
    parts = jget('/api/validate', method='POST', body={'format': 'premodern', 'maindeck': '1 Lightning Bolt', 'sideboard': '16 Island'})
    assert parts['valid'] is False and parts['parsed']['maindeck_count'] == 1 and parts['parsed']['sideboard_count'] == 16, parts
    assert {'deck_too_small', 'sideboard_too_large'} <= {e['code'] for e in parts['errors']}, parts['errors']
    cl_valid = jget('/api/validate/cardlist', method='POST', body={'format': 'premodern', 'decklist': '4 Lightning Bolt\n4x Swords to Plowshares\n# comment\nWasteland'})
    assert cl_valid['text'] == 'No errors found in this card list' and cl_valid['valid'] is True and cl_valid['checked_lines'] == 3, cl_valid
    cl_mixed = jget('/api/validate/cardlist', method='POST', body={'format': 'premodern', 'decklist': '4 Brainstorm\n4 Mystery Card\n5 Lightning Bolt\n4 Lightning Bolt (XYZ)\n4 Brainstorm'})
    assert cl_mixed['text'] == 'Brainstorm is banned in this format\nMystery Card is not part of this format\nBrainstorm is banned in this format', cl_mixed
    assert cl_mixed['valid'] is False and cl_mixed['checked_lines'] == 5, cl_mixed
    cl_empty = jget('/api/validate/cardlist', method='POST', body={'format': 'premodern', 'decklist': '# only comment'})
    assert cl_empty['text'] == 'Card list is empty' and cl_empty['valid'] is False, cl_empty
    assert jget('/api/validate/cardlist', method='POST', body={'format': 'nope', 'decklist': '4 Lightning Bolt'}, expect=404)['error'] == 'format_not_found'
    assert jget('/api/validate/cardlist', method='POST', body={'format': 'premodern'}, expect=400)['error'] == 'bad_request'
    assert jget('/api/validate', method='POST', body={'format': 'nope', 'decklist': VALID_DECK}, expect=404)['error'] == 'format_not_found'
    assert jget('/api/validate', method='POST', body={'format': 'premodern'}, expect=400)['error'] == 'bad_request'
    badline = jget('/api/validate', method='POST', body={'format': 'premodern', 'decklist': 'oops'}, expect=400)
    assert badline['error'] == 'bad_decklist' and 'line 1' in badline['message'], badline

    def q(s):
        return urllib.parse.quote(s, safe='')
    c1 = jget(f'/api/formats/premodern/legality?card={q("Brainstorm")}')
    assert c1['legal'] is False and c1['card']['reasons'] == ['banned'], c1
    c2 = jget(f'/api/formats/premodern/legality?card={q("Lightning Bolt")}&quantity=5&set=4ED')
    assert c2['legal'] is False and c2['card']['reasons'] == ['too_many_copies'], c2
    c3 = jget(f'/api/formats/premodern/legality?card={q("Liliana of the Veil")}')
    assert c3['card']['reasons'] == ['not_in_format'], c3
    assert jget('/api/formats/premodern/legality', expect=400)['error'] == 'bad_request'
    assert jget(f'/api/formats/nope/legality?card={q("Lightning Bolt")}', expect=404)['error'] == 'format_not_found'

    card_list = jget('/api/cards?q=bolt')
    assert any(c['name'] == 'Lightning Bolt' for c in card_list['cards']), card_list
    assert jget('/api/cards?format=premodern&q=lotus')['count'] == 0, 'Black Lotus is not in the Premodern set list'

    http_fmt = jget('/api/import/format', method='POST', body={
        'definition': {'id': 'http-custom', 'name': 'HTTP Custom', 'sets': ['TMP'], 'rules': {'min_maindeck': 0}}
    })
    assert http_fmt['imported'] == 1 and len(http_fmt['sha256']) == 64 and http_fmt['provenance_recorded'] is True, http_fmt
    assert jget('/api/formats/http-custom')['sets_count'] == 1
    http_cards = jget('/api/import/cards', method='POST', body={
        'cards': [{'name': 'HTTP Card', 'set': 'TMP', 'rarity': 'common', 'type_line': 'Sorcery'}]
    })
    assert http_cards['imported'] == 1 and http_cards['provenance_recorded'] is True, http_cards
    assert jget(f'/api/formats/premodern/legality?card={q("HTTP Card")}')['legal'] is True
    assert jget('/api/import/format', method='POST', body={}, expect=400)['error'] == 'bad_request'
    assert jget('/api/import/cards', method='POST', body={}, expect=400)['error'] == 'bad_request'

    exported_http = jget('/api/export')
    assert exported_http['port'] == 'p16-validator-badaro' and exported_http['counts']['formats'] == 4 and exported_http['counts']['cards'] == 52, exported_http['counts']
    prov_http = jget('/api/provenance')
    prov_srcs = ' '.join(r['source'] for r in prov_http['records'])
    assert prov_http['count'] >= 6 and 'import-format:http' in prov_srcs and 'import-cards:http' in prov_srcs, prov_srcs

    root_html = http('GET', '/')[0].decode()
    assert 'Badaro Validator' in root_html and 'validateForm' in root_html and 'formatSelect' in root_html, root_html[:400]
    assert 'id="deckInput"' in root_html and 'for="deckInput"' in root_html and 'cardForm' in root_html and 'importForm' in root_html
    assert '/assets/app.css' in root_html and '/assets/app.js' in root_html and '<label' in root_html
    assert '<title>🐴 MTG Deck Validator</title>' in root_html and 'id="resultOutput"' in root_html and 'readonly' in root_html
    assert 'Format:' in root_html and 'Card List:' in root_html and 'Result:' in root_html
    css = http('GET', '/assets/app.css')[0].decode()
    assert '@media' in css and 'overflow-wrap' in css and 'max-width: 720px' in css
    assert 'color-scheme' in css and ':focus-visible' in css and 'linear-gradient' in css and '#e9ecef' in css
    js = http('GET', '/assets/app.js')[0].decode()
    assert '/api/validate/cardlist' in js and '/api/validate' in js and '/api/formats/' in js and 'cardForm' in js and 'resultOutput' in js
    shared = http('GET', '/assets/README.txt')[0].decode()
    assert 'rust-embed' in shared, shared
    nope = jget('/api/nope', expect=404)
    assert nope['error'] == 'not_found', nope
    raw_404, ctype_404 = http('GET', '/nope', expect=404)
    assert '404 not found' in raw_404.decode() and 'text/html' in ctype_404
    print('HTTP walk PASS (healthz, formats, fixture equality, validate parity, card legality, cards filter, imports, export, provenance, UI/assets, 400/404 envelopes)')

    # Restart persistence under --data-dir.
    server.terminate()
    server.wait(timeout=10)
    probe = socket.socket(); probe.bind(('127.0.0.1', 0)); port2 = probe.getsockname()[1]; probe.close()
    server = subprocess.Popen([bin_path, '--data-dir', data, 'serve', '--addr', f'127.0.0.1:{port2}'],
                              stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
    global_port = port
    port = port2
    health2 = wait_health(port2)
    assert health2['formats'] == 4 and health2['cards'] == 52, health2
    assert jget('/api/formats/smoke-custom')['banned'] == ['Dark Ritual']
    assert jget('/api/formats/http-custom')['sets_count'] == 1
    assert jget(f'/api/formats/premodern/legality?card={q("HTTP Card")}')['legal'] is True
    print('restart persistence PASS (imported formats/cards and provenance survive under --data-dir)')
finally:
    if server.poll() is None:
        server.terminate()
        try:
            server.wait(timeout=10)
        except Exception:
            server.kill()

print('smoke walk: p16-validator-badaro CLI + HTTP + /healthz + UI + provenance + restart PASS')
PY
bash "$ROOT/scripts/mutate-p16-validator-badaro.sh"
echo "P16 gate: PASS"
