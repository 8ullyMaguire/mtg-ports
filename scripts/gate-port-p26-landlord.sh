#!/usr/bin/env bash
# P26 gate — combined clean-room landlord + mtgoncurve.com parity port.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

echo "== parity matrix =="
python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P26-landlord.csv')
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
expected = [f'P26-{i:02d}' for i in range(1, 21)]
if ids != expected:
    sys.exit(f'expected 20 combined inventory rows P26-01..P26-20, got {ids}')
must_block = {'P26-20': 'out-of-scope', 'P26-07': 'out-of-scope', 'P26-09': 'out-of-scope'}
must_pass = {'P26-18'}
for rid, status in must_block.items():
    got = next(r['status'] for r in rows if r['id'] == rid)
    if got != status:
        sys.exit(f'{rid} expected status {status}, got {got}')
for rid in must_pass:
    got = next(r['status'] for r in rows if r['id'] == rid)
    if got != 'pass':
        sys.exit(f'{rid} expected status pass, got {got}')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out={sum(r["status"]=="out-of-scope" for r in rows)}')
for r in rows:
    if r['status'] != 'pass':
        print(f'  {r["status"]}: {r["id"]} -> {r["evidence"][:120]}')
PY

echo "== fixture hashes =="
sha256sum \
  crates/port-p26-landlord/fixtures/cards.json \
  crates/port-p26-landlord/fixtures/deck-sample.txt \
  crates/port-p26-landlord/fixtures/deck-advanced.txt \
  crates/port-p26-landlord/fixtures/expected-permalink.json \
  crates/port-p26-landlord/migrations/0001_init.sql

echo "== unit tests =="
cargo test -p port-p26-landlord --quiet

echo "== release build =="
cargo build --release -p port-p26-landlord
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p26-landlord"
test -x "$BIN"

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p26-smoke.XXXXXX")"
SERVER_PID=""
cleanup() {
  rm -rf "$SMOKE_DIR"
  if [ -n "$SERVER_PID" ]; then kill "$SERVER_PID" 2>/dev/null || true; wait "$SERVER_PID" 2>/dev/null || true; fi
}
trap cleanup EXIT

FIXTURE_DIR="crates/port-p26-landlord/fixtures"
FIXTURE_CARDS="$FIXTURE_DIR/cards.json"
FIXTURE_DECK="$FIXTURE_DIR/deck-sample.txt"
FIXTURE_ADV="$FIXTURE_DIR/deck-advanced.txt"
FIXTURE_PERMALINK="$FIXTURE_DIR/expected-permalink.json"

echo "== CLI smoke (actual release binary) =="
"$BIN" --version | grep -q '^port-p26-landlord '
DATA="$SMOKE_DIR/data"
"$BIN" --headless --data-dir "$DATA" sample-deck > "$SMOKE_DIR/sample.txt"
cmp "$SMOKE_DIR/sample.txt" "$FIXTURE_DECK"
"$BIN" --headless --data-dir "$DATA" status > "$SMOKE_DIR/status0.json"
"$BIN" --headless --data-dir "$DATA" run --file "$FIXTURE_DECK" --runs 200 --seed 7 --on-the-play > "$SMOKE_DIR/run1.json" 2> "$SMOKE_DIR/run1.err"
"$BIN" --headless --data-dir "$DATA" run --file "$FIXTURE_DECK" --runs 200 --seed 7 --on-the-play > "$SMOKE_DIR/run2.json" 2> "$SMOKE_DIR/run2.err"
cmp "$SMOKE_DIR/run1.json" "$SMOKE_DIR/run2.json"
"$BIN" --headless --data-dir "$DATA" run --file "$FIXTURE_DECK" --runs 100 --seed 7 --on-the-draw > "$SMOKE_DIR/run_draw.json" 2> /dev/null
"$BIN" --headless --data-dir "$DATA" analysis --file "$FIXTURE_DECK" --runs 80 --seed 7 --on-the-play > "$SMOKE_DIR/analysis_play.json"
"$BIN" --headless --data-dir "$DATA" analysis --file "$FIXTURE_DECK" --runs 80 --seed 7 --on-the-draw > "$SMOKE_DIR/analysis_draw.json"
"$BIN" --headless --data-dir "$DATA" analysis --file "$FIXTURE_ADV" --runs 100 --seed 3 --on-the-play > "$SMOKE_DIR/analysis_adv.json"
"$BIN" --headless --data-dir "$DATA" inspect --file "$FIXTURE_ADV" > "$SMOKE_DIR/inspect_adv.json"
"$BIN" --headless --data-dir "$DATA" permalink --file "$FIXTURE_DECK" --runs 1 --on-the-play > "$SMOKE_DIR/permalink.json"
V0="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["v0"])' "$SMOKE_DIR/permalink.json")"
"$BIN" --headless --data-dir "$DATA" decode-permalink "$V0" > "$SMOKE_DIR/decode.json"
ADV_V0="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["share"]["v0"])' "$SMOKE_DIR/analysis_adv.json")"
"$BIN" --headless --data-dir "$DATA" decode-permalink "$ADV_V0" > "$SMOKE_DIR/decode_adv.json"
"$BIN" --headless --data-dir "$DATA" cards > "$SMOKE_DIR/cards.json"
"$BIN" --headless --data-dir "$DATA" cards --query lightning > "$SMOKE_DIR/cards_q.json"

