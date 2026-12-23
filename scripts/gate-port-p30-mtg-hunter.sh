#!/usr/bin/env bash
# P30 gate — clean-room mtg-hunter parity port.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

echo "== parity matrix =="
python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P30-mtg-hunter.csv')
rows = list(csv.DictReader(p.open()))
required = ['id', 'upstream', 'surface', 'behavior', 'test', 'status', 'evidence']
if not rows:
    sys.exit('empty parity file')
if list(rows[0].keys()) != required:
    sys.exit(f'bad columns: {list(rows[0].keys())}')
allowed = {'pass', 'blocked', 'out-of-scope'}
for r in rows:
    for k in required:
        if not (r.get(k) or '').strip():
            sys.exit(f'empty {k} in {r.get("id")}')
    if r['status'] not in allowed:
        sys.exit(f'bad status in {r["id"]}: {r["status"]}')
    if 'todo' in (r['test'] + ' ' + r['evidence']).lower():
        sys.exit(f'todo marker in {r["id"]}')
ids = [r['id'] for r in rows]
expected = [f'P30-{i:02d}' for i in range(1, 12)]
if ids != expected:
    sys.exit(f'expected 11 inventory rows P30-01..P30-11, got {ids}')
must = {'P30-04': 'out-of-scope', 'P30-11': 'out-of-scope'}
for rid, status in must.items():
    got = next(r['status'] for r in rows if r['id'] == rid)
    if got != status:
        sys.exit(f'{rid} expected status {status}, got {got}')
for r in rows:
    if r['status'] == 'pass' and ('tests::' not in r['test'] and 'gate smoke' not in r['test']):
        sys.exit(f'pass row {r["id"]} lacks a real test/smoke reference')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out={sum(r["status"]=="out-of-scope" for r in rows)}')
for r in rows:
    if r['status'] != 'pass':
        print(f'  {r["status"]}: {r["id"]} -> {r["evidence"][:140]}')
PY

echo "== fixture hashes =="
sha256sum \
  crates/port-p30-mtg-hunter/fixtures/cards.json \
  crates/port-p30-mtg-hunter/fixtures/expected-search-bolt.json \
  crates/port-p30-mtg-hunter/migrations/0001_init.sql

echo "== unit tests =="
cargo test -p port-p30-mtg-hunter --quiet

echo "== release build =="
cargo build --release -p port-p30-mtg-hunter
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p30-mtg-hunter"
test -x "$BIN"

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p30-smoke.XXXXXX")"
SERVER_PID=""
cleanup() {
  rm -rf "$SMOKE_DIR"
  if [ -n "$SERVER_PID" ]; then kill "$SERVER_PID" 2>/dev/null || true; wait "$SERVER_PID" 2>/dev/null || true; fi
}
trap cleanup EXIT

FIXTURE_DIR="crates/port-p30-mtg-hunter/fixtures"
FIXTURE_CARDS="$FIXTURE_DIR/cards.json"
FIXTURE_SEARCH="$FIXTURE_DIR/expected-search-bolt.json"

