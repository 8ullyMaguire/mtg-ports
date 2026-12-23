#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P11-legality-checker.csv')
with p.open(newline='') as fh:
    reader = csv.DictReader(fh)
    required = ['id','upstream','surface','behavior','test','status','evidence']
    if reader.fieldnames != required:
        sys.exit(f'bad columns: {reader.fieldnames}')
    rows = list(reader)
if len(rows) != 18:
    sys.exit(f'expected 18 parity rows, got {len(rows)}')
ids = [r['id'] for r in rows]
expected_ids = [f'P11-{i:02d}' for i in range(1, 19)]
if ids != expected_ids:
    sys.exit(f'bad row ids: {ids}')
allowed = {'pass','blocked','out-of-scope'}
for r in rows:
    for k in required:
        if not (r.get(k) or '').strip():
            sys.exit(f'empty {k} in {r.get("id")}')
    if r['status'] not in allowed:
        sys.exit(f'bad status in {r["id"]}: {r["status"]}')
    if r['status'] == 'blocked' and not r['evidence'].lower().startswith('blocked:'):
        sys.exit(f'blocked row missing exact blocker: {r["id"]}')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out={sum(r["status"]=="out-of-scope" for r in rows)}')
PY

echo "fixture hashes:"
sha256sum crates/port-p11-legality-checker/fixtures/oracle_cards.json \
  crates/port-p11-legality-checker/fixtures/format_definitions/*.json \
  crates/port-p11-legality-checker/fixtures/whatsinstandard.json \
  crates/port-p11-legality-checker/fixtures/moxfield_collection.csv \
  crates/port-p11-legality-checker/fixtures/expected_premodern.csv \
  crates/port-p11-legality-checker/assets/* \
  crates/port-p11-legality-checker/migrations/*
ORACLE_HASH="$(sha256sum crates/port-p11-legality-checker/fixtures/oracle_cards.json | awk '{print $1}')"
test "$ORACLE_HASH" = "68620d1a142ffbfa1ecbb19a38664f4e8ab6fc07d5b21945b1c0adbb512fda38" || { echo "oracle fixture hash drift: $ORACLE_HASH" >&2; exit 1; }
CSV_HASH="$(sha256sum crates/port-p11-legality-checker/fixtures/expected_premodern.csv | awk '{print $1}')"
test "$CSV_HASH" = "e329ef9a357b26e4d685a85681651cee3d75e94a2459047bb315fbac466a3852" || { echo "expected CSV fixture hash drift: $CSV_HASH" >&2; exit 1; }

cargo test -p port-p11-legality-checker --quiet
cargo build --release -p port-p11-legality-checker
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p11-legality-checker"
test -x "$BIN"

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p11-smoke.XXXXXX")"
PORT="$(python3 - <<'PY'
import socket
s = socket.socket(); s.bind(('127.0.0.1', 0)); print(s.getsockname()[1]); s.close()
PY
)"
SERVER_PID=""
cleanup() {
  rm -rf "$SMOKE_DIR"
  if [ -n "$SERVER_PID" ]; then
    kill "$SERVER_PID" 2>/dev/null || true
    wait "$SERVER_PID" 2>/dev/null || true
  fi
}
trap cleanup EXIT

DATA="$SMOKE_DIR/data"
FIX="crates/port-p11-legality-checker/fixtures"
cat > "$SMOKE_DIR/deck_valid.txt" <<'EOF'
# smoke valid deck
Deck:
4 Lightning Bolt
2x Counterspell
1 Birds of Paradise (LEA) *promo*
Sideboard:
2 Swords to Plowshares
EOF
cat > "$SMOKE_DIR/deck_invalid.txt" <<'EOF'
4 Lightning Bolt
1 Black Lotus
1 Shock
1 Not A Card
EOF

# ---- CLI smoke (real release binary, empty --data-dir) ----
"$BIN" --version > "$SMOKE_DIR/version.txt"
"$BIN" --headless --data-dir "$DATA" status > "$SMOKE_DIR/status.json"
"$BIN" --headless --data-dir "$DATA" formats > "$SMOKE_DIR/formats.json"
"$BIN" --headless --data-dir "$DATA" format premodern > "$SMOKE_DIR/format_premodern.json"
"$BIN" --headless --data-dir "$DATA" format-file premodern > "$SMOKE_DIR/format_premodern_file.json"
"$BIN" --headless --data-dir "$DATA" format-cards premodern > "$SMOKE_DIR/format_cards.json"
"$BIN" --headless --data-dir "$DATA" definitions > "$SMOKE_DIR/definitions.json"
"$BIN" --headless --data-dir "$DATA" definition heirloom > "$SMOKE_DIR/definition_heirloom.json"
"$BIN" --headless --data-dir "$DATA" build-format premodern > "$SMOKE_DIR/build_premodern.json"
"$BIN" --headless --data-dir "$DATA" build-heirloom heirloom > "$SMOKE_DIR/build_heirloom.json"
"$BIN" --headless --data-dir "$DATA" build-rarity --id rarity_pct > "$SMOKE_DIR/build_rarity.json"
"$BIN" --headless --data-dir "$DATA" percentile --mode global > "$SMOKE_DIR/percentile_global.json"
"$BIN" --headless --data-dir "$DATA" percentile --mode rarity > "$SMOKE_DIR/percentile_rarity.json"
"$BIN" --headless --data-dir "$DATA" validate premodern --deck "$SMOKE_DIR/deck_valid.txt" > "$SMOKE_DIR/validate_valid.json"
set +e
"$BIN" --headless --data-dir "$DATA" validate premodern --deck "$SMOKE_DIR/deck_invalid.txt" > "$SMOKE_DIR/validate_invalid.json"
VALID_EXIT=$?
set -e
test "$VALID_EXIT" -eq 1 || { echo "expected validate invalid exit 1, got $VALID_EXIT" >&2; exit 1; }
"$BIN" --headless --data-dir "$DATA" check-card "Black Lotus" --format premodern > "$SMOKE_DIR/check_banned.json"
"$BIN" --headless --data-dir "$DATA" check-card "Lightning Bolt" --format premodern > "$SMOKE_DIR/check_legal.json"
"$BIN" --headless --data-dir "$DATA" check-card "Shock" --format premodern > "$SMOKE_DIR/check_illegal.json"
"$BIN" --headless --data-dir "$DATA" search bolt > "$SMOKE_DIR/search.json"
"$BIN" --headless --data-dir "$DATA" export-csv premodern "$SMOKE_DIR/premodern.csv" > "$SMOKE_DIR/csv_export.json"
cmp "$SMOKE_DIR/premodern.csv" "$FIX/expected_premodern.csv"
"$BIN" --headless --data-dir "$DATA" import-csv "$FIX/moxfield_collection.csv" --id collection > "$SMOKE_DIR/import_csv.json"
"$BIN" --headless --data-dir "$DATA" import-format "$FIX/format_definitions/premodern.json" --id imported_premodern --definition > "$SMOKE_DIR/import_format.json"
"$BIN" --headless --data-dir "$DATA" export-format premodern "$SMOKE_DIR/premodern_export.json" > "$SMOKE_DIR/export_format.json"
"$BIN" --headless --data-dir "$DATA" update-check --now 2026-12-22 > "$SMOKE_DIR/update_check.json"
"$BIN" --headless --data-dir "$DATA" snapshots > "$SMOKE_DIR/snapshots.json"
"$BIN" --headless --data-dir "$DATA" snapshot 1 > "$SMOKE_DIR/snapshot_1.json"
"$BIN" --headless --data-dir "$DATA" validations > "$SMOKE_DIR/validations.json"
"$BIN" --headless --data-dir "$DATA" provenance > "$SMOKE_DIR/provenance.json"
"$BIN" --headless --data-dir "$DATA" export "$SMOKE_DIR/state.json" > "$SMOKE_DIR/export_result.json"
"$BIN" --headless --data-dir "$DATA" --import "$SMOKE_DIR/state.json" > "$SMOKE_DIR/import_state.json"
test -f "$DATA/formats/premodern.json"
test -f "$DATA/format_definitions/premodern.json"

python3 - "$SMOKE_DIR" "$FIX" <<'PY'
import json, sys
from pathlib import Path
d = Path(sys.argv[1])
fix = Path(sys.argv[2])
def load(name):
    return json.loads((d / name).read_text())

assert (d / "version.txt").read_text().strip().startswith("port-p11-legality-checker ")
status = load("status.json")
assert status["port"] == "p11-legality-checker" and status["cards"] == 17, status
assert status["format_definitions"] == 3 and status["formats"] == 3, status
formats = load("formats.json")
assert formats["count"] == 3 and {f["id"] for f in formats["formats"]} == {"standard", "premodern", "heirloom"}, formats
pre = load("format_premodern.json")
expected_pre = {
    "sets": ["ICE", "LEA"],
    "cards": ["Birds of Paradise", "Counterspell", "Dark Ritual", "Lightning Bolt", "Swords to Plowshares"],
    "banned": ["Black Lotus", "Brainstorm"],
}
assert pre["sets"] == expected_pre["sets"] and pre["cards"] == expected_pre["cards"] and pre["banned"] == expected_pre["banned"], pre
assert len(pre["hash"]) == 64 and "premodern.json" in pre["source"], pre
pre_file = load("format_premodern_file.json")
assert pre_file == expected_pre, pre_file
fc = load("format_cards.json")
assert fc["format"] == "premodern" and fc["count"] == 5 and "Lightning Bolt" in fc["cards"], fc
defs = load("definitions.json")
assert defs["count"] == 3
hdef = load("definition_heirloom.json")
assert hdef["sets"] == [] and hdef["banned"] == ["Black Lotus"], hdef
bp = load("build_premodern.json")
assert bp["cards"] == expected_pre["cards"], bp
bh = load("build_heirloom.json")
assert bh["cards"] == ["Birds of Paradise", "Llanowar Elves", "Opt"], bh
assert bh["sets"] == ["IKO", "LEA", "M21"], bh
br = load("build_rarity.json")
assert br["format"]["id"] == "rarity_pct" and br["format"]["cards"].__len__() == 6, br
assert br["thresholds"]["by_rarity"]["common"]["usd"] == 0.15, br
pg = load("percentile_global.json")
assert pg["mode"] == "global" and pg["percentage"] == 0.9 and pg["thresholds"]["usd"] == 6.0 and pg["thresholds"]["tix"] == 0.5, pg
assert pg["count"] == 6 and "Fabled Passage" in pg["cards"], pg
pr = load("percentile_rarity.json")
assert pr["mode"] == "rarity" and pr["percentage"] == 0.8 and pr["thresholds"]["by_rarity"]["common"]["usd"] == 0.15, pr
vv = load("validate_valid.json")
assert vv["legal"] is True and vv["issues"] == [] and vv["cards_checked"] == 4, vv
assert len(vv["deck_hash"]) == 64 and abs(vv["deck_prices"]["usd"] - 5.65) < 1e-9 and abs(vv["deck_prices"]["tix"] - 0.37) < 1e-9, vv
vi = load("validate_invalid.json")
assert vi["legal"] is False and len(vi["issues"]) == 3, vi
assert vi["issues"][0] == {"card": "Black Lotus", "status": "banned"}, vi
assert vi["issues"][1] == {"card": "Shock", "status": "illegal"}, vi
assert load("check_banned.json")["status"] == "banned"
assert load("check_legal.json")["status"] == "legal"
assert load("check_illegal.json")["status"] == "illegal"
search = load("search.json")
assert search["count"] == 1 and search["results"][0]["name"] == "Lightning Bolt", search
assert load("csv_export.json")["exported"] is True
assert (d / "premodern.csv").read_bytes() == (fix / "expected_premodern.csv").read_bytes()
ics = load("import_csv.json")
assert ics["id"] == "collection" and ics["sets"] == ["ICE", "LEA"], ics
assert ics["cards"] == ["Brainstorm", "Lightning Bolt"], ics
ifm = load("import_format.json")
assert ifm["id"] == "imported_premodern" and ifm["banned"] == ["Black Lotus", "Brainstorm"], ifm
assert (d / "premodern_export.json").exists()
ue = load("export_format.json")
assert ue["exported"] is True and ue["format"] == "premodern", ue
uc = load("update_check.json")
assert uc["updated"] is True and uc["latest_set"] == "Threshold Set" and uc["reason"] == "threshold_met", uc
assert len(uc["snapshot"]["hash"]) == 64 and len(uc["formats"]) >= 3, uc
sns = load("snapshots.json")
assert sns["count"] == 1 and sns["snapshots"][0]["kind"] == "format-refresh", sns
s1 = load("snapshot_1.json")
assert len(s1["hash"]) == 64 and len(s1["payload"]["formats"]) >= 3, s1
vals = load("validations.json")
assert vals["count"] >= 2, vals
prov = load("provenance.json")
sources = {e["source"] for e in prov["entries"]}
assert "embedded:fixtures/oracle_cards.json" in sources, sources
assert "embedded:fixtures/format_definitions/premodern.json" in sources, sources
assert "embedded:fixtures/whatsinstandard.json" in sources, sources
assert any("import-csv" in s for s in sources), sources
assert load("export_result.json")["exported"] is True
state = json.loads((d / "state.json").read_text())
assert state["port"] == "p11-legality-checker" and len(state["formats"]) >= 6 and len(state["format_definitions"]) >= 4, state
imp = load("import_state.json")
assert imp["imported"] is True and imp["kind"] == "state-snapshot", imp
print("CLI smoke: status/formats/format/format-file/format-cards/definitions/build/percentile/validate/check/search/csv/import/export/update/snapshots/provenance/state PASS")
PY

# ---- HTTP smoke (real release binary on free localhost port) ----
"$BIN" --data-dir "$DATA" serve --addr "127.0.0.1:$PORT" > "$SMOKE_DIR/server.log" 2>&1 &
SERVER_PID=$!
python3 - "$PORT" "$FIX" <<'PY'
import json, sys, time, urllib.error, urllib.parse, urllib.request
from pathlib import Path
port = int(sys.argv[1])
fix = Path(sys.argv[2])
base = f"http://127.0.0.1:{port}"

def fetch(path, method="GET", body=None, headers=None):
    if isinstance(body, (dict, list)):
        body = json.dumps(body).encode()
        headers = {"content-type": "application/json", **(headers or {})}
    elif isinstance(body, str):
        body = body.encode()
    req = urllib.request.Request(base + path, data=body, method=method, headers=headers or {})
    try:
        with urllib.request.urlopen(req, timeout=5) as r:
            return r.status, dict(r.headers), r.read()
    except urllib.error.HTTPError as e:
        return e.code, dict(e.headers), e.read()

last_err = None
for _ in range(80):
    try:
        status, _, data = fetch("/healthz")
        if status == 200:
            break
    except Exception as e:
        last_err = e
    time.sleep(0.1)
else:
    raise SystemExit(f"server did not become ready: {last_err}")

def jget(path, method="GET", body=None, code=200, headers=None):
    status, _, data = fetch(path, method=method, body=body, headers=headers)
    if status != code:
        raise AssertionError(f"{method} {path}: expected {code}, got {status}: {data[:400]!r}")
    return json.loads(data)

health = jget("/healthz")
assert health["status"] == "ok" and health["port"] == "p11-legality-checker", health
assert health["runtime"] == "rust-single-binary", health
assert health["ui_assets"] >= 1 and health["shared_ui_assets"] >= 1, health
hashes = {h["name"]: h["sha256"] for h in health["fixture_hashes"]}
assert hashes["fixtures/oracle_cards.json"] == "68620d1a142ffbfa1ecbb19a38664f4e8ab6fc07d5b21945b1c0adbb512fda38", hashes
assert health["summary"]["port"] == "p11-legality-checker" and health["summary"]["formats"] >= 5, health["summary"]

status = jget("/api/status")
assert status["port"] == "p11-legality-checker" and status["cards"] == 17, status
formats = jget("/api/formats")
assert formats["count"] >= 5, formats
pre = jget("/api/formats/premodern")
expected_pre = {
    "sets": ["ICE", "LEA"],
    "cards": ["Birds of Paradise", "Counterspell", "Dark Ritual", "Lightning Bolt", "Swords to Plowshares"],
    "banned": ["Black Lotus", "Brainstorm"],
}
assert pre["sets"] == expected_pre["sets"] and pre["cards"] == expected_pre["cards"] and pre["banned"] == expected_pre["banned"], pre
assert len(pre["hash"]) == 64, pre
pre_file = jget("/api/formats/premodern/file")
assert pre_file == expected_pre, pre_file
code, headers, data = fetch("/api/formats/premodern/csv")
assert code == 200 and data == (fix / "expected_premodern.csv").read_bytes(), (code, data[:200])
assert "text/csv" in headers.get("content-type", "").lower()
missing_fmt = jget("/api/formats/missing", code=404)
assert missing_fmt["error"] == "format_not_found", missing_fmt
cards_text = fetch("/format_cards/premodern")[2].decode()
assert "Lightning Bolt" in cards_text and "<br>" in cards_text
code, _, text = fetch("/format_cards/missing")
assert code == 404 and b"Format not found" in text, (code, text)

valid = jget("/api/validate", method="POST", body={"format": "premodern", "decklist": "4 Lightning Bolt\n2x Counterspell"})
assert valid["legal"] is True and valid["issues"] == [], valid
invalid = jget("/api/validate", method="POST", body={"format": "premodern", "decklist": "4 Lightning Bolt\n1 Black Lotus\n1 Shock"})
assert invalid["legal"] is False and [i["status"] for i in invalid["issues"]] == ["banned", "illegal"], invalid
budget = jget("/api/validate", method="POST", body={"format": "premodern", "decklist": "4 Lightning Bolt", "max_deck_usd": 1.0})
assert budget["legal"] is False and budget["issues"][-1]["status"] == "over_budget", budget
bad_body = jget("/api/validate", method="POST", body="{not json", code=400)
assert bad_body["error"] == "bad_request", bad_body
unknown_validate = jget("/api/validate", method="POST", body={"format": "nope", "decklist": "4 Lightning Bolt"}, code=404)
assert unknown_validate["error"] == "format_not_found", unknown_validate
cc = jget("/api/validate/card?name=Black%20Lotus&format=premodern")
assert cc["status"] == "banned" and cc["legal"] is False, cc
assert jget("/api/validate/card?format=premodern", code=400)["error"] == "bad_request"

search = jget("/api/search?q=bolt")
assert search["count"] == 1 and search["results"][0]["name"] == "Lightning Bolt", search
no_q = jget("/api/search", code=400)
assert no_q["error"] == "bad_query", no_q
bad_q = jget("/api/search?q=o:%22unterminated", code=400)
assert bad_q["error"] == "bad_query", bad_q

pct = jget("/api/percentile?mode=rarity&percentage=0.8&legality=standard")
assert pct["thresholds"]["by_rarity"]["common"]["usd"] == 0.15 and pct["count"] == 6, pct
pct_global = jget("/api/percentile?mode=global&percentage=0.9&legality=standard")
assert pct_global["thresholds"]["usd"] == 6.0 and pct_global["thresholds"]["tix"] == 0.5, pct_global

uc = jget("/api/update-check?now=2026-12-22", method="POST")
assert uc["updated"] is False and uc["reason"] == "no_update_needed", uc
uc_force = jget("/api/update-check?now=2026-12-22&force=true", method="POST")
assert uc_force["updated"] is True and uc_force["reason"] == "forced", uc_force
sns = jget("/api/snapshots")
assert sns["count"] >= 2, sns
s1 = jget("/api/snapshots/1")
assert s1["kind"] == "format-refresh" and len(s1["hash"]) == 64, s1
assert jget("/api/snapshots/999", code=404)["error"] == "snapshot_not_found"

httpdef = jget("/api/import/format?kind=definition&id=httpdef&source=smoke", method="POST",
               body={"sets": ["m21"], "banned": ["Shock"]})
assert httpdef["id"] == "httpdef" and httpdef["banned"] == ["Shock"], httpdef
built = jget("/api/formats/httpdef/build?legality=standard&max_usd=1&max_tix=0.1", method="POST")
assert built["cards"] == ["Forest", "Llanowar Elves"] and built["sets"] == ["M21"], built
httpcoll = jget("/api/import/csv?id=httpcoll&source=smoke", method="POST",
                body=(fix / "moxfield_collection.csv").read_text(), headers={"content-type": "text/csv"})
assert httpcoll["sets"] == ["ICE", "LEA"] and httpcoll["cards"] == ["Brainstorm", "Lightning Bolt"], httpcoll
oracle_import = jget("/api/import/oracle?source=smoke", method="POST", body=(fix / "oracle_cards.json").read_text())
assert oracle_import["imported"] is True and oracle_import["cards"] == 17, oracle_import
exported = jget("/api/export")
assert exported["port"] == "p11-legality-checker" and len(exported["formats"]) >= 6, exported
imported = jget("/api/import?source=smoke", method="POST", body=exported)
assert imported["imported"] is True and imported["kind"] == "state-snapshot", imported
form_created = jget("/api/formats", method="POST", body={"id": "apifmt", "sets": ["LEA"], "cards": ["Lightning Bolt"], "banned": []})
assert form_created["id"] == "apifmt" and form_created["cards"] == ["Lightning Bolt"], form_created

for path in ["/", "/search?q=bolt", "/validator", "/formats", "/format/premodern"]:
    code, _, html = fetch(path)
    body = html.decode()
    assert code == 200 and "<html" in body and "<title>🐴 MTG Tool</title>" in body and "<style>" in body, f"bad UI page {path}: {code}"
home = fetch("/")[2].decode()
assert "<form" in home and "MTG Card Search" in home and "Card Search" in home and "Deck Validator" in home, home[:400]
assert "Enter Scryfall query..." in home and "Results (0)" in home and "Formats</a>" not in home
search_page = fetch("/search?q=bolt")[2].decode()
assert "<strong>Lightning Bolt</strong> - Instant - {R}" in search_page and "Results (1)" in search_page, search_page[:400]
bad_query_page = fetch("/search?q=o:%22unterminated")[2].decode()
assert "Results (0)" in bad_query_page
validator = fetch("/validator")[2].decode()
assert "Deck Validator" in validator and "Select format:" in validator and '<select name="format" id="format">' in validator, validator[:400]
assert 'value="premodern.json"' in validator and 'value="standard.json" selected' in validator
assert "/format_cards/standard.json" in validator and "View allowed cards" in validator and 'target="_blank"' in validator
assert "textarea" in validator and 'aria-label="Decklist"' in validator
form_body = urllib.parse.urlencode({"format": "premodern.json", "decklist": "4 Lightning Bolt\n1 Black Lotus\n1 Shock"})
code, headers, html = fetch("/validator", method="POST", body=form_body,
                            headers={"content-type": "application/x-www-form-urlencoded"})
text = html.decode()
assert code == 200 and "Validation Results:" in text, text[:400]
assert "Black Lotus - banned" in text and "Shock - illegal" in text, text[:400]
assert '<p class="error">❌ Your deck is invalid.</p>' in text, text[:400]
assert 'value="premodern.json" selected' in text and "/format_cards/premodern.json" in text
form_ok = urllib.parse.urlencode({"format": "premodern.json", "decklist": "4 Lightning Bolt\n2x Counterspell"})
code, headers, html = fetch("/validator", method="POST", body=form_ok,
                            headers={"content-type": "application/x-www-form-urlencoded"})
ok_text = html.decode()
assert code == 200 and '<li class="ok"></li>' in ok_text and '<p class="ok">✅ Your deck is valid.</p>' in ok_text, ok_text[:400]
css = fetch("/static/app.css")[2].decode()
assert "color-scheme" in css
shared_asset = fetch("/assets/README.txt")[2].decode()
assert "rust-embed" in shared_asset
assert jget("/api/nope", code=404)["error"] == "not_found"
assert jget("/nope", code=404)["error"] == "not_found"
print("HTTP smoke: healthz/status/formats/csv/format_cards/validate/search/percentile/update/snapshots/import/export/build/UI/assets/errors PASS")
PY

kill "$SERVER_PID" 2>/dev/null || true
wait "$SERVER_PID" 2>/dev/null || true
SERVER_PID=""

bash "$ROOT/scripts/mutate-p11-legality-checker.sh"
echo "P11 gate: PASS"