python3 - "$SMOKE_DIR" <<'PY'
import hashlib, json, sys
smoke = sys.argv[1]
def load(name):
    return json.load(open(f"{smoke}/{name}"))
# A second clean-room snapshot for the update CLI.
custom = [
    {
        "name": "Smoke Bolt",
        "mana_cost": "{1}{R}",
        "type_line": "Instant",
        "oracle_text": "Smoke test only.",
        "color_identity": ["R"],
        "set": "SMK",
        "rarity": "common",
        "oracle_id": "p26-cleanroom-smoke-bolt",
        "legalities": {"legacy": "legal"},
    },
    {
        "name": "Smoke Land",
        "mana_cost": "",
        "type_line": "Basic Land — Island",
        "oracle_text": "Add {U}.",
        "color_identity": ["U"],
        "set": "SMK",
        "rarity": "common",
        "oracle_id": "p26-cleanroom-smoke-land",
        "legalities": {"legacy": "legal"},
    },
]
raw = json.dumps(custom, indent=2) + "\n"
open(f"{smoke}/custom-cards.json", "w").write(raw)
print("prepared custom snapshot", hashlib.sha256(raw.encode()).hexdigest())
PY

CUSTOM_SHA="$(sha256sum "$SMOKE_DIR/custom-cards.json" | awk '{print $1}')"
"$BIN" --headless --data-dir "$DATA" import-cards "$SMOKE_DIR/custom-cards.json" --version smoke-v2 --source smoke:custom > "$SMOKE_DIR/import_cards.json"
"$BIN" --headless --data-dir "$DATA" snapshots > "$SMOKE_DIR/snapshots.json"
"$BIN" --headless --data-dir "$DATA" snapshot 2 > "$SMOKE_DIR/snapshot2.json"
"$BIN" --headless --data-dir "$DATA" export-cards --out "$SMOKE_DIR/custom-export.json" > "$SMOKE_DIR/export_cards.json"
cmp "$SMOKE_DIR/custom-cards.json" "$SMOKE_DIR/custom-export.json"
"$BIN" --headless --data-dir "$DATA" status > "$SMOKE_DIR/status1.json"
"$BIN" --headless --data-dir "$DATA" provenance > "$SMOKE_DIR/provenance.json"
"$BIN" --headless --data-dir "$DATA" export "$SMOKE_DIR/state.json" > "$SMOKE_DIR/export_state.json"
"$BIN" --headless --data-dir "$SMOKE_DIR/data-import" import "$SMOKE_DIR/state.json" --source smoke:state > "$SMOKE_DIR/import_state.json"
"$BIN" --headless --data-dir "$SMOKE_DIR/data-global" --import "$SMOKE_DIR/custom-cards.json" > "$SMOKE_DIR/global_import.json"
"$BIN" --headless --data-dir "$DATA" --export "$SMOKE_DIR/global_export.json" > "$SMOKE_DIR/global_export_meta.json"
"$BIN" --headless --data-dir "$SMOKE_DIR/data-import" cards > "$SMOKE_DIR/cards_imported.json"

