#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
CRATE="crates/port-p32-mtg-mazz3rr"
BIN_NAME="port-p32-mtg-mazz3rr"

python3 - <<'PY'
import csv, sys
p = 'parity/P32-mtg-mazz3rr.csv'
with open(p, newline='') as fh:
    reader = csv.DictReader(fh)
    required = ['id','upstream','surface','behavior','test','status','evidence']
    if reader.fieldnames != required:
        sys.exit(f'bad columns: {reader.fieldnames}')
    rows = list(reader)
if len(rows) != 10:
    sys.exit(f'expected 10 parity rows (P32 inventory), got {len(rows)}')
allowed = {'pass','blocked','out-of-scope'}
expected_ids = [f'P32-{i:02d}' for i in range(1, 11)]
if [r.get('id') for r in rows] != expected_ids:
    sys.exit(f'parity ids mismatch: {[r.get("id") for r in rows]}')
for r in rows:
    for k in required:
        if not (r.get(k) or '').strip():
            sys.exit(f'empty {k} in {r.get("id")}')
    if r['status'] not in allowed:
        sys.exit(f'bad status in {r["id"]}: {r["status"]}')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out={sum(r["status"]=="out-of-scope" for r in rows)}')
PY

python3 - <<'PY'
import hashlib, pathlib, sys
expected = {
    'fixtures/cards.json': 'c77f45e45cbf2460911eb64698ecc86e552331fec2cead40683b86810903372a',
    'fixtures/deck-arena.txt': '401c5ec2aa39df31d0e1a3ac6bfc54b994e7bbd5ca40c95ebebfb3e24bc49be7',
    'fixtures/deck-commander.txt': '0f1a898ef37c20657edb01af8ed41210ede1f02c0f6bb6de80d57ca828a18aee',
    'fixtures/expected-extended.txt': 'b74df934409c30cda6b97a4f618e01516c9aee1210abf9d137be7f87b4dcc797',
    'fixtures/expected-regular.txt': '0f90d4ced0c9f48b098b699e1028b0d2d292a7d7a1ccc133f728e86504b4329b',
    'fixtures/sources.json': 'e3f91bfc66a61391c8203122544af7d37c4ca5f446fad97819b25d234307ef4f',
    'migrations/0001_init.sql': 'fae94f66f24ed7fa7758e11a06eac426ac3ab6d8e9933fa58abb30ed26b1e674',
    'assets/app.js': '2c5c5bb19786b50bf595cec16be906308ea44ed33c8af5c083f3f7b172a65b7f',
    'assets/index.html': 'e799e3ffa8702d97d7d47e2bfca6ab26c524f3269fb1151a8f7c086032db28ed',
    'assets/style.css': '636f64eda713e783217d80295631c87eff70e0085dba09f5c23c5ced7259ae44',
}
print('fixture hashes:')
for rel, want in expected.items():
    p = pathlib.Path('crates/port-p32-mtg-mazz3rr') / rel
    got = hashlib.sha256(p.read_bytes()).hexdigest()
    print(f'{got}  {p}')
    if got != want:
        sys.exit(f'fixture hash drift for {rel}: {got} != {want}')
PY

cargo test -p "$BIN_NAME" --quiet
cargo build --release -p "$BIN_NAME"
BIN="$CARGO_TARGET_DIR/release/$BIN_NAME"
test -x "$BIN"

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p32-smoke.XXXXXX")"
PORT="$(python3 - <<'PY'
import socket
s = socket.socket()
s.bind(('127.0.0.1', 0))
print(s.getsockname()[1])
s.close()
PY
)"
SERVER_PID=""
cleanup() {
  rm -rf "$SMOKE_DIR"
  if [ -n "$SERVER_PID" ]; then kill "$SERVER_PID" 2>/dev/null || true; fi
}
trap cleanup EXIT

python3 - "$SMOKE_DIR" <<'PY'
import json, pathlib, sys
smoke = pathlib.Path(sys.argv[1])
crate = pathlib.Path('crates/port-p32-mtg-mazz3rr')
fixture_deck = (crate / 'fixtures/deck-arena.txt').read_text()
(smoke / 'variant.deck').write_text(fixture_deck.rstrip() + '\n# smoke variant comment\n')
custom_cards = [
    {"id": "p32-smoke-1", "name": "Smoke Bolt", "mana_cost": "{R}", "cmc": 1,
     "type_line": "Instant", "set": "SMK", "collector_number": "1",
     "oracle_id": "p32-smoke-oracle-1", "legalities": {"legacy": "legal"}},
    {"id": "p32-smoke-2", "name": "Smoke Land", "cmc": 0,
     "type_line": "Basic Land — Island", "set": "SMK", "collector_number": "2",
     "oracle_id": "p32-smoke-oracle-2", "color_identity": ["U"], "legalities": {"legacy": "legal"}},
]
(smoke / 'custom-cards.json').write_text(json.dumps(custom_cards, indent=2) + '\n')
PY

