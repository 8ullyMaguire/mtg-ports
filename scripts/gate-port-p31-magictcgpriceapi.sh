#!/usr/bin/env bash
# P31 gate — clean-room MagicTCGPriceAPI parity port.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

echo "== parity matrix =="
python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P31-magictcgpriceapi.csv')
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
    if r['status'] == 'pass' and ('todo' in r['test'].lower() or 'todo' in r['evidence'].lower()):
        sys.exit(f'todo marker in pass row {r["id"]}')
ids = [r['id'] for r in rows]
expected = [f'P31-{i:02d}' for i in range(1, 14)]
if ids != expected:
    sys.exit(f'expected 13 combined inventory rows P31-01..P31-13, got {ids}')
must = {f'P31-{i:02d}': 'pass' for i in range(1, 14)}
must['P31-08'] = 'out-of-scope'
for rid, status in must.items():
    got = next(r['status'] for r in rows if r['id'] == rid)
    if got != status:
        sys.exit(f'{rid} expected status {status}, got {got}')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out={sum(r["status"]=="out-of-scope" for r in rows)}')
for r in rows:
    if r['status'] != 'pass':
        print(f'  {r["status"]}: {r["id"]} -> {r["evidence"][:150]}')
PY

echo "== fixture hashes =="
sha256sum \
  crates/port-p31-magictcgpriceapi/fixtures/price-book.json \
  crates/port-p31-magictcgpriceapi/fixtures/expected-tcgplayer.json \
  crates/port-p31-magictcgpriceapi/fixtures/expected-ebay.json \
  crates/port-p31-magictcgpriceapi/fixtures/expected-cfb.json \
  crates/port-p31-magictcgpriceapi/fixtures/expected-image.json \
  crates/port-p31-magictcgpriceapi/migrations/0001_init.sql

echo "== unit tests =="
cargo test -p port-p31-magictcgpriceapi --quiet

echo "== release build =="
cargo build --release -p port-p31-magictcgpriceapi
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p31-magictcgpriceapi"
test -x "$BIN"

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p31-smoke.XXXXXX")"
SERVER_PID=""
cleanup() {
  rm -rf "$SMOKE_DIR"
  if [ -n "$SERVER_PID" ]; then kill "$SERVER_PID" 2>/dev/null || true; wait "$SERVER_PID" 2>/dev/null || true; fi
}
trap cleanup EXIT

FIXTURE_DIR="crates/port-p31-magictcgpriceapi/fixtures"
FIXTURE_BOOK="$FIXTURE_DIR/price-book.json"
EXPECTED_TCG="$FIXTURE_DIR/expected-tcgplayer.json"
EXPECTED_EBAY="$FIXTURE_DIR/expected-ebay.json"
EXPECTED_CFB="$FIXTURE_DIR/expected-cfb.json"
EXPECTED_IMAGE="$FIXTURE_DIR/expected-image.json"

python3 - "$SMOKE_DIR" <<'PY'
import hashlib, json, sys
smoke = sys.argv[1]
custom = {
    "version": "smoke-v2",
    "currency": "USD",
    "cards": [
        {
            "name": "Tarmogoyf",
            "set": "Modern Masters",
            "set_code": "mma",
            "image_url": "https://fixtures.invalid/scans/en/mma/tarmogoyf.jpg",
            "quotes": [
                {"provider": "tcgplayer", "observed_at": "2026-12-15", "low": "$101.00", "mid": "$120.00", "high": "$155.00"}
            ],
        },
        {
            "name": "Smoke Test Card",
            "set": "Smoke Set",
            "set_code": "smk",
            "image_url": "https://fixtures.invalid/scans/en/smk/smoke-test-card.jpg",
            "quotes": [
                {"provider": "tcgplayer", "observed_at": "2026-12-15", "low": "$1.00", "mid": "$1.50", "high": "$2.00"},
                {"provider": "ebay", "observed_at": "2026-12-15", "price": "$1.25"},
                {"provider": "cfb", "observed_at": "2026-12-15", "price": "$1.40"},
            ],
        },
    ],
}
raw = json.dumps(custom, indent=2) + "\n"
open(f"{smoke}/custom-book.json", "w").write(raw)
open(f"{smoke}/bad.json", "w").write("{not json")
print("prepared custom price book", hashlib.sha256(raw.encode()).hexdigest())
PY