echo "== CLI smoke (actual release binary) =="
"$BIN" --version | grep -q '^port-p30-mtg-hunter '
DATA="$SMOKE_DIR/data"
"$BIN" --headless --data-dir "$DATA" status > "$SMOKE_DIR/status0.json"
"$BIN" --headless --data-dir "$DATA" search --q bolt --limit 5 > "$SMOKE_DIR/search_bolt.json"
cmp "$SMOKE_DIR/search_bolt.json" "$FIXTURE_SEARCH"
"$BIN" --headless --data-dir "$DATA" search '(fire OR ice) AND NOT sword' > "$SMOKE_DIR/search_bool.json"
"$BIN" --headless --data-dir "$DATA" search --oracle '~ deals 3' > "$SMOKE_DIR/search_oracle.json"
"$BIN" --headless --data-dir "$DATA" search --q bolt --colors R --color-only > "$SMOKE_DIR/search_only.json"
"$BIN" --headless --data-dir "$DATA" facets --color R --color-only > "$SMOKE_DIR/facets_red.json"
"$BIN" --headless --data-dir "$DATA" search --power 2 --toughness 2 > "$SMOKE_DIR/search_pt.json"
"$BIN" --headless --data-dir "$DATA" facets --power 2 > "$SMOKE_DIR/facets_power.json"
"$BIN" --headless --data-dir "$DATA" card Counterspell > "$SMOKE_DIR/card_counterspell.json"
"$BIN" --headless --data-dir "$DATA" deals --max-price 0.25 > "$SMOKE_DIR/deals_cheap.json"
"$BIN" --headless --data-dir "$DATA" deals --min-savings 75 > "$SMOKE_DIR/deals_savings.json"
"$BIN" --headless --data-dir "$DATA" alerts create --name "Bolt deal" --q bolt --max-price 2.25 > "$SMOKE_DIR/alert_create.json"
"$BIN" --headless --data-dir "$DATA" alerts list > "$SMOKE_DIR/alerts_list.json"
"$BIN" --headless --data-dir "$DATA" alerts check --id 1 > "$SMOKE_DIR/alert_check1.json"
"$BIN" --headless --data-dir "$DATA" alerts check --id 1 > "$SMOKE_DIR/alert_check2.json"
"$BIN" --headless --data-dir "$DATA" alerts delete 1 > "$SMOKE_DIR/alert_delete.json"

python3 - "$SMOKE_DIR" <<'PY'
import json, sys
smoke = sys.argv[1]
def load(name):
    with open(f"{smoke}/{name}") as f:
        return json.load(f)
st = load("status0.json")
assert st["port"] == "p30-mtg-hunter" and st["runtime"] == "rust-single-binary", st
assert st["cards"] == 12 and st["printings"] == 20 and st["rulings"] == 10, st
assert st["routes"] == 19 and st["ui_assets"] == 4 and st["shared_ui_assets"] >= 1, st
assert st["network"] == "disabled" and "clean-room" in st["attribution"].lower()
assert len(st["fixture_hashes"]) == 3
bolt = load("search_bolt.json")
assert bolt["total"] == 1 and bolt["hits"][0]["_id"] == "lightning-bolt"
assert bolt["hits"][0]["_source"]["name"] == "Lightning Bolt"
bs = load("search_bool.json")
assert bs["total"] == 1 and bs["hits"][0]["_id"] == "fire-ice"
oracle = load("search_oracle.json")
assert oracle["total"] == 1 and oracle["hits"][0]["_id"] == "lightning-bolt"
only = load("search_only.json")
assert only["total"] == 1 and only["hits"][0]["_id"] == "lightning-bolt"
facets = load("facets_red.json")
assert facets["total"] == 1
red = next(b for b in facets["facets"]["colors"] if b["value"] == "R")
assert red["count"] == 1
pt = load("search_pt.json")
assert pt["total"] == 1 and pt["hits"][0]["_id"] == "grizzly-bears", pt
fp = load("facets_power.json")
assert fp["total"] == 1, fp
assert next(b for b in fp["facets"]["powers"] if b["value"] == "2")["count"] == 1
assert next(b for b in fp["facets"]["toughnesses"] if b["value"] == "2")["count"] == 1
card = load("card_counterspell.json")
assert card["object"] == "card_detail" and card["name"] == "Counterspell"
assert len(card["printings"]) == 2 and card["legalities"]["modern"] == "legal"
assert card["image"]["available"] is False and card["image"]["reason"] == "artwork_not_supplied"
deals = load("deals_cheap.json")
assert deals["count"] == 6 and deals["total"] == 6
assert any(d["set_code"] == "M19" and d["price"] == 0.25 for d in deals["deals"])
sav = load("deals_savings.json")
assert sav["count"] == 1 and sav["deals"][0]["savings_pct"] == 75.0
ac = load("alert_create.json")
assert ac["name"] == "Bolt deal" and ac["id"] == 1 and ac["max_price"] == 2.25
al = load("alerts_list.json")
assert al["count"] == 1
c1 = load("alert_check1.json")
assert c1["total_matches"] == 1 and c1["new_count"] == 1
assert c1["matches"][0]["card_id"] == "lightning-bolt"
c2 = load("alert_check2.json")
assert c2["total_matches"] == 1 and c2["new_count"] == 0
assert load("alert_delete.json")["deleted"] is True
print("CLI search/detail/deals/alerts smoke PASS")
PY

