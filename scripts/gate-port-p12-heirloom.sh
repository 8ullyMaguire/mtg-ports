#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="$ROOT/target"
python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P12-heirloom.csv')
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
if len(rows) != 26:
    sys.exit(f'expected 26 rows (P12a 13 + P12b 13), got {len(rows)}')
if len({r['id'] for r in rows}) != 26:
    sys.exit('duplicate parity ids')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out-of-scope={sum(r["status"]=="out-of-scope" for r in rows)}')
for r in rows:
    if r['status'] != 'pass':
        print(f"  {r['id']} {r['status']}: {r['evidence']}")
PY
echo "fixture hashes:"
sha256sum crates/port-p12-heirloom/fixtures/pricebook.json crates/port-p12-heirloom/fixtures/deck-sample.txt crates/port-p12-heirloom/migrations/0001_init.sql crates/port-p12-heirloom/assets/app.css
cargo test -p port-p12-heirloom --quiet
cargo build --release -p port-p12-heirloom
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p12-heirloom"
test -x "$BIN"
SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p12-smoke.XXXXXX")"
SERVER_PID=""
cleanup() {
  if [ -n "$SERVER_PID" ]; then kill "$SERVER_PID" 2>/dev/null || true; wait "$SERVER_PID" 2>/dev/null || true; fi
  rm -rf "$SMOKE_DIR"
}
trap cleanup EXIT
PORT="$(python3 - <<'PY'
import socket
s=socket.socket(); s.bind(('127.0.0.1',0)); print(s.getsockname()[1]); s.close()
PY
)"
python3 - "$BIN" "$PORT" "$SMOKE_DIR" "$ROOT" <<'PY'
import json, os, subprocess, sys, time, urllib.error, urllib.parse, urllib.request
bin_path, port, smoke, root = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
data = os.path.join(smoke, 'data')
deck_path = os.path.join(root, 'crates/port-p12-heirloom/fixtures/deck-sample.txt')
fixture_deck = open(deck_path).read()

def cli(*args, data_dir=data, expect=0):
    cmd = [bin_path, '--headless', '--data-dir', data_dir, *args]
    proc = subprocess.run(cmd, capture_output=True, text=True)
    if proc.returncode != expect:
        raise SystemExit(f'CLI failed {cmd}: rc={proc.returncode} stdout={proc.stdout!r} stderr={proc.stderr!r}')
    return proc

def cli_json(*args, **kw):
    proc = cli(*args, **kw)
    return json.loads(proc.stdout) if proc.stdout.strip() else None

version = subprocess.run([bin_path, '--version'], capture_output=True, text=True, check=True).stdout
assert 'port-p12-heirloom' in version and '0.1.0' in version, version
print('CLI version ok:', version.strip())

st = cli_json('status')
assert st['port'] == 'p12-heirloom' and st['card_count'] == 12 and st['printing_count'] == 16 and st['set_count'] == 5, st
assert st['month'] == '2026-12' and st['monthly_refresh'] is True and st['next_refresh'] == '2027-01-01', st
assert st['live_v2_legal'] == 8 and len(st['fixture_hashes']) == 3, st
pol = cli_json('policy')
assert pol['count'] == 4 and [p['id'] for p in pol['policies']] == ['v1-mtgo','v1-paper-eur','v1-mysql','v2'], pol
assert pol['policies'][0]['caps']['Common'] == 0.05 and pol['policies'][1]['caps']['Common'] == 0.15, pol