CUSTOM_SHA="$(sha256sum "$SMOKE_DIR/custom-book.json" | awk '{print $1}')"
FIXTURE_SHA="$(sha256sum "$FIXTURE_BOOK" | awk '{print $1}')"

echo "== CLI smoke (actual release binary) =="
"$BIN" --version | grep -q '^port-p31-magictcgpriceapi '
DATA="$SMOKE_DIR/data"
"$BIN" --headless --data-dir "$DATA" status > "$SMOKE_DIR/status0.json"
"$BIN" --headless --data-dir "$DATA" snapshots > "$SMOKE_DIR/snapshots0.json"
"$BIN" --headless --data-dir "$DATA" snapshot 1 > "$SMOKE_DIR/snapshot1.json"
"$BIN" --headless --data-dir "$DATA" provenance > "$SMOKE_DIR/provenance0.json"
"$BIN" --headless --data-dir "$DATA" sample-book > "$SMOKE_DIR/sample-book.txt"
cmp "$SMOKE_DIR/sample-book.txt" "$FIXTURE_BOOK"
"$BIN" --headless --data-dir "$DATA" export-book > "$SMOKE_DIR/export_book0.txt"
cmp "$SMOKE_DIR/export_book0.txt" "$FIXTURE_BOOK"
"$BIN" --headless --data-dir "$DATA" export-book --out "$SMOKE_DIR/book1.json" > "$SMOKE_DIR/export_meta1.json"
cmp "$SMOKE_DIR/book1.json" "$FIXTURE_BOOK"
"$BIN" --headless --data-dir "$DATA" tcgplayer --cardname Tarmogoyf --cardset 'Modern Masters' > "$SMOKE_DIR/s_tcg.json"
cmp "$SMOKE_DIR/s_tcg.json" "$EXPECTED_TCG"
"$BIN" --headless --data-dir "$DATA" tcgplayer --cardname Tarmogoyf > "$SMOKE_DIR/s_tcg_any.json"
cmp "$SMOKE_DIR/s_tcg_any.json" "$EXPECTED_TCG"
"$BIN" --headless --data-dir "$DATA" tcgplayer --cardname Tarmogoyf --cardset mma > "$SMOKE_DIR/s_tcg_code.json"
cmp "$SMOKE_DIR/s_tcg_code.json" "$EXPECTED_TCG"
"$BIN" --headless --data-dir "$DATA" ebay --cardname 'Restoration Angel' --cardset promo > "$SMOKE_DIR/s_ebay.json"
cmp "$SMOKE_DIR/s_ebay.json" "$EXPECTED_EBAY"
"$BIN" --headless --data-dir "$DATA" cfb --cardname 'Dark Confidant' --cardset ravnica > "$SMOKE_DIR/s_cfb.json"
cmp "$SMOKE_DIR/s_cfb.json" "$EXPECTED_CFB"
"$BIN" --headless --data-dir "$DATA" image-url --cardname 'Pillar of Flame' --cardset fnmp > "$SMOKE_DIR/s_image.json"
cmp "$SMOKE_DIR/s_image.json" "$EXPECTED_IMAGE"
"$BIN" --headless --data-dir "$DATA" history --cardname Tarmogoyf --cardset 'Modern Masters' > "$SMOKE_DIR/history0.json"
"$BIN" --headless --data-dir "$DATA" cards > "$SMOKE_DIR/cards0.json"
"$BIN" --headless --data-dir "$DATA" cards --query lightning > "$SMOKE_DIR/cards_lightning.json"

set +e
"$BIN" --headless --data-dir "$DATA" tcgplayer --cardname 'Not A Real Card' > /dev/null 2> "$SMOKE_DIR/err_unknown.txt"; rc_unknown=$?
"$BIN" --headless --data-dir "$DATA" image-url --cardname 'Not A Real Card' > /dev/null 2> "$SMOKE_DIR/err_image.txt"; rc_image=$?
"$BIN" --headless --data-dir "$DATA" tcgplayer --cardname '' > /dev/null 2> "$SMOKE_DIR/err_empty.txt"; rc_empty=$?
"$BIN" --headless --data-dir "$DATA" import "$SMOKE_DIR/bad.json" > /dev/null 2> "$SMOKE_DIR/err_import.txt"; rc_import=$?
"$BIN" --headless --data-dir "$DATA" tcgplayer > /dev/null 2> "$SMOKE_DIR/err_missing_arg.txt"; rc_missing_arg=$?
"$BIN" --bogus-flag > /dev/null 2> "$SMOKE_DIR/err_usage.txt"; rc_usage=$?
set -e
test "$rc_unknown" -eq 1
test "$rc_image" -eq 1
test "$rc_empty" -eq 1
test "$rc_import" -eq 1
test "$rc_missing_arg" -eq 2
test "$rc_usage" -eq 2
grep -q 'price_not_found' "$SMOKE_DIR/err_unknown.txt"
grep -q 'image_not_found' "$SMOKE_DIR/err_image.txt"
grep -q 'bad_query' "$SMOKE_DIR/err_empty.txt"
grep -q 'bad_query' "$SMOKE_DIR/err_import.txt"

