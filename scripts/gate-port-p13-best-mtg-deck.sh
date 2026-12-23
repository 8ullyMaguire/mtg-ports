#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P13-best-mtg-deck.csv')
rows = list(csv.DictReader(p.open(newline='')))
required = ['id', 'upstream', 'surface', 'behavior', 'test', 'status', 'evidence']
if not rows:
    sys.exit('empty parity file')
if list(rows[0].keys()) != required:
    sys.exit(f'bad columns: {list(rows[0].keys())}')
allowed = {'pass', 'blocked', 'out-of-scope'}
for r in rows:
    if None in r or None in r.values():
        sys.exit(f'extra columns or missing columns in {r.get("id")}: {r}')
    for k in required:
        if not (r.get(k) or '').strip():
            sys.exit(f'empty {k} in {r.get("id")}')
    if r['status'] not in allowed:
        sys.exit(f'bad status in {r["id"]}: {r["status"]}')
if len(rows) != 14:
    sys.exit(f'expected 14 P13 inventory rows, got {len(rows)}')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out-of-scope={sum(r["status"]=="out-of-scope" for r in rows)}')
PY

echo "fixture hashes:"
sha256sum \
  crates/port-p13-best-mtg-deck/fixtures/cards.json \
  crates/port-p13-best-mtg-deck/fixtures/formats.json \
  crates/port-p13-best-mtg-deck/assets/index.html \
  crates/port-p13-best-mtg-deck/migrations/0001_init.sql

cargo test -p port-p13-best-mtg-deck --quiet
cargo build --release -p port-p13-best-mtg-deck
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p13-best-mtg-deck"
test -x "$BIN"
SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p13-smoke.XXXXXX")"
cleanup() { rm -rf "$SMOKE_DIR"; }
trap cleanup EXIT
PORT="$(python3 - <<'PY'
import socket
s=socket.socket(); s.bind(('127.0.0.1',0)); print(s.getsockname()[1]); s.close()
PY
)"
python3 - "$BIN" "$PORT" "$SMOKE_DIR" "$ROOT" <<'PY'
import json, os, socket, subprocess, sys, time, urllib.error, urllib.parse, urllib.request

bin_path, port, smoke, root = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
data = os.path.join(smoke, 'data')
cards_fixture = json.load(open(os.path.join(root, 'crates/port-p13-best-mtg-deck/fixtures/cards.json')))['cards']
formats_fixture = json.load(open(os.path.join(root, 'crates/port-p13-best-mtg-deck/fixtures/formats.json')))['formats']
card_map = {c['name'].lower(): c for c in cards_fixture}

def cli(*args, expect=0, env=None):
    cmd = [bin_path, '--headless', '--data-dir', data, *args]
    proc = subprocess.run(cmd, capture_output=True, text=True, env=env)
    if proc.returncode != expect:
        raise SystemExit(f'CLI failed {cmd}: rc={proc.returncode} stdout={proc.stdout!r} stderr={proc.stderr!r}')
    return json.loads(proc.stdout) if proc.stdout.strip() else None

version = subprocess.run([bin_path, '--version'], capture_output=True, text=True, check=True).stdout
assert 'port-p13-best-mtg-deck' in version and '0.1.0' in version, version
print('CLI version ok:', version.strip())

# Single-binary check: run with an unusable PATH and no HOME dependency.
single = cli('formats', env={'PATH': '/nonexistent'})
assert single['count'] == 13, single
print('single binary without external runtime PATH ok')

# --- CLI walk ---
formats = cli('formats')
assert formats['count'] == 13, formats
fmt_names = [f['name'] for f in formats['formats']]
for expected in ['Standard', 'Modern', 'Pioneer', 'Pauper', 'Legacy', 'Vintage', 'Commander',
                 'Commander 1v1', 'Historic', 'Brawl', 'Historic Brawl', 'Penny', 'Cube']:
    assert expected in fmt_names, fmt_names
