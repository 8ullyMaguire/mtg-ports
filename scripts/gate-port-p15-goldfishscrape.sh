#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

python3 - <<'PY'
import csv, sys
p = 'parity/P15-goldfishscrape.csv'
with open(p, newline='') as fh:
    reader = csv.DictReader(fh)
    required = ['id','upstream','surface','behavior','test','status','evidence']
    if reader.fieldnames != required:
        sys.exit(f'bad columns: {reader.fieldnames}')
    rows = list(reader)
if len(rows) != 10:
    sys.exit(f'expected 10 parity rows (P15 inventory), got {len(rows)}')
allowed = {'pass','blocked','out-of-scope'}
expected_ids = [f'P15-{i:02d}' for i in range(1, 11)]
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
    'fixtures/aliases.json': '64f5213b42b402e20a1fd4b44fb1418d791f395af0cb0498b0cdaa952c0d071b',
    'fixtures/decks.json': 'ad2e5ae94f40ee9e0bcbdb8bbabbabe4339a28919de62e40d8f5035cec70a27a',
    'fixtures/formats.json': '280ee01780d7b1135abe10a0272b84d80aa92f51d36daceb934933c78efb189c',
    'fixtures/prices.json': '194fd85d2f8e22e368c45293a36e882f551b20caa2dd5390d84d046c9f1bf515',
    'fixtures/sources.json': '2595e695c81fe94942ac9403c6355e3e30095bcec7d6d1362c1cc8709f6be63f',
    'assets/app.css': 'b83a8865275b27401d1ea7e346989d05c4217b9cc47439368fa8c36092c5de7b',
    'migrations/0001_init.sql': '03bb1b782dcd86f64b88f1e394cf0c1bfa596b76c87c0a3856bd9c04fe394bc4',
}
print('fixture hashes:')
for rel, want in expected.items():
    p = pathlib.Path('crates/port-p15-goldfishscrape') / rel
    got = hashlib.sha256(p.read_bytes()).hexdigest()
    print(f'{got}  {p}')
    if got != want:
        sys.exit(f'fixture hash drift for {rel}: {got} != {want}')
PY

cargo test -p port-p15-goldfishscrape --quiet
cargo build --release -p port-p15-goldfishscrape
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p15-goldfishscrape"
test -x "$BIN"

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p15-smoke.XXXXXX")"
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
fixtures = json.load(open('crates/port-p15-goldfishscrape/fixtures/decks.json'))
(smoke / 'fixture.deck').write_text(fixtures[0]['decklist'])
(smoke / 'custom.deck').write_text('4 Lightning Bolt (M10) 146\n2 Consider (MID) 44\n')
(smoke / 'misspelled.deck').write_text('4 Lightning Bolt (M10) 146\n1 Lightnig Bolt (M10) 146\n')
PY

DATA="$SMOKE_DIR/data"
DATA2="$SMOKE_DIR/data2"
HTTP_DATA="$SMOKE_DIR/httpdata"

# ---- CLI smoke (real release binary, empty --data-dir) ----
"$BIN" --version > "$SMOKE_DIR/version.txt"
"$BIN" --headless --data-dir "$DATA" status > "$SMOKE_DIR/status.json"
"$BIN" --headless --data-dir "$DATA" decks > "$SMOKE_DIR/decks.json"
"$BIN" --headless --data-dir "$DATA" deck fixture-standard-mono-red > "$SMOKE_DIR/deck.json"
"$BIN" --headless --data-dir "$DATA" prices > "$SMOKE_DIR/prices.json"
"$BIN" --headless --data-dir "$DATA" price "Lightning Bolt" > "$SMOKE_DIR/price.json"
"$BIN" --headless --data-dir "$DATA" formats > "$SMOKE_DIR/formats.json"
"$BIN" --headless --data-dir "$DATA" format standard > "$SMOKE_DIR/format.json"
"$BIN" --headless --data-dir "$DATA" sources > "$SMOKE_DIR/sources.json"
"$BIN" --headless --data-dir "$DATA" parse-decklist "$SMOKE_DIR/fixture.deck" > "$SMOKE_DIR/parsed.json"
"$BIN" --headless --data-dir "$DATA" --source user-supplied import-decklist "$SMOKE_DIR/custom.deck" --name "Smoke Custom" --author smoke --format standard --archetype Control > "$SMOKE_DIR/import_custom.json"
"$BIN" --headless --data-dir "$DATA" --source user-supplied import-decklist "$SMOKE_DIR/custom.deck" --name "Smoke Custom" --author smoke --format standard --archetype Control > "$SMOKE_DIR/import_custom_dup.json"