"$BIN" --headless --data-dir "$DATA" import "$SMOKE_DIR/custom-book.json" --source smoke:custom > "$SMOKE_DIR/import_custom.json"
"$BIN" --headless --data-dir "$DATA" status > "$SMOKE_DIR/status1.json"
"$BIN" --headless --data-dir "$DATA" snapshots > "$SMOKE_DIR/snapshots1.json"
"$BIN" --headless --data-dir "$DATA" snapshot 2 > "$SMOKE_DIR/snapshot2.json"
"$BIN" --headless --data-dir "$DATA" provenance > "$SMOKE_DIR/provenance1.json"
"$BIN" --headless --data-dir "$DATA" history --cardname Tarmogoyf --cardset 'Modern Masters' > "$SMOKE_DIR/history1.json"
"$BIN" --headless --data-dir "$DATA" cards --query smoke > "$SMOKE_DIR/cards_smoke.json"
"$BIN" --headless --data-dir "$DATA" export-book > "$SMOKE_DIR/export_book1.json"
cmp "$SMOKE_DIR/export_book1.json" "$SMOKE_DIR/custom-book.json"
"$BIN" --headless --data-dir "$DATA" export --out "$SMOKE_DIR/state.json" > "$SMOKE_DIR/export_state_meta.json"
"$BIN" --headless --data-dir "$DATA" tcgplayer --cardname Tarmogoyf --cardset 'Modern Masters' > "$SMOKE_DIR/s_tcg_new.json"
"$BIN" --headless --data-dir "$DATA" tcgplayer --cardname 'Smoke Test Card' --cardset smk > "$SMOKE_DIR/s_tcg_smoke.json"
"$BIN" --headless --data-dir "$DATA" cfb --cardname 'Smoke Test Card' --cardset smk > "$SMOKE_DIR/s_cfb_smoke.json"

"$BIN" --headless --data-dir "$SMOKE_DIR/data-state" import-state "$SMOKE_DIR/state.json" --source smoke:state > "$SMOKE_DIR/import_state.json"
"$BIN" --headless --data-dir "$SMOKE_DIR/data-state" status > "$SMOKE_DIR/state_status.json"
"$BIN" --headless --data-dir "$SMOKE_DIR/data-state" export-book > "$SMOKE_DIR/export_book_state.json"
cmp "$SMOKE_DIR/export_book_state.json" "$SMOKE_DIR/custom-book.json"

"$BIN" --headless --data-dir "$SMOKE_DIR/data-global" --import "$SMOKE_DIR/custom-book.json" > "$SMOKE_DIR/global_import.json"
"$BIN" --headless --data-dir "$SMOKE_DIR/data-global" status > "$SMOKE_DIR/global_status.json"
"$BIN" --headless --data-dir "$SMOKE_DIR/data-global" --export "$SMOKE_DIR/global_state.json" > "$SMOKE_DIR/global_export.json"
"$BIN" --headless --data-dir "$SMOKE_DIR/data-global" export-book > "$SMOKE_DIR/global_book.json"
cmp "$SMOKE_DIR/global_book.json" "$SMOKE_DIR/custom-book.json"

python3 - "$SMOKE_DIR" "$FIXTURE_DIR" "$CUSTOM_SHA" "$FIXTURE_SHA" <<'PY'
import hashlib, json, os, sys
smoke, fixture_dir, custom_sha, fixture_sha = sys.argv[1:5]
def load(name):
    with open(f"{smoke}/{name}") as f:
        return json.load(f)
def raw(name):
    return open(f"{smoke}/{name}", "rb").read()