DATA="$SMOKE_DIR/data"
DATA2="$SMOKE_DIR/data2"
DATA3="$SMOKE_DIR/data3"
HTTP_DATA="$SMOKE_DIR/httpdata"

# ---- CLI smoke (real release binary, fresh --data-dir) ----
"$BIN" --version > "$SMOKE_DIR/version.txt"
"$BIN" --headless --data-dir "$DATA" status > "$SMOKE_DIR/status.json"
test "$(stat -c %a "$DATA")" = "700"
test "$(stat -c %a "$DATA/port.sqlite3")" = "600"
"$BIN" --headless --data-dir "$DATA" decks > "$SMOKE_DIR/decks.json"
"$BIN" --headless --data-dir "$DATA" deck p32-cleanroom-mono-red > "$SMOKE_DIR/deck.json"
"$BIN" --headless --data-dir "$DATA" cards --q bolt > "$SMOKE_DIR/cards.json"
"$BIN" --headless --data-dir "$DATA" card "Lightning Bolt" --set m10 --collector 146 > "$SMOKE_DIR/card.json"
"$BIN" --headless --data-dir "$DATA" card "Fire" > "$SMOKE_DIR/card_fire.json"
"$BIN" --headless --data-dir "$DATA" snapshots > "$SMOKE_DIR/snapshots.json"
"$BIN" --headless --data-dir "$DATA" snapshot 1 > "$SMOKE_DIR/snapshot.json"
"$BIN" --headless --data-dir "$DATA" sources > "$SMOKE_DIR/sources.json"
"$BIN" --headless --data-dir "$DATA" parse-decklist "$CRATE/fixtures/deck-arena.txt" > "$SMOKE_DIR/parsed.json"
"$BIN" --headless --data-dir "$DATA" normalize "$CRATE/fixtures/deck-arena.txt" --format modern > "$SMOKE_DIR/normalized.json"
"$BIN" --headless --data-dir "$DATA" export-deck p32-cleanroom-mono-red --format arena > "$SMOKE_DIR/export-arena.txt"
"$BIN" --headless --data-dir "$DATA" export-deck p32-cleanroom-mono-red --format arena-extended > "$SMOKE_DIR/export-extended.txt"
cmp "$SMOKE_DIR/export-arena.txt" "$CRATE/fixtures/expected-regular.txt"
cmp "$SMOKE_DIR/export-extended.txt" "$CRATE/fixtures/expected-extended.txt"
"$BIN" --headless --data-dir "$DATA" export-deck p32-cleanroom-mono-red --format forge > "$SMOKE_DIR/export-forge.txt"
"$BIN" --headless --data-dir "$DATA" export-deck p32-cleanroom-mono-red --format xmage > "$SMOKE_DIR/export-xmage.txt"
"$BIN" --headless --data-dir "$DATA" export-deck p32-cleanroom-mono-red --format json > "$SMOKE_DIR/export-json.json"
# Export round-trip: Forge and XMage exports must import back through the parser.
"$BIN" --headless --data-dir "$DATA" parse-decklist "$SMOKE_DIR/export-forge.txt" > "$SMOKE_DIR/rt-forge.json"
"$BIN" --headless --data-dir "$DATA" parse-decklist "$SMOKE_DIR/export-xmage.txt" > "$SMOKE_DIR/rt-xmage.json"
# Descriptive output filename via --out-dir.
"$BIN" --headless --data-dir "$DATA" export-deck p32-cleanroom-mono-red --format forge --out-dir "$SMOKE_DIR/auto" > "$SMOKE_DIR/export-forge-dir.json"
"$BIN" --headless --data-dir "$DATA" export-cards --out "$SMOKE_DIR/cards-export.json" > "$SMOKE_DIR/export-cards.json"
cmp "$SMOKE_DIR/cards-export.json" "$CRATE/fixtures/cards.json"

"$BIN" --headless --data-dir "$DATA" --source user-supplied import-deck "$SMOKE_DIR/variant.deck" --name "Smoke Variant" --format modern --author smoke > "$SMOKE_DIR/import_variant.json"
"$BIN" --headless --data-dir "$DATA" --source user-supplied import-deck "$SMOKE_DIR/variant.deck" --name "Smoke Variant" --format modern --author smoke > "$SMOKE_DIR/import_variant_dup.json"