hollow = cli_json('legal', 'Hollow Ember', '--mode', 'v1', '--policy', 'v1-mtgo')
assert hollow['legal'] is True and hollow['month'] == '2026-12' and 'eligible_printing:LEG' in hollow['reason'], hollow
assert hollow['live']['v2']['legal'] is True and hollow['live']['v1-paper-eur']['legal'] is True, hollow
verdant_v1 = cli_json('legal', 'Verdant Pact', '--mode', 'v1', '--policy', 'v1-mtgo')
assert verdant_v1['legal'] is False and 'tix=0.07>cap0.05' in verdant_v1['reason'], verdant_v1
verdant_mysql = cli_json('legal', 'Verdant Pact', '--mode', 'v1', '--policy', 'v1-mysql')
assert verdant_mysql['legal'] is True, verdant_mysql
verdant_paper = cli_json('legal', 'Verdant Pact', '--mode', 'v1', '--policy', 'v1-paper-eur')
assert verdant_paper['legal'] is False and 'eur=0.16>cap0.15' in verdant_paper['reason'], verdant_paper
promo = cli_json('legal', 'Promo Jewel', '--mode', 'v1', '--policy', 'v1-mtgo')
assert promo['legal'] is True and 'promo_original_rarity' in promo['reason'], promo
precon = cli_json('legal', 'Precon Crown', '--mode', 'v1', '--policy', 'v1-mtgo')
assert precon['legal'] is True and 'precon_original_rarity' in precon['reason'], precon
titan = cli_json('legal', "Titan's Requiem", '--mode', 'v2')
assert titan['legal'] is False and titan['live']['v1-mtgo']['legal'] is True, titan
sunlit = cli_json('legal', 'Sunlit Archive', '--mode', 'v2')
assert sunlit['legal'] is False and sunlit['live']['v1-mtgo']['legal'] is True, sunlit
unprinted = cli_json('legal', 'Unprinted Legend', '--mode', 'both')
assert unprinted['v1']['legal'] is False and 'not_legacy_legal' in unprinted['v1']['reason'] and unprinted['v2']['legal'] is True, unprinted
basic = cli_json('legal', 'Basic Isle', '--mode', 'v1')
assert basic['legal'] is True and 'basic_land' in basic['reason'], basic

ll_v1 = cli_json('legal-list', '--mode', 'v1', '--policy', 'v1-mtgo')
assert ll_v1['count'] == 9 and len(ll_v1['hash']) == 64, ll_v1
ll_paper = cli_json('legal-list', '--mode', 'v1', '--policy', 'v1-paper-eur')
assert ll_paper['count'] == 8, ll_paper
ll_v2 = cli_json('legal-list', '--mode', 'v2')
assert ll_v2['count'] == 8, ll_v2
ll_both = cli_json('legal-list', '--mode', 'both')
assert ll_both['count'] == 6, ll_both

tr = cli_json('trends', '--card', 'Hollow Ember', '--currency', 'usd')
usd_stats = tr['currencies']['usd']
assert usd_stats['low'] == 0.02 and usd_stats['high'] == 0.04 and usd_stats['latest'] == 0.04 and usd_stats['trend'] == 0.03 and usd_stats['observations'] == 3, tr
hi = cli_json('history', 'Hollow Ember')
assert hi['count'] == 9 and hi['history'][0]['observed_at'] == '2026-10-01', hi
pr = cli_json('printings', '--card', 'Moonlit Broker')
assert pr['count'] == 2 and {p['set'] for p in pr['printings']} == {'LEG','MOD'}, pr
pt = cli_json('prices', '--sort', 'usd', '--currency', 'usd')
assert pt['count'] == 12 and pt['rows'][0]['name'] == 'Basic Isle', pt
hollow_row = next(r for r in pt['rows'] if r['name'] == 'Hollow Ember')
assert hollow_row['lowest_seen_across_sets']['usd'] == 0.04 and hollow_row['price_stats']['usd']['trend'] == 0.03, hollow_row
sets = cli_json('sets')
assert sets['count'] == 5 and any(s['code'] == 'LEG' for s in sets['sets']), sets

deck_v1 = cli_json('check-deck', deck_path, '--mode', 'v1')
assert deck_v1['legal'] is True and deck_v1['main_count'] == 13 and deck_v1['sideboard_count'] == 1 and not deck_v1['errors'], deck_v1
deck_v2 = cli_json('check-deck', deck_path, '--mode', 'v2')
assert deck_v2['legal'] is False and len(deck_v2['errors']) == 1 and 'Sunlit Archive' in deck_v2['errors'][0], deck_v2
deck_unknown = cli_json('check-deck', '-') if False else None
bad_deck_path = os.path.join(smoke, 'bad-deck.txt')
open(bad_deck_path, 'w').write('4 Not A Real Card\n')
bad_deck = cli_json('check-deck', bad_deck_path)
assert bad_deck['legal'] is False and 'unknown card' in bad_deck['errors'][0], bad_deck