st0 = load("status0.json")
assert st0["port"] == "p31-magictcgpriceapi" and st0["runtime"] == "rust-single-binary", st0
assert st0["cards"] == 5 and st0["printings"] == 6 and st0["observations"] == 19 and st0["price_books"] == 1, st0
assert st0["routes"] == 21 and st0["ui_assets"] == 3 and st0["shared_ui_assets"] >= 1, st0
assert st0["cache_ttl_seconds"] == 300 and st0["providers"] == ["tcgplayer", "ebay", "cfb"]
assert st0["active_snapshot"]["version"] == "fixture-1" and st0["active_snapshot"]["sha256"] == fixture_sha
assert any(h["name"] == "fixtures/price-book.json" and h["sha256"] == fixture_sha for h in st0["fixture_hashes"])
assert len(st0["fixture_hashes"]) == 6
assert "clean-room" in st0["attribution"].lower()

snaps0 = load("snapshots0.json")
assert snaps0["count"] == 1 and snaps0["active_id"] == 1
snap1 = load("snapshot1.json")
assert snap1["id"] == 1 and snap1["version"] == "fixture-1" and snap1["active"] is True
assert snap1["card_count"] == 6 and snap1["observation_count"] == 19 and snap1["sha256"] == fixture_sha

prov0 = load("provenance0.json")
assert prov0["count"] >= 1
assert any(e.get("source") == "embedded:fixtures/price-book.json" and e.get("sha256") == fixture_sha for e in prov0["entries"]), prov0

hist0 = load("history0.json")
assert hist0["object"] == "price_history" and hist0["count"] == 4 and hist0["cardname"] == "Tarmogoyf"
s = hist0["series"]
assert [r["observed_at"] for r in s] == ["2026-11-01", "2026-12-01", "2026-12-01", "2026-12-01"]
assert s[0]["low"] == "$89.50" and s[1]["low"] == "$97.25" and s[1]["mid"] == "$115.20" and s[1]["high"] == "$149.98"

cards0 = load("cards0.json")
assert cards0["object"] == "card_list" and cards0["count"] == 6
assert len(cards0["cards"]) == 6
tg = next(c for c in cards0["cards"] if c["name"] == "Tarmogoyf")
assert tg["set"] == "Modern Masters" and tg["set_code"] == "mma"
assert tg["latest"]["tcgplayer"]["low"] == "$97.25" and tg["latest"]["ebay"]["price"] == "$99.00"
assert tg["latest"]["cfb"]["price"] == "$110.00"
cl = load("cards_lightning.json")
assert cl["count"] == 2 and {c["set_code"] for c in cl["cards"]} == {"m10", "m11"}

imp = load("import_custom.json")
assert imp["object"] == "price_book_snapshot" and imp["snapshot_id"] == 2
assert imp["version"] == "smoke-v2" and imp["source"] == "smoke:custom"
assert imp["cards"] == 2 and imp["observations"] == 4 and imp["sha256"] == custom_sha and imp["active"] is True

st1 = load("status1.json")
assert st1["cards"] == 6 and st1["printings"] == 7 and st1["observations"] == 23 and st1["price_books"] == 2, st1
assert st1["active_snapshot"]["version"] == "smoke-v2" and st1["active_snapshot"]["sha256"] == custom_sha

snaps1 = load("snapshots1.json")
assert snaps1["count"] == 2 and snaps1["active_id"] == 2
snap2 = load("snapshot2.json")
assert snap2["id"] == 2 and snap2["version"] == "smoke-v2" and snap2["source"] == "smoke:custom"
assert snap2["card_count"] == 2 and snap2["observation_count"] == 4 and snap2["sha256"] == custom_sha and snap2["active"] is True

prov1 = load("provenance1.json")
assert prov1["count"] >= 2
sources = [e.get("source") for e in prov1["entries"]]
assert "embedded:fixtures/price-book.json" in sources and "smoke:custom" in sources, sources
assert any(e.get("sha256") == custom_sha for e in prov1["entries"])

hist1 = load("history1.json")
assert hist1["count"] == 5
last = hist1["series"][-1]
assert last["provider"] == "tcgplayer" and last["observed_at"] == "2026-12-15" and last["low"] == "$101.00"

cs = load("cards_smoke.json")
assert cs["count"] == 1 and cs["cards"][0]["name"] == "Smoke Test Card"
assert cs["cards"][0]["latest"]["cfb"]["price"] == "$1.40"

assert raw("s_tcg_new.json") == b'["$101.00", "$120.00", "$155.00"]'
assert raw("s_tcg_smoke.json") == b'["$1.00", "$1.50", "$2.00"]'
assert raw("s_cfb_smoke.json") == b'["$1.40"]'