python3 - "$SMOKE_DIR" <<'PY'
import hashlib, json, sys
smoke = sys.argv[1]
custom = {"cards": [{
    "name": "Smoke Card",
    "mana_cost": "{1}{R}",
    "type_line": "Sorcery",
    "oracle_text": "Smoke Card deals 1 damage to any target.",
    "colors": ["R"],
    "legalities": {"legacy": "legal"},
    "rulings": [{"date": "2026-01-01", "text": "Smoke ruling."}],
    "printings": [{
        "multiverseid": 9901, "set_code": "SMK", "set_name": "Smoke Set",
        "rarity": "common", "med_price": 1.5, "hi_price": 3.0
    }]
}]}
raw = json.dumps(custom, indent=2) + "\n"
open(f"{smoke}/custom-cards.json", "w").write(raw)
open(f"{smoke}/custom-cards.jsonl", "w").write(json.dumps(custom["cards"][0]) + "\n")
print("prepared custom payload", hashlib.sha256(raw.encode()).hexdigest())
PY

CUSTOM_SHA="$(sha256sum "$SMOKE_DIR/custom-cards.json" | awk '{print $1}')"
"$BIN" --headless --data-dir "$DATA" import "$SMOKE_DIR/custom-cards.json" --source smoke:custom > "$SMOKE_DIR/import.json"
"$BIN" --headless --data-dir "$DATA" search --q smoke > "$SMOKE_DIR/search_smoke.json"
"$BIN" --headless --data-dir "$DATA" card smoke-card > "$SMOKE_DIR/card_smoke.json"
"$BIN" --headless --data-dir "$DATA" export "$SMOKE_DIR/export.json" > "$SMOKE_DIR/export_meta.json"
"$BIN" --headless --data-dir "$SMOKE_DIR/data-import" import "$SMOKE_DIR/export.json" --source smoke:roundtrip > "$SMOKE_DIR/import_roundtrip.json"
"$BIN" --headless --data-dir "$SMOKE_DIR/data-import" search --q smoke > "$SMOKE_DIR/search_roundtrip.json"
"$BIN" --headless --data-dir "$SMOKE_DIR/global-data" --import "$SMOKE_DIR/custom-cards.jsonl" > "$SMOKE_DIR/global_import.json"
"$BIN" --headless --data-dir "$SMOKE_DIR/global-data" --export "$SMOKE_DIR/global-export.json" > "$SMOKE_DIR/global_export.json"
"$BIN" --headless --data-dir "$DATA" provenance > "$SMOKE_DIR/provenance.json"
"$BIN" --headless --data-dir "$DATA" status > "$SMOKE_DIR/status1.json"

set +e
"$BIN" --headless --data-dir "$DATA" search --q '"bad' > /dev/null 2> "$SMOKE_DIR/err_query.txt"; rc_query=$?
"$BIN" --headless --data-dir "$DATA" card Nope > /dev/null 2> "$SMOKE_DIR/err_card.txt"; rc_card=$?
"$BIN" --headless --data-dir "$DATA" import "$SMOKE_DIR/missing.json" > /dev/null 2> "$SMOKE_DIR/err_missing.txt"; rc_missing=$?
echo 'not json' > "$SMOKE_DIR/bad.json"
"$BIN" --headless --data-dir "$DATA" import "$SMOKE_DIR/bad.json" > /dev/null 2> "$SMOKE_DIR/err_import.txt"; rc_import=$?
"$BIN" --bogus-flag > /dev/null 2> "$SMOKE_DIR/err_usage.txt"; rc_usage=$?
set -e
test "$rc_query" -eq 1 && test "$rc_card" -eq 1 && test "$rc_missing" -eq 1 && test "$rc_import" -eq 1 && test "$rc_usage" -eq 2
grep -q 'bad_query' "$SMOKE_DIR/err_query.txt"
grep -q 'not_found' "$SMOKE_DIR/err_card.txt"
grep -q 'bad_request' "$SMOKE_DIR/err_missing.txt"
grep -q 'bad_import' "$SMOKE_DIR/err_import.txt"