export_path = os.path.join(smoke, 'export.json')
exp = cli_json('export', export_path)
assert exp['exported'] is True and os.path.exists(export_path), exp
exported = json.load(open(export_path))
assert exported['port'] == 'p12-heirloom' and len(exported['cards']) == 12 and len(exported['history']) == 54, exported.keys()

data2 = os.path.join(smoke, 'data2')
imp = cli_json('import', export_path, data_dir=data2)
assert imp['imported'] is True and imp['cards'] == 12, imp
st2 = cli_json('status', data_dir=data2)
assert st2['card_count'] == 12 and st2['history_observations'] == 54, st2
prov_text = open(os.path.join(data2, 'provenance.jsonl')).read()
assert 'embedded:fixtures/pricebook.json' in prov_text and 'cli:import:' in prov_text, prov_text

# Price rise import: monthly snapshot unchanged until refresh; v2 lowest seen stays .09.
update = {
  "observed_at": "2027-01-05",
  "cards": [{
    "name": "Moonlit Broker", "legacy_legal": True, "colors": ["B"], "mana_cost": "{1}{B}", "type": "Creature — Human Rogue",
    "printings": [
      {"set": "LEG", "collector_number": "109", "rarity": "Uncommon", "usd": 0.60, "tix": 0.35, "eur": 0.60},
      {"set": "MOD", "collector_number": "059", "rarity": "Uncommon", "usd": 0.95, "tix": 0.80, "eur": 0.85}
    ]
  }]
}
update_path = os.path.join(smoke, 'price-rise.json')
open(update_path, 'w').write(json.dumps(update))
imp2 = cli_json('import-pricebook', update_path)
assert imp2['imported'] is True and imp2['snapshot_unchanged_until_refresh'] is True, imp2
frozen = cli_json('legal', 'Moonlit Broker', '--mode', 'v1', '--month', '2026-12')
assert frozen['legal'] is True and frozen['live']['v1-mtgo']['legal'] is False, frozen
broker = cli_json('card', 'Moonlit Broker')
assert broker['lowest_seen_across_sets']['tix'] == 0.09 and broker['lowest_seen_across_sets']['usd'] == 0.19, broker
assert broker['heirloom_legal'] is True and broker['live']['v2']['legal'] is True, broker

ref = cli_json('refresh', '--month', '2027-01', '--note', 'smoke monthly refresh')
assert ref['refreshed'] is True and ref['month'] == '2027-01', ref
new = cli_json('legal', 'Moonlit Broker', '--mode', 'v1', '--month', '2027-01')
assert new['legal'] is False and 'tix=0.35>cap0.10' in new['reason'], new
old = cli_json('legal', 'Moonlit Broker', '--mode', 'v1', '--month', '2026-12')
assert old['legal'] is True, old
new_v2 = cli_json('legal', 'Moonlit Broker', '--mode', 'v2', '--month', '2027-01')
assert new_v2['legal'] is True, new_v2
upd = cli_json('updated')
assert upd['last_refresh_month'] == '2027-01' and upd['next_refresh'] == '2027-02-01' and upd['monthly_refresh'] is True, upd
snaps = cli_json('snapshots')
assert snaps['count'] == 2 and [s['month'] for s in snaps['snapshots']] == ['2026-12','2027-01'], snaps