state = load("state.json")
assert state["schema"] == "port-p31-magictcgpriceapi.state.v1"
assert state["active_snapshot"]["version"] == "smoke-v2" and state["active_snapshot"]["sha256"] == custom_sha
assert state["active_snapshot"]["raw_json"] == open(f"{smoke}/custom-book.json").read()
assert load("export_state_meta.json")["exported"] is True
assert load("export_meta1.json")["exported"] is True

imst = load("import_state.json")
assert imst["object"] == "state_import" and imst["kind"] == "state-snapshot" and imst["imported"] is True
assert imst["cards"] == 2 and imst["observations"] == 4 and imst["version"] == "smoke-v2"
assert imst["source"] == "smoke:state" and imst["sha256"] == custom_sha
st_state = load("state_status.json")
assert st_state["cards"] == 6 and st_state["printings"] == 7 and st_state["observations"] == 23 and st_state["price_books"] == 2, st_state
assert st_state["active_snapshot"]["version"] == "smoke-v2"

gi = load("global_import.json")
assert gi["object"] == "price_book_snapshot" and gi["cards"] == 2 and gi["observations"] == 4
assert gi["version"] == "smoke-v2" and gi["source"].startswith("file:") and gi["sha256"] == custom_sha
gs = load("global_status.json")
assert gs["cards"] == 6 and gs["printings"] == 7 and gs["observations"] == 23 and gs["price_books"] == 2
assert load("global_export.json")["exported"] is True
gstate = load("global_state.json")
assert gstate["schema"] == "port-p31-magictcgpriceapi.state.v1" and gstate["active_snapshot"]["sha256"] == custom_sha

prov_lines = open(os.path.join(smoke, "data", "provenance.jsonl")).read().strip().splitlines()
assert len(prov_lines) >= 2
assert os.stat(os.path.join(smoke, "data")).st_mode & 0o777 == 0o700
assert os.stat(os.path.join(smoke, "data", "port.sqlite3")).st_mode & 0o777 == 0o600
assert os.stat(os.path.join(smoke, "data", "provenance.jsonl")).st_mode & 0o777 == 0o600
print("CLI smoke PASS (status, legacy quotes, history, cards, import/export, state round-trip, provenance, exit codes)")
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
python3 - "$PORT" "$SMOKE_DIR" "$FIXTURE_DIR" "$CUSTOM_SHA" "$FIXTURE_SHA" <<'PY'
import hashlib, json, os, sys, time, urllib.error, urllib.parse, urllib.request
port, smoke, fixture_dir, custom_sha, fixture_sha = sys.argv[1:6]
base = f"http://127.0.0.1:{port}"
for _ in range(150):
    try:
        urllib.request.urlopen(base + "/healthz", timeout=1).read(); break
    except Exception:
        time.sleep(0.1)
else:
    raise SystemExit("server did not start")

def load(name):
    with open(f"{smoke}/{name}") as f:
        return json.load(f)

def fixture(name):
    return open(f"{fixture_dir}/{name}", "rb").read()

def req(path, code=200, method="GET", body=None, raw=False, cachebust=True):
    data = body if isinstance(body, (bytes, type(None))) else json.dumps(body).encode()
    hdrs = {"Content-Type": "application/json"} if body is not None and not isinstance(body, bytes) else {}
    url = base + path
    if method == "GET" and cachebust:
        url += ("&" if "?" in url else "?") + "smoke=" + urllib.parse.quote(path)
    r = urllib.request.Request(url, data=data, method=method, headers=hdrs)
    try:
        resp = urllib.request.urlopen(r, timeout=10)
        status, payload, headers = resp.status, resp.read(), resp.headers
    except urllib.error.HTTPError as e:
        status, payload, headers = e.code, e.read(), e.headers
    if status != code:
        raise SystemExit(f"{method} {path}: HTTP {status} expected {code}: {payload[:400]!r}")
    if raw:
        return payload, headers
    return json.loads(payload), headers

health, _ = req("/healthz")
assert health["status"] == "ok" and health["port"] == "p31-magictcgpriceapi", health
assert health["runtime"] == "rust-single-binary" and health["routes"] == 21, health
assert health["cards"] == 5 and health["printings"] == 6 and health["observations"] == 19 and health["price_books"] == 1, health
assert health["cache_ttl_seconds"] == 300 and health["ui_assets"] == 3 and health["shared_ui_assets"] >= 1
assert any(h["name"] == "fixtures/price-book.json" and h["sha256"] == fixture_sha for h in health["fixture_hashes"])

