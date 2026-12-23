#!/usr/bin/env bash
# Deterministic gate for port-p29-magic-search-engine (no network).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
PORT_ID="port-p29-magic-search-engine"
CRATE="crates/$PORT_ID"
PARITY="parity/P29-magic-search-engine.csv"

echo "== parity matrix =="
python3 - "$PARITY" <<'PY'
import csv, sys
path = sys.argv[1]
rows = list(csv.reader(open(path, newline="")))
if not rows:
    raise SystemExit("parity CSV is empty")
header = rows[0]
expected = ["id", "upstream", "surface", "behavior", "test", "status", "evidence"]
if header != expected:
    raise SystemExit(f"bad parity header: {header}")
counts = {"pass": 0, "blocked": 0, "out-of-scope": 0}
seen = set()
for i, row in enumerate(rows[1:], start=2):
    if len(row) != 7:
        raise SystemExit(f"row {i}: expected 7 columns, got {len(row)}")
    if any(not cell.strip() for cell in row):
        raise SystemExit(f"row {i}: empty cell: {row}")
    rid, upstream, surface, behavior, test, status, evidence = [c.strip() for c in row]
    if rid in seen:
        raise SystemExit(f"duplicate id {rid}")
    seen.add(rid)
    if status not in counts:
        raise SystemExit(f"row {i} ({rid}): status must be pass/blocked/out-of-scope, got {status!r}")
    if rid == "" or upstream == "" or surface == "" or behavior == "":
        raise SystemExit(f"row {i}: missing descriptive cell")
    if status == "pass":
        if not test or not evidence:
            raise SystemExit(f"row {i} ({rid}): pass row needs test and evidence")
        if "todo" in (test + evidence).lower():
            raise SystemExit(f"row {i} ({rid}): todo left in pass row")
    counts[status] += 1
if counts["pass"] == 0:
    raise SystemExit("no pass rows")
total_data = len(rows) - 1
print(f"parity: {counts['pass']}/{total_data} pass, {counts['blocked']} blocked, {counts['out-of-scope']} out-of-scope ({len(seen)} inventory rows)")
PY

echo "== unit tests =="
cargo test -p "$PORT_ID" --quiet

echo "== release build =="
cargo build --release -p "$PORT_ID" --quiet
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/$PORT_ID"
test -x "$BIN"
"$BIN" --version
if ldd "$BIN" 2>/dev/null | grep -qi 'ruby\|rails\|python\|node\|jvm'; then
  echo "foreign runtime dependency found in binary" >&2
  exit 1
fi

echo "== fixture hashes =="
sha256sum "$CRATE/fixtures/cards.json" "$CRATE/fixtures/expected-search.json" "$CRATE/fixtures/expected-card.json" "$CRATE/migrations/0001_init.sql"

echo "== CLI smoke (real binary, temp data dir) =="
SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/p29-smoke.XXXXXX")"
SERVER_PID=""
cleanup() {
  if [ -n "${SERVER_PID:-}" ]; then kill "$SERVER_PID" 2>/dev/null || true; wait "$SERVER_PID" 2>/dev/null || true; fi
  rm -rf "$SMOKE_DIR"
}
trap cleanup EXIT
DATA="$SMOKE_DIR/cli-data"
"$BIN" --data-dir "$DATA" --headless find "lightning bolt" | grep -x "Lightning Bolt" >/dev/null
"$BIN" --data-dir "$DATA" find -v "!Lightning Bolt" | grep "Lightning Bolt deals 3 damage to any target." >/dev/null
"$BIN" --data-dir "$DATA" find --checklist "s:m10" | grep $'M10\t146\tLightning Bolt' >/dev/null
"$BIN" --data-dir "$DATA" find --json "t:goblin" | grep '"name": "Goblin Guide"' >/dev/null
"$BIN" --data-dir "$DATA" status | grep '"cards": 24' >/dev/null
"$BIN" --data-dir "$DATA" card --set m10 --number 146 --json | grep '"usd": "0.50"' >/dev/null
"$BIN" --data-dir "$DATA" card --set m10 --number 146 | grep "Prices: usd=0.50" >/dev/null
"$BIN" --data-dir "$DATA" sets | grep "Magic 2010" >/dev/null
"$BIN" --data-dir "$DATA" set dom --json | grep '"name": "Teferi, Hero of Dominaria"' >/dev/null
"$BIN" --data-dir "$DATA" formats | grep "modern" >/dev/null
"$BIN" --data-dir "$DATA" format modern --json | grep '"banned_count": 1' >/dev/null
"$BIN" --data-dir "$DATA" random --seed 42 | grep "/card/aer/60" >/dev/null
"$BIN" --data-dir "$DATA" autocomplete light > "$SMOKE_DIR/ac.txt"; test "$(cat "$SMOKE_DIR/ac.txt")" = "Lightning Bolt"
"$BIN" --data-dir "$DATA" fts lightning | grep '"name": "Lightning Bolt"' >/dev/null
"$BIN" --data-dir "$DATA" help syntax | grep "Boolean expressions" >/dev/null
"$BIN" --data-dir "$DATA" provenance | grep '"count": 2' >/dev/null
if "$BIN" --data-dir "$DATA" find "bogusfield:x" >/dev/null 2>&1; then
  echo "bad query unexpectedly succeeded" >&2; exit 1