std = next(f for f in formats['formats'] if f['name'] == 'Standard')
assert std['arena'] is True and std['deck_count'] == 2, std

cards = cli('cards', '--q', 'lightning bolt')
assert cards['count'] >= 1 and all('lightning bolt' in c['name'].lower() for c in cards['cards']), cards
island = cli('card-show', 'Island')
expected_island = next(c for c in cards_fixture if c['name'] == 'Island')
assert json.dumps(island, sort_keys=True) == json.dumps(expected_island, sort_keys=True), (island, expected_island)

coll_text = '1 fireflux squad\n1  fireflux squad\n1x fireflux squad\n1 fireflux squad (mtga) 333\nfireflux squad 1\n'
coll_file = os.path.join(smoke, 'collection.txt')
open(coll_file, 'w').write(coll_text)
parsed = cli('collection-parse', coll_file)
assert parsed['collection']['fireflux squad'] == 5, parsed
for b in ['island', 'mountain', 'swamp', 'plains', 'forest']:
    assert parsed['collection'][b] == 25, parsed
assert parsed['total_copies'] == 130 and parsed['different_cards'] == 6, parsed
bad_file = os.path.join(smoke, 'bad_collection.txt')
open(bad_file, 'w').write('fireflux squad')
bad = subprocess.run([bin_path, '--headless', '--data-dir', data, 'collection-parse', bad_file], capture_output=True, text=True)
assert bad.returncode == 1 and 'This line is not in the right format' in bad.stderr, (bad.returncode, bad.stderr)

# Normalized collection text helper from fixture deck cards.
def deck_text(fmt, deck):
    f = next(x for x in formats_fixture if x['name'] == fmt)
    d = next(x for x in f['decks'] if x['name'] == deck)
    lines = [f"{n} {c}" for c, n in d['mainboard'].items()]
    if d['sideboard']:
        lines.append('Sideboard')
        lines += [f"{n} {c}" for c, n in d['sideboard'].items()]
    return '\n'.join(lines) + '\n'

def expected_deck(fmt, deck, collection_map, currency):
    f = next(x for x in formats_fixture if x['name'] == fmt)
    d = next(x for x in f['decks'] if x['name'] == deck)
    total = {}
    for c, n in d['mainboard'].items():
        total[c] = total.get(c, 0) + n
    for c, n in d['sideboard'].items():
        total[c] = total.get(c, 0) + n
    price = 0.0
    owned_val = 0.0
    your_cards = 0
    for c, n in total.items():
        card = card_map[c.lower()]
        unit = card['prices_usd'] if currency == 'usd' else card['prices_eur']
        price += n * unit
        owned = collection_map.get(c.lower(), 0)
        m = min(n, owned)
        your_cards += m
        owned_val += m * unit
    price_int = int(price)
    your_price = int(price_int - owned_val)
    value = int((1 - your_price / price_int) * 100) if price_int else 0
    cards_total = sum(total.values())
    return {
        'tot_price': price_int,
        'your_price': your_price,
        'value': value,
        'cards_needed': cards_total - your_cards,
        'cards_total': cards_total,
    }

complete_file = os.path.join(smoke, 'complete.txt')
open(complete_file, 'w').write('4 Lightning Bolt\n4 Mountain\n2 Solitude\n2 Island\n')
parsed_complete = cli('collection-parse', complete_file)['collection']
legacy = cli('collection-complete', complete_file, '--format', 'Legacy', '--currency', 'eur', '--sort', 'cheapest')
assert legacy['count'] == 1 and legacy['decks'][0]['name'] == 'Burn', legacy
exp = expected_deck('Legacy', 'Burn', parsed_complete, 'eur')
for k, v in exp.items():
    assert legacy['decks'][0][k] == v, (k, legacy['decks'][0][k], v, exp)