root_bytes, root_h = req("/", raw=True)
assert root_h.get("Content-Type", "").startswith("text/html")
assert b"MagicTCGPriceAPI" in root_bytes and b'id="quote-form"' in root_bytes
assert root_bytes == req("/ui", raw=True)[0]

def legacy_quote(path, expected_bytes, expect_cache=None):
    payload, hdrs = req(path, raw=True)
    assert payload == expected_bytes, f"{path}: {payload!r} != {expected_bytes!r}"
    assert hdrs.get("Content-Type") == "application/json", hdrs.get("Content-Type")
    assert hdrs.get("Cache-Control") == "no-cache", hdrs.get("Cache-Control")
    assert hdrs.get("X-Cache-TTL") == "300"
    if expect_cache is not None:
        assert hdrs.get("X-Cache") == expect_cache, hdrs.get("X-Cache")
    return hdrs

legacy_quote("/api/tcgplayer/price.json?cardname=Tarmogoyf&cardset=Modern%20Masters", fixture("expected-tcgplayer.json"), "MISS")
legacy_quote("/api/tcgplayer/price.json?cardname=Tarmogoyf&cardset=Modern%20Masters", fixture("expected-tcgplayer.json"), "HIT")
legacy_quote("/api/tcgplayer/price.json?cardname=Tarmogoyf", fixture("expected-tcgplayer.json"), "MISS")
legacy_quote("/api/tcgplayer/price.json?cardname=Tarmogoyf&cardset=MMA", fixture("expected-tcgplayer.json"), "MISS")
legacy_quote("/api/ebay/price.json?cardname=Restoration%20Angel&cardset=promo", fixture("expected-ebay.json"), "MISS")
legacy_quote("/api/cfb/price.json?cardname=Dark%20Confidant&cardset=ravnica", fixture("expected-cfb.json"), "MISS")
legacy_quote("/api/cfb/price.json?cardname=Dark%20Confidant&setname=ravnica", fixture("expected-cfb.json"), "HIT")
legacy_quote("/api/images/imageurl.json?cardname=Pillar%20of%20Flame&cardset=fnmp", fixture("expected-image.json"), "MISS")

hist, _ = req("/api/history/price.json?cardname=Tarmogoyf&cardset=Modern%20Masters")
assert hist["object"] == "price_history" and hist["count"] == 4 and hist["cardname"] == "Tarmogoyf"
dates = [r["observed_at"] for r in hist["series"]]
assert dates == sorted(dates)
tcg_rows = [r for r in hist["series"] if r["provider"] == "tcgplayer"]
assert tcg_rows[-1]["low"] == "$97.25" and tcg_rows[-1]["mid"] == "$115.20" and tcg_rows[-1]["high"] == "$149.98"

cards, _ = req("/api/cards?query=lightning")
assert cards["count"] == 2 and {c["set_code"] for c in cards["cards"]} == {"m10", "m11"}
status, _ = req("/api/status")
assert status["cards"] == 5 and status["printings"] == 6 and status["observations"] == 19 and status["price_books"] == 1
snaps, _ = req("/api/snapshots")
assert snaps["count"] == 1 and snaps["active_id"] == 1
snap, _ = req("/api/snapshots/1")
assert snap["version"] == "fixture-1" and snap["card_count"] == 6 and snap["observation_count"] == 19 and snap["active"]
prov, _ = req("/api/provenance")
assert prov["count"] >= 1 and any(e.get("source") == "embedded:fixtures/price-book.json" for e in prov["entries"])
raw_book, book_h = req("/api/export-book", raw=True)
assert raw_book == fixture("price-book.json") and "json" in book_h.get("Content-Type", "")

