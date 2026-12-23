#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
CRATE="crates/port-p46-mtg-to-xmage"

python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P46-mtg-to-xmage.csv')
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
inventory_ids = {f'P46-{i:02d}' for i in range(1, 16)}
if not inventory_ids.issubset(ids):
    sys.exit(f'missing inventory rows: {sorted(inventory_ids - ids)}')
if len(rows) != 22:
    sys.exit(f'expected 22 P46 rows, got {len(rows)}')
counts = {s: sum(r['status'] == s for r in rows) for s in ['pass','blocked','out-of-scope']}
print(f"parity rows: {len(rows)}; pass={counts['pass']} blocked={counts['blocked']} out={counts['out-of-scope']}")
PY

echo "no-network dependency check:"
if grep -nE '^(reqwest|ureq|isahc|surf|hyper|curl|attohttpc|minreq)[ =]' "$CRATE/Cargo.toml"; then
  echo "HTTP client dependency found — P46 must stay offline-only"
  exit 1
fi
if grep -rnE 'reqwest::|ureq::|isahc::|minreq::' "$CRATE/src" ; then
  echo "network client use found in P46 sources"
  exit 1
fi
echo "ok: no network client dependency or use"

echo "fixture hashes:"
sha256sum "$CRATE"/fixtures/*/*.json "$CRATE"/fixtures/*/*.html "$CRATE"/fixtures/*/decks/* \
  "$CRATE"/assets/* "$CRATE"/migrations/*.sql

cargo test -p port-p46-mtg-to-xmage --quiet
cargo build --release -p port-p46-mtg-to-xmage
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p46-mtg-to-xmage"
test -x "$BIN"

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p46-smoke.XXXXXX")"
cleanup() { rm -rf "$SMOKE_DIR"; }
trap cleanup EXIT

python3 - "$BIN" "$SMOKE_DIR" "$ROOT" <<'PY'
import hashlib, json, os, shutil, socket, sqlite3, subprocess, sys, time, urllib.error, urllib.request

BIN, SMOKE, ROOT = sys.argv[1], sys.argv[2], os.path.abspath(sys.argv[3])
crate = os.path.join(ROOT, 'crates', 'port-p46-mtg-to-xmage')
fixtures = os.path.join(crate, 'fixtures')
home = os.path.join(SMOKE, 'home'); os.makedirs(home, exist_ok=True)
env = os.environ.copy(); env['HOME'] = home
cli_data = os.path.join(SMOKE, 'cli_data')
http_data = os.path.join(SMOKE, 'http_data')
legacy_out = os.path.join(SMOKE, 'legacy_out')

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

# --- version / help / sources ---------------------------------------------
ver = subprocess.run([BIN, '--version'], capture_output=True, text=True, env=env)
assert ver.returncode == 0 and 'port-p46-mtg-to-xmage' in ver.stdout, ver.stdout
help_text = run(['help-legacy'], parse=False).stdout
for token in ['-moxfield username', '-mtggoldfish username', '-archidekt username',
              '-tappedout username', '-o path', '-v', 'MTG-To-Xmage']:
    assert token in help_text, f'missing {token!r} in legacy help'
# Upstream `program.py --help` / `-h` prints the legacy argparse help; subcommand help stays clap.
for help_arg in (['--help'], ['-h']):
    hproc = subprocess.run([BIN] + help_arg, capture_output=True, text=True, env=env)
    assert hproc.returncode == 0 and 'MTG-To-Xmage | Download your online MTG decks' in hproc.stdout, hproc.stdout
    assert '-moxfield username' in hproc.stdout and 'usage: port-p46-mtg-to-xmage' in hproc.stdout, hproc.stdout
fetch_help = subprocess.run([BIN, 'fetch', '--help'], capture_output=True, text=True, env=env)
assert fetch_help.returncode == 0 and 'Usage: port-p46-mtg-to-xmage fetch' in fetch_help.stdout, fetch_help.stdout
src = run(['sources'])
assert src['count'] == 4
for entry in src['sources']:
    assert entry['network_fetch'] is False and entry['mode'] == 'fixture-or-user-payload'
    assert entry['public_only_note']
assert [s['id'] for s in src['sources']] == ['moxfield', 'mtggoldfish', 'archidekt', 'tappedout']

# --- seeded fixture decks in a fresh data dir ------------------------------
deck_data = run(['decks', 'list'])
assert deck_data['count'] == 5, deck_data
by_key = {(d['source'], d['username'], d['deck_id']): d for d in deck_data['decks']}
assert by_key[('moxfield', 'fixture_mage', 'arcades-aggro')]['format'] == 'commander'
assert by_key[('moxfield', 'fixture_mage', 'arcades-aggro')]['card_count'] == 8
assert by_key[('moxfield', 'fixture_mage', 'arcades-aggro')]['problematic_count'] == 1
assert by_key[('moxfield', 'fixture_mage', 'fixture-modern')]['card_count'] == 10
assert by_key[('mtggoldfish', 'fixture_mage', '1234567')]['format'] == 'modern'
assert by_key[('mtggoldfish', 'fixture_mage', '1234567')]['name'] == 'Goldfish Goblins'
assert by_key[('archidekt', 'fixture_mage', '101')]['format'] == 'commander'
assert by_key[('tappedout', 'fixture_mage', 'fixture-tappedout-deck')]['format'] == 'commander'
assert all(d['origin'] == 'fixture' for d in deck_data['decks'])

# fixture hash table (9 authored fixtures embedded)
prov = run(['provenance'])
assert len(prov['fixture_hashes']) == 9
assert prov['count'] >= 5
names = {f['name'] for f in prov['fixture_hashes']}
assert 'fixtures/moxfield/user_decks.json' in names and 'fixtures/tappedout/user_decks.html' in names
mox_sha = hashlib.sha256(open(os.path.join(fixtures, 'moxfield', 'user_decks.json'), 'rb').read()).hexdigest()
assert any(f['sha256'] == mox_sha for f in prov['fixture_hashes'])

# --- fetch each source -----------------------------------------------------
mox = run(['fetch', 'moxfield', 'fixture_mage', '--out', os.path.join(SMOKE, 'cli_out'), '--json'])
assert mox['schema'] == 'p46-fetch-v1' and mox['source'] == 'moxfield' and mox['username'] == 'fixture_mage'
assert mox['count'] == 2 and mox['cards'] == 18 and mox['problematic'] == 1, mox
assert mox['public_only_note'] == 'Only public decks are searchable in Moxfield'
paths = {d['deck_id']: d for d in mox['decks']}
arc = paths['arcades-aggro']
assert arc['format'] == 'commander' and arc['cards'] == 8 and arc['problematic'] == ['Bonecrusher Giant // Stomp']
assert arc['path'].endswith(os.path.join('commander', 'Arcades Aggro.dck')), arc['path']
assert arc['public_url'] == 'https://www.moxfield.com/decks/arcades-aggro'
dck = open(arc['path'], 'r').read()
assert dck == '4 [21:123] Lightning Bolt\n2 [ELD:115] Bonecrusher Giant\n1 [M21:456] Fire // Ice\nSB: 1 [M19:212] Arcades, the Strategist\n', dck
assert arc['dck_sha256'] == hashlib.sha256(dck.encode()).hexdigest()
modern = paths['fixture-modern']
assert modern['path'].endswith(os.path.join('modern', 'Fixture Modern.dck')), modern['path']
assert open(modern['path'], 'r').read() == '4 [M19:314] Llanowar Elves\n4 [M21:159] Shock\nSB: 2 [M21:96] Duress\n'

gf = run(['fetch', 'mtggoldfish', 'fixture_mage', '--out', os.path.join(SMOKE, 'cli_out'), '--json'])
assert gf['count'] == 1
assert gf['decks'][0]['format'] == 'modern', gf['decks'][0]
assert gf['decks'][0]['path'] == os.path.join(os.path.join(SMOKE, 'cli_out'), 'MtgGoldfish', 'modern', 'Goldfish Goblins.dck'), gf['decks'][0]['path']
assert 'SB: 2' in open(gf['decks'][0]['path'], 'r').read()

arch = run(['fetch', 'archidekt', 'fixture_mage', '--out', os.path.join(SMOKE, 'cli_out'), '--json'])
assert arch['count'] == 1 and arch['decks'][0]['format'] == 'commander'
assert arch['decks'][0]['path'] == os.path.join(SMOKE, 'cli_out', 'Archidekt', 'commander', 'Archidekt Control.dck')
assert 'SB: 1' in open(arch['decks'][0]['path'], 'r').read()

tapped = run(['fetch', 'tappedout', 'fixture_mage', '--out', os.path.join(SMOKE, 'cli_out'), '--json'])
assert tapped['count'] == 1 and tapped['decks'][0]['format'] == 'commander'
assert tapped['decks'][0]['path'] == os.path.join(SMOKE, 'cli_out', 'Tappedout', 'commander', 'Tappedout Dragons.dck')

# modern fetch accepts the legacy short -o flag (and --output alias)
short_out = os.path.join(SMOKE, 'short_out')
short_fetch = run(['fetch', 'archidekt', 'fixture_mage', '-o', short_out, '--json'])
assert short_fetch['out_dir'] == short_out and short_fetch['count'] == 1, short_fetch
assert os.path.isfile(os.path.join(short_out, 'Archidekt', 'commander', 'Archidekt Control.dck'))

# --- public-only / bad-source errors --------------------------------------
bad_source = run(['fetch', 'bogus', 'fixture_mage'], expect=1, parse=False)
assert 'bad_source' in bad_source.stderr and 'moxfield' in bad_source.stderr, bad_source.stderr
nobody = run(['fetch', 'moxfield', 'nobody_here'], expect=1, parse=False)
assert 'not_found' in nobody.stderr and 'Only public decks are searchable in Moxfield' in nobody.stderr, nobody.stderr
nobody_gf = run(['fetch', 'mtggoldfish', 'nobody_here'], expect=1, parse=False)
assert 'Only legal decks are searchable in MtgGoldfish' in nobody_gf.stderr, nobody_gf.stderr

# --- legacy single-dash mode + -o + -v + saved usernames -------------------
leg = subprocess.run([BIN, '--data-dir', cli_data, '-moxfield', 'fixture_mage', '-o', legacy_out, '-v'],
                     capture_output=True, text=True, env=env)
assert leg.returncode == 0, leg.stderr
assert leg.stdout.startswith('Starting Moxfield | fixture_mage'), leg.stdout
assert 'saved' in leg.stdout and 'Arcades Aggro.dck' in leg.stdout, leg.stdout
assert '2 decks converted' in leg.stdout, leg.stdout
assert '1 card(s) might not have been imported incorrectly, check your deck.' in leg.stdout, leg.stdout
assert os.path.isfile(os.path.join(legacy_out, 'commander', 'Arcades Aggro.dck'))
assert os.path.isfile(os.path.join(legacy_out, 'modern', 'Fixture Modern.dck'))
leg_gf = subprocess.run([BIN, '--data-dir', cli_data, '-mtggoldfish', 'fixture_mage', '-vv', '-o', legacy_out],
                        capture_output=True, text=True, env=env)
assert leg_gf.returncode == 0 and 'Starting MtgGoldfish | fixture_mage' in leg_gf.stdout, leg_gf.stdout
assert 'https://www.mtggoldfish.com/deck/1234567' in leg_gf.stdout, leg_gf.stdout

# no-flag mode: fresh config prints legacy help; saved config runs every saved source
no_flags_dir = os.path.join(SMOKE, 'no_flags_data')
empty_run = subprocess.run([BIN, '--data-dir', no_flags_dir], capture_output=True, text=True, env=env)
assert empty_run.returncode == 0 and 'usage: port-p46-mtg-to-xmage' in empty_run.stdout, empty_run.stdout
assert '-tappedout username' in empty_run.stdout, empty_run.stdout
run(['config', 'set', 'moxfield', 'fixture_mage'], data_dir=no_flags_dir, parse=False)
run(['config', 'set', 'folder', os.path.join(SMOKE, 'no_flags_out')], data_dir=no_flags_dir, parse=False)
saved_run = subprocess.run([BIN, '--data-dir', no_flags_dir], capture_output=True, text=True, env=env)
assert saved_run.returncode == 0, saved_run.stderr
assert saved_run.stdout.startswith('Starting Moxfield | fixture_mage'), saved_run.stdout
assert '2 decks converted' in saved_run.stdout, saved_run.stdout
assert os.path.isfile(os.path.join(SMOKE, 'no_flags_out', 'commander', 'Arcades Aggro.dck'))
explicit_run = subprocess.run([BIN, '--data-dir', no_flags_dir, 'run'], capture_output=True, text=True, env=env)
assert explicit_run.returncode == 0 and '2 decks converted' in explicit_run.stdout, explicit_run.stdout

# --- config ----------------------------------------------------------------
cfg = run(['config', 'list'])
assert cfg['config']['moxfield'] == 'fixture_mage' and cfg['config']['mtggoldfish'] == 'fixture_mage'
assert cfg['keys'] == ['folder', 'moxfield', 'mtggoldfish', 'archidekt', 'tappedout']
assert cfg['file'].endswith('config.json')
cfg_file = os.path.join(cli_data, 'config.json')
raw_cfg = open(cfg_file, 'r').read()
assert raw_cfg.startswith('{\n    "folder": ""') and json.loads(raw_cfg)['folder'] == '', raw_cfg[:80]
setf = run(['config', 'set', 'folder', os.path.join(SMOKE, 'cfg_target')])
assert setf['updated'] is True and setf['key'] == 'folder'
assert json.loads(open(cfg_file).read())['folder'] == os.path.join(SMOKE, 'cfg_target')
assert run(['config', 'get', 'folder'], parse=False).stdout.strip() == os.path.join(SMOKE, 'cfg_target')
assert run(['config', 'get', 'moxfield'], parse=False).stdout.strip() == 'fixture_mage'
run(['config', 'set', 'nope', 'x'], expect=1, parse=False)
run(['config', 'set', 'folder', 'a\nb'], expect=1, parse=False)
cfg_fetch = run(['fetch', 'moxfield', 'fixture_mage', '--json'])
assert cfg_fetch['out_dir'] == os.path.join(SMOKE, 'cfg_target')
assert os.path.isfile(os.path.join(SMOKE, 'cfg_target', 'modern', 'Fixture Modern.dck'))

# --- config file wins on open (legacy edited config.json) ------------------
edited = json.loads(open(cfg_file).read())
edited['archidekt'] = 'edited_user'
open(cfg_file, 'w').write(json.dumps(edited, indent=4))
assert run(['config', 'get', 'archidekt'], parse=False).stdout.strip() == 'edited_user'

# --- import-deck (permission-mode payload) ---------------------------------
eng_raw = open(os.path.join(fixtures, 'moxfield', 'decks', 'fixture-modern.json')).read()
imp = run(['import-deck', 'moxfield', 'importer', 'paid-deck', '--file',
           os.path.join(fixtures, 'moxfield', 'decks', 'fixture-modern.json'),
           '--name', 'Imported Fixture', '--out', os.path.join(SMOKE, 'imp_out')])
assert imp['imported'] is True and imp['cards'] == 10 and imp['name'] == 'Imported Fixture'
assert imp['path'] == os.path.join(SMOKE, 'imp_out', 'modern', 'Imported Fixture.dck'), imp['path']
assert imp['sha256'] == hashlib.sha256(eng_raw.encode()).hexdigest()
assert 'import' in imp['origin']
bad_payload_file = os.path.join(SMOKE, 'bad.json')
open(bad_payload_file, 'w').write('{"format":"modern","mainboard":{}}')
bad_imp = run(['import-deck', 'moxfield', 'importer', 'empty', '--file', bad_payload_file], expect=1, parse=False)
assert 'no mainboard cards' in bad_imp.stderr, bad_imp.stderr
bad_src_imp = run(['import-deck', 'nope', 'importer', 'x', '--file', bad_payload_file], expect=1, parse=False)
assert 'bad_source' in bad_src_imp.stderr, bad_src_imp.stderr

# --- decks get / filters / sqlite -----------------------------------------
imp_deck = run(['decks', 'list', '--source', 'moxfield', '--username', 'importer'])
assert imp_deck['count'] == 1 and imp_deck['decks'][0]['deck_id'] == 'paid-deck'
one = run(['decks', 'get', str(imp_deck['decks'][0]['id'])])
assert one['name'] == 'Imported Fixture' and one['dck_content'].startswith('4 [M19:314] Llanowar Elves')
run(['decks', 'get', '99999'], expect=1, parse=False)
db = sqlite3.connect(os.path.join(cli_data, 'port.sqlite3'))
assert db.execute('SELECT COUNT(*) FROM decks').fetchone()[0] == 6
assert db.execute('SELECT COUNT(*) FROM imports').fetchone()[0] == 1
assert db.execute('SELECT COUNT(*) FROM config').fetchone()[0] == 5
db.close()

# --- wrappers --------------------------------------------------------------
wrap_dir = os.path.join(SMOKE, 'wrappers')
wr = run(['install-wrappers', '--dir', wrap_dir, '--binary', '/opt/bin/port-p46-mtg-to-xmage'])
assert wr['written'] is True
desktop = open(os.path.join(wrap_dir, 'download-decks.desktop')).read()
bat = open(os.path.join(wrap_dir, 'download-decks.bat')).read()
assert '/opt/bin/port-p46-mtg-to-xmage' in desktop and '/opt/bin/port-p46-mtg-to-xmage' in bat
assert 'Exec=' in desktop or 'exec=' in desktop

# --- export / import state -------------------------------------------------
state_file = os.path.join(SMOKE, 'state.json')
exp = run(['export', state_file])
assert exp['exported'] is True and exp['decks'] == 6
state = json.load(open(state_file))
assert state['schema'] == 'p46-state-v1' and state['count'] == 6
assert state['config']['moxfield'] == 'fixture_mage'
cli_imp_data = os.path.join(SMOKE, 'cli_imp_data')
im = run(['import', state_file], data_dir=cli_imp_data)
assert im['imported'] is True and im['deck_count'] == 6 and im['card_count'] > 40, im
assert run(['decks', 'list'], data_dir=cli_imp_data)['count'] == 6
bad_state = os.path.join(SMOKE, 'bad_state.json')
open(bad_state, 'w').write('{"schema":"unknown"}')
run(['import', bad_state], data_dir=cli_imp_data, expect=1, parse=False)

# --- HTTP + embedded UI walk ------------------------------------------------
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
    assert health['status'] == 'ok' and health['port'] == 'p46-mtg-to-xmage'
    assert health['runtime'] == 'rust-single-binary'
    assert health['decks'] == 5 and health['imports'] == 0 and health['routes'] == 18
    assert health['ui_assets'] == 3 and health['shared_ui_assets'] >= 1
    assert health['fixture_count'] == 9

    _, html = http_request('GET', '/')
    _, js = http_request('GET', '/assets/app.js')
    _, css = http_request('GET', '/assets/style.css')
    _, js_alias = http_request('GET', '/app.js')
    _, css_alias = http_request('GET', '/style.css')
    assert js_alias == js and css_alias == css
    assert '<meta name="viewport"' in html and 'MTG-To-XMage' in html
    assert 'aria-live' in html and 'role="status"' in html
    assert 'fetchForm' in html and 'importForm' in html and 'decksTable' in html and 'configForm' in html
    assert 'deckFilterForm' in html and 'deckDetail' in html and 'importsTable' in html and 'skip-link' in html
    assert 'scope="col"' in html
    assert '/api/fetch' in js and '/api/import-deck' in js and '/api/config/set' in js
    assert '/api/imports' in js and 'showDeck' in js and 'downloadDckButton' in js and 'deckFilterForm' in js
    assert 'prefers-reduced-motion' in css and 'focus-visible' in css
    assert 'minmax(0, 1fr)' in css and 'color: #e8eef4' in css and '(max-width: 720px)' in css
    assert '.skip-link' in css and '.table-wrap' in css and '#deckDetailContent' in css
    for asset in (html, js, css):
        assert 'http://' not in asset and 'https://' not in asset, 'external URL in UI asset'

    st, _ = http_request('GET', '/api/status')
    assert st['port'] == 'p46-mtg-to-xmage' and st['counts']['decks'] == 5
    assert st['sources'] == ['moxfield', 'mtggoldfish', 'archidekt', 'tappedout'] and st['fixture_count'] == 9

    sources_http, _ = http_request('GET', '/api/sources')
    assert sources_http['count'] == 4

    fetched, _ = http_request('POST', '/api/fetch', {'source': 'archidekt', 'username': 'fixture_mage'})
    assert fetched['count'] == 1 and fetched['decks'][0]['format'] == 'commander'
    http_request('POST', '/api/fetch', {'source': 'bogus', 'username': 'x'}, expect=400)
    http_request('POST', '/api/fetch', {'source': 'moxfield', 'username': 'nobody_here'}, expect=404)
    http_request('POST', '/api/fetch', {}, expect=400)
    http_request('POST', '/api/fetch', 'not json', expect=400)

    imported, _ = http_request('POST', '/api/import-deck', {
        'source': 'moxfield', 'username': 'importer', 'deck_id': 'http-deck',
        'name': 'HTTP Fixture', 'payload': eng_raw,
    })
    assert imported['imported'] is True and imported['cards'] == 10 and imported['name'] == 'HTTP Fixture'
    assert imported['path'].endswith(os.path.join('modern', 'HTTP Fixture.dck'))
    http_request('POST', '/api/import-deck', {
        'source': 'moxfield', 'username': 'importer', 'deck_id': 'bad', 'payload': '{"format":"modern","mainboard":{}}',
    }, expect=400)
    http_request('POST', '/api/import-deck', {'source': 'moxfield'}, expect=400)
    http_request('POST', '/api/import-deck', {'source': 'nope', 'username': 'u', 'deck_id': 'd', 'payload': eng_raw}, expect=400)
    bad_http, _ = http_request('POST', '/api/import-deck', {'source': 'moxfield'}, expect=400)
    assert bad_http['error'] == 'bad_request', bad_http
    assert bad_http['detail'] == 'import-deck requires source, username, deck_id and payload', bad_http

    decks_http, _ = http_request('GET', '/api/decks')
    assert decks_http['count'] == 6
    filtered_http, _ = http_request('GET', '/api/decks?source=archidekt&username=fixture_mage')
    assert filtered_http['count'] == 1 and filtered_http['decks'][0]['deck_id'] == '101', filtered_http
    one_http, _ = http_request('GET', f"/api/decks/{decks_http['decks'][0]['id']}")
    assert 'dck_content' in one_http
    http_request('GET', '/api/decks/99999', expect=404)

    cfg_http, _ = http_request('GET', '/api/config')
    assert cfg_http['config']['archidekt'] == 'fixture_mage'
    hset, _ = http_request('POST', '/api/config/set', {'key': 'folder', 'value': os.path.join(SMOKE, 'http_out')})
    assert hset['updated'] is True
    http_request('POST', '/api/config/set', {'key': 'nope', 'value': 'x'}, expect=400)
    http_request('POST', '/api/config/set', {'key': 'folder', 'value': 'a\nb'}, expect=400)
    http_request('POST', '/api/config/set', {'key': 'folder'}, expect=400)
    cfg_http2, _ = http_request('GET', '/api/config')
    assert cfg_http2['config']['folder'] == os.path.join(SMOKE, 'http_out')
    assert json.loads(open(os.path.join(http_data, 'config.json')).read())['folder'] == os.path.join(SMOKE, 'http_out')

    prov_http, _ = http_request('GET', '/api/provenance')
    assert len(prov_http['fixture_hashes']) == 9 and prov_http['count'] >= 3
    imports_http, _ = http_request('GET', '/api/imports')
    assert imports_http['count'] == 1 and imports_http['imports'][0]['deck_count'] == 1
    help_http, _ = http_request('GET', '/api/help')
    assert '-moxfield' in help_http['options'] and 'XMage' in help_http['help']

    exported, _ = http_request('GET', '/api/export')
    assert exported['schema'] == 'p46-state-v1' and exported['count'] == 6
    reimported, _ = http_request('POST', '/api/import', exported)
    assert reimported['imported'] is True and reimported['deck_count'] == 6
    http_request('POST', '/api/import', {'schema': 'nope'}, expect=400)
    http_request('POST', '/api/import', 'not json', expect=400)

    http_request('GET', '/api/does-not-exist', expect=404)
    http_request('GET', '/nope', expect=404)
finally:
    server.terminate()
    try:
        server.wait(timeout=5)
    except subprocess.TimeoutExpired:
        server.kill()
    server.wait()

print('smoke walk: CLI + legacy flags + HTTP + UI + provenance PASSED')
PY

echo "mutation battery:"
bash scripts/mutate-p46-mtg-to-xmage.sh

echo "PASS"