all_tiers = cli('collection-complete', complete_file, '--currency', 'eur')
assert all_tiers['count'] == 13, all_tiers
std_cheap = cli('collection-complete', complete_file, '--format', 'Standard', '--currency', 'eur', '--sort', 'cheapest')
prices = [d['your_price'] for d in std_cheap['decks']]
assert prices == sorted(prices), prices
std_val = cli('collection-complete', complete_file, '--format', 'Standard', '--currency', 'eur', '--sort', 'value')
values = [d['value'] for d in std_val['decks']]
assert values == sorted(values, reverse=True), values
dimir_text = deck_text('Standard', 'Dimir Rogues')
open(os.path.join(smoke, 'dimir.txt'), 'w').write(dimir_text)
dimir_rank = cli('collection-complete', os.path.join(smoke, 'dimir.txt'), '--format', 'Standard', '--currency', 'eur', '--sort', 'cheapest')
assert dimir_rank['decks'][0]['name'] == 'Dimir Rogues' and dimir_rank['decks'][0]['your_price'] == 0 and dimir_rank['decks'][0]['value'] == 100, dimir_rank

val_file = os.path.join(smoke, 'value.txt')
open(val_file, 'w').write('4 Island\n1 Unknown Card\n')
usd_val = cli('collection-value', val_file, '--no-basics', '--currency', 'usd')
eur_val = cli('collection-value', val_file, '--no-basics', '--currency', 'eur')
assert usd_val['tot_value'] == 1.44 and eur_val['tot_value'] == 0.24, (usd_val, eur_val)
assert usd_val['unrecognized'] == ['unknown card'] and usd_val['recognized'][0]['name'] == 'island', usd_val

deck_file = os.path.join(smoke, 'deck.txt')
open(deck_file, 'w').write('4 Lightning Bolt\n2 Mountain\n1 Solitude\nSideboard\n1 Lava Spike\n1 Not A Real Card\n')
parsed_deck = cli('deck-parse', deck_file)
assert parsed_deck['mainboard'] == {'lightning bolt': 4, 'mountain': 2, 'solitude': 1}, parsed_deck
assert parsed_deck['sideboard_map'] == {'lava spike': 1}, parsed_deck
assert parsed_deck['ok'] is False and any(m['reason'] == 'unknown_card' for m in parsed_deck['mistakes']), parsed_deck
formatted = cli('deck-format', deck_file, '--deck-name', 'Smoke Deck', '--player-name', 'Alice', '--event-name', 'Local Event', '--role', 'Winner', '--note', 'note')
bb = formatted['bbcode']
assert bb.startswith('[table][tr][td3][b]Smoke Deck[/b] by Alice Winner[/td3][/tr]'), bb
assert '4 [card]Lightning Bolt[/card]' in bb and 'Sideboard (1):' in bb and 'Main Deck: 7' in bb, bb
assert '<table class="deck"' in formatted['html'] and 'https://deckbox.org/mtg/lightning bolt' in formatted['html'], formatted['html']

std_detail = cli('deck-show', 'Standard', 'Dimir Rogues', '--currency', 'usd')
basics = {b: 25 for b in ['island', 'mountain', 'swamp', 'plains', 'forest']}
exp_std = expected_deck('Standard', 'Dimir Rogues', basics, 'usd')
for k, v in exp_std.items():
    assert std_detail[k] == v, (k, std_detail[k], v, exp_std)
assert std_detail['arena'] is True and std_detail['wc'] and std_detail['cards_total'] == 60, std_detail
assert std_detail['mtga'].startswith('Deck\n'), std_detail['mtga']

mtga_out = os.path.join(smoke, 'dimir-mtga.txt')
mtga_meta = cli('export-mtga', 'Standard', 'Dimir Rogues', '--out', mtga_out)
assert mtga_meta['bytes'] > 100 and os.path.exists(mtga_out), mtga_meta
mtga_txt = open(mtga_out).read()
assert mtga_txt.startswith('Deck\n') and sum(int(l.split(' ')[0]) for l in mtga_txt.splitlines()[1:] if l) == 60, mtga_txt[:200]
brawl_raw = subprocess.run([bin_path, '--headless', '--data-dir', data, 'export-mtga', 'Brawl', 'Magda, Brazen Outlaw', '--raw'], capture_output=True, text=True, check=True).stdout
assert brawl_raw.startswith('Commander\n1 Magda, Brazen Outlaw\n\nDeck\n'), brawl_raw[:100]