set +e
"$BIN" --headless --data-dir "$DATA" --source youtube import-deck "$SMOKE_DIR/variant.deck" > "$SMOKE_DIR/bad_source.out" 2> "$SMOKE_DIR/bad_source.err"
BAD_STATUS=$?
"$BIN" --headless --data-dir "$DATA" import-deck "$SMOKE_DIR/variant.deck" > "$SMOKE_DIR/missing_source.out" 2> "$SMOKE_DIR/missing_source.err"
MISSING_STATUS=$?
set -e
test "$BAD_STATUS" -ne 0
test "$MISSING_STATUS" -ne 0
grep -q 'source_disabled' "$SMOKE_DIR/bad_source.err"
grep -q 'youtube' "$SMOKE_DIR/bad_source.err"
grep -q 'source_required' "$SMOKE_DIR/missing_source.err"

"$BIN" --headless --data-dir "$DATA" export "$SMOKE_DIR/state.json" > "$SMOKE_DIR/state-export.json"
"$BIN" --headless --data-dir "$DATA2" --source user-supplied --import "$SMOKE_DIR/state.json" > "$SMOKE_DIR/state-import.json"
"$BIN" --headless --data-dir "$DATA2" status > "$SMOKE_DIR/status2.json"

"$BIN" --headless --data-dir "$DATA3" --source user-supplied import-cards "$SMOKE_DIR/custom-cards.json" --version smoke-v2 > "$SMOKE_DIR/import_cards.json"
"$BIN" --headless --data-dir "$DATA3" --source user-supplied import-cards "$SMOKE_DIR/custom-cards.json" --version smoke-v2 > "$SMOKE_DIR/import_cards_dup.json"
"$BIN" --headless --data-dir "$DATA3" status > "$SMOKE_DIR/status3.json"
"$BIN" --headless --data-dir "$DATA3" cards --q Smoke > "$SMOKE_DIR/cards3.json"
"$BIN" --headless --data-dir "$DATA3" card "Smoke Bolt" > "$SMOKE_DIR/card_smoke.json"
"$BIN" --headless --data-dir "$DATA3" export-cards --out "$SMOKE_DIR/smoke-export.json" > "$SMOKE_DIR/export_cards2.json"
cmp "$SMOKE_DIR/smoke-export.json" "$SMOKE_DIR/custom-cards.json"

python3 - "$SMOKE_DIR" <<'PY'
import hashlib, json, pathlib, sys
smoke = pathlib.Path(sys.argv[1])
crate = pathlib.Path('crates/port-p32-mtg-mazz3rr')
def load(name):
    return json.load(open(smoke / name))
def sha(path):
    return hashlib.sha256(pathlib.Path(path).read_bytes()).hexdigest()

assert (smoke / 'version.txt').read_text().strip().startswith('port-p32-mtg-mazz3rr ')
fixture_cards = crate / 'fixtures/cards.json'
fixture_deck = crate / 'fixtures/deck-arena.txt'
expected_regular = (crate / 'fixtures/expected-regular.txt').read_text()
expected_extended = (crate / 'fixtures/expected-extended.txt').read_text()
cards_sha = sha(fixture_cards)

status = load('status.json')
assert status['port'] == 'p32-mtg-mazz3rr' and status['runtime'] == 'rust-single-binary'
assert status['cards'] == 30 and status['card_snapshots'] == 1 and status['decks'] == 2
assert status['decklists'] == 4 and status['imports'] == 0
assert status['routes'] == 22 and status['ui_assets'] == 3 and status['shared_ui_assets'] >= 1
assert status['scraping'] is False and status['network'] is False
assert status['source_modes'] == ['user-supplied', 'permitted-fixture', 'permitted-snapshot']
assert status['sources']['disabled_count'] >= 44
assert status['active_snapshot']['version'] == 'embedded-fixture-1'
assert status['active_snapshot']['sha256'] == cards_sha
assert len(status['fixture_hashes']) == 10
assert any(h['name'] == 'fixtures/cards.json' and h['sha256'] == cards_sha for h in status['fixture_hashes'])

decks = load('decks.json')
assert decks['count'] == 2
assert decks['decks'][0]['slug'] == 'p32-cleanroom-mono-red'
assert decks['decks'][1]['slug'] == 'p32-cleanroom-atraxa'
deck = load('deck.json')
assert deck['counts'] == {'mainboard': 60, 'sideboard': 15, 'commander': 0, 'companion': 0, 'total': 75}
assert deck['mainboard_dict']['Lightning Bolt'] == 4 and deck['mainboard_dict']['Mountain'] == 20
assert deck['sideboard_dict']['Smash to Smithereens'] == 4
assert deck['color'] == 'R' and deck['color_identity'] == 'R' and deck['archetype'] == 'aggro'
assert abs(deck['avg_cmc'] - 97.0/55.0) < 1e-9
assert deck['metadata']['format'] == 'modern'
assert len(deck['decklist_id']) == 36 and len(deck['decklist_sha256']) == 64
assert deck['decklist'] == expected_regular and deck['decklist_extended'] == expected_extended