set +e
"$BIN" --headless --data-dir "$DATA" --source mtggoldfish import-decklist "$SMOKE_DIR/custom.deck" > "$SMOKE_DIR/bad_source.out" 2> "$SMOKE_DIR/bad_source.err"
BAD_STATUS=$?
"$BIN" --headless --data-dir "$DATA" import-decklist "$SMOKE_DIR/custom.deck" > "$SMOKE_DIR/missing_source.out" 2> "$SMOKE_DIR/missing_source.err"
MISSING_STATUS=$?
set -e
test "$BAD_STATUS" -ne 0
test "$MISSING_STATUS" -ne 0
grep -q 'source_disabled' "$SMOKE_DIR/bad_source.err"
grep -q 'mtggoldfish' "$SMOKE_DIR/bad_source.err"
grep -q 'source_required' "$SMOKE_DIR/missing_source.err"

"$BIN" --headless --data-dir "$DATA" --source user-supplied import-decklist "$SMOKE_DIR/misspelled.deck" --name "Smoke Clean" --format standard --archetype Control > "$SMOKE_DIR/import_clean.json"
CLEAN_ID="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["deck_id"])' "$SMOKE_DIR/import_clean.json")"
"$BIN" --headless --data-dir "$DATA" clean-database > "$SMOKE_DIR/clean_dry.json"
"$BIN" --headless --data-dir "$DATA" clean-database --apply > "$SMOKE_DIR/clean_apply.json"
"$BIN" --headless --data-dir "$DATA" deck "$CLEAN_ID" > "$SMOKE_DIR/clean_deck.json"
"$BIN" --headless --data-dir "$DATA" export "$SMOKE_DIR/export.json" > "$SMOKE_DIR/export_result.json"
"$BIN" --headless --data-dir "$DATA2" --source user-supplied --import "$SMOKE_DIR/export.json" > "$SMOKE_DIR/import_dataset.json"
"$BIN" --headless --data-dir "$DATA2" status > "$SMOKE_DIR/status2.json"

python3 - "$SMOKE_DIR" <<'PY'
import hashlib, json, pathlib, sys
smoke = pathlib.Path(sys.argv[1])
def load(name):
    return json.load(open(smoke / name))

assert (smoke / 'version.txt').read_text().strip().startswith('port-p15-goldfishscrape ')
status = load('status.json')
assert status['port'] == 'p15-goldfishscrape'
assert status['decks'] == 5 and status['prices'] == 20 and status['price_cards'] == 19
assert status['formats'] == 4 and status['sources'] == 6 and status['imports'] == 0
assert status['runtime'] if 'runtime' in status else True
decks = load('decks.json')
assert decks['count'] == 5 and decks['decks'][0]['slug'] == 'fixture-standard-mono-red'
deck = load('deck.json')
assert deck['counts'] == {'mainboard': 12, 'sideboard': 3, 'commander': 0, 'total': 15}
assert deck['mainboard_dict'] == {'Lava Spike': 4, 'Lightning Bolt': 4, 'Monastery Swiftspear': 4}
assert deck['price']['mainboard_usd_cents'] == 1196
assert deck['price']['sideboard_usd_cents'] == 1850
assert deck['price']['total_usd_cents'] == 3046
assert deck['price']['missing_priced'] == []
assert deck['legality']['legal'] is True and deck['legality']['format'] == 'standard'
parsed = load('parsed.json')
assert parsed['counts'] == {'mainboard': 12, 'sideboard': 3, 'commander': 0, 'total': 15}
assert parsed['mainboard_dict'] == deck['mainboard_dict']
assert parsed['hash'] == deck['hash'] and len(parsed['hash']) == 64
prices = load('prices.json')
assert prices['count'] == 19 and prices['printing_count'] == 20
price = load('price.json')
assert price['card_name'] == 'Lightning Bolt' and price['printing_count'] == 2
assert price['best_usd'] == 1.25 and price['min_usd'] == 1.25 and price['max_usd'] == 25.0
assert price['best_printing']['set_code'] == 'M10'
formats = load('formats.json')
assert formats['count'] == 4
fmt = load('format.json')
assert fmt['code'] == 'standard' and fmt['deck_count'] == 2
assert fmt['legal_decks'] == 2 and fmt['illegal_decks'] == 0
assert any(a['name'] == 'Control' and a['decks'] == 1 and abs(a['share'] - 0.5) < 1e-12 for a in fmt['archetypes'])
sources = load('sources.json')
assert sources['count'] == 6 and sources['enabled_count'] == 3 and sources['disabled_count'] == 3
for name in ['mtggoldfish', 'aetherhub', 'mtgazone']:
    entry = next(s for s in sources['sources'] if s['name'] == name)
    assert entry['enabled'] is False and 'live scraping disabled' in entry['reason']