admin = cli_json('admin', 'update', export_path, '--month', '2027-02')
assert admin['imported']['imported'] is True and admin['refresh']['refreshed'] is True and admin['refresh']['month'] == '2027-02', admin
imports = cli_json('admin', 'imports')
assert imports['count'] >= 3, imports
tmpl = cli_json('template')
assert 'cards' in tmpl and tmpl['cards'][0]['printings'], tmpl
bad_json_path = os.path.join(smoke, 'bad.json')
open(bad_json_path, 'w').write('{bad json')
badproc = cli('import-pricebook', bad_json_path, expect=1)
assert 'bad_request' in badproc.stderr, badproc.stderr
print('CLI smoke: version/status/policy/legal/v1-mtgo/v1-paper-eur/v1-mysql/v2/promo-precon/one-cheap/legal-list/trends/history/printings/prices/check-deck/export-import/monthly-refresh/admin-imports PASS')

# ---------------- HTTP smoke ----------------
http_data = os.path.join(smoke, 'http-data')
server = subprocess.Popen([bin_path, '--headless', '--data-dir', http_data, 'serve', '--addr', f'127.0.0.1:{port}'], stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
base = f'http://127.0.0.1:{port}'
def request(path, method='GET', body=None, headers=None):
    data_bytes = None
    hdrs = dict(headers or {})
    if body is not None:
        if isinstance(body, str):
            body = body.encode()
        data_bytes = body
    req = urllib.request.Request(base + path, data=data_bytes, method=method, headers=hdrs)
    try:
        with urllib.request.urlopen(req, timeout=5) as resp:
            return resp.status, resp.read()
    except urllib.error.HTTPError as e:
        return e.code, e.read()
def jget(path, code=200, **kw):
    status, raw = request(path, **kw)
    if status != code:
        raise SystemExit(f'HTTP {path}: expected {code}, got {status}: {raw[:500]!r}')
    return json.loads(raw)

try:
    deadline = time.time() + 20
    health = None
    while time.time() < deadline:
        try:
            status, raw = request('/healthz')
            if status == 200:
                health = json.loads(raw)
                break
        except Exception:
            pass
        time.sleep(0.1)
    if health is None:
        raise SystemExit('server did not become healthy: ' + (server.stderr.read() if server.stderr else ''))
    assert health['status'] == 'ok' and health['port'] == 'p12-heirloom' and health['runtime'] == 'rust-single-binary', health
    assert health['summary']['card_count'] == 12 and len(health['fixture_hashes']) == 3 and health['ui_assets'] == 1, health
    assert health['shared_ui_assets'] >= 1, health

    assert jget('/api/status')['card_count'] == 12
    assert jget('/api/policy')['count'] == 4
    assert jget('/api/sets')['count'] == 5
    assert jget('/api/updated')['next_refresh'] == '2027-01-01'
    assert jget('/api/cards')['count'] == 12
    assert jget('/api/cards?q=Ember')['count'] == 1
    assert jget('/api/cards/Hollow%20Ember')['heirloom_legal'] is True
    assert jget('/api/legal/Hollow%20Ember?mode=v1&policy=v1-mtgo')['legal'] is True
    assert jget('/api/legal/Promo%20Jewel?mode=v1')['legal'] is True
    assert 'promo_original_rarity' in jget('/api/legal/Promo%20Jewel?mode=v1')['reason']
    assert jget('/api/legal/Precon%20Crown?mode=v1')['legal'] is True
    assert jget('/api/legal/Verdant%20Pact?mode=v1&policy=v1-mysql')['legal'] is True
    assert jget('/api/legal/Verdant%20Pact?mode=v1&policy=v1-paper-eur')['legal'] is False
    assert jget('/api/legal/Titan%27s%20Requiem?mode=v2')['legal'] is False
    assert jget('/api/legal/Unprinted%20Legend?mode=both')['v2']['legal'] is True
    llv2 = jget('/api/legal-list?mode=v2&month=2026-12')
    assert llv2['count'] == 8 and len(llv2['hash']) == 64, llv2
    assert jget('/api/v2/legality-list?mode=v1&policy=v1-paper-eur')['count'] == 8
    assert jget('/api/legal-list?mode=both')['count'] == 6
    pt = jget('/api/prices/table?sort=usd&currency=usd')
    assert pt['count'] == 12 and pt['rows'][0]['name'] == 'Basic Isle', pt
    tr = jget('/api/prices/trends?card=Hollow%20Ember')
    assert tr['currencies']['usd']['trend'] == 0.03 and tr['currencies']['usd']['low'] == 0.02, tr
    assert jget('/api/history?card=Hollow%20Ember')['count'] == 9
    assert jget('/api/prices/history/Hollow%20Ember')['count'] == 9
    prs = jget('/api/printings?card=Moonlit%20Broker')
    assert prs['count'] == 2 and {p['set'] for p in prs['printings']} == {'LEG','MOD'}, prs
    assert jget('/api/v2/schema')['heirloom_rule'] == 'usd<=0.5 and tix<=0.2'
    v2legal = jget('/api/v2/cards?legal=1')
    assert v2legal['count'] == 8, v2legal
    v2card = jget('/api/v2/card/Unprinted%20Legend')
    assert v2card['heirloom_legal'] == 1 and v2card['v2']['legal'] is True and v2card['v1']['legal'] is False, v2card
    assert jget('/api/template')['cards'][0]['printings']
    assert jget('/api/export')['port'] == 'p12-heirloom'

    d1 = jget('/api/check-deck', method='POST', body=json.dumps({'deck': fixture_deck, 'mode': 'v1'}).encode(), headers={'Content-Type': 'application/json'})
    assert d1['legal'] is True and d1['main_count'] == 13, d1
    d2 = jget('/api/check-deck?mode=v2', method='POST', body=fixture_deck.encode())
    assert d2['legal'] is False and 'Sunlit Archive' in d2['errors'][0], d2
    bad = jget('/api/check-deck', code=400, method='POST', body=b'not a deck line')
    assert bad['error'] == 'bad_request', bad
    bad_mode = jget('/api/legal-list?mode=bad', code=400)
    assert bad_mode['error'] == 'bad_request', bad_mode
    nf = jget('/api/nope', code=404)
    assert nf['error'] == 'not_found', nf
    nfcard = jget('/api/cards/Nope', code=404)
    assert nfcard['error'] == 'card_not_found', nfcard
    bmonth = jget('/api/legal/Hollow%20Ember?month=2020-01', code=404)
    assert bmonth['error'] == 'snapshot_not_found', bmonth

    # HTTP import + refresh + admin update path
    http_pb = {
      'observed_at': '2027-01-20',
      'cards': [{'name': 'Http Imported', 'legacy_legal': False, 'colors': ['G'], 'mana_cost': '{G}', 'type': 'Instant',
                 'printings': [{'set': 'NEW', 'collector_number': '7', 'rarity': 'Common', 'usd': 0.30, 'tix': 0.10, 'eur': 0.20}]}]
    }
    imp = jget('/api/import/pricebook?source=smoke-http', method='POST', body=json.dumps(http_pb).encode(), headers={'Content-Type': 'application/json'})
    assert imp['imported'] is True and imp['provenance'] is True, imp
    assert jget('/api/v2/cards?q=Http%20Imported&legal=1')['count'] == 1
    assert jget('/api/cards/Http%20Imported')['lowest_seen_across_sets']['usd'] == 0.30
    ref = jget('/api/refresh?month=2027-01', method='POST', body=b'{}', headers={'Content-Type': 'application/json'})
    assert ref['refreshed'] is True and ref['month'] == '2027-01', ref
    assert jget('/api/legal/Http%20Imported?mode=v2&month=2027-01')['legal'] is True
    assert jget('/api/legal/Http%20Imported?mode=v1&month=2027-01')['legal'] is False
    assert jget('/api/updated')['last_refresh_month'] == '2027-01'
    admin_pb = {
      'observed_at': '2027-02-01',
      'cards': [{'name': 'Http Admin Updated', 'legacy_legal': True, 'colors': ['R'], 'mana_cost': '{R}', 'type': 'Instant',
                 'printings': [{'set': 'NEW', 'collector_number': '8', 'rarity': 'Common', 'usd': 0.04, 'tix': 0.02, 'eur': 0.10}]}]
    }
    admin = jget('/api/admin/update?month=2027-02', method='POST', body=json.dumps(admin_pb).encode(), headers={'Content-Type': 'application/json'})
    assert admin['imported']['imported'] is True and admin['refresh']['refreshed'] is True and admin['refresh']['month'] == '2027-02', admin
    assert jget('/api/legal/Http%20Admin%20Updated?mode=both&month=2027-02')['legal'] is True
    assert jget('/api/snapshots')['count'] == 3

    # UI routes
    for path in ['/', '/v1', '/v1/index', '/v1/search.php', '/v2', '/v2/index', '/index',
                 '/search?q=Ember&select=Heirloom', '/user/Guest', '/heirloom', '/heirloom?mode=v2',
                 '/check', '/prices', '/trends', '/history', '/sets', '/admin', '/card/Hollow%20Ember']:
        status, raw = request(path)
        html = raw.decode()
        if status != 200 or '<html' not in html or '/static/app.css' not in html:
            raise SystemExit(f'bad UI page {path}: status={status} body={html[:300]!r}')
    v1page = request('/v1?cardSearch=Ember&format=Heirloom')[1].decode()
    assert 'id="frmSearch"' in v1page and 'id="cardTable"' in v1page and 'Hollow Ember' in v1page
    assert "name=\"showOnlyNames\"" in v1page and 'Penny Dreadful' in v1page
    namespage = request('/v1?cardSearch=&showOnlyNames=1')[1].decode()
    assert '<table id="cardTable"><tbody>' in namespage and 'Moonlit Broker' in namespage and '<thead>' not in namespage
    filtered = request('/v1?cardSearch=&color[]=B&rarity[]=U')[1].decode()
    assert 'Moonlit Broker' in filtered and 'Obsidian Ledger' not in filtered and 'Hollow Ember' not in filtered
    v2page = request('/v2')[1].decode()
    assert 'name="select"' in v2page and 'Heirloom' in v2page and '/search' in v2page
    searchpage = request('/search?q=Unprinted&select=Heirloom')[1].decode()
    assert 'Search results for' in searchpage and 'Unprinted Legend' in searchpage
    assert "Titan's Requiem" not in request('/search?q=Titan&select=Heirloom')[1].decode()
    heirloom_page = request('/heirloom?mode=v2')[1].decode()
    assert 'legal-list' in heirloom_page and 'Hash' in heirloom_page and 'Unprinted Legend' in heirloom_page
    check_page = request('/check?mode=v1&deck=' + urllib.parse.quote(fixture_deck))[1].decode()
    assert 'LEGAL' in check_page and 'Hollow Ember' in check_page
    check_v2 = request('/check?mode=v2&deck=' + urllib.parse.quote(fixture_deck))[1].decode()
    assert 'ILLEGAL' in check_v2 and 'Sunlit Archive' in check_v2
    user = request('/user/Guest')[1].decode()
    assert 'User: Guest' in user
    home = request('/')[1].decode()
    assert 'Heirloom v1 + v2 Parity Port' in home and 'monthly refresh' in home
    cardpage = request('/card/Promo%20Jewel')[1].decode()
    assert 'promo_original_rarity' in cardpage and 'Printings and per-set prices' in cardpage
    css = request('/static/app.css')[1].decode()
    assert '@media' in css and 'overflow-wrap' in css and 'max-width: 720px' in css
    assert 'color-scheme' in css
    assert 'rust-embed' in request('/assets/README.txt')[1].decode()
    s404, raw404 = request('/nope')
    assert s404 == 404 and '404' in raw404.decode() and '<html' in raw404.decode()
    print('HTTP smoke: health/status/policy/cards/legal/legal-list/trends/history/printings/prices/v2-schema/v2-cards/check-deck/errors/import-refresh-admin/export/UI/assets/404 PASS')
finally:
    server.terminate()
    try:
        server.wait(timeout=5)
    except Exception:
        server.kill()
PY

bash "$ROOT/scripts/mutate-p12-heirloom.sh"
echo "P12 gate: PASS"