cards = load('cards.json')
assert cards['count'] == 2
assert {c['name'] for c in cards['cards']} == {'Lightning Bolt', 'Rift Bolt'}
card = load('card.json')
assert card['name'] == 'Lightning Bolt' and card['id'] == 'p32-cleanroom-0001'
assert card['set'] == 'm10' and card['collector_number'] == '146'
assert load('card_fire.json')['name'] == 'Fire // Ice'
assert load('snapshots.json')['count'] == 1 and load('snapshots.json')['active_id'] == 1
assert load('snapshot.json')['version'] == 'embedded-fixture-1' and load('snapshot.json')['active'] is True

sources = load('sources.json')
assert sources['allowed_count'] == 3 and sources['disabled_count'] >= 44
allowed_names = {s['name'] for s in sources['allowed']}
assert allowed_names == {'user-supplied', 'permitted-fixture', 'permitted-snapshot'}
disabled_names = {s['name'] for s in sources['disabled']}
assert {'youtube', 'aetherhub', 'archidekt', '17lands', 'mtggoldfish', 'goldfish'}.issubset(disabled_names)
assert 'no scraping' in sources['policy']

parsed = load('parsed.json')
assert parsed['count'] == 1
p0 = parsed['decks'][0]
assert p0['counts'] == {'mainboard': 60, 'sideboard': 15, 'commander': 0, 'companion': 0, 'total': 75}
assert p0['metadata']['name'] == 'P32 Cleanroom Mono-Red'
assert p0['regular_sha256'] == hashlib.sha256(expected_regular.encode()).hexdigest()
assert p0['extended_sha256'] == hashlib.sha256(expected_extended.encode()).hexdigest()
assert len(p0['decklist_id']) == 36 and len(p0['decklist_extended_id']) == 36
assert next(e for e in p0['mainboard'] if e['name'] == 'Lightning Bolt')['quantity'] == 4

norm = load('normalized.json')
assert norm['counts'] == {'mainboard': 60, 'sideboard': 15, 'commander': 0, 'companion': 0, 'total': 75}
assert norm['mainboard_dict']['Lightning Bolt'] == 4 and norm['sideboard_dict']['Dragon\'s Claw'] == 4
assert norm['decklist'] == expected_regular, 'normalised regular decklist differs from fixture'
assert norm['decklist_extended'] == expected_extended, 'normalised extended decklist differs from fixture'
assert norm['decklist_id'] == p0['decklist_id']
assert norm['archetype'] == 'aggro' and norm['color'] == 'R'
assert abs(norm['avg_cmc'] - 97.0/55.0) < 1e-9
assert norm['type_counts']['creatures'] == 12 and norm['type_counts']['instants'] == 24

forge = (smoke / 'export-forge.txt').read_text()
assert forge.startswith('[metadata]\nName=P32 Cleanroom Mono-Red')
assert 'Format=modern' in forge and 'Author=cleanroom-fixture' in forge and 'Source=permitted-fixture' in forge
assert '[Main]' in forge and '4 Lightning Bolt|M10' in forge and '4 Eidolon of the Great Revel|JOU' in forge
assert '[Sideboard]' in forge and '4 Smash to Smithereens|M13' in forge
xmage = (smoke / 'export-xmage.txt').read_text()
assert xmage.startswith('NAME:P32 Cleanroom Mono-Red') and 'FORMAT:modern' in xmage
assert '4 [M10:146] Lightning Bolt' in xmage and '20 [M10:243] Mountain' in xmage
assert 'SB: 4 [M13:148] Smash to Smithereens' in xmage
exp_json = load('export-json.json')
assert exp_json['metadata']['format'] == 'modern'
assert exp_json['decklist'] == expected_extended
assert exp_json['decklist_id'] == norm['decklist_id']
rt_forge = load('rt-forge.json')
assert rt_forge['count'] == 1
rf = rt_forge['decks'][0]
assert rf['metadata']['name'] == 'P32 Cleanroom Mono-Red' and rf['metadata']['format'] == 'modern'
assert rf['metadata']['author'] == 'cleanroom-fixture'
assert rf['counts'] == {'mainboard': 60, 'sideboard': 15, 'commander': 0, 'companion': 0, 'total': 75}
assert next(e for e in rf['mainboard'] if e['name'] == 'Lightning Bolt')['set_code'] == 'm10'
assert next(e for e in rf['sideboard'] if e['name'] == 'Smash to Smithereens')['quantity'] == 4
rt_xmage = load('rt-xmage.json')
assert rt_xmage['count'] == 1
rx = rt_xmage['decks'][0]
assert rx['metadata']['name'] == 'P32 Cleanroom Mono-Red' and rx['metadata']['format'] == 'modern'
assert rx['counts'] == {'mainboard': 60, 'sideboard': 15, 'commander': 0, 'companion': 0, 'total': 75}
xb = next(e for e in rx['mainboard'] if e['name'] == 'Lightning Bolt')
assert xb['quantity'] == 4 and xb['set_code'] == 'm10' and xb['collector_number'] == '146'
xs = next(e for e in rx['sideboard'] if e['name'] == 'Smash to Smithereens')
assert xs['set_code'] == 'm13' and xs['collector_number'] == '148'
auto = load('export-forge-dir.json')
assert auto['exported'] is True and auto['filename'] == 'forge__cleanroom-fixture_P32_Cleanroom_Mono-Red.dck'
assert auto['file'].endswith('/' + auto['filename']) and pathlib.Path(auto['file']).read_text() == forge
ec = load('export-cards.json')
assert ec['exported'] is True and ec['sha256'] == cards_sha