python3 - "$SMOKE_DIR" "$CUSTOM_SHA" "$FIXTURE_CARDS" <<'PY'
import json, os, sys
smoke, custom_sha, fixture_cards = sys.argv[1:4]
def load(name):
    with open(f"{smoke}/{name}") as f:
        return json.load(f)
imp = load("import.json")
assert imp["object"] == "card_import" and imp["imported"] == 1, imp
assert imp["sha256"] == custom_sha and imp["cards_total"] == 13, imp
assert imp["source"] == "smoke:custom"
sm = load("search_smoke.json")
assert sm["total"] == 1 and sm["hits"][0]["_id"] == "smoke-card"
assert sm["hits"][0]["_source"]["namelessText"] == "~ deals 1 damage to any target."
cs = load("card_smoke.json")
assert cs["rulings"][0]["text"] == "Smoke ruling." and len(cs["printings"]) == 1
meta = load("export_meta.json")
assert meta["object"] == "card_export" and meta["exported"] is True and meta["cards"] == 13
exp = load("export.json")
assert exp["schema"] == "port-p30-mtg-hunter.export.v1" and len(exp["cards"]) == 13
rt = load("import_roundtrip.json")
assert rt["imported"] == 13 and rt["cards_total"] == 13
srt = load("search_roundtrip.json")
assert srt["total"] == 1 and srt["hits"][0]["_id"] == "smoke-card"
gi = load("global_import.json")
assert gi["object"] == "card_import" and gi["imported"] == 1 and gi["source"].startswith("file:")
assert load("global_export.json")["exported"] is True
assert os.path.exists(f"{smoke}/global-export.json")
st1 = load("status1.json")
assert st1["cards"] == 13 and st1["imports"] >= 2
prov = load("provenance.json")
assert prov["count"] >= 2
sources = [e.get("source") for e in prov["entries"]]
assert "embedded:fixtures/cards.json" in sources and "smoke:custom" in sources
cards_sha = __import__("hashlib").sha256(open(fixture_cards, "rb").read()).hexdigest()
assert any(e.get("sha256") == cards_sha for e in prov["entries"])
assert any(e.get("sha256") == custom_sha for e in prov["entries"])
assert os.stat(f"{smoke}/data").st_mode & 0o777 == 0o700
assert os.stat(f"{smoke}/data/port.sqlite3").st_mode & 0o777 == 0o600
assert os.stat(f"{smoke}/data/provenance.jsonl").st_mode & 0o777 == 0o600
lines = open(f"{smoke}/data/provenance.jsonl").read().strip().splitlines()
assert len(lines) >= 2
print("CLI import/export/provenance/errors/permissions smoke PASS")
PY

echo "== HTTP smoke (actual release binary) =="
PORT="$(python3 - <<'PY'
import socket
s = socket.socket(); s.bind(('127.0.0.1', 0)); print(s.getsockname()[1]); s.close()
PY
)"
SERVER_DATA="$SMOKE_DIR/server-data"
"$BIN" --data-dir "$SERVER_DATA" serve --addr "127.0.0.1:$PORT" > "$SMOKE_DIR/server.log" 2>&1 &
SERVER_PID=$!
python3 - "$PORT" "$SMOKE_DIR" <<'PY'
import json, os, sys, time, urllib.error, urllib.request
port, smoke = sys.argv[1], sys.argv[2]
base = f"http://127.0.0.1:{port}"
for _ in range(150):
    try:
        urllib.request.urlopen(base + "/healthz", timeout=1).read()
        break
    except Exception:
        time.sleep(0.1)
else:
    raise SystemExit("server did not become ready")