chrome() { "$BIN" --headless --data-dir "$DATA" "$@"; }
set +e
chrome run --code '1 Not A Real Card' --runs 10 > /dev/null 2> "$SMOKE_DIR/err_bad_card.txt"; rc_bad_card=$?
chrome run --file "$SMOKE_DIR/missing.txt" --runs 10 > /dev/null 2> "$SMOKE_DIR/err_missing.txt"; rc_missing=$?
chrome run --code '4 Lightning Bolt' --runs 0 > /dev/null 2> "$SMOKE_DIR/err_runs.txt"; rc_runs=$?
chrome run --code '4 Lightning Bolt' --mulligan-on-lands 'x,y' > /dev/null 2> "$SMOKE_DIR/err_lands.txt"; rc_lands=$?
"$BIN" --bogus-flag > /dev/null 2> "$SMOKE_DIR/err_usage.txt"; rc_usage=$?
set -e
test "$rc_bad_card" -eq 1
test "$rc_missing" -eq 1
test "$rc_runs" -eq 1
test "$rc_lands" -eq 1
test "$rc_usage" -eq 2
grep -q 'bad_query' "$SMOKE_DIR/err_bad_card.txt"
grep -q 'Cannot find card named' "$SMOKE_DIR/err_bad_card.txt"
grep -q 'bad_query' "$SMOKE_DIR/err_runs.txt"
grep -q 'bad_query' "$SMOKE_DIR/err_lands.txt"

python3 - "$SMOKE_DIR" "$FIXTURE_CARDS" "$FIXTURE_DECK" "$FIXTURE_ADV" "$FIXTURE_PERMALINK" "$CUSTOM_SHA" <<'PY'
import hashlib, json, os, stat, sys
smoke, fixture_cards, fixture_deck, fixture_adv, fixture_permalink, custom_sha = sys.argv[1:7]
def load(name):
    with open(f"{smoke}/{name}") as f:
        return json.load(f)
def sha(path):
    return hashlib.sha256(open(path, "rb").read()).hexdigest()

cards_sha = sha(fixture_cards)
st = load("status0.json")
assert st["port"] == "p26-landlord" and st["runtime"] == "rust-single-binary", st
assert st["cards"] == 31 and st["card_snapshots"] == 1 and st["simulations"] == 0, st
assert st["routes"] == 21 and st["ui_assets"] == 3 and st["shared_ui_assets"] >= 1, st
assert st["strategies"] == ["london", "never", "always"]
assert st["modifiers"] == ["X", "T", "M"]
assert st["active_snapshot"]["version"] == "embedded-fixture-1"
assert st["active_snapshot"]["sha256"] == cards_sha
assert any(h["name"] == "fixtures/cards.json" and h["sha256"] == cards_sha for h in st["fixture_hashes"]), st["fixture_hashes"]
assert len(st["fixture_hashes"]) == 5, st["fixture_hashes"]
assert "clean-room" in st["attribution"].lower() or "no upstream" in st["attribution"].lower()

r1 = load("run1.json")
assert r1 == load("run2.json"), "seeded run output is not deterministic"
assert r1["deck_size"] == 60
assert len(r1["card_observations"]) == 10 and len(r1["land_counts"]) == 4
assert r1["total_land_counts"]["total"] == 24 and r1["non_land_counts"]["total"] == 36
assert abs(r1["deck_average_cmc"] - (4 / 3)) < 1e-9, r1["deck_average_cmc"]
assert 1000 <= r1["accumulated_opening_hand_size"] <= 1400, r1["accumulated_opening_hand_size"]
assert r1["accumulated_opening_hand_land_count"] > 0
bolt = next(c for c in r1["card_observations"] if c["card"]["name"] == "Lightning Bolt")
assert bolt["card_count"] == 4 and bolt["cmc"] == 1 and bolt["card"]["turn"] == 1
assert bolt["card"]["mana_cost_string"] == "{R}"
assert bolt["observations"]["total_runs"] == 200
assert 0 <= bolt["observations"]["play"] <= bolt["observations"]["mana"] <= bolt["observations"]["cmc"] <= 200
assert all(o["observations"]["total_runs"] == 200 for o in r1["card_observations"])
kinds = [l["card"]["kind"] for l in r1["land_counts"]]
assert kinds == sorted(kinds), kinds
rd = load("run_draw.json")
assert rd["deck_size"] == 60 and len(rd["card_observations"]) == 10