fi
# CLI export / import round-trip and top-level flags
"$BIN" --data-dir "$DATA" export "$SMOKE_DIR/state.json" | grep '"exported": true' >/dev/null
"$BIN" --data-dir "$DATA" --import "$SMOKE_DIR/state.json" | grep '"card_count": 24' >/dev/null
"$BIN" --data-dir "$DATA" --export "$SMOKE_DIR/state2.json" | grep '"exported": true' >/dev/null
python3 - "$SMOKE_DIR/state.json" "$SMOKE_DIR/state2.json" <<'PY'
import json, sys
a = json.load(open(sys.argv[1]))
b = json.load(open(sys.argv[2]))
assert a["schema"] == b["schema"] == "port-p29-magic-search-engine.state.v1"
assert a["fixture"] == b["fixture"]
assert len(b["fixture"]["cards"]) == 24 and len(b["fixture"]["sets"]) == 20
PY
# Data dir and SQLite permissions + schema/FTS verification.
test "$(stat -c '%a' "$DATA")" = "700"
test "$(stat -c '%a' "$DATA/port.sqlite3")" = "600"
python3 - "$DATA/port.sqlite3" <<'PY'
import sqlite3, sys
conn = sqlite3.connect(sys.argv[1])
assert conn.execute("SELECT COUNT(*) FROM cards").fetchone()[0] == 24
assert conn.execute("SELECT COUNT(*) FROM printings").fetchone()[0] == 28
assert conn.execute("SELECT COUNT(*) FROM sets").fetchone()[0] == 20
assert conn.execute("SELECT COUNT(*) FROM cards_fts").fetchone()[0] == 24
assert conn.execute("SELECT COUNT(*) FROM schema_migrations").fetchone()[0] == 1
assert conn.execute("PRAGMA journal_mode").fetchone()[0].lower() == "wal"
assert conn.execute("SELECT COUNT(*) FROM cards_fts WHERE cards_fts MATCH 'lightning'").fetchone()[0] == 1
print("CLI SQLite/FTS/permissions smoke PASS")
PY
echo "CLI smoke PASS"

echo "== HTTP smoke (actual release binary) =="
PORT="$(python3 - <<'PY'
import socket
s = socket.socket(); s.bind(('127.0.0.1', 0)); print(s.getsockname()[1]); s.close()
PY
)"
SERVER_DATA="$SMOKE_DIR/server-data"
"$BIN" --data-dir "$SERVER_DATA" serve --addr "127.0.0.1:$PORT" > "$SMOKE_DIR/server.log" 2>&1 &
SERVER_PID=$!
python3 - "$PORT" "$CRATE" "$SMOKE_DIR" <<'PY'
import json, os, stat, sys, time, urllib.request, urllib.error
port, crate, smoke = sys.argv[1:4]
base = f"http://127.0.0.1:{port}"

for _ in range(150):
    try:
        urllib.request.urlopen(base + "/healthz", timeout=1).read()
        break
    except Exception:
        time.sleep(0.1)