def req(method, path, body=None, content_type="application/json"):
    data = None if body is None else (body if isinstance(body, bytes) else body.encode())
    r = urllib.request.Request(base + path, data=data, method=method)
    if body is not None:
        r.add_header("content-type", content_type)
    try:
        with urllib.request.urlopen(r, timeout=5) as resp:
            raw = resp.read()
            return resp.status, raw, dict(resp.headers)
    except urllib.error.HTTPError as e:
        return e.code, e.read(), dict(e.headers)

def jreq(method, path, body=None):
    status, raw, headers = req(method, path, body)
    try:
        return status, json.loads(raw)
    except Exception:
        return status, {"_raw": raw[:200].decode(errors="replace")}

status, health = jreq("GET", "/healthz")
assert status == 200 and health["status"] == "ok", health
assert health["port"] == "p30-mtg-hunter" and health["runtime"] == "rust-single-binary"
assert health["cards"] == 12 and health["printings"] == 20 and health["routes"] == 19
assert health["ui_assets"] == 4 and health["shared_ui_assets"] >= 1
assert len(health["fixture_hashes"]) == 3

status, html, headers = req("GET", "/")
assert status == 200 and b"MtG Hunter" in html and b'id="search-form"' in html
assert b'id="facets"' in html and b'id="card-detail"' in html and b'/static/style.css' in html
assert b'id="about-btn"' in html and b'id="about-dialog"' in html and b'id="facet-groups"' in html
assert b"Clear all filters" in html and b'id="panel-cmc"' in html and b'id="panel-paper"' in html
assert b'id="search-oracle"' in html and b'id="search-type"' in html and b'id="search-flavor"' in html
assert "text/html" in headers.get("content-type", "")
for asset, needle in [("/static/app.js", b"/api/search"), ("/assets/app.js", b"/api/deals"), ("/static/style.css", b"@media")]:
    st, raw, headers = req("GET", asset)
    assert st == 200 and needle in raw, asset
    st2, raw2, _ = req("GET", asset)
    assert raw2 == raw

st, js, _ = req("GET", "/static/app.js")
for endpoint in [b"/api/search", b"/api/facets", b"/api/cards/", b"/api/deals", b"/api/alerts", b"/api/import"]:
    assert endpoint in js, endpoint
for ui_hook in [b"about-btn", b"about-dialog", b"clear", b"powers", b"toughnesses", b"data-only"]:
    assert ui_hook in js, ui_hook

status, s = jreq("GET", "/api/status")
assert status == 200 and s["cards"] == 12 and s["routes"] == 19 and s["network"] == "disabled"

status, r = jreq("GET", "/api/search?q=bolt")
assert status == 200 and r["total"] == 1 and r["hits"][0]["_id"] == "lightning-bolt"
status, r = jreq("GET", "/api/search?q=fire&colors=R,U&color_op=or")
assert status == 200 and r["total"] == 1 and r["hits"][0]["_id"] == "fire-ice"
status, r = jreq("GET", "/api/search?limit=0")
assert status == 400 and r["code"] == "bad_query" and r["object"] == "error"
status, r = jreq("GET", "/api/search?q=%22bad")
assert status == 400 and r["code"] == "bad_query"

status, f = jreq("GET", "/api/facets?color=R&color_only=1")
assert status == 200 and f["total"] == 1
assert next(b for b in f["facets"]["colors"] if b["value"] == "R")["count"] == 1

status, hp = jreq("GET", "/api/search?power=2&toughness=2")
assert status == 200 and hp["total"] == 1 and hp["hits"][0]["_id"] == "grizzly-bears", hp
status, ht = jreq("GET", "/api/search?toughness=2")
assert status == 200 and ht["total"] == 2, ht
status, hbad = jreq("GET", "/api/search?power=2&power_op=xor")
assert status == 400 and hbad["code"] == "bad_query", hbad
status, pf = jreq("GET", "/api/facets")
assert status == 200 and pf["total"] == 12
assert {b["value"]: b["count"] for b in pf["facets"]["powers"]} == {"0": 1, "1": 1, "2": 1}
assert {b["value"]: b["count"] for b in pf["facets"]["toughnesses"]} == {"1": 1, "2": 2}