index_bytes, index_h = req("/ui", raw=True)
assert index_h.get("Content-Type", "").startswith("text/html")
index = index_bytes.decode()
assert "MagicTCGPriceAPI" in index and 'id="quote-form"' in index and 'id="cardname"' in index
assert 'id="history-table"' in index and 'id="import-button"' in index and 'id="status-panel"' in index
assert 'class="skip-link"' in index and 'id="main"' in index and '<caption>' in index and 'scope="col"' in index
assert 'class="empty-row"' in index and 'aria-describedby="import-hint"' in index
assert '<script src="/static/app.js"></script>' in index and "https://" not in index and "http://" not in index
ui_slash, _ = req("/ui/", raw=True)
assert ui_slash == index_bytes
appjs_bytes, appjs_h = req("/static/app.js", raw=True)
appjs = appjs_bytes.decode()
assert "javascript" in appjs_h.get("Content-Type", "") and "fetch(" in appjs
assert "/api/tcgplayer/price.json" in appjs and "URLSearchParams" in appjs and 'response.headers.get("x-cache")' in appjs
assert "price-list" in appjs and "empty-row" in appjs and "Raw JSON" in appjs
assert "https://" not in appjs and "http://" not in appjs
css_bytes, css_h = req("/static/style.css", raw=True)
css = css_bytes.decode()
assert "text/css" in css_h.get("Content-Type", "") and "@media (max-width: 820px)" in css and "@media (max-width: 520px)" in css and "--accent" in css
assert ".skip-link" in css and ":focus-visible" in css and ".price-value" in css
shared, _ = req("/assets/README.txt", raw=True)
assert shared, "shared port-ui asset missing"
sample, _ = req("/api/sample-book")
assert sample["file"] == "price-book.json" and sample["code"] == open(f"{fixture_dir}/price-book.json").read()

custom_raw = open(f"{smoke}/custom-book.json", "rb").read()
imported, _ = req("/api/import", method="POST", body=custom_raw)
assert imported["object"] == "price_book_snapshot" and imported["snapshot_id"] == 2, imported
assert imported["version"] == "smoke-v2" and imported["source"] == "http:import"
assert imported["cards"] == 2 and imported["observations"] == 4 and imported["sha256"] == custom_sha

new_payload, new_h = req("/api/tcgplayer/price.json?cardname=Tarmogoyf&cardset=Modern%20Masters", raw=True)
assert new_payload == b'["$101.00", "$120.00", "$155.00"]', new_payload
assert new_h.get("X-Cache") == "MISS", "import should clear the quote cache"
again, again_h = req("/api/tcgplayer/price.json?cardname=Tarmogoyf&cardset=Modern%20Masters", raw=True)
assert again == new_payload and again_h.get("X-Cache") == "HIT"
smoke_payload, _ = req("/api/tcgplayer/price.json?cardname=Smoke%20Test%20Card&cardset=smk", raw=True)
assert smoke_payload == b'["$1.00", "$1.50", "$2.00"]'
cfb_payload, _ = req("/api/cfb/price.json?cardname=Smoke%20Test%20Card&cardset=smk", raw=True)
assert cfb_payload == b'["$1.40"]'

hist2, _ = req("/api/history/price.json?cardname=Tarmogoyf&cardset=Modern%20Masters")
assert hist2["count"] == 5 and hist2["series"][-1]["observed_at"] == "2026-12-15"
assert hist2["series"][-1]["low"] == "$101.00"
status2, _ = req("/api/status")
assert status2["cards"] == 6 and status2["printings"] == 7 and status2["observations"] == 23 and status2["price_books"] == 2, status2
assert status2["active_snapshot"]["version"] == "smoke-v2"
snaps2, _ = req("/api/snapshots")
assert snaps2["count"] == 2 and snaps2["active_id"] == 2
snap2, _ = req("/api/snapshots/2")
assert snap2["version"] == "smoke-v2" and snap2["source"] == "http:import"
assert snap2["card_count"] == 2 and snap2["observation_count"] == 4 and snap2["sha256"] == custom_sha and snap2["active"]
prov2, _ = req("/api/provenance")
assert prov2["count"] >= 2 and prov2["entries"][-1]["source"] == "http:import"
assert prov2["entries"][-1]["sha256"] == custom_sha
http_export, _ = req("/api/export-book", raw=True)
assert http_export == custom_raw
state, _ = req("/api/export")
assert state["schema"] == "port-p31-magictcgpriceapi.state.v1"
assert state["active_snapshot"]["version"] == "smoke-v2"
assert state["active_snapshot"]["raw_json"] == custom_raw.decode()
state_imported, _ = req("/api/import", method="POST", body=state)
assert state_imported["object"] == "state_import" and state_imported["kind"] == "state-snapshot"
assert state_imported["imported"] is True and state_imported["cards"] == 2 and state_imported["observations"] == 4
assert state_imported["version"] == "smoke-v2" and state_imported["sha256"] == custom_sha
status3, _ = req("/api/status")
assert status3["cards"] == 6 and status3["printings"] == 7 and status3["observations"] == 27 and status3["price_books"] == 3, status3
assert status3["active_snapshot"]["version"] == "smoke-v2"
final_book, _ = req("/api/export-book", raw=True)
assert final_book == custom_raw