extra_cards = os.path.join(smoke, 'extra_cards.json')
open(extra_cards, 'w').write(json.dumps([{'name': 'Imported Smoke Card', 'rarity': 'Common', 'card_type': 'Instant', 'prices_usd': 0.5, 'prices_eur': 0.4}]))
imp = cli('import-cards', extra_cards)
assert imp['imported'] == 1 and imp['provenance_recorded'] is True, imp
imp_card = cli('card-show', 'Imported Smoke Card')
assert imp_card['prices_usd'] == 0.5 and imp_card['prices_eur'] == 0.4 and imp_card['rarity'] == 'Common', imp_card

saved = cli('collection-save', 'CLI Saved Collection', complete_file)
assert saved['id'] >= 1 and saved['name'] == 'CLI Saved Collection', saved
col_id = saved['id']

snap_out = os.path.join(smoke, 'snapshot.json')
snap_meta = cli('export', '--out', snap_out)
assert snap_meta['cards'] >= 510 and snap_meta['formats'] == 13 and os.path.exists(snap_out), snap_meta
snap = json.load(open(snap_out))
assert len(snap['cards']) >= 510 and len(snap['formats']) == 13 and len(snap['collections']) >= 1, snap.keys()

prov = cli('provenance')
prov_text = json.dumps(prov)
assert prov['count'] >= 4 and 'embedded:fixtures/cards.json' in prov_text and 'embedded:fixtures/formats.json' in prov_text and 'import-cards:' in prov_text and 'export:snapshot' in prov_text, prov_text[:500]
print('CLI walk PASS (formats, cards, collection parse/complete/value, deck parse/format, deck-show, MTGA export, import, collection save, snapshot export, provenance)')

# --- HTTP walk ---
def http(method, path, body=None, headers=None, expect=200, base_port=None):
    url = f'http://127.0.0.1:{base_port or port}{path}'
    if isinstance(body, (dict, list)):
        data_bytes = json.dumps(body).encode()
        hdr = {'Content-Type': 'application/json'}
    elif isinstance(body, str):
        data_bytes = body.encode()
        hdr = {}
    elif isinstance(body, bytes):
        data_bytes = body
        hdr = {}
    else:
        data_bytes = None
        hdr = {}
    if headers:
        hdr.update(headers)
    req = urllib.request.Request(url, data=data_bytes, headers=hdr, method=method)
    try:
        resp = urllib.request.urlopen(req, timeout=8)
        status, raw, rh = resp.status, resp.read(), resp.headers
    except urllib.error.HTTPError as err:
        status, raw, rh = err.code, err.read(), err.headers
    if status != expect:
        raise SystemExit(f'HTTP {method} {path}: expected {expect}, got {status}: {raw[:500]!r}')
    return raw, rh

def json_http(method, path, body=None, expect=200, base_port=None):
    raw, _ = http(method, path, body, expect=expect, base_port=base_port)
    return json.loads(raw)

def wait_health(p):
    deadline = time.time() + 15
    while time.time() < deadline:
        try:
            return json_http('GET', '/healthz', base_port=p)
        except Exception:
            time.sleep(0.15)
    raise SystemExit('healthz timeout')