status, c = jreq("GET", "/api/cards/Counterspell")
assert status == 200 and c["object"] == "card_detail" and len(c["printings"]) == 2
assert c["image"]["available"] is False
status, nf = jreq("GET", "/api/cards/not-a-card")
assert status == 404 and nf["code"] == "not_found"

status, d = jreq("GET", "/api/deals?max_price=0.25")
assert status == 200 and d["count"] == 6
status, d = jreq("GET", "/api/deals?mode=bogus")
assert status == 400 and d["code"] == "bad_query"

alert_payload = json.dumps({
    "name": "HTTP Bolt deal",
    "max_price": 2.25,
    "query": {"q": "bolt", "colors": ["R"]},
})
status, a = jreq("POST", "/api/alerts", alert_payload)
assert status == 201 and a["name"] == "HTTP Bolt deal" and a["id"] == 1, (status, a)
status, lst = jreq("GET", "/api/alerts")
assert status == 200 and lst["count"] == 1
status, chk = jreq("POST", "/api/alerts/1/check")
assert status == 200 and chk["total_matches"] == 1 and chk["new_count"] == 1
assert chk["matches"][0]["card_id"] == "lightning-bolt"
status, chk2 = jreq("POST", "/api/alerts/check")
assert status == 200 and chk2["total_new"] == 0
status, dup = jreq("POST", "/api/alerts", alert_payload)
assert status == 400 and dup["code"] == "bad_request"
status, dele = jreq("DELETE", "/api/alerts/1")
assert status == 200 and dele["deleted"] is True
status, nf = jreq("GET", "/api/alerts/1")
assert status == 404 and nf["code"] == "not_found"

custom = {"cards": [{
    "name": "HTTP Smoke Card", "type_line": "Instant", "mana_cost": "{U}",
    "oracle_text": "HTTP Smoke Card draws a card.", "colors": ["U"],
    "legalities": {"legacy": "legal"},
    "printings": [{"multiverseid": 9902, "set_code": "HTP", "set_name": "HTTP Set", "rarity": "common", "med_price": 0.5}]
}]}
status, imp = jreq("POST", "/api/import?source=smoke:http", json.dumps(custom))
assert status == 200 and imp["imported"] == 1 and imp["cards_total"] == 13, (status, imp)
status, sm = jreq("GET", "/api/search?q=http+smoke")
assert status == 200 and sm["total"] == 1 and sm["hits"][0]["_id"] == "http-smoke-card"
status, exp = jreq("GET", "/api/export")
assert status == 200 and exp["schema"] == "port-p30-mtg-hunter.export.v1" and len(exp["cards"]) == 13
status, fx = jreq("GET", "/api/fixture")
assert status == 200 and len(fx["cards"]) == 12
status, prov = jreq("GET", "/api/provenance")
assert status == 200 and prov["count"] >= 2
assert any(e.get("source") == "smoke:http" for e in prov["entries"])
status, err = jreq("GET", "/api/nope")
assert status == 404 and err["code"] == "not_found"
status, err = jreq("GET", "/no-such-route")
assert status == 404 and err["code"] == "not_found"
status, bad = jreq("POST", "/api/alerts", "{not json")
assert status == 400 and bad["code"] == "bad_request"

assert os.stat(f"{smoke}/server-data").st_mode & 0o777 == 0o700
assert os.stat(f"{smoke}/server-data/port.sqlite3").st_mode & 0o777 == 0o600
for side in ("port.sqlite3-wal", "port.sqlite3-shm"):
    side_path = f"{smoke}/server-data/{side}"
    assert os.path.exists(side_path), side
    assert os.stat(side_path).st_mode & 0o777 == 0o600, (side, oct(os.stat(side_path).st_mode & 0o777))
print("HTTP health/UI/search/facets/card/deals/alerts/import/export/provenance/errors smoke PASS")
PY
kill "$SERVER_PID" 2>/dev/null || true
wait "$SERVER_PID" 2>/dev/null || true
SERVER_PID=""

echo "== mutation battery =="
bash scripts/mutate-p30-mtg-hunter.sh

echo "P30 gate PASS"