imp = load('import_variant.json')
assert imp['imported'] is True and imp['duplicate'] is False and imp['inserted'] == 1
assert imp['source'] == 'user-supplied' and len(imp['sha256']) == 64
imp_dup = load('import_variant_dup.json')
assert imp_dup['duplicate'] is True and imp_dup['inserted'] == 0
assert imp_dup['sha256'] == imp['sha256'] and imp_dup['existing_deck_id'] == imp['deck_id']
assert 'source_disabled' in (smoke / 'bad_source.err').read_text()
assert 'youtube' in (smoke / 'bad_source.err').read_text()
assert 'source_required' in (smoke / 'missing_source.err').read_text()

state = json.load(open(smoke / 'state.json'))
assert state['schema'] == 'port-p32-mtg-mazz3rr.state.v1' and len(state['decks']) == 3
assert state['cards_snapshot']['sha256'] == cards_sha
si = load('state-import.json')
assert si['object'] == 'state_import' and si['imported'] is True and si['decks_inserted'] == 1
assert si['decks_skipped'] == 2 and si['cards_snapshot_duplicate'] is True
status2 = load('status2.json')
assert status2['decks'] == 3 and status2['decklists'] == 4 and status2['cards'] == 30

ci = load('import_cards.json')
assert ci['imported'] is True and ci['cards'] == 2 and ci['version'] == 'smoke-v2'
assert ci['skipped'] == 0 and ci['source'] == 'user-supplied'
ci_dup = load('import_cards_dup.json')
assert ci_dup['duplicate'] is True and ci_dup['inserted'] == 0
status3 = load('status3.json')
assert status3['cards'] == 2 and status3['card_snapshots'] == 2
assert status3['active_snapshot']['version'] == 'smoke-v2'
assert load('cards3.json')['count'] == 2
assert load('card_smoke.json')['name'] == 'Smoke Bolt'
ec2 = load('export_cards2.json')
assert ec2['sha256'] == sha(smoke / 'custom-cards.json')

prov = [json.loads(l) for l in (smoke / 'data' / 'provenance.jsonl').read_text().strip().splitlines()]
assert any(e['source'] == 'embedded:fixtures/cards.json' and e['sha256'] == cards_sha for e in prov)
assert any(e['source'] == 'embedded:fixtures/deck-arena.txt' and e['sha256'] == sha(fixture_deck) for e in prov)
assert sum(1 for e in prov if e['source'] == 'import:decklist:user-supplied' and e['sha256'] == imp['sha256']) == 1
prov2 = [json.loads(l) for l in (smoke / 'data2' / 'provenance.jsonl').read_text().strip().splitlines()]
assert any(e['source'] == 'import:state:user-supplied' for e in prov2)
prov3 = [json.loads(l) for l in (smoke / 'data3' / 'provenance.jsonl').read_text().strip().splitlines()]
assert any(e['source'] == 'import:card-snapshot:user-supplied' and e['sha256'] == sha(smoke / 'custom-cards.json') for e in prov3)
print('CLI smoke: status/decks/deck/cards/card/snapshots/sources/parse-decklist/normalize/exports/import/dedupe/disabled-source/state-roundtrip/cards/provenance/permissions PASS')
PY