imp = load('import_custom.json')
assert imp['imported'] is True and imp['duplicate'] is False and imp['inserted'] == 1
assert imp['source'] == 'user-supplied' and len(imp['sha256']) == 64
imp_dup = load('import_custom_dup.json')
assert imp_dup['duplicate'] is True and imp_dup['inserted'] == 0 and imp_dup['sha256'] == imp['sha256']
assert 'source_disabled' in (smoke / 'bad_source.err').read_text() and 'mtggoldfish' in (smoke / 'bad_source.err').read_text()
assert 'source_required' in (smoke / 'missing_source.err').read_text()
dry = load('clean_dry.json')
assert dry['renamed'] == 1 and dry['merged'] == 1 and dry['changed'] is True and dry['applied'] is False
apply = load('clean_apply.json')
assert apply['applied'] is True and apply['renamed'] == 1 and apply['merged'] == 1
clean_deck = load('clean_deck.json')
assert clean_deck['mainboard_dict'] == {'Lightning Bolt': 5} and clean_deck['counts']['mainboard'] == 5
exp = load('export_result.json')
assert exp['exported'] is True
exported = json.load(open(smoke / 'export.json'))
assert exported['port'] == 'p15-goldfishscrape'
assert len(exported['decks']) == 7 and len(exported['prices']) == 20 and len(exported['formats']) == 4
ds = load('import_dataset.json')
assert ds['imported'] is True and ds['duplicate'] is False
assert ds['counts']['decks'] == 2 and ds['decks_skipped'] == 5 and ds['inserted'] == 2
status2 = load('status2.json')
assert status2['decks'] == 7 and status2['prices'] == 20 and status2['formats'] == 4
prov_lines = (smoke / 'data' / 'provenance.jsonl').read_text().strip().splitlines()
prov = [json.loads(l) for l in prov_lines]
deck_sha = hashlib.sha256(open('crates/port-p15-goldfishscrape/fixtures/decks.json', 'rb').read()).hexdigest()
assert any(e['source'] == 'embedded:fixtures/decks.json' and e['sha256'] == deck_sha for e in prov)
assert sum(1 for e in prov if e['source'] == 'import:decklist:user-supplied' and e['sha256'] == imp['sha256']) == 1
prov2 = [json.loads(l) for l in (smoke / 'data2' / 'provenance.jsonl').read_text().strip().splitlines()]
assert any(e['source'] == 'embedded:fixtures/decks.json' for e in prov2)
assert any(e['source'] == 'import:dataset:user-supplied' for e in prov2)
print('CLI smoke: status/decks/deck/parse-decklist/prices/price/formats/format/sources/import/dedupe/disabled-source/clean-database/export/import-dataset/provenance PASS')
PY