ap = load("analysis_play.json")
ad = load("analysis_draw.json")
assert ap["object"] == "analysis" and ap["statistics"]["deck_size"] == 60
assert ap["statistics"]["lands"] == 24 and ap["statistics"]["spells"] == 36
assert ap["turn_table"][0]["draws"] == 0 and ad["turn_table"][0]["draws"] == 1
assert len(ap["turn_table"]) == 2 and len(ap["table"]) == 10
assert ap["charts"]["metric"] == "p_mana_cmc" and len(ap["charts"]["bars"]) == 10
assert any("London mulligan" in s for s in ap["assumptions"])
assert all(row["highlighted"] == (row["p_mana_cmc"] >= 90.0) for row in ap["table"])
assert ap["statistics"]["recommended_land_count"] == 20.0  # avg non-land CMC 1.33 -> 20 lands per upstream formula
assert ap["share"]["v0"] and ap["share"]["url_path"].endswith(ap["share"]["v0"])

adv = load("analysis_adv.json")
assert adv["object"] == "analysis" and adv["statistics"]["deck_size"] == 50
assert len(adv["table"]) == 4 and len(adv["turn_table"]) == 5 and len(adv["charts"]["bars"]) == 4
ban = next(r for r in adv["table"] if r["name"] == "Banefire")
assert ban["cmc"] == 5 and ban["turn"] == 5 and ban["mana_cost_string"] == "{4}{R}"
opt = next(r for r in adv["table"] if r["name"] == "Opt")
assert opt["turn"] == 2 and opt["turn_offset"] == 1
insp = load("inspect_adv.json")
assert insp["object"] == "inspect" and insp["deck_size"] == 50 and len(insp["cards"]) == 4 and len(insp["lands"]) == 6
assert any(l["name"] == "Llanowar Elves" and l["kind"] == "ForcedLand" and l["is_land"] for l in insp["lands"])
assert any("Llanowar Elves | land ForcedLand" in line for line in insp["play_lines"])
assert any("Banefire | cost {4}{R} | turn 5 (+0)" in line for line in insp["play_lines"])
perm = load("permalink.json")
assert perm["object"] == "permalink" and perm["v0"] and perm["url_path"] == "/?v0=" + perm["v0"]
dec = load("decode.json")
assert dec["object"] == "permalink_decode"
assert dec["inputs"]["code"] == open(fixture_deck).read()
assert dec["inputs"]["on_the_play"] is True and dec["inputs"]["mulligan_down_to"] == 5
assert dec["inputs"]["mulligan_on_lands"] == [0, 1, 6, 7] and dec["inputs"]["cards_to_keep"] == ""
dec_adv = load("decode_adv.json")
assert dec_adv["inputs"]["code"] == open(fixture_adv).read()
cards = load("cards.json")
assert cards["count"] == 31 and len(cards["cards"]) == 31
cards_q = load("cards_q.json")
assert cards_q["count"] == 1 and cards_q["cards"][0]["name"] == "Lightning Bolt"
imp = load("import_cards.json")
assert imp["object"] == "card_snapshot" and imp["cards"] == 2 and imp["sha256"] == custom_sha, imp
assert imp["version"] == "smoke-v2" and imp["source"] == "smoke:custom" and imp["active"] is True
snaps = load("snapshots.json")
assert snaps["count"] == 2 and snaps["active_id"] == 2, snaps
snap2 = load("snapshot2.json")
assert snap2["id"] == 2 and snap2["version"] == "smoke-v2" and snap2["source"] == "smoke:custom"
assert snap2["card_count"] == 2 and snap2["active"] is True and snap2["sha256"] == custom_sha
exp_cards = load("export_cards.json")
assert exp_cards["exported"] is True and exp_cards["sha256"] == custom_sha
st1 = load("status1.json")
assert st1["cards"] == 2 and st1["card_snapshots"] == 2 and st1["active_snapshot"]["version"] == "smoke-v2"
assert st1["simulations"] >= 3, st1["simulations"]
prov = load("provenance.json")
assert prov["count"] >= 2
sources = [e.get("source") for e in prov["entries"]]
assert "embedded:fixtures/cards.json" in sources and "smoke:custom" in sources, sources
assert any(e.get("sha256") == cards_sha for e in prov["entries"])
assert any(e.get("sha256") == custom_sha for e in prov["entries"])
state = load("state.json")
assert state["schema"] == "port-p26-landlord.state.v1" and state["active_snapshot"]["version"] == "smoke-v2"
assert state["active_snapshot"]["sha256"] == custom_sha
assert load("export_state.json")["exported"] is True
imst = load("import_state.json")
assert imst["object"] == "state_import" and imst["imported"] is True and imst["kind"] == "state-snapshot"
assert imst["cards"] == 2 and imst["source"] == "smoke:state"
gi = load("global_import.json")
assert gi["object"] == "card_snapshot" and gi["cards"] == 2 and gi["active"] is True
assert gi["source"].startswith("file:") and gi["sha256"] == custom_sha
assert load("global_export_meta.json")["exported"] is True
assert load("cards_imported.json")["count"] == 2
prov_lines = open(os.path.join(smoke, "data", "provenance.jsonl")).read().strip().splitlines()
assert len(prov_lines) >= 2
assert os.stat(os.path.join(smoke, "data")).st_mode & 0o777 == 0o700
assert os.stat(os.path.join(smoke, "data", "port.sqlite3")).st_mode & 0o777 == 0o600
print("CLI smoke PASS (status, run/analysis/inspect, permalink, cards, snapshots, state import/export, provenance, exit codes)")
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
python3 - "$PORT" "$SMOKE_DIR" "$FIXTURE_CARDS" "$FIXTURE_DECK" "$FIXTURE_ADV" "$FIXTURE_PERMALINK" "$CUSTOM_SHA" <<'PY'
import json, sys, time, urllib.error, urllib.parse, urllib.request
port, smoke, fixture_cards, fixture_deck, fixture_adv, fixture_permalink, custom_sha = sys.argv[1:8]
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
def req(path, code=200, method="GET", body=None, raw=False, cachebust=True):
    data = body if isinstance(body, (bytes, type(None))) else json.dumps(body).encode()
    hdrs = {"Content-Type": "application/json"} if body is not None and not isinstance(body, bytes) else {}
    url = base + path
    if method == "GET" and cachebust:
        url += ("&" if "?" in url else "?") + "smoke=" + urllib.parse.quote(path)
    r = urllib.request.Request(url, data=data, method=method, headers=hdrs)
    try:
        resp = urllib.request.urlopen(r, timeout=10)
        status, payload, ctype = resp.status, resp.read(), resp.headers.get("Content-Type", "")
    except urllib.error.HTTPError as e:
        status, payload, ctype = e.code, e.read(), e.headers.get("Content-Type", "")
    if status != code:
        raise SystemExit(f"{method} {path}: HTTP {status} expected {code}: {payload[:400]!r}")
    if raw:
        return payload, ctype
    return json.loads(payload), ctype