else:
    raise SystemExit("server did not become ready")

class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None
no_redirect = urllib.request.build_opener(NoRedirect)

def req(path, code=200, method="GET", body=None, follow=True, content_type="application/json"):
    data = None
    headers = {}
    if body is not None:
        data = body if isinstance(body, bytes) else json.dumps(body).encode()
        headers["Content-Type"] = content_type
    r = urllib.request.Request(base + path, data=data, method=method, headers=headers)
    opener = urllib.request.urlopen if follow else no_redirect.open
    try:
        with opener(r, timeout=10) as resp:
            raw = resp.read()
            assert resp.status == code, (path, resp.status, raw[:300])
            return resp, raw
    except urllib.error.HTTPError as e:
        raw = e.read()
        assert e.code == code, (path, e.code, raw[:300])
        return e, raw

def jreq(path, code=200):
    _, raw = req(path, code)
    return json.loads(raw)

health = jreq("/healthz")
assert health["status"] == "ok" and health["port"] == "p29-magic-search-engine"
assert health["cards"] == 24 and health["printings"] == 28 and health["sets"] == 20
assert health["formats"] == 7 and health["fts_rows"] == 24 and health["routes"] == 44
assert health["runtime"] == "rust-single-binary"

# Byte-for-byte fixture equality for the upstream-shaped JSON API.
_, search_bytes = req("/cardapi/search?q=lightning+bolt")
assert search_bytes == open(os.path.join(crate, "fixtures/expected-search.json"), "rb").read(), search_bytes
_, card_bytes = req("/cardapi/m10/146")
assert card_bytes == open(os.path.join(crate, "fixtures/expected-card.json"), "rb").read(), card_bytes
wallet = json.loads(search_bytes)
assert wallet["total"] == 1 and wallet["warnings"] is None and wallet["cards"][0]["name"] == "Lightning Bolt"
_, missing = req("/cardapi/m10/999", 404)
assert json.loads(missing) == {"error": "Not found"}

# API surface
search = jreq("/api/search?q=t%3Acreature+-mv%3E%3D2&per_page=2&page=1")
assert search["total"] == 4 and search["total_pages"] == 2 and len(search["cards"]) == 2
assert jreq("/api/search?q=t%3Ainstant+s%3Adom")["total"] == 0
assert jreq("/api/cards?q=lightning")["total"] == 1
assert jreq("/api/card/m10/146")["name"] == "Lightning Bolt"
assert len(jreq("/api/card/m10/146")["printings"]) == 3
assert jreq("/api/card/m10/146")["prices"]["usd"] == "0.50"
assert jreq("/api/sets")["count"] == 20
assert jreq("/api/sets/dom")["card_count"] == 4
assert jreq("/api/formats")["count"] == 7
assert jreq("/api/formats/modern")["banned"][0]["name"] == "Gitaxian Probe"
assert jreq("/api/autocomplete?q=light")["suggestions"][0]["name"] == "Lightning Bolt"
assert jreq("/api/autocomplete?q=gob&limit=1")["count"] == 1
fts = jreq("/api/fts?q=draw+card")
assert fts["count"] >= 1 and any(c["name"] == "Gitaxian Probe" for c in fts["cards"])
rand = jreq("/api/random?seed=42")
assert rand["seed"] == 42 and rand["card"]["name"] == "Fatal Push" and rand["card"]["card_path"] == "/card/aer/60"
r, _ = req("/random?seed=42", 302, follow=False)
assert r.headers["Location"] == "/card/aer/60"
prov = jreq("/api/provenance")
assert prov["count"] >= 2 and prov["entries"][0]["sha256"]
status = jreq("/api/status")
assert status["cards"] == 24 and status["ui_assets"] >= 3