# ---- HTTP smoke walk ----
"$BIN" --data-dir "$HTTP_DATA" serve --addr "127.0.0.1:$PORT" > "$SMOKE_DIR/server.log" 2>&1 &
SERVER_PID=$!
python3 - "$PORT" "$SMOKE_DIR" <<'PY'
import hashlib, json, sys, time, urllib.request, urllib.error
port, smoke = sys.argv[1], sys.argv[2]
base = f"http://127.0.0.1:{port}"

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
assert health["status"] == "ok" and health["port"] == "p15-goldfishscrape"
assert health["runtime"] == "rust-single-binary", health
assert health["ui_assets"] >= 1 and health["shared_ui_assets"] >= 1
deck_sha = hashlib.sha256(open("crates/port-p15-goldfishscrape/fixtures/decks.json", "rb").read()).hexdigest()
assert any(h["name"] == "fixtures/decks.json" and h["sha256"] == deck_sha for h in health["fixture_hashes"]), health["fixture_hashes"]
assert len(health["fixture_hashes"]) == 7

status = jget("/api/status")
assert status["decks"] == 5 and status["prices"] == 20 and status["price_cards"] == 19
assert status["formats"] == 4 and status["sources"] == 6 and status["imports"] == 0

decks = jget("/api/decks")
assert decks["count"] == 5 and decks["decks"][0]["slug"] == "fixture-standard-mono-red"
assert jget("/api/decks?format=standard")["count"] == 2
deck = jget("/api/decks/fixture-standard-mono-red")
assert deck["counts"] == {"mainboard": 12, "sideboard": 3, "commander": 0, "total": 15}
assert deck["mainboard_dict"] == {"Lava Spike": 4, "Lightning Bolt": 4, "Monastery Swiftspear": 4}
assert deck["price"]["total_usd_cents"] == 3046
assert deck["legality"]["legal"] is True
assert deck["legality"]["format"] == "standard"
assert jget("/api/decks/fixture-standard-azorius-control")["price"]["total_usd_cents"] == 3630
phoenix = jget("/api/decks/fixture-modern-phoenix")
assert phoenix["legality"]["legal"] is False
assert any(v["name"] == "Faithless Looting" and v["reason"] == "banned" for v in phoenix["legality"]["violations"])
commander = jget("/api/decks/fixture-commander-artifacts")
assert commander["mainboard_dict"]["Sol Ring"] == 2 and commander["price"]["total_usd_cents"] == 560
assert jget("/api/decks/9999", code=404)["error"] == "deck_not_found"
assert jget("/api/decks/nope", code=404)["error"] == "deck_not_found"

prices = jget("/api/prices")
assert prices["count"] == 19 and prices["printing_count"] == 20
assert jget("/api/prices?q=bolt")["count"] == 2
bolt = jget("/api/prices/Lightning%20Bolt")
assert bolt["card_name"] == "Lightning Bolt" and bolt["printing_count"] == 2
assert bolt["best_usd"] == 1.25 and bolt["min_usd"] == 1.25 and bolt["max_usd"] == 25.0
assert bolt["best_printing"]["set_code"] == "M10"
assert jget("/api/prices/lightning%20bolt")["card_name"] == "Lightning Bolt"
assert jget("/api/prices/lightnig%20bolt")["card_name"] == "Lightning Bolt"
assert jget("/api/prices/Not%20A%20Card", code=404)["error"] == "card_not_found"

formats = jget("/api/formats")
assert formats["count"] == 4
std = next(f for f in formats["formats"] if f["code"] == "standard")
assert std["deck_count"] == 2 and std["banned"] == ["Fable of the Mirror-Breaker"]
control = next(a for a in std["archetypes"] if a["name"] == "Control")
assert control["decks"] == 1 and abs(control["share"] - 0.5) < 1e-12
std_detail = jget("/api/formats/standard")
assert std_detail["legal_decks"] == 2 and std_detail["illegal_decks"] == 0
modern_detail = jget("/api/formats/modern")
assert modern_detail["legal_decks"] == 1 and modern_detail["illegal_decks"] == 1
assert any(d["slug"] == "fixture-modern-phoenix" and d["legal"] is False for d in modern_detail["decks"])
assert jget("/api/formats/vintage", code=404)["error"] == "format_not_found"