cards_sha = __import__("hashlib").sha256(open(fixture_cards, "rb").read()).hexdigest()
health, ct = req("/healthz")
assert health["status"] == "ok" and health["port"] == "p26-landlord", health
assert health["runtime"] == "rust-single-binary" and health["ui_assets"] == 3 and health["shared_ui_assets"] >= 1, health
assert health["cards"] == 31 and health["card_snapshots"] == 1 and health["simulations"] == 0, health
assert health["routes"] == 21
assert any(h["name"] == "fixtures/cards.json" and h["sha256"] == cards_sha for h in health["fixture_hashes"]), health["fixture_hashes"]

status, _ = req("/api/status")
assert status["cards"] == 31 and status["active_snapshot"]["version"] == "embedded-fixture-1"
assert status["attribution"] and status["assumptions"]

index_bytes, index_ct = req("/", raw=True)
assert "text/html" in index_ct
index = index_bytes.decode()
assert "MTG On Curve" in index and "Calculate the probability to play cards on curve" in index
assert 'id="copy-link"' in index and 'class="brand-mark"' in index
assert 'id="deck-code"' in index and 'class="textarea is-danger"' in index and 'id="mulligan-on-lands"' in index
assert 'mulligan-lands-label">[ 0, 1, 6, 7 ]' in index
assert 'id="chart-bars"' in index and 'role="list"' in index and 'href="/about"' in index
assert "https://" not in index and "http://" not in index
about_bytes, _ = req("/about", raw=True)
about = about_bytes.decode()
assert "Assumptions" in about and "London mulligan" in about and "Acknowledgments" in about
assert "So what is the simulation capable of modeling?" in about
assert "Interpreting the results" in about and "?v0=" in about
appjs_bytes, appjs_ct = req("/static/app.js", raw=True)
appjs = appjs_bytes.decode()
assert "javascript" in appjs_ct and 'fetch("/api/run"' in appjs and 'URLSearchParams' in appjs and '"v0"' in appjs
assert "clipboard" in appjs and "is-danger" in appjs and "toLocaleString" in appjs
assert "https://" not in appjs and "http://" not in appjs
css_bytes, css_ct = req("/static/style.css", raw=True)
css = css_bytes.decode()
assert "text/css" in css_ct and "@media (max-width: 820px)" in css and "@media (max-width: 520px)" in css
assert "[hidden] { display: none !important; }" in css
assert ".chart-track {\n  display: block;" in css and ".chart-fill {\n  display: block;" in css
assert "--success: #2e8449;" in css and ".textarea.is-danger { border-color: var(--danger); }" in css
shared_bytes, _ = req("/assets/README.txt", raw=True)
assert shared_bytes, "shared port-ui asset missing"