# Original legacy shape: absent/blank cardname -> 200 empty-string arrays.
for ep, want in [
    ("/api/tcgplayer/price.json", b'["", "", ""]'),
    ("/api/ebay/price.json", b'[""]'),
    ("/api/cfb/price.json", b'[""]'),
    ("/api/images/imageurl.json", b'[""]'),
]:
    payload, hdrs = req(ep + "?smoke=empty", raw=True)
    assert payload == want, (ep, payload)
    assert hdrs.get("Content-Type") == "application/json", hdrs.get("Content-Type")
    assert hdrs.get("Cache-Control") == "no-cache", hdrs.get("Cache-Control")
blank_payload, _ = req("/api/tcgplayer/price.json?cardname=%20%20&smoke=blank", raw=True)
assert blank_payload == b'["", "", ""]', blank_payload
err, _ = req("/api/tcgplayer/price.json?cardname=Nope", code=404)
assert err["error"] == "price_not_found", err
err, _ = req("/api/tcgplayer/price.json?cardname=Tarmogoyf&cardset=NoSuchSet", code=404)
assert err["error"] == "price_not_found", err
err, _ = req("/api/images/imageurl.json?cardname=Nope", code=404)
assert err["error"] == "image_not_found", err
err, _ = req("/api/import", code=400, method="POST", body=b"not json")
assert err["error"] == "bad_query", err
err, _ = req("/api/import", code=400, method="POST", body={"schema": "wrong"})
assert err["error"] == "bad_query", err
err, _ = req("/api/snapshots/999", code=404)
assert err["error"] == "snapshot_not_found", err
err, _ = req("/static/nope.js", code=404)
assert err["error"] == "not_found", err
err, _ = req("/nope", code=404)
assert err["error"] == "not_found", err

assert os.stat(f"{smoke}/server-data").st_mode & 0o777 == 0o700
assert os.stat(f"{smoke}/server-data/port.sqlite3").st_mode & 0o777 == 0o600
print("HTTP smoke PASS (UI, legacy byte parity, cache MISS/HIT, history, import/export, state, errors, provenance)")
PY

kill "$SERVER_PID" 2>/dev/null || true
wait "$SERVER_PID" 2>/dev/null || true
SERVER_PID=""

PORT2="$(python3 - <<'PY'
import socket
s = socket.socket(); s.bind(('127.0.0.1', 0)); print(s.getsockname()[1]); s.close()
PY
)"
"$BIN" --data-dir "$SERVER_DATA" serve --addr "127.0.0.1:$PORT2" > "$SMOKE_DIR/server2.log" 2>&1 &
SERVER_PID=$!
python3 - "$PORT2" "$SMOKE_DIR" "$CUSTOM_SHA" <<'PY'
import json, sys, time, urllib.request
port, smoke, custom_sha = sys.argv[1:4]
base = f"http://127.0.0.1:{port}"
for _ in range(150):
    try:
        urllib.request.urlopen(base + "/healthz", timeout=1).read(); break
    except Exception:
        time.sleep(0.1)
else:
    raise SystemExit("server did not restart")

def get(path):
    return json.loads(urllib.request.urlopen(base + path + ("&" if "?" in path else "?") + "smoke=restart", timeout=5).read())

health = get("/healthz")
assert health["cards"] == 6 and health["printings"] == 7 and health["observations"] == 27 and health["price_books"] == 3, health
assert health["cache"]["entries"] == 0, health["cache"]
status = get("/api/status")
assert status["active_snapshot"]["version"] == "smoke-v2" and status["active_snapshot"]["sha256"] == custom_sha
exported = urllib.request.urlopen(base + "/api/export-book?smoke=restart", timeout=5).read()
assert exported == open(f"{smoke}/custom-book.json", "rb").read()
resp = urllib.request.urlopen(base + "/api/tcgplayer/price.json?cardname=Tarmogoyf&cardset=Modern%20Masters&smoke=restart", timeout=5)
assert resp.read() == b'["$101.00", "$120.00", "$155.00"]'
assert resp.headers.get("X-Cache") == "MISS"
print("HTTP restart persistence PASS")
PY
kill "$SERVER_PID" 2>/dev/null || true
wait "$SERVER_PID" 2>/dev/null || true
SERVER_PID=""

echo "== mutation battery =="
bash "$ROOT/scripts/mutate-p31-magictcgpriceapi.sh"

echo "P31 gate: PASS"