sources = jget("/api/sources")
assert sources["count"] == 6 and sources["enabled_count"] == 3 and sources["disabled_count"] == 3
assert "no default network scraping" in sources["policy"]
for name in ["mtggoldfish", "aetherhub", "mtgazone"]:
    entry = next(s for s in sources["sources"] if s["name"] == name)
    assert entry["enabled"] is False and "live scraping disabled" in entry["reason"]

parsed = jget("/api/parse-decklist", method="POST", body="4 Lightning Bolt (M10) 146\nSB: 2 Counterspell (MH2) 267\n")
assert parsed["counts"] == {"mainboard": 4, "sideboard": 2, "commander": 0, "total": 6}
assert parsed["mainboard_dict"] == {"Lightning Bolt": 4}
assert parsed["sideboard_dict"] == {"Counterspell": 2}
assert len(parsed["hash"]) == 64
bad_deck = jget("/api/parse-decklist", method="POST", body="not a deck line", code=400)
assert bad_deck["error"] == "bad_decklist"

# Explicit source mode refusals and imports.
assert jget("/api/import/decklist", method="POST", body="4 Lightning Bolt\n", code=400)["error"] == "source_required"
disabled = jget("/api/import/decklist?source=mtggoldfish", method="POST", body="4 Lightning Bolt\n", code=403)
assert disabled["error"] == "source_disabled" and "mtggoldfish" in disabled["detail"]
http_import = jget(
    "/api/import/decklist?source=user-supplied",
    method="POST",
    body={"decklist": "4 Lightning Bolt (M10) 146\n2 Consider (MID) 44\n", "name": "HTTP Custom", "format": "standard", "archetype": "Control"},
)
assert http_import["imported"] is True and http_import["duplicate"] is False and http_import["inserted"] == 1
http_dup = jget(
    "/api/import/decklist?source=user-supplied",
    method="POST",
    body={"decklist": "4 Lightning Bolt (M10) 146\n2 Consider (MID) 44\n", "name": "HTTP Custom", "format": "standard", "archetype": "Control"},
)
assert http_dup["duplicate"] is True and http_dup["inserted"] == 0
assert jget("/api/decks")["count"] == 6

assert jget("/api/import", method="POST", body="{}", code=400)["error"] == "source_required"
assert jget("/api/import?source=aetherhub", method="POST", body="{}", code=403)["error"] == "source_disabled"
assert jget("/api/import?source=user-supplied", method="POST", body="not json", code=400)["error"] == "bad_import"
dataset = {"prices": [{"card_name": "Smoke Card", "set_code": "TST", "collector_number": "1", "vendor": "fixture-vendor", "usd": 1.0, "tix": 0.1, "eur": 0.9}]}
ds_import = jget("/api/import?source=user-supplied", method="POST", body=dataset)
assert ds_import["imported"] is True and ds_import["counts"]["prices"] == 1
assert jget("/api/prices?q=smoke")["count"] == 1
ds_dup = jget("/api/import?source=user-supplied", method="POST", body=dataset)
assert ds_dup["duplicate"] is True and ds_dup["inserted"] == 0

# HTTP clean_database dry-run/apply with a misspelled deck.
clean_import = jget(
    "/api/import/decklist?source=user-supplied",
    method="POST",
    body={"decklist": "4 Lightning Bolt (M10) 146\n1 Lightnig Bolt (M10) 146\n", "name": "HTTP Clean", "format": "standard"},
)
clean_id = clean_import["deck_id"]
dry = jget("/api/clean-database", method="POST", body={"apply": False})
assert dry["renamed"] == 1 and dry["merged"] == 1 and dry["changed"] is True and dry["applied"] is False
before = jget(f"/api/decks/{clean_id}")
assert before["mainboard_dict"]["Lightning Bolt"] == 4 and before["mainboard_dict"]["Lightnig Bolt"] == 1
applied = jget("/api/clean-database", method="POST", body={"apply": True})
assert applied["applied"] is True
after = jget(f"/api/decks/{clean_id}")
assert after["mainboard_dict"] == {"Lightning Bolt": 5} and after["counts"]["mainboard"] == 5
assert jget("/api/decks")["count"] == 7

