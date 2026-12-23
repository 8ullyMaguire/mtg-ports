#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="$ROOT/target"

python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P38-wordpress-mtg-tooltips.csv')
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
if len(rows) != 16:
    sys.exit(f'expected 16 P38 inventory rows, got {len(rows)}')
ids = [r['id'] for r in rows]
if ids != [f'P38-{i:02d}' for i in range(1, 17)]:
    sys.exit(f'unexpected ids: {ids}')
counts = {s: sum(r['status'] == s for r in rows) for s in allowed}
if counts['pass'] != 14 or counts['blocked'] != 0 or counts['out-of-scope'] != 2:
    sys.exit(f'unexpected counts: {counts}')
print(f'parity rows: {len(rows)}; pass={counts["pass"]} blocked={counts["blocked"]} out={counts["out-of-scope"]}')
PY

echo "fixture hashes:"
sha256sum crates/port-p38-wordpress-mtg-tooltips/fixtures/* \
  crates/port-p38-wordpress-mtg-tooltips/migrations/0001_init.sql \
  crates/port-p38-wordpress-mtg-tooltips/assets/*

cargo test -p port-p38-wordpress-mtg-tooltips --quiet
cargo build --release -p port-p38-wordpress-mtg-tooltips
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p38-wordpress-mtg-tooltips"
test -x "$BIN"

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p38-smoke.XXXXXX")"
cleanup() { rm -rf "$SMOKE_DIR"; }
trap cleanup EXIT

python3 - "$BIN" "$SMOKE_DIR" <<'PY'
import hashlib, json, os, re, socket, stat, subprocess, sys, time, urllib.error, urllib.parse, urllib.request

bin_path, smoke = sys.argv[1], sys.argv[2]
root = os.getcwd()
crate = os.path.join(root, 'crates', 'port-p38-wordpress-mtg-tooltips')
fixtures = os.path.join(crate, 'fixtures')
examples = json.load(open(os.path.join(fixtures, 'examples.json')))['examples']
expected_render = open(os.path.join(fixtures, 'expected_render.html')).read()
deck_example = next(e for e in examples if e['id'] == 'deck_title_escape')
card_example = next(e for e in examples if e['id'] == 'card_arena')
expected_hashes = {
    'cards_p01.jsonl': '6dd378540dacb92f95b7bc1fac74589a2ac3c7a05f1a5d9df075a99ccd0c5fcf',
    'cards_p27.json': '573129d3512c20e5b3d48f5b71678530fed53d58901aca2c606cb8506b04f2c7',
    'examples.json': '0383a820c25982d89d42906d6d22570fbf5644adae9a4e89b32be65614bf9d48',
    'expected_render.html': '805f3f8eaeba9963133bbaf6013f1a373df647ad9596c3305232a931cf8ad345',
    'sets.json': '2c6aabda5d358ce5060cd0f6409235f93a0be10c289b6d143ecad229bf3c3f1f',
}
for name, want in expected_hashes.items():
    got = hashlib.sha256(open(os.path.join(fixtures, name), 'rb').read()).hexdigest()
    assert got == want, (name, got, want)
data = os.path.join(smoke, 'cli-data')

def cli(*args, expect=0, raw=False, data_dir=None, input_text=None):
    cmd = [bin_path, '--headless', '--data-dir', data_dir or data, *args]
    proc = subprocess.run(cmd, capture_output=True, text=True, input=input_text)
    if proc.returncode != expect:
        raise SystemExit(f'CLI failed {cmd}: rc={proc.returncode} stdout={proc.stdout!r} stderr={proc.stderr!r}')
    if expect != 0:
        return proc
    if raw:
        return proc.stdout
    return json.loads(proc.stdout) if proc.stdout.strip() else None

# --- CLI walk (release binary, fresh --data-dir) ---
ver = subprocess.run([bin_path, '--version'], capture_output=True, text=True, check=True).stdout.strip()
assert ver == 'port-p38-wordpress-mtg-tooltips 0.1.0', ver
status = cli('status')
assert status['port'] == 'p38-wordpress-mtg-tooltips' and status['runtime'] == 'rust-single-binary'
assert status['cards'] == 40 and status['sets'] == 8 and status['cards_with_image'] == 11, status
assert status['source_policy']['php_runtime'] is False and status['source_policy']['network'] is False
assert status['source_policy']['scraping'] is False and status['source_policy']['wordpress_runtime'] is False
assert len(status['fixtures']) == 5
assert len(fixtures_hash := cli('fixtures')['fixtures']) == 5
assert {f['path'] for f in fixtures_hash} == {f'fixtures/{n}' for n in expected_hashes}
prov_lines = [l for l in open(os.path.join(data, 'provenance.jsonl')).read().splitlines() if l.strip()]
assert len(prov_lines) == 3, prov_lines
assert all(('seed:fixtures/' in l) for l in prov_lines), prov_lines

# Card index / tooltip reads.
cards = cli('cards', '--q', 'damage')
assert cards['total'] >= 1 and any(c['name'] == 'Lightning Bolt' for c in cards['cards'])
assert cli('cards', '--set', 'GK1')['total'] == 1
assert cli('cards', '--set', 'gk1', '--nr', '57')['cards'][0]['name'] == 'Abrupt Decay'
assert cli('cards', '--limit', '2', '--offset', '1')['count'] == 2
bad = cli('cards', '--limit', '0', expect=1)
assert 'bad_query:' in bad.stderr
decay = cli('card', 'Abrupt Decay', '--set', 'GK1', '--nr', '57')
assert decay['found'] is True and decay['printing_matched'] is True
assert decay['set'] == 'gk1' and decay['set_name'] == 'GRN Guild Kit'
assert decay['type_line'] == 'Instant' and 'Destroy target' in decay['oracle_text']
assert decay['image_uri'].startswith('https://cards.scryfall.io/')
assert decay['deckbox_url'] == 'https://deckbox.org/mtg/Abrupt Decay?set=GK1&nr=57'
bolt = cli('card', 'Lightning Bolt')
assert bolt['found'] is True and bolt['type_line'] == 'Instant' and '3 damage' in bolt['oracle_text']
assert bolt['image_uri'] is None and bolt['image']['available'] is False
missing = cli('card', 'Nonexistent Card', expect=1)
assert 'not_found:' in missing.stderr
tip = cli('tooltip', 'Abrupt Decay', '--set', 'GK1', '--nr', '57')
assert tip['found'] is True and tip['printing_matched'] is True and tip['image']['available'] is True
assert tip['type_line'] == 'Instant' and 'Destroy target' in tip['oracle_text']
fallback = cli('tooltip', 'Lightning Bolt', '--set', 'M10', '--nr', '146')
assert fallback['found'] is True and fallback['printing_matched'] is False and fallback['type_line'] == 'Instant'
unknown = cli('tooltip', 'Nonexistent Card')
assert unknown['found'] is False and unknown['type_line'] is None and unknown['oracle_text'] is None
assert unknown['image_uri'] is None and unknown['image']['available'] is False
tip_html = cli('tooltip', 'Abrupt Decay', '--set', 'GK1', '--nr', '57', '--format', 'html', raw=True)
assert 'deckbox_local_tooltip' in tip_html and 'tooltip-image' in tip_html

# Shortcode rendering (byte parity against fixture).
assert cli('render', card_example['shortcode'], '--format', 'html', raw=True) == (
    '<a class="deckbox_link" target="_blank" href="https://deckbox.org/mtg/Abrupt Decay?set=GK1&amp;nr=57">Abrupt Decay</a>'
)
assert cli('render-card', 'Mountain (FIN)', '--format', 'html', raw=True) == (
    '<a class="deckbox_link" target="_blank" href="https://deckbox.org/mtg/Mountain?set=FIN">Mountain</a>'
)
emb = cli('render-card', 'Lightning Bolt', '--style', 'embedded', '--format', 'html', raw=True)
assert 'https://deckbox.org/mtg/Lightning Bolt/tooltip' in emb
deck_file = os.path.join(smoke, 'deck-example.txt')
open(deck_file, 'w').write(deck_example['shortcode'])
rendered_deck = cli('render', '--file', deck_file, '--format', 'html', raw=True)
assert rendered_deck == expected_render, rendered_deck[:300]
assert cli('render', '[d]4 Sol Ring[/d]', '--format', 'html', raw=True).startswith(
    '<table class="mtg_deck mtg_deck_tooltip"'
)
parsed = cli('parse', '[card]Lightning Bolt[/card] and [c]Mountain (FIN)[/c]')
assert parsed['count'] == 2 and parsed['shortcodes'][1]['parsed']['set'] == 'FIN'
parsed_deck = cli('parse', deck_example['shortcode'])
assert parsed_deck['shortcodes'][0]['parsed']['categories'][0]['name'] == 'Creatures'
ex = cli('examples')
assert ex['count'] == 9
ex_deck = next(e for e in ex['examples'] if e['id'] == 'deck_title_escape')
assert ex_deck['html'] == expected_render

# Settings CLI + persistence.
settings = cli('settings')
assert settings['raw']['tooltip'][0] == {'style': 0, 'deck_width': 510, 'font_size': 100, 'line_height': 140}
assert settings['effective']['style'] == 'tooltip'
changed = cli('set-settings', '--style', 'embedded', '--deck-width', '600', '--font-size', '90', '--line-height', '120')
assert changed['changed'] is True and changed['message'] == 'settings saved'
assert changed['settings']['effective']['style'] == 'embedded'
deck_html = cli('render', '[deck]4 Lightning Bolt[/deck]', '--format', 'html', raw=True)
assert 'mtg_deck_embedded' in deck_html and 'max-width:600px;font-size:90%;line-height:120%' in deck_html
same = cli('set-settings', '--style', 'embedded', '--deck-width', '600', '--font-size', '90', '--line-height', '120')
assert same['changed'] is False and same['message'] is None
# absint + empty fallback behavior via CLI values
weird = cli('set-settings', '--style=tooltip', '--deck-width=-700', '--font-size=abc', '--line-height=0')
assert weird['settings']['raw']['tooltip'][0]['deck_width'] == 700
assert weird['settings']['raw']['tooltip'][0]['font_size'] == 100
assert weird['settings']['raw']['tooltip'][0]['line_height'] == 140
assert cli('reset-settings')['settings']['raw']['tooltip'][0]['style'] == 0

# Import / export / provenance / bad input.
payload_file = os.path.join(smoke, 'import-card.json')
payload = json.dumps([{
    'name': 'Smoke User Card', 'set': 'tst', 'collector_number': '7',
    'type_line': 'Instant', 'oracle_text': 'Draw a card.', 'mana_cost': '{1}{U}', 'cmc': 2
}])
open(payload_file, 'w').write(payload)
imp = cli('import', payload_file)
assert imp['inserted'] == 1 and imp['updated'] == 0 and imp['cards'] == 41
assert imp['sha256'] == hashlib.sha256(payload.encode()).hexdigest()
prov_text = open(os.path.join(data, 'provenance.jsonl')).read()
assert 'cli:import:' in prov_text and imp['sha256'] in prov_text
bad_file = os.path.join(smoke, 'bad-import.json')
open(bad_file, 'w').write('[{"name":"No Data"}]')
bad_imp = cli('import', bad_file, expect=1)
assert 'bad_request:' in bad_imp.stderr
assert cli('status')['cards'] == 41
export_file = os.path.join(smoke, 'export.json')
exp = cli('export', '--out', export_file)
assert exp['exported'] is True and exp['cards'] == 41
export_doc = json.load(open(export_file))
assert export_doc['format'] == 'mtg-ports-p38-export' and len(export_doc['cards']) == 41
assert export_doc['settings']['tooltip'][0]['style'] == 0
# Global --export flag also works.
open(export_file, 'w').write('')
g = cli('--export', export_file)
assert g['exported'] is True and g['cards'] == 41
# 0700 dir / 0600 sqlite modes.
assert stat.S_IMODE(os.stat(data).st_mode) == 0o700
assert stat.S_IMODE(os.stat(os.path.join(data, 'port.sqlite3')).st_mode) == 0o600
print('CLI walk PASS (release binary, fixtures, card/tooltip reads, byte-exact render, settings, import/export, provenance, modes)')

# --- HTTP walk (fresh data dir) ---
def free_port():
    s = socket.socket()
    s.bind(('127.0.0.1', 0))
    p = s.getsockname()[1]
    s.close()
    return p

def wait_health(port):
    last = None
    for _ in range(80):
        try:
            with urllib.request.urlopen(f'http://127.0.0.1:{port}/healthz', timeout=1) as r:
                if r.status == 200:
                    return json.loads(r.read())
        except Exception as e:
            last = e
        time.sleep(0.1)
    raise SystemExit(f'server did not become healthy: {last}')

def http(method, path, body=None, headers=None, base_port=None, expect=200, raw=False):
    url = f'http://127.0.0.1:{base_port or port}{path}'
    data = body.encode() if isinstance(body, str) else body
    req = urllib.request.Request(url, data=data, method=method, headers=headers or {})
    try:
        resp = urllib.request.urlopen(req, timeout=5)
        status, payload, ctype = resp.status, resp.read(), resp.headers.get('content-type', '')
    except urllib.error.HTTPError as e:
        status, payload, ctype = e.code, e.read(), e.headers.get('content-type', '')
    if expect is not None and status != expect:
        raise SystemExit(f'HTTP {method} {path}: expected {expect} got {status}: {payload[:400]!r}')
    if raw:
        return status, payload, ctype
    if 'json' in ctype:
        return json.loads(payload)
    return payload.decode()

server_data = os.path.join(smoke, 'server-data')
port = free_port()
server = subprocess.Popen([bin_path, '--data-dir', server_data, 'serve', '--addr', f'127.0.0.1:{port}'],
                          stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
try:
    health = wait_health(port)
    assert health['status'] == 'ok' and health['port'] == 'p38-wordpress-mtg-tooltips', health
    assert health['runtime'] == 'rust-single-binary' and health['version'] == '0.1.0'
    assert health['cards'] == 40 and health['sets'] == 8 and health['ui_assets'] >= 7, health
    assert health['source_policy']['php_runtime'] is False
    assert health['source_policy']['wordpress_runtime'] is False
    assert health['source_policy']['network'] is False and health['source_policy']['scraping'] is False

    status = http('GET', '/api/status')
    assert status['cards'] == 40 and len(status['fixtures']) == 5 and status['source_policy']['clean_room'] is True
    assert http('GET', '/api/fixtures')['count'] == 5
    assert http('GET', '/api/sets')['total'] == 8
    assert http('GET', '/api/examples')['count'] == 9

    q = http('GET', '/api/cards?q=damage')
    assert q['total'] >= 1 and any(c['name'] == 'Lightning Bolt' for c in q['cards'])
    assert http('GET', '/api/cards?set=GK1')['total'] == 1
    assert len(http('GET', '/api/cards?limit=2&offset=1')['cards']) == 2
    decay = http('GET', '/api/cards/Abrupt%20Decay?set=GK1&nr=57')
    assert decay['found'] is True and decay['printing_matched'] is True and decay['collector_number'] == '57'
    assert decay['set_name'] == 'GRN Guild Kit' and decay['image']['available'] is True
    assert decay['image_uri'].startswith('https://cards.scryfall.io/')
    nf = http('GET', '/api/cards/Nonexistent%20Card', expect=404)
    assert nf['error'] == 'not_found'
    bq = http('GET', '/api/cards?limit=0', expect=400)
    assert bq['error'] == 'bad_query'

    tip = http('GET', '/api/tooltip?name=Abrupt%20Decay&set=GK1&nr=57')
    assert tip['found'] is True and tip['printing_matched'] is True and tip['type_line'] == 'Instant'
    assert tip['image']['available'] is True and tip['image_uri'].startswith('https://')
    tip2 = http('GET', '/api/tooltip?name=Lightning%20Bolt&set=M10&nr=146')
    assert tip2['found'] is True and tip2['printing_matched'] is False and tip2['image_uri'] is None
    tip3 = http('GET', '/api/tooltip?href=' + urllib.parse.quote('https://deckbox.org/mtg/Abrupt Decay?set=GK1&nr=57', safe=''))
    assert tip3['found'] is True and tip3['name'] == 'Abrupt Decay' and tip3['printing_matched'] is True
    miss = http('GET', '/api/tooltip?name=Nonexistent%20Card')
    assert miss['found'] is False and miss['type_line'] is None and miss['oracle_text'] is None
    assert miss['image']['available'] is False and 'not in local card fixture' in miss['note']
    tip_html = http('GET', '/api/tooltip?name=Abrupt%20Decay&set=GK1&nr=57&format=html')
    assert 'deckbox_local_tooltip' in tip_html and 'tooltip-image' in tip_html and 'Destroy target' in tip_html
    assert http('GET', '/api/tooltip?name=x&format=xml', expect=400)['error'] == 'bad_query'
    assert http('GET', '/api/tooltip', expect=400)['error'] == 'bad_query'

    # Render / parse API.
    _, rendered, ctype = http('POST', '/api/render?format=html', body=card_example['shortcode'],
                              headers={'Content-Type': 'text/plain'}, raw=True)
    assert ctype.startswith('text/html')
    assert rendered.decode() == '<a class="deckbox_link" target="_blank" href="https://deckbox.org/mtg/Abrupt Decay?set=GK1&amp;nr=57">Abrupt Decay</a>'
    rjson = http('POST', '/api/render?format=json', body=json.dumps({'content': deck_example['shortcode']}),
                 headers={'Content-Type': 'application/json'})
    assert rjson['html'] == expected_render and rjson['shortcode_count'] == 1
    get_r = http('GET', '/api/render?format=html&content=' + urllib.parse.quote('[card]Mountain (FIN)[/card]'))
    assert get_r == '<a class="deckbox_link" target="_blank" href="https://deckbox.org/mtg/Mountain?set=FIN">Mountain</a>'
    parsed_http = http('POST', '/api/parse', body='[card]Lightning Bolt[/card] [d]2 Mountain[/d]',
                       headers={'Content-Type': 'text/plain'})
    assert parsed_http['count'] == 2 and parsed_http['shortcodes'][1]['kind'] == 'deck'
    assert http('POST', '/api/parse', body='{', headers={'Content-Type': 'application/json'}, expect=400)['error'] == 'bad_request'

    # Import / export API + provenance.
    http_payload = json.dumps({'cards': [{
        'name': 'HTTP Smoke Card', 'set': 'tst', 'collector_number': '8',
        'type_line': 'Sorcery', 'oracle_text': 'Scry 1.', 'mana_cost': '{U}', 'cmc': 1
    }]})
    imp = http('POST', '/api/import?source=smoke:http', body=http_payload, headers={'Content-Type': 'application/json'})
    assert imp['inserted'] == 1 and imp['cards'] == 41 and imp['sha256'] == hashlib.sha256(http_payload.encode()).hexdigest()
    bad_imp = http('POST', '/api/import?source=smoke:bad', body='[{"name":"No Data"}]', expect=400)
    assert bad_imp['error'] == 'bad_request'
    assert http('GET', '/api/cards?q=HTTP%20Smoke')['total'] == 1
    exp = http('GET', '/api/export')
    assert exp['format'] == 'mtg-ports-p38-export' and len(exp['cards']) == 41

    # Settings API + nonce + admin form.
    st = http('GET', '/api/settings')
    assert st['raw']['tooltip'][0] == {'style': 0, 'deck_width': 510, 'font_size': 100, 'line_height': 140}
    assert st['effective']['style'] == 'tooltip'
    nf_settings = http('POST', '/api/settings', body=json.dumps({'style': 'embedded'}), expect=403)
    assert nf_settings['error'] == 'security_check_failed'
    admin_html = http('GET', '/admin/settings')
    assert 'Deckbox MtG Card Tooltips Settings' in admin_html and 'label for="tooltip_style"' in admin_html
    assert 'label for="tooltip_deck_width"' in admin_html and 'label for="tooltip_font_size"' in admin_html
    assert 'label for="tooltip_line_height"' in admin_html and 'Save Changes' in admin_html
    m = re.search(r'name="deckbox_settings_nonce" value="([0-9a-f]+)"', admin_html)
    assert m, admin_html[:400]
    nonce = m.group(1)
    saved = http('POST', '/api/settings', body=json.dumps({
        'style': 'embedded', 'tooltip_deck_width': '640', 'tooltip_font_size': '95',
        'tooltip_line_height': '130', 'deckbox_settings_nonce': nonce
    }), headers={'Content-Type': 'application/json'})
    assert saved['changed'] is True and saved['message'] == 'settings saved'
    st2 = http('GET', '/api/settings')
    assert st2['effective']['style'] == 'embedded' and st2['effective']['deck_width'] == 640
    assert st2['effective']['font_size'] == 95 and st2['effective']['line_height'] == 130
    # Form postback with nonce saves and echoes message; bad nonce is 403.
    form_body = urllib.parse.urlencode({
        'isPostback': '1', 'deckbox_settings_nonce': nonce,
        'tooltip_style': '1', 'tooltip_deck_width': '610', 'tooltip_font_size': '105',
        'tooltip_line_height': '145'
    })
    form_resp = http('POST', '/admin/settings', body=form_body,
                     headers={'Content-Type': 'application/x-www-form-urlencoded'})
    assert 'settings saved' in form_resp and 'Deckbox MtG Card Tooltips Settings' in form_resp
    assert 'class="updated"' in form_resp and 'class="form-table"' in form_resp
    bad_form = http('POST', '/admin/settings', body=form_body.replace(nonce, 'deadbeef'), expect=403)
    assert 'Security check failed!' in bad_form
    st3 = http('GET', '/api/settings')
    assert st3['effective']['style'] == 'tooltip' and st3['effective']['deck_width'] == 610
    # Rendered decks reflect saved settings via API.
    deck_default = http('POST', '/api/render?format=html', body='[deck]4 Lightning Bolt[/deck]',
                        headers={'Content-Type': 'text/plain'})
    assert 'mtg_deck_tooltip' in deck_default and 'max-width:610px;font-size:105%;line-height:145%' in deck_default

    # Embedded assets + UI pages + errors.
    assert b'deckbox_local_tooltip' in http('GET', '/assets/tooltip.js', raw=True)[1]
    assert b'deckbox_local_tooltip' in http('GET', '/tooltip.js', raw=True)[1]
    assert b'a.deckbox_link' in http('GET', '/assets/wp_deckbox_mtg.css', raw=True)[1]
    assert b'a.deckbox_link' in http('GET', '/wp_deckbox_mtg.css', raw=True)[1]
    assert b'/api/render' in http('GET', '/assets/app.js', raw=True)[1]
    tipjs = http('GET', '/assets/tooltip.js', raw=True)[1]
    assert b'aria-describedby' in tipjs and b'offsetHeight' in tipjs
    assert b'deckboxLocalTooltip' in tipjs and b'swapEmbeddedImage' in tipjs
    assert b'deckbox:rendered' in tipjs and b'isConnected' in tipjs
    assert b'deckbox:rendered' in http('GET', '/assets/app.js', raw=True)[1]
    p38css = http('GET', '/assets/app.css', raw=True)[1]
    assert b':root' in p38css and b'@media' in p38css and b'overflow-wrap' in p38css
    assert b'.hero' in p38css and b'.site-nav' in p38css and b'.panel' in p38css
    wpcss = http('GET', '/assets/wp_deckbox_mtg.css', raw=True)[1]
    assert b'#f7f7f7' in wpcss and b'border: 1px solid #cccccc' in wpcss
    assert b'max-height: 250px' in wpcss and b'z-index: 1000' in wpcss
    index_asset = http('GET', '/assets/index.html', raw=True)[1]
    assert b'<form' in index_asset and b'shortcodeInput' in index_asset
    assert b'Static assets for mtg-ports are embedded' in http('GET', '/assets/README.txt', raw=True)[1]
    ui = http('GET', '/')
    assert 'P38 wordpress_mtg_tooltips local port' in ui and 'id="shortcodeInput"' in ui
    assert 'id="renderBtn"' in ui and 'id="exampleList"' in ui and 'examplesData' in ui
    assert 'tooltip.js' in ui and 'a class="deckbox_link"' in ui
    assert 'class="hero"' in ui and 'class="site-nav"' in ui and 'aria-current="page"' in ui
    assert '<footer' in ui and 'id="renderResult"' in ui and 'id="renderSource"' in ui
    cards_ui = http('GET', '/cards?q=Abrupt')
    assert 'Local card index' in cards_ui and 'label for="q"' in cards_ui and 'Abrupt Decay' in cards_ui
    assert 'class="table-wrap"' in cards_ui and 'scope="col"' in cards_ui
    assert 'cards.scryfall.io' in cards_ui and 'aria-current="page"' in cards_ui
    docs_ui = http('GET', '/docs')
    assert 'Shortcode reference' in docs_ui and '[card]' in docs_ui and 'deckbox_settings_nonce' in docs_ui
    assert 'class="panel"' in docs_ui and 'doc-list' in docs_ui
    settings_ui = http('GET', '/settings')
    assert 'Deckbox MtG Card Tooltips Settings' in settings_ui and 'deckbox_tooltip_options' in settings_ui
    assert 'class="form-table"' in settings_ui and 'aria-current="page"' in settings_ui
    assert 'Playground' in http('GET', '/render')
    notfound = http('GET', '/no-such-page', expect=404)
    assert '404 not found' in notfound and 'class="site-footer"' in notfound
    api_nf = http('GET', '/api/nope', expect=404)
    assert api_nf['error'] == 'not_found'
    assert stat.S_IMODE(os.stat(server_data).st_mode) == 0o700
    assert stat.S_IMODE(os.stat(os.path.join(server_data, 'port.sqlite3')).st_mode) == 0o600
    prov_after = open(os.path.join(server_data, 'provenance.jsonl')).read()
    assert 'smoke:http' in prov_after and hashlib.sha256(http_payload.encode()).hexdigest() in prov_after
    print('HTTP walk PASS (healthz, status, cards, tooltip json/html, render/parse, import/export, settings nonce/form, assets, UI, 404s, modes)')

    # Restart and verify persistence under --data-dir without duplicate seeding/provenance.
    server.terminate()
    server.wait(timeout=10)
    port2 = free_port()
    server = subprocess.Popen([bin_path, '--data-dir', server_data, 'serve', '--addr', f'127.0.0.1:{port2}'],
                              stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
    health2 = wait_health(port2)
    port = port2
    assert health2['cards'] == 41 and health2['sets'] == 8, health2
    st4 = http('GET', '/api/settings')
    assert st4['effective']['style'] == 'tooltip' and st4['effective']['deck_width'] == 610
    assert http('GET', '/api/cards?q=HTTP%20Smoke')['total'] == 1
    prov2 = [l for l in open(os.path.join(server_data, 'provenance.jsonl')).read().splitlines() if l.strip()]
    assert len(prov2) == len(prov_after.splitlines()), (len(prov2), len(prov_after.splitlines()))
    print('restart persistence PASS (no duplicate seed/provenance, settings and imports preserved)')
finally:
    if server.poll() is None:
        server.terminate()
        try:
            server.wait(timeout=10)
        except Exception:
            server.kill()

print('smoke walk: p38-wordpress-mtg-tooltips CLI + HTTP + /healthz + UI + assets + restart PASS')
PY

bash "$ROOT/scripts/mutate-p38-wordpress-mtg-tooltips.sh"
echo "P38 gate: PASS"