sample, _ = req("/api/sample-deck")
assert sample["code"] == open(fixture_deck).read()
assert sample["advanced_code"] == open(fixture_adv).read()

cli_run = load("run1.json")
run_body = {
    "code": open(fixture_deck).read(), "runs": 200, "seed": 7, "on_the_play": True,
    "initial_hand_size": 7, "mulligan_down_to": 5, "mulligan_on_lands": [0, 1, 6, 7],
    "acceptable_hand_list": [], "cards_to_keep": None, "strategy": "london",
}
run_resp, _ = req("/api/run", method="POST", body=run_body)
assert run_resp == cli_run, "HTTP /api/run differs from CLI run output"

adv_body = {
    "code": open(fixture_adv).read(), "runs": 100, "seed": 3, "on_the_play": True,
    "initial_hand_size": 7, "mulligan_down_to": 5, "mulligan_on_lands": [0, 1, 6, 7],
    "acceptable_hand_list": [], "cards_to_keep": None, "strategy": "london",
}
an_resp, _ = req("/api/analysis", method="POST", body=adv_body)
assert an_resp == load("analysis_adv.json"), "HTTP /api/analysis differs from CLI analysis output"
assert an_resp["object"] == "analysis" and an_resp["statistics"]["deck_size"] == 50
assert len(an_resp["table"]) == 4 and len(an_resp["turn_table"]) == 5
ban = next(r for r in an_resp["table"] if r["name"] == "Banefire")
assert ban["cmc"] == 5 and ban["turn"] == 5 and ban["mana_cost_string"] == "{4}{R}"
opt = next(r for r in an_resp["table"] if r["name"] == "Opt")
assert opt["turn"] == 2 and opt["turn_offset"] == 1
assert len(an_resp["charts"]["bars"]) == 4
assert all(r["highlighted"] == (r["p_mana_cmc"] >= 90.0) for r in an_resp["table"])
insp, _ = req("/api/inspect", method="POST", body={"code": "4 Lightning Bolt"})
assert insp["object"] == "inspect" and insp["deck_size"] == 4
assert any("Lightning Bolt" in line for line in insp["play_lines"])

fixed_body = {
    "code": "4 Lightning Bolt\n16 Mountain", "runs": 1, "on_the_play": True,
    "initial_hand_size": 7, "mulligan_down_to": 5, "mulligan_on_lands": [0, 1, 6, 7],
    "acceptable_hand_list": [], "cards_to_keep": "", "seed": None, "strategy": None,
}
perm_bytes, _ = req("/api/permalink", method="POST", body=fixed_body, raw=True)
fixture_perm = open(fixture_permalink, "rb").read()
assert perm_bytes == fixture_perm, f"permalink response not byte-identical to fixture: {perm_bytes[:200]!r}"
perm_json = json.loads(perm_bytes)
decoded, _ = req("/api/decode", method="POST", body={"v0": perm_json["v0"]})
assert decoded["inputs"] == perm_json["inputs"] and decoded["run_input"]["code"] == "4 Lightning Bolt\n16 Mountain"
assert perm_json["url_path"] == "/?v0=" + perm_json["v0"]