server = subprocess.Popen([bin_path, '--data-dir', data, 'serve', '--addr', f'127.0.0.1:{port}'],
                          stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
try:
    health = wait_health(port)
    assert health['status'] == 'ok' and health['port'] == 'p13-best-mtg-deck', health
    assert health['runtime'] == 'rust-single-binary' and health['cards'] >= 510, health
    assert health['formats'] == 13 and health['decks'] == 15 and health['collections'] >= 1, health
    assert health['ui_assets'] >= 1 and 'shared_ui_assets' in health, health
    print('healthz PASS:', {k: health[k] for k in ['status', 'port', 'version', 'runtime', 'cards', 'formats', 'decks', 'collections', 'ui_assets']})

    ui, _ = http('GET', '/')
    ui = ui.decode()
    for needle in ['P13 Best-MTG-Deck local port', 'id="collectionForm"', 'id="formatterForm"', 'id="valueForm"', 'id="formatSelect"', 'id="sortSelect"', 'Fixtures only']:
        assert needle in ui, f'UI missing {needle}'
    assert b'P13 Best-MTG-Deck local port' in http('GET', '/assets/index.html')[0]

    hf = json_http('GET', '/api/formats')
    assert hf['count'] == 13, hf
    hstd = json_http('GET', '/api/formats/Standard?currency=eur')
    assert hstd['count'] == 2 and hstd['arena'] is True, hstd
    hv = [d['value'] for d in hstd['decks']]
    assert hv == sorted(hv, reverse=True), hv
    hcheap = json_http('GET', '/api/formats/Standard?currency=eur&sort=cheapest')
    hp = [d['your_price'] for d in hcheap['decks']]
    assert hp == sorted(hp), hp
    assert [d['rank'] for d in hcheap['decks']] == [1, 2], hcheap

    hparse = json_http('POST', '/api/collection/parse', {'text': coll_text})
    assert hparse['collection']['fireflux squad'] == 5 and hparse['collection']['island'] == 25, hparse
    hval = json_http('POST', '/api/collection/value', {'text': '4 Island\n1 Unknown Card\n', 'currency': 'usd', 'add_basics': False})
    assert hval['tot_value'] == 1.44 and hval['unrecognized'] == ['unknown card'], hval

    hleg = json_http('POST', '/api/collection/complete', {'text': '4 Lightning Bolt\n4 Mountain\n2 Solitude\n2 Island\n', 'format': 'Legacy', 'currency': 'eur', 'sort': 'cheapest'})
    hexp = expected_deck('Legacy', 'Burn', parsed_complete, 'eur')
    for k, v in hexp.items():
        assert hleg['decks'][0][k] == v, (k, hleg['decks'][0][k], v, hexp)
    hdimir = json_http('POST', '/api/collection/complete', {'text': dimir_text, 'format': 'Standard', 'currency': 'eur', 'sort': 'cheapest'})
    assert hdimir['decks'][0]['name'] == 'Dimir Rogues' and hdimir['decks'][0]['your_price'] == 0 and hdimir['decks'][0]['value'] == 100, hdimir
    hall = json_http('POST', '/api/collection/complete', {'text': '4 Lightning Bolt\n', 'currency': 'eur'})
    assert hall['count'] == 13, hall

    # Error envelopes and status codes.
    e404 = json_http('GET', '/api/formats/NopeFormat', expect=404)
    assert e404['success'] is False and 'not_found' in e404['error'], e404
    e404b = json_http('GET', '/api/formats/Standard/decks/Nope%20Deck', expect=404)
    assert e404b['success'] is False, e404b
    e404c = json_http('GET', '/api/cards/No%20Such%20Card', expect=404)
    assert e404c['success'] is False, e404c
    e400 = json_http('POST', '/api/collection/parse', {'text': 'fireflux squad'}, expect=400)
    assert e400['success'] is False and 'This line is not in the right format' in e400['error'], e400
    e400b = json_http('POST', '/api/collection/complete', {'text': '4 Island', 'currency': 'gbp'}, expect=400)
    assert 'bad_currency' in e400b['error'], e400b
    e400c = json_http('POST', '/api/collection/complete', {'text': '4 Island', 'sort': 'sideways'}, expect=400)
    assert 'bad_sort' in e400c['error'], e400c

    hparse2 = json_http('POST', '/api/deck/parse', {'text': open(deck_file).read()})
    assert hparse2['mainboard'] == {'lightning bolt': 4, 'mountain': 2, 'solitude': 1}, hparse2
    hformat = json_http('POST', '/api/deck/format', {'text': open(deck_file).read(), 'deck_name': 'HTTP Deck', 'player_name': 'Bob', 'event_name': 'Online', 'role': 'Top 8', 'note': 'n'})
    assert '[card]Lightning Bolt[/card]' in hformat['bbcode'] and 'HTTP Deck' in hformat['bbcode'], hformat
    assert '<table class="deck"' in hformat['html'], hformat['html'][:200]

    hdeck = json_http('GET', '/api/formats/Standard/decks/Dimir%20Rogues?currency=usd')
    hexp_std = expected_deck('Standard', 'Dimir Rogues', basics, 'usd')
    for k, v in hexp_std.items():
        assert hdeck[k] == v, (k, hdeck[k], v, hexp_std)
    assert hdeck['arena'] is True and len(hdeck['list']) > 0 and hdeck['mtga'].startswith('Deck\n'), hdeck
    mtga_raw, mtga_headers = http('GET', '/api/formats/Standard/decks/Dimir%20Rogues/mtga')
    assert b'Deck\n' == mtga_raw[:5] and 'text/plain' in mtga_headers.get('Content-Type', ''), (mtga_raw[:40], mtga_headers)
    brawl_mtga, _ = http('GET', '/api/formats/Brawl/decks/Magda%2C%20Brazen%20Outlaw/mtga')
    assert brawl_mtga.decode().startswith('Commander\n1 Magda, Brazen Outlaw\n\nDeck\n'), brawl_mtga[:80]

    hcard = json_http('GET', '/api/cards/Island')
    assert json.dumps(hcard, sort_keys=True) == json.dumps(expected_island, sort_keys=True), (hcard, expected_island)
    hcards = json_http('GET', '/api/cards?q=lightning%20bolt')
    assert hcards['count'] >= 1, hcards
    himp = json_http('POST', '/api/cards', {'cards': [{'name': 'HTTP Smoke Card', 'rarity': 'Uncommon', 'card_type': 'Sorcery', 'prices_usd': 0.25, 'prices_eur': 0.2}]})
    assert himp['imported'] == 1 and himp['provenance_recorded'] is True, himp
    hcard2 = json_http('GET', '/api/cards/HTTP%20Smoke%20Card')
    assert hcard2['card_type'] == 'Sorcery' and hcard2['prices_usd'] == 0.25, hcard2

    hcoll = json_http('POST', '/api/collections', {'name': 'HTTP Collection', 'text': '4 Lightning Bolt\n4 Mountain\n'}, expect=201)
    assert hcoll['id'] >= 2 and hcoll['total_copies'] >= 8, hcoll
    hcg = json_http('GET', f"/api/collections/{hcoll['id']}")
    assert hcg['cards']['lightning bolt'] == 4, hcg
    hcc = json_http('GET', f"/api/collections/{hcoll['id']}/complete?format=Legacy&currency=eur")
    assert hcc['format'] == 'Legacy' and len(hcc['decks']) == 1, hcc
    hlist = json_http('GET', '/api/collections')
    assert hlist['count'] >= 2, hlist
    saved_get = json_http('GET', f'/api/collections/{col_id}')
    assert saved_get['name'] == 'CLI Saved Collection', saved_get

    hprov = json_http('GET', '/api/provenance')
    prov_json = json.dumps(hprov)
    assert hprov['count'] >= 5 and 'embedded:fixtures/cards.json' in prov_json and 'http:/api/cards' in prov_json and 'import-cards:' in prov_json, prov_json[:800]

    # Legacy page routes (original Best-MTG-Deck Bootstrap-styled shell).
    sign_page, _ = http('GET', '/sign')
    sign_html = sign_page.decode()
    assert 'Best-MTG-Deck' in sign_html and 'Best MTG Deck for You' in sign_html and '<form' in sign_html and 'name="comment"' in sign_html, sign_html[:300]
    assert 'name="dollars"' in sign_html and 'name="mtga"' in sign_html and 'Prices in USD' in sign_html and 'placeholder="1 teferi, hero of dominaria"' in sign_html, sign_html[:500]
    assert 'Find Decks' in sign_html and 'Price Cards' in sign_html and 'Format Decklist' in sign_html and 'aria-current="page"' in sign_html, sign_html[:500]
    fmt_page, _ = http('GET', '/Standard/%E2%82%AC')
    fmt_html = fmt_page.decode()
    assert 'Dimir Rogues' in fmt_html and 'Value you own' in fmt_html and 'Standard Tiers by % Price you already have' in fmt_html, fmt_html[:500]
    assert 'Tot price (€)' in fmt_html and 'Your Price (€)' in fmt_html and 'Tot Cards' in fmt_html, fmt_html[:500]
    assert 'href="/Modern/%E2%82%AC"' in fmt_html and '/calc?format=Standard&amp;deck=Dimir%20Rogues&amp;currency=%E2%82%AC' in fmt_html, fmt_html[:800]
    assert 'sortable' in fmt_html and 'deck-links' in fmt_html, fmt_html[:500]
    fmt_mtga = http('GET', '/Standard/mtga')[0].decode()
    assert 'Mythics' in fmt_mtga and 'Rare' in fmt_mtga and 'Uncommon' in fmt_mtga and 'Common' in fmt_mtga, fmt_mtga[:500]
    assert 'Tot Cards' in fmt_mtga and 'Dimir Rogues' in fmt_mtga and 'Modern' not in fmt_mtga.split('deck-links')[1].split('</div>')[0], fmt_mtga[:800]
    fmt_usd = http('GET', '/Standard/%24')[0].decode()
    assert 'Tot price ($)' in fmt_usd and 'Your Price ($)' in fmt_usd, fmt_usd[:500]
    http('GET', '/Standard/gbp', expect=404)
    post_body = urllib.parse.urlencode({'comment': '4 Lightning Bolt\n4 Mountain\n'})
    posted, _ = http('POST', '/Standard/%E2%82%AC', post_body, headers={'Content-Type': 'application/x-www-form-urlencoded'})
    posted_html = posted.decode()
    assert 'Dimir Rogues' in posted_html and 'Standard Tiers by % Price you already have' in posted_html and 'Value you own' in posted_html, posted_html[:500]
    dimir_first_card = next(iter(next(d for d in next(f for f in formats_fixture if f['name'] == 'Standard')['decks'] if d['name'] == 'Dimir Rogues')['mainboard']))
    calc_page, _ = http('GET', '/calc/Standard/Dimir%20Rogues/%E2%82%AC')
    calc_html = calc_page.decode()
    assert dimir_first_card in calc_html and 'Copies you need' in calc_html and 'Value you own:' in calc_html, calc_html[:600]
    assert 'Card</th><th># you have / # you need</th><th>Price For You</th><th>Tot Price</th><th>Wildcards</th>' in calc_html, calc_html[:800]
    assert 'MTGA:' in calc_html and 'Deck list in plain text' in calc_html and 'Paper:' in calc_html and 'Building Dimir Rogues should cost you about' in calc_html, calc_html[:800]
    assert 'https://deckbox.org/mtg/' in calc_html and 'Your Price (€)' in calc_html, calc_html[:800]
    calc_mtga = http('GET', '/calc?format=Standard&deck=Dimir%20Rogues&currency=mtga')[0].decode()
    assert 'MTGA:' in calc_mtga and 'Paper:' not in calc_mtga and 'Copies you need' not in calc_mtga, calc_mtga[:600]
    calc_q, _ = http('GET', '/calc?format=Standard&deck=Dimir%20Rogues&currency=%E2%82%AC')
    assert dimir_first_card in calc_q.decode(), 'query calc page missing card'
    val_page, _ = http('GET', '/value')
    val_page_html = val_page.decode()
    assert '<form' in val_page_html and 'name="comment"' in val_page_html and 'name="dollars"' in val_page_html, val_page_html[:500]
    val_body = urllib.parse.urlencode({'comment': '4 Island\n1 Unknown Card\n', 'dollars': 'dollar'})
    val_res, _ = http('POST', '/value_result', val_body, headers={'Content-Type': 'application/x-www-form-urlencoded'})
    val_html = val_res.decode()
    assert '1.44' in val_html and 'unknown card' in val_html and 'Cards Not Recognised' in val_html and 'Your Collection is worth' in val_html, val_html[:500]
    fmt_form, _ = http('GET', '/decklist_formatter')
    fmt_form_html = fmt_form.decode()
    assert '<form' in fmt_form_html and 'name="deck_list"' in fmt_form_html and 'Deck Formatter' in fmt_form_html, fmt_form_html[:600]
    assert 'Deck Info' in fmt_form_html and 'Clear Deck' in fmt_form_html and 'Translate &amp; Format' in fmt_form_html and 'Top 16' in fmt_form_html, fmt_form_html[:900]
    fmt_body = urllib.parse.urlencode({'deck_list': open(deck_file).read(), 'deck_name': 'Form Deck', 'player_name': 'Alice', 'event_name': 'Event', 'player_role': 'Winner', 'note_redazione': 'note'})
    fmt_res, _ = http('POST', '/decklist_formatter', fmt_body, headers={'Content-Type': 'application/x-www-form-urlencoded'})
    fmt_html2 = fmt_res.decode()
    assert 'Form Deck' in fmt_html2 and 'Lightning Bolt' in fmt_html2 and 'Mistakes' in fmt_html2 and '[table]' in fmt_html2, fmt_html2[:600]
    assert 'BBCode Deck:' in fmt_html2 and 'Copy BBCode' in fmt_html2 and 'Parsed Input' in fmt_html2 and 'id="html_out"' in fmt_html2, fmt_html2[:900]
    nf_page, _ = http('GET', '/gibberish', expect=404)
    assert 'The requested URL was not found on the server' in nf_page.decode(), nf_page[:200]
    dl_page, _ = http('GET', '/download1.3', expect=404)
    assert 'OrensMTGA' in dl_page.decode() or 'not ported' in dl_page.decode(), dl_page[:200]
    nf_api = json_http('GET', '/api/nope', expect=404)
    assert nf_api['success'] is False and 'not_found' in nf_api['error'], nf_api
    print('HTTP walk PASS (api formats/collection/deck/cards/collections/provenance, error envelopes, legacy pages, UI assets)')

    # Restart persistence.
    server.terminate(); server.wait(timeout=10)
    probe = socket.socket(); probe.bind(('127.0.0.1', 0)); port2 = probe.getsockname()[1]; probe.close()
    server = subprocess.Popen([bin_path, '--data-dir', data, 'serve', '--addr', f'127.0.0.1:{port2}'],
                              stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
    health2 = wait_health(port2)
    assert health2['cards'] >= 511 and health2['collections'] >= 2 and health2['formats'] == 13, health2
    restored = json_http('GET', f'/api/collections/{hcoll["id"]}', base_port=port2)
    assert restored['name'] == 'HTTP Collection' and restored['cards']['lightning bolt'] == 4, restored
    restored_card = json_http('GET', '/api/cards/HTTP%20Smoke%20Card', base_port=port2)
    assert restored_card['card_type'] == 'Sorcery', restored_card
    restored_std = json_http('GET', '/api/formats/Standard?currency=eur', base_port=port2)
    assert restored_std['count'] == 2, restored_std
    print('restart persistence PASS')
finally:
    if server.poll() is None:
        server.terminate()
        try:
            server.wait(timeout=10)
        except Exception:
            server.kill()

print('smoke walk: p13-best-mtg-deck CLI + HTTP + /healthz + legacy pages + UI + restart restore PASS')
PY

bash "$ROOT/scripts/mutate-p13-best-mtg-deck.sh"
echo "P13 gate: PASS"