prov = jget("/api/provenance")
assert prov["count"] >= 8
sources_seen = {e["source"] for e in prov["entries"]}
assert "embedded:fixtures/decks.json" in sources_seen
assert "import:decklist:user-supplied" in sources_seen
assert "import:dataset:user-supplied" in sources_seen
assert any(e["source"] == "embedded:fixtures/decks.json" and e["sha256"] == deck_sha for e in prov["entries"])
assert sum(1 for e in prov["entries"] if e["source"] == "import:decklist:user-supplied" and e["sha256"] == http_import["sha256"]) == 1

exported = jget("/api/export")
assert exported["port"] == "p15-goldfishscrape"
assert len(exported["decks"]) == 7 and len(exported["prices"]) == 21 and len(exported["formats"]) == 4
assert jget("/api/nope", code=404)["error"] == "not_found"

# UI pages and embedded assets.
for path in [
    "/", "/decks", "/decks?format=standard", "/decks/fixture-standard-mono-red",
    "/prices", "/prices?q=bolt", "/prices/Lightning%20Bolt",
    "/formats", "/formats/standard", "/sources", "/import", "/provenance",
]:
    html = request(path).decode()
    assert "<html" in html and "/static/app.css" in html, f"bad UI page {path}"
home = request("/").decode()
assert "<form" in home and "GoldfishScrape" in home
assert "<h1>GoldfishScrape Homepage</h1>" in home and "Popular decks" in home and "Tools &amp; features" in home
assert 'class="skip-link"' in home and '<nav class="site-nav" aria-label="Main">' in home and 'role="search"' in home
deck_page = request("/decks/fixture-standard-mono-red").decode()
assert "Mono-Red Aggro" in deck_page and "Lightning Bolt" in deck_page and "legal" in deck_page
import_page = request("/import").decode()
assert "/api/parse-decklist" in import_page and "clean-database" in import_page and "mtggoldfish" in import_page
for id in ["parseText", "importText", "datasetText"]:
    assert f'<label for="{id}">' in import_page, f"missing label for {id}"
assert 'aria-live="polite"' in import_page
sources_page = request("/sources").decode()
assert "mtggoldfish" in sources_page and "disabled" in sources_page
format_page = request("/formats/standard").decode()
assert "Standard" in format_page and "Mono-Red Aggro" in format_page and "Control" in format_page
price_page = request("/prices/Lightning%20Bolt").decode()
assert "Lightning Bolt" in price_page and "$1.25" in price_page
provenance_page = request("/provenance").decode()
assert 'class="data-table hash-table"' in provenance_page and 'class="path"' in provenance_page
for path in ["/decks", "/prices", "/formats", "/sources", "/import", "/provenance", "/decks/fixture-standard-mono-red", "/prices/Lightning%20Bolt", "/formats/standard"]:
    html = request(path).decode()
    assert html.count("<h1") == 1, f"expected one h1 on {path}"
    assert 'aria-current="page"' in html, f"missing aria-current on {path}"
css = request("/static/app.css").decode()
assert "@media" in css and "overflow-wrap" in css and "max-width: 720px" in css
assert "color-scheme" in css
assert "--brand: #ee9746" in css and ".hash-table" in css and "--link: #0068db" in css
assert "rust-embed" in request("/assets/README.txt").decode()
assert jget("/nope", code=404)["error"] == "not_found"
assert jget("/static/nope.css", code=404)["error"] == "not_found"
print("HTTP smoke: health/status/decks/deck/prices/price/formats/format/sources/parse/import/dedupe/disabled-source/clean-database/provenance/export/UI/assets/404 PASS")
PY

kill "$SERVER_PID" 2>/dev/null || true
wait "$SERVER_PID" 2>/dev/null || true
SERVER_PID=""

bash "$ROOT/scripts/mutate-p15-goldfishscrape.sh"
echo "P15 gate: PASS"