# ---- HTTP smoke walk (actual release binary) ----
"$BIN" --headless --data-dir "$HTTP_DATA" serve --addr "127.0.0.1:$PORT" > "$SMOKE_DIR/server.log" 2>&1 &
SERVER_PID=$!
python3 - "$PORT" "$SMOKE_DIR" "$CRATE" <<'PY'
import hashlib, json, pathlib, sys, time, urllib.request, urllib.error
port, smoke, crate = sys.argv[1], pathlib.Path(sys.argv[2]), pathlib.Path(sys.argv[3])
base = f"http://127.0.0.1:{port}"
fixture_deck = (crate / 'fixtures/deck-arena.txt').read_text()
expected_regular = (crate / 'fixtures/expected-regular.txt').read_text()
expected_extended = (crate / 'fixtures/expected-extended.txt').read_text()
cards_sha = hashlib.sha256((crate / 'fixtures/cards.json').read_bytes()).hexdigest()

def wait():
    for _ in range(150):
        try:
            urllib.request.urlopen(base + "/healthz", timeout=1).read()
            return
        except Exception:
            time.sleep(0.1)
    raise SystemExit("server did not start")
wait()

def request(path, method="GET", body=None, headers=None, code=200):
    data = None
    hdrs = dict(headers or {})
    if body is not None:
        if isinstance(body, (dict, list)):
            data = json.dumps(body).encode()
            hdrs.setdefault("Content-Type", "application/json")
        elif isinstance(body, str):
            data = body.encode()
            hdrs.setdefault("Content-Type", "text/plain")
        else:
            data = body
    req = urllib.request.Request(base + path, data=data, headers=hdrs, method=method)
    try:
        r = urllib.request.urlopen(req, timeout=8)
        status, raw = r.status, r.read()
    except urllib.error.HTTPError as e:
        status, raw = e.code, e.read()
    if status != code:
        raise SystemExit(f"{method} {path}: HTTP {status} expected {code}: {raw[:400]!r}")
    return raw

def jget(path, code=200, **kw):
    return json.loads(request(path, code=code, **kw))

health = jget("/healthz")
assert health["status"] == "ok" and health["port"] == "p32-mtg-mazz3rr"
assert health["runtime"] == "rust-single-binary"
assert health["cards"] == 30 and health["decks"] == 2 and health["routes"] == 22
assert health["ui_assets"] == 3 and health["shared_ui_assets"] >= 1
assert health["scraping"] is False and health["network"] is False
assert len(health["fixture_hashes"]) == 10
assert any(h["name"] == "fixtures/cards.json" and h["sha256"] == cards_sha for h in health["fixture_hashes"])

status = jget("/api/status")
assert status["decks"] == 2 and status["decklists"] == 4 and status["imports"] == 0
assert status["sources"]["disabled_count"] >= 44

sources = jget("/api/sources")
assert sources["allowed_count"] == 3 and sources["disabled_count"] >= 44
assert "no scraping" in sources["policy"]
assert any(s["name"] == "youtube" for s in sources["disabled"])
assert any(s["name"] == "aetherhub" for s in sources["disabled"])

cards = jget("/api/cards?q=bolt")
assert cards["count"] == 2
bolt = jget("/api/cards/Lightning%20Bolt")
assert bolt["name"] == "Lightning Bolt" and bolt["id"] == "p32-cleanroom-0001"
on_collector = jget("/api/cards/Lightning%20Bolt?set=M10&collector=146")
assert on_collector["id"] == "p32-cleanroom-0001"
assert jget("/api/cards/Fire")["name"] == "Fire // Ice"
assert jget("/api/cards/No%20Such%20Card", code=404)["error"] == "card_not_found"

snaps = jget("/api/snapshots")
assert snaps["count"] == 1 and snaps["active_id"] == 1
assert jget("/api/snapshots/1")["version"] == "embedded-fixture-1"
assert jget("/api/snapshots/99", code=404)["error"] == "snapshot_not_found"
assert jget("/api/snapshots/abc", code=400)["error"] == "bad_query"

decks = jget("/api/decks")
assert decks["count"] == 2
assert jget("/api/decks?format=modern")["count"] == 1
assert jget("/api/decks?format=commander")["count"] == 1
assert jget("/api/decks?archetype=aggro")["count"] == 2
deck = jget("/api/decks/p32-cleanroom-mono-red")
assert deck["counts"] == {"mainboard": 60, "sideboard": 15, "commander": 0, "companion": 0, "total": 75}
assert deck["mainboard_dict"]["Lightning Bolt"] == 4 and deck["archetype"] == "aggro"
assert jget("/api/decks/9999", code=404)["error"] == "deck_not_found"
assert jget("/api/decks/nope", code=404)["error"] == "deck_not_found"