export_bytes, export_ct = req("/api/export-cards", raw=True)
assert export_bytes == open(fixture_cards, "rb").read(), "export-cards not byte-identical to fixture"
assert "json" in export_ct
snaps, _ = req("/api/snapshots")
assert snaps["count"] == 1 and snaps["active_id"] == 1
sims, _ = req("/api/simulations")
assert sims["count"] == 1 and sims["simulations"][0]["runs"] == 200
sim1, _ = req("/api/simulations/1")
assert sim1["result"]["deck_size"] == 60 and sim1["request"]["runs"] == 200
prov, _ = req("/api/provenance")
assert prov["count"] >= 1 and any(e.get("source") == "embedded:fixtures/cards.json" for e in prov["entries"])

custom_raw = open(f"{smoke}/custom-cards.json").read()
imp_cards, _ = req("/api/import-cards", method="POST", body=custom_raw.encode())
assert imp_cards["object"] == "card_snapshot" and imp_cards["cards"] == 2 and imp_cards["sha256"] == custom_sha
http_export, _ = req("/api/export-cards", raw=True)
assert http_export == open(f"{smoke}/custom-cards.json", "rb").read()
snaps2, _ = req("/api/snapshots")
assert snaps2["count"] == 2 and snaps2["active_id"] == 2
snap2, _ = req("/api/snapshots/2")
assert snap2["version"] == "http-snapshot" and snap2["source"] == "http:import-cards" and snap2["active"]
status2, _ = req("/api/status")
assert status2["cards"] == 2 and status2["active_snapshot"]["version"] == "http-snapshot"
prov2, _ = req("/api/provenance")
assert prov2["count"] >= 2 and prov2["entries"][-1]["source"] == "http:import-cards"
state, _ = req("/api/export")
assert state["schema"] == "port-p26-landlord.state.v1" and state["active_snapshot"]["version"] == "http-snapshot"
imported, _ = req("/api/import", method="POST", body=state)
assert imported["imported"] and imported["kind"] == "state-snapshot" and imported["cards"] == 2
http_export2, _ = req("/api/export-cards", raw=True)
assert http_export2 == open(f"{smoke}/custom-cards.json", "rb").read()

# Error contract: 400 bad_query, 400 bad_request, 404 *_not_found and fallback JSON.
err, _ = req("/api/run", code=400, method="POST", body={"code": "1 Not A Real Card", "runs": 10})
assert err["error"] == "bad_query" and "Not A Real Card" in err["detail"], err
err, _ = req("/api/run", code=400, method="POST", body=b"{")
assert err["error"] == "bad_request", err
err, _ = req("/api/run", code=400, method="POST", body={"code": "4 Lightning Bolt", "runs": 0})
assert err["error"] == "bad_query", err
err, _ = req("/api/decode", code=400, method="POST", body={"v0": "!!!!"})
assert err["error"] == "bad_query", err
err, _ = req("/api/import", code=400, method="POST", body={"schema": "wrong"})
assert err["error"] == "bad_request", err
err, _ = req("/api/import-cards", code=400, method="POST", body="not json")
assert err["error"] == "bad_query", err
err, _ = req("/api/snapshots/999", code=404)
assert err["error"] == "snapshot_not_found", err
err, _ = req("/api/simulations/999", code=404)
assert err["error"] == "simulation_not_found", err
err, _ = req("/static/nope.js", code=404)
assert err["error"] == "not_found", err
err, _ = req("/nope", code=404)
assert err["error"] == "not_found", err

# Server data dir permissions.
import os, stat
assert os.stat(f"{smoke}/server-data").st_mode & 0o777 == 0o700
assert os.stat(f"{smoke}/server-data/port.sqlite3").st_mode & 0o777 == 0o600
print("HTTP smoke PASS (UI, status, run/analysis/inspect parity, permalink bytes, import/export, errors, provenance)")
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
import hashlib, json, sys, time, urllib.request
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
assert health["cards"] == 2 and health["card_snapshots"] == 3 and health["simulations"] == 1, health
exported = urllib.request.urlopen(base + "/api/export-cards?smoke=restart", timeout=5).read()
assert exported == open(f"{smoke}/custom-cards.json", "rb").read()
print("HTTP restart persistence PASS")
PY
kill "$SERVER_PID" 2>/dev/null || true
wait "$SERVER_PID" 2>/dev/null || true
SERVER_PID=""

echo "== mutation battery =="
bash "$ROOT/scripts/mutate-p26-landlord.sh"

echo "P26 gate: PASS"