# Error contract
err = jreq("/api/search?q=t%3Agoblin+OR", 400)
assert err["error"] == "bad_query" and err["code"] == 400
err = jreq("/api/search?q=badfield%3Ax", 400)
assert err["error"] == "bad_query"
err = jreq("/api/card/m10/999", 404)
assert err["error"] == "card_not_found"
err = jreq("/api/sets/nope", 404)
assert err["error"] == "set_not_found"
err = jreq("/api/formats/nope", 404)
assert err["error"] == "format_not_found"
err = jreq("/api/fts?q=%21%21%21", 400)
assert err["error"] == "bad_query"
err = jreq("/nope", 404)
assert err["error"] == "not_found"
err = jreq("/static/nope.js", 404)
assert err["error"] == "not_found"

# HTML/UI surface
_, root = req("/")
assert b'class="site-logo"' in root and b"/static/app.js" in root and b"Syntax Help" in root
assert b'class="site-head"' in root and b'class="footer-nav"' in root
_, js = req("/static/app.js")
assert b"/api/autocomplete" in js and b"deck-export-format" in js
_, css = req("/static/style.css")
assert b"site-head" in css and b"footer-nav" in css and b".btn-outline" in css and b"@media" in css
_, shared = req("/assets/README.txt")
assert b"port-ui" in shared or len(shared) > 0
_, card_html = req("/card/m10/146")
for needle in [b"Lightning Bolt", b"Prices", b"0.50", b"Printings", b"2xm", b"Legalities", b"Rulings", b"planeswalker"]:
    assert needle in card_html, needle
_, card_named = req("/card/m10/146/lightning-bolt")
assert b"Lightning Bolt" in card_named
_, search_html = req("/card?q=t%3Acreature+-mv%3E%3D2")
assert b"Goblin Guide" in search_html and b"4 cards found where" in search_html
assert b"results-summary" in search_html and b"the card types include" in search_html
_, bolt_search = req("/card?q=lightning+bolt")
assert b"1 card found where" in bolt_search and b"the name includes" in bolt_search
_, bad_html = req("/card?q=t%3Agoblin+OR", 400)
assert b"bad_query" in bad_html
_, sets_html = req("/set")
assert b"Magic 2010" in sets_html and b"Dominaria" in sets_html
_, set_html = req("/set/dom")
assert b"Llanowar Elves" in set_html and b"Teferi, Hero of Dominaria" in set_html
_, missing_scans = req("/set/dom/missing_scans")
assert b"no card images are bundled" in missing_scans.lower() or b"No card images are bundled" in missing_scans
req("/set/nope", 404)
_, formats_html = req("/format")
assert b"Modern" in formats_html and b"Commander" in formats_html
_, fmt_html = req("/format/modern")
assert b"Gitaxian Probe" in fmt_html
req("/format/nope", 404)
_, syntax_html = req("/help/syntax")
assert b"Boolean expressions" in syntax_html and b"mana&gt;=" in syntax_html
_, rules_html = req("/help/rules")
assert b"Comprehensive Rules" in rules_html
assert b"clean-room" in req("/help/contact")[1].lower()
assert b"single-binary" in req("/about")[1].lower()

# New parity-close surfaces: artists, settings, deck visualizer, placeholder nav targets.
_, artists_html = req("/artist")
assert b"Fixture Artist A" in artists_html and b"/artist/fixture_artist_a" in artists_html
_, artist_html = req("/artist/fixture_artist_a")
assert b"Fixture Artist A drew" in artist_html and b"Lightning Bolt" in artist_html
req("/artist/nope", 404)
_, settings_html = req("/settings")
assert b'name="default_view"' in settings_html and b'name="default_deck_export"' in settings_html
assert b"Card Details (view:default)" in settings_html and b"Checklist (view:checklist)" in settings_html
resp, _ = req("/settings", code=303, method="POST", body=b"default_view=checklist&default_deck_export=arena", follow=False, content_type="application/x-www-form-urlencoded")
cookies = "; ".join(resp.headers.get_all("Set-Cookie") or [])
assert "p29_view=checklist" in cookies and "p29_deck_export=arena" in cookies, cookies
_, deck_get = req("/deck/visualize")
assert b"Deck visualizer" in deck_get and b"Paste or upload a deck" in deck_get
_, deck_post = req("/deck/visualize", method="POST", body=b"deck=4+Lightning+Bolt%0A2+Forest%0ASideboard%0A1+Goblin+Guide", content_type="application/x-www-form-urlencoded")
for needle in [b"Deck visualizer", b"Instant (4)", b"Land (2)", b"Sideboard", b"Goblin Guide", b"Export deck", b"deck-export-output", b"deck-copy", b"deck-download"]:
    assert needle in deck_post, needle