exp = jget("/api/decks/p32-cleanroom-mono-red/export?format=arena")
assert exp["format"] == "arena" and exp["text"] == expected_regular
assert exp["sha256"] == hashlib.sha256(expected_regular.encode()).hexdigest()
assert request("/api/decks/p32-cleanroom-mono-red/export?format=arena&raw=1").decode() == expected_regular
exp_ext = jget("/api/decks/p32-cleanroom-mono-red/export?format=arena-extended")
assert exp_ext["text"] == expected_extended
forge_exp = jget("/api/decks/p32-cleanroom-mono-red/export?format=forge")
assert "4 Lightning Bolt|M10" in forge_exp["text"]
assert forge_exp["filename"] == "forge__cleanroom-fixture_P32_Cleanroom_Mono-Red.dck"
assert "SB: 4 [M13:148] Smash to Smithereens" in jget("/api/decks/p32-cleanroom-mono-red/export?format=xmage")["text"]
dl = urllib.request.urlopen(base + "/api/decks/p32-cleanroom-mono-red/export?format=forge&download=1", timeout=8)
assert dl.read().decode().startswith("[metadata]\nName=P32 Cleanroom Mono-Red")
assert 'attachment; filename="forge__cleanroom-fixture_P32_Cleanroom_Mono-Red.dck"' in dl.headers.get("Content-Disposition", "")
rt_http = jget("/api/parse-decklist", method="POST", body=forge_exp["text"])
assert rt_http["decks"][0]["counts"]["mainboard"] == 60 and rt_http["decks"][0]["counts"]["sideboard"] == 15
assert json.loads(jget("/api/decks/p32-cleanroom-mono-red/export?format=json")["text"])["decklist"] == expected_extended
assert jget("/api/decks/p32-cleanroom-mono-red/export?format=nope", code=400)["error"] == "bad_query"

parsed = jget("/api/parse-decklist", method="POST", body=fixture_deck)
assert parsed["count"] == 1
p0 = parsed["decks"][0]
assert p0["counts"] == {"mainboard": 60, "sideboard": 15, "commander": 0, "companion": 0, "total": 75}
assert p0["decklist_id"] and len(p0["regular_sha256"]) == 64
parsed_json = jget("/api/parse-decklist", method="POST", body={"decklist": fixture_deck})
assert parsed_json["decks"][0]["regular_sha256"] == p0["regular_sha256"]
assert jget("/api/parse-decklist", method="POST", body="not a deck line", code=400)["error"] == "bad_decklist"

norm = jget("/api/normalize", method="POST", body={"decklist": fixture_deck, "format": "modern"})
assert norm["counts"]["mainboard"] == 60 and norm["archetype"] == "aggro"
assert norm["decklist"] == expected_regular and norm["decklist_extended"] == expected_extended
assert norm["decklist_id"] == p0["decklist_id"]
assert jget("/api/normalize", method="POST", body=fixture_deck)["counts"]["mainboard"] == 60
assert jget("/api/normalize", method="POST", body="Deck\n1 Not A Real Card\n", code=404)["error"] == "card_not_found"

assert jget("/api/import-deck", method="POST", body=fixture_deck, code=400)["error"] == "source_required"
disabled = jget("/api/import-deck?source=youtube", method="POST", body=fixture_deck, code=403)
assert disabled["error"] == "source_disabled" and "youtube" in disabled["detail"]
http_import = jget(
    "/api/import-deck?source=user-supplied",
    method="POST",
    body={"decklist": fixture_deck.rstrip() + "\n# http smoke comment\n", "name": "HTTP Smoke", "format": "modern", "author": "http"},
)
assert http_import["imported"] is True and http_import["duplicate"] is False and http_import["inserted"] == 1
http_dup = jget(
    "/api/import-deck?source=user-supplied",
    method="POST",
    body={"decklist": fixture_deck.rstrip() + "\n# http smoke comment\n", "name": "HTTP Smoke", "format": "modern", "author": "http"},
)
assert http_dup["duplicate"] is True and http_dup["inserted"] == 0
assert jget("/api/decks")["count"] == 3
assert jget("/api/decks?format=modern")["count"] == 2

assert jget("/api/import", method="POST", body="{}", code=400)["error"] == "source_required"
assert jget("/api/import?source=aetherhub", method="POST", body="{}", code=403)["error"] == "source_disabled"
assert jget("/api/import?source=user-supplied", method="POST", body="{}", code=400)["error"] == "bad_import"
assert jget("/api/import?source=user-supplied", method="POST", body="not a deck line", code=400)["error"] == "bad_decklist"
exported = jget("/api/export")
assert exported["schema"] == "port-p32-mtg-mazz3rr.state.v1" and len(exported["decks"]) == 3
assert exported["cards_snapshot"]["sha256"] == cards_sha
assert jget("/api/export-formats")["formats"] == ["arena", "arena-extended", "json", "forge", "xmage"]