for path in ["/deck", "/sealed", "/pack", "/product", "/limited_format"]:
    _, html = req(path)
    assert b"clean-room" in html.lower(), path

# Import/export over HTTP replaces the catalogue and persists across restart.
exported = jreq("/api/export")
assert exported["schema"] == "port-p29-magic-search-engine.state.v1"
assert len(exported["fixture"]["cards"]) == 24
subset = {
    "schema": "port-p29-magic-search-engine.fixture.v1",
    "sets": [{"code": "tst", "name": "Test Set", "released_at": "2025-01-01", "set_type": "expansion", "block": None}],
    "cards": [{
        "oracle_id": "p29-test-card", "name": "Test Card", "mana_cost": "{1}", "mana_value": 1.0,
        "colors": [], "color_identity": [], "type_line": "Artifact", "types": ["artifact"],
        "supertypes": [], "subtypes": [], "oracle_text": "Test.", "flavor_text": "", "layout": "normal",
        "power": None, "toughness": None, "loyalty": None, "keywords": [],
        "legalities": {"standard": "legal"}, "rulings": [],
        "printings": [{"set": "tst", "collector_number": "1", "rarity": "common", "artist": "Tester"}]
    }]
}
imported = json.loads(req("/api/import", method="POST", body=subset)[1])
assert imported["imported"] and imported["card_count"] == 1
assert jreq("/healthz")["cards"] == 1
assert jreq("/api/search?q=test")["cards"][0]["name"] == "Test Card"
err = json.loads(req("/api/import", code=400, method="POST", body=b"not json")[1])
assert err["error"] == "bad_query"
err = json.loads(req("/api/import", code=400, method="POST", body={"schema": "wrong"})[1])
assert err["error"] == "bad_request"

# Server data dir permissions.
assert os.stat(f"{smoke}/server-data").st_mode & 0o777 == 0o700
assert os.stat(f"{smoke}/server-data/port.sqlite3").st_mode & 0o777 == 0o600
print("HTTP smoke PASS (byte fixtures, API, HTML/UI, errors, import/export, permissions)")
PY
kill "$SERVER_PID" 2>/dev/null || true
wait "$SERVER_PID" 2>/dev/null || true
SERVER_PID=""

# Restart persistence over the imported subset fixture.
PORT2="$(python3 - <<'PY'
import socket
s = socket.socket(); s.bind(('127.0.0.1', 0)); print(s.getsockname()[1]); s.close()
PY
)"
"$BIN" --data-dir "$SERVER_DATA" serve --addr "127.0.0.1:$PORT2" > "$SMOKE_DIR/server2.log" 2>&1 &
SERVER_PID=$!
python3 - "$PORT2" <<'PY'
import json, sys, time, urllib.request
port = sys.argv[1]
base = f"http://127.0.0.1:{port}"
for _ in range(150):
    try:
        urllib.request.urlopen(base + "/healthz", timeout=1).read(); break
    except Exception:
        time.sleep(0.1)
else:
    raise SystemExit("restarted server not ready")
health = json.loads(urllib.request.urlopen(base + "/healthz", timeout=5).read())
assert health["cards"] == 1 and health["fts_rows"] == 1, health
search = json.loads(urllib.request.urlopen(base + "/api/search?q=test", timeout=5).read())
assert search["total"] == 1 and search["cards"][0]["name"] == "Test Card"
prov = json.loads(urllib.request.urlopen(base + "/api/provenance", timeout=5).read())
assert prov["count"] >= 3 and prov["entries"][-1]["source"] == "http:import"
print("HTTP restart persistence PASS")
PY
kill "$SERVER_PID" 2>/dev/null || true
wait "$SERVER_PID" 2>/dev/null || true
SERVER_PID=""

echo "== mutation battery =="
bash "$ROOT/scripts/mutate-p29-magic-search-engine.sh"

echo "P29 gate: PASS"