# UI pages and embedded assets.
for path in [
    "/", "/import", "/decks", "/decks?format=modern", "/decks/p32-cleanroom-mono-red",
    "/cards", "/cards?q=bolt", "/cards/Lightning%20Bolt", "/sources", "/provenance",
]:
    html = request(path).decode()
    assert "<html" in html and "/static/style.css" in html and "/static/app.js" in html, f"bad UI page {path}"
home = request("/").decode()
assert "<form id=\"deck-form\"" in home and "user-supplied" in home and "mtg-mazz3rr" in home and "youtube" in home
assert "id=\"card-form\"" in home and "id=\"cards-json\"" in home and "id=\"load-sample\"" in home
assert "class=\"skip-link\"" in home and "aria-current=\"page\"" in home and "id=\"deck-author\"" in home
deck_page = request("/decks/p32-cleanroom-mono-red").decode()
assert "Mainboard" in deck_page and "Sideboard" in deck_page and "Lightning Bolt" in deck_page
assert "class=\"table-wrap\"" in deck_page and "raw=1&amp;download=1" in deck_page
assert "download=\"forge__cleanroom-fixture_P32_Cleanroom_Mono-Red.dck\"" in deck_page
cards_page = request("/cards?q=bolt").decode()
assert "Lightning Bolt" in cards_page and "Rift Bolt" in cards_page
sources_page = request("/sources").decode()
assert "youtube" in sources_page and "disabled" in sources_page
import_page = request("/import").decode()
assert "Import deck data" in import_page and "/api/normalize" in import_page
prov_page = request("/provenance").decode()
assert "embedded:fixtures/cards.json" in prov_page
card_page = request("/cards/Lightning%20Bolt").decode()
assert "Lightning Bolt" in card_page
css = request("/static/style.css").decode()
assert "color-scheme" in css and ":focus-visible" in css and ".table-wrap" in css
assert "@media (max-width: 640px)" in css and "prefers-color-scheme" in css
app_js = request("/static/app.js").decode()
assert "/api/normalize" in app_js and "/api/import-cards" in app_js and "load-sample" in app_js
assert "deck-author" in app_js and "cards-version" in app_js
assert "rust-embed" in request("/assets/README.txt").decode()
assert jget("/api/nope", code=404)["error"] == "not_found"
assert jget("/nope", code=404)["error"] == "not_found"
assert jget("/static/nope.css", code=404)["error"] == "not_found"
http_cards = [
    {"id": "p32-http-1", "name": "HTTP Bolt", "mana_cost": "{R}", "cmc": 1,
     "type_line": "Instant", "set": "HTP", "collector_number": "1",
     "oracle_id": "p32-http-oracle-1", "legalities": {"legacy": "legal"}},
]
assert jget("/api/import-cards", method="POST", body=http_cards, code=400)["error"] == "source_required"
assert jget("/api/import-cards?source=youtube", method="POST", body=http_cards, code=403)["error"] == "source_disabled"
hc = jget("/api/import-cards?source=user-supplied&version=http-v1", method="POST", body=http_cards)
assert hc["imported"] is True and hc["cards"] == 1 and hc["version"] == "http-v1"
assert jget("/api/import-cards?source=user-supplied&version=http-v1", method="POST", body=http_cards)["duplicate"] is True
assert jget("/api/cards?q=HTTP")["count"] == 1
assert jget("/api/snapshots")["count"] == 2
assert jget("/api/status")["cards"] == 1

prov = jget("/api/provenance")
assert prov["count"] >= 6
sources_seen = {e["source"] for e in prov["entries"]}
assert "embedded:fixtures/cards.json" in sources_seen
assert "embedded:fixtures/deck-arena.txt" in sources_seen
assert "import:decklist:user-supplied" in sources_seen
assert "import:card-snapshot:user-supplied" in sources_seen
assert any(e["source"] == "embedded:fixtures/cards.json" and e["sha256"] == cards_sha for e in prov["entries"])
assert sum(1 for e in prov["entries"] if e["source"] == "import:decklist:user-supplied" and e["sha256"] == http_import["sha256"]) == 1

print("HTTP smoke: health/status/cards/snapshots/decks/deck/exports/parse/normalize/import/dedupe/disabled-source/state/provenance/UI/assets/404 PASS")
PY

kill "$SERVER_PID" 2>/dev/null || true
wait "$SERVER_PID" 2>/dev/null || true
SERVER_PID=""

bash "$ROOT/scripts/mutate-p32-mtg-mazz3rr.sh"
echo "P32 gate: PASS"