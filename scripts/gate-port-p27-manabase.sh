#!/usr/bin/env bash
# P27 gate — clean-room Chris-Cunningham/Manabase parity port.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

echo "== parity matrix =="
python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P27-manabase.csv')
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
expected = [f'P27-{i:02d}' for i in range(1, 17)]
if ids != expected:
    sys.exit(f'expected 16 inventory rows P27-01..P27-16, got {ids}')
status_by_id = {r['id']: r['status'] for r in rows}
if status_by_id['P27-14'] != 'out-of-scope':
    sys.exit(f'P27-14 expected out-of-scope, got {status_by_id["P27-14"]}')
if status_by_id['P27-15'] != 'pass' or status_by_id['P27-16'] != 'pass':
    sys.exit('P27-15/P27-16 must be pass (comparison + benchmarks surfaces)')
if sum(r['status'] == 'pass' for r in rows) < 15:
    sys.exit('expected at least 15 pass rows')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out={sum(r["status"]=="out-of-scope" for r in rows)}')
for r in rows:
    if r['status'] != 'pass':
        print(f'  {r["status"]}: {r["id"]} -> {r["evidence"][:160]}')
PY

echo "== fixture hashes =="
sha256sum \
  crates/port-p27-manabase/fixtures/cards.json \
  crates/port-p27-manabase/fixtures/deck-sample.txt \
  crates/port-p27-manabase/fixtures/deck-fetch.txt \
  crates/port-p27-manabase/fixtures/expected-benchmarks.json \
  crates/port-p27-manabase/migrations/0001_init.sql

echo "== unit tests =="
cargo test -p port-p27-manabase --quiet

echo "== release build =="
cargo build --release -p port-p27-manabase
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p27-manabase"
test -x "$BIN"

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p27-smoke.XXXXXX")"
SERVER_PID=""
cleanup() {
  rm -rf "$SMOKE_DIR"
  if [ -n "$SERVER_PID" ]; then kill "$SERVER_PID" 2>/dev/null || true; wait "$SERVER_PID" 2>/dev/null || true; fi
}
trap cleanup EXIT

FIXTURE_DIR="crates/port-p27-manabase/fixtures"
FIXTURE_CARDS="$FIXTURE_DIR/cards.json"
FIXTURE_DECK="$FIXTURE_DIR/deck-sample.txt"
FIXTURE_FETCH="$FIXTURE_DIR/deck-fetch.txt"
FIXTURE_BENCH="$FIXTURE_DIR/expected-benchmarks.json"

echo "== CLI smoke (actual release binary) =="
"$BIN" --version | grep -q '^port-p27-manabase '
DATA="$SMOKE_DIR/data"
"$BIN" --headless --data-dir "$DATA" sample-deck > "$SMOKE_DIR/sample.txt"
cmp "$SMOKE_DIR/sample.txt" "$FIXTURE_DECK"
"$BIN" --headless --data-dir "$DATA" sample-fetch-deck > "$SMOKE_DIR/sample_fetch.txt"
cmp "$SMOKE_DIR/sample_fetch.txt" "$FIXTURE_FETCH"
"$BIN" --headless --data-dir "$DATA" status > "$SMOKE_DIR/status0.json"
"$BIN" --headless --data-dir "$DATA" benchmarks --format json > "$SMOKE_DIR/bench.json"
cmp "$SMOKE_DIR/bench.json" "$FIXTURE_BENCH"
"$BIN" --headless --data-dir "$DATA" benchmarks --format text > "$SMOKE_DIR/bench.txt"
"$BIN" --headless --data-dir "$DATA" parse --file "$FIXTURE_DECK" > "$SMOKE_DIR/parse_sample.json"
"$BIN" --headless --data-dir "$DATA" parse --file "$FIXTURE_FETCH" > "$SMOKE_DIR/parse_fetch.json"
"$BIN" --headless --data-dir "$DATA" sources --file "$FIXTURE_DECK" > "$SMOKE_DIR/sources_sample.json"
"$BIN" --headless --data-dir "$DATA" run --file "$FIXTURE_DECK" --trials 250 --seed 7 --maxturns 4 --name sample > "$SMOKE_DIR/run1.json" 2> "$SMOKE_DIR/run1.err"
"$BIN" --headless --data-dir "$DATA" run --file "$FIXTURE_DECK" --trials 250 --seed 7 --maxturns 4 --name sample > "$SMOKE_DIR/run2.json" 2> "$SMOKE_DIR/run2.err"
cmp "$SMOKE_DIR/run1.json" "$SMOKE_DIR/run2.json"
"$BIN" --headless --data-dir "$DATA" run --file "$FIXTURE_DECK" --trials 150 --seed 7 --maxturns 4 --name sample-draw --on-the-draw > "$SMOKE_DIR/run_draw.json" 2> /dev/null
"$BIN" --headless --data-dir "$DATA" run --file "$FIXTURE_FETCH" --trials 120 --seed 5 --maxturns 4 --name fetch > "$SMOKE_DIR/run_fetch.json" 2> /dev/null
"$BIN" --headless --data-dir "$DATA" lines --file "$FIXTURE_DECK" --trials 1 --seed 3 --maxturns 4 > "$SMOKE_DIR/lines.json"
"$BIN" --headless --data-dir "$DATA" report --name sample --format json > "$SMOKE_DIR/report.json"
"$BIN" --headless --data-dir "$DATA" report --name sample --format text > "$SMOKE_DIR/report.txt"
"$BIN" --headless --data-dir "$DATA" report --name sample --format html > "$SMOKE_DIR/report.html"
"$BIN" --headless --data-dir "$DATA" report --name sample --format reddit > "$SMOKE_DIR/report.md"
"$BIN" --headless --data-dir "$DATA" report --name sample --format json --out "$SMOKE_DIR/report_out.json" > /dev/null
cmp "$SMOKE_DIR/report.json" "$SMOKE_DIR/report_out.json"
"$BIN" --headless --data-dir "$DATA" compare --names sample,fetch > "$SMOKE_DIR/compare.md"
"$BIN" --headless --data-dir "$DATA" compare --names sample,fetch --format json > "$SMOKE_DIR/compare.json"
"$BIN" --headless --data-dir "$DATA" cards > "$SMOKE_DIR/cards.json"
"$BIN" --headless --data-dir "$DATA" cards --query bolt > "$SMOKE_DIR/cards_q.json"
"$BIN" --headless --data-dir "$DATA" decks > "$SMOKE_DIR/decks.json"
"$BIN" --headless --data-dir "$DATA" simulations > "$SMOKE_DIR/simulations.json"
"$BIN" --headless --data-dir "$DATA" simulation 1 > "$SMOKE_DIR/simulation1.json"
# Deck change archive/reset.
"$BIN" --headless --data-dir "$DATA" run --code $'4 Lightning Bolt\n4 Mountain\n' --trials 20 --seed 2 --maxturns 2 --name arch > "$SMOKE_DIR/run_arch1.json" 2> /dev/null
"$BIN" --headless --data-dir "$DATA" run --code $'4 Plains\n4 Siege Rhino\n' --trials 30 --seed 2 --maxturns 2 --name arch > "$SMOKE_DIR/run_arch2.json" 2> /dev/null
"$BIN" --headless --data-dir "$DATA" export "$SMOKE_DIR/state.json" > "$SMOKE_DIR/export_state.json"
"$BIN" --headless --data-dir "$DATA" provenance > "$SMOKE_DIR/provenance.json"

# Snapshot import/export/state restore in separate data dirs.
python3 - "$SMOKE_DIR" <<'PY'
import hashlib, json, sys
smoke = sys.argv[1]
custom = [
    {"name": "Smoke Bolt", "manaCost": "{1}{R}", "cmc": 2, "types": ["Instant"], "subtypes": [], "supertypes": [], "text": "Smoke test only."},
    {"name": "Smoke Land", "manaCost": "", "cmc": 0, "types": ["Land"], "subtypes": ["Island"], "supertypes": ["Basic"], "text": "({T}: Add {U}.)"},
    {"name": "Smoke Rhino", "manaCost": "{1}{W}{B}{G}", "cmc": 4, "types": ["Creature"], "subtypes": ["Rhino"], "supertypes": [], "text": "Trample."},
]
raw = json.dumps(custom, indent=2) + "\n"
open(f"{smoke}/custom-cards.json", "w").write(raw)
print("prepared custom snapshot", hashlib.sha256(raw.encode()).hexdigest())
PY
CUSTOM_SHA="$(sha256sum "$SMOKE_DIR/custom-cards.json" | awk '{print $1}')"
DATA_IMPORT="$SMOKE_DIR/data-import"
"$BIN" --headless --data-dir "$DATA_IMPORT" import-cards "$SMOKE_DIR/custom-cards.json" --version smoke-v2 --source smoke:custom > "$SMOKE_DIR/import_cards.json"
"$BIN" --headless --data-dir "$DATA_IMPORT" snapshots > "$SMOKE_DIR/snapshots.json"
"$BIN" --headless --data-dir "$DATA_IMPORT" snapshot 2 > "$SMOKE_DIR/snapshot2.json"
"$BIN" --headless --data-dir "$DATA_IMPORT" export-cards --out "$SMOKE_DIR/custom-export.json" > "$SMOKE_DIR/export_cards.json"
cmp "$SMOKE_DIR/custom-cards.json" "$SMOKE_DIR/custom-export.json"
"$BIN" --headless --data-dir "$DATA_IMPORT" status > "$SMOKE_DIR/status_import.json"
"$BIN" --headless --data-dir "$DATA_IMPORT" provenance > "$SMOKE_DIR/provenance_import.json"
"$BIN" --headless --data-dir "$DATA_IMPORT" export "$SMOKE_DIR/state_import.json" > "$SMOKE_DIR/export_state_import.json"
DATA_STATE="$SMOKE_DIR/data-state"
"$BIN" --headless --data-dir "$DATA_STATE" import "$SMOKE_DIR/state.json" --source smoke:state > "$SMOKE_DIR/import_state.json"
"$BIN" --headless --data-dir "$DATA_STATE" report --name sample --format json > "$SMOKE_DIR/report_restored.json"
"$BIN" --headless --data-dir "$DATA_STATE" status > "$SMOKE_DIR/status_state.json"
DATA_GLOBAL="$SMOKE_DIR/data-global"
"$BIN" --headless --data-dir "$DATA_GLOBAL" --import "$SMOKE_DIR/custom-cards.json" > "$SMOKE_DIR/global_import.json"
"$BIN" --headless --data-dir "$DATA" --export "$SMOKE_DIR/global_export.json" > "$SMOKE_DIR/global_export_meta.json"

set +e
"$BIN" --headless --data-dir "$DATA" run --code '1 Not A Real Card' --trials 10 > /dev/null 2> "$SMOKE_DIR/err_bad_card.txt"; rc_bad_card=$?
"$BIN" --headless --data-dir "$DATA" run --file "$SMOKE_DIR/missing.txt" --trials 10 > /dev/null 2> "$SMOKE_DIR/err_missing.txt"; rc_missing=$?
"$BIN" --headless --data-dir "$DATA" run --code '4 Lightning Bolt' --trials 0 > /dev/null 2> "$SMOKE_DIR/err_trials.txt"; rc_trials=$?
"$BIN" --headless --data-dir "$DATA" run --code '4 Lightning Bolt' --on-the-play --on-the-draw > /dev/null 2> "$SMOKE_DIR/err_order.txt"; rc_order=$?
"$BIN" --headless --data-dir "$DATA" report --name nope > /dev/null 2> "$SMOKE_DIR/err_report.txt"; rc_report=$?
"$BIN" --headless --data-dir "$DATA" compare --names sample > /dev/null 2> "$SMOKE_DIR/err_compare_one.txt"; rc_compare_one=$?
"$BIN" --headless --data-dir "$DATA" compare --names sample,nope > /dev/null 2> "$SMOKE_DIR/err_compare_missing.txt"; rc_compare_missing=$?
"$BIN" --headless --data-dir "$DATA" compare --names sample,sample > /dev/null 2> "$SMOKE_DIR/err_compare_dup.txt"; rc_compare_dup=$?
"$BIN" --headless --data-dir "$DATA" benchmarks --lands 61 > /dev/null 2> "$SMOKE_DIR/err_bench.txt"; rc_bench=$?
printf 'not json\n' > "$SMOKE_DIR/bad-cards.json"
"$BIN" --headless --data-dir "$DATA" import-cards "$SMOKE_DIR/bad-cards.json" > /dev/null 2> "$SMOKE_DIR/err_import.txt"; rc_import=$?
"$BIN" --bogus-flag > /dev/null 2> "$SMOKE_DIR/err_usage.txt"; rc_usage=$?
set -e
test "$rc_bad_card" -eq 1
test "$rc_missing" -eq 1
test "$rc_trials" -eq 1
test "$rc_order" -eq 1
test "$rc_report" -eq 1
test "$rc_compare_one" -eq 1
test "$rc_compare_missing" -eq 1
test "$rc_compare_dup" -eq 1
test "$rc_bench" -eq 1
test "$rc_import" -eq 1
test "$rc_usage" -eq 2
grep -q 'bad_query' "$SMOKE_DIR/err_bad_card.txt"
grep -q 'card not found' "$SMOKE_DIR/err_bad_card.txt"
grep -q 'bad_query' "$SMOKE_DIR/err_trials.txt"
grep -q 'bad_query' "$SMOKE_DIR/err_order.txt"
grep -q 'deck_not_found' "$SMOKE_DIR/err_report.txt"
grep -q 'bad_query' "$SMOKE_DIR/err_compare_one.txt"
grep -q 'deck_not_found' "$SMOKE_DIR/err_compare_missing.txt"
grep -q 'bad_query' "$SMOKE_DIR/err_compare_dup.txt"
grep -q 'bad_query' "$SMOKE_DIR/err_import.txt"

python3 - "$SMOKE_DIR" "$FIXTURE_CARDS" "$FIXTURE_BENCH" "$CUSTOM_SHA" <<'PY'
import hashlib, json, os, sys
smoke, fixture_cards, fixture_bench, custom_sha = sys.argv[1:5]
def load(name):
    with open(f"{smoke}/{name}") as f:
        return json.load(f)
def sha(path):
    return hashlib.sha256(open(path, "rb").read()).hexdigest()

cards_sha = sha(fixture_cards)
st = load("status0.json")
assert st["port"] == "p27-manabase" and st["runtime"] == "rust-single-binary", st
assert st["cards"] == 29 and st["card_snapshots"] == 1 and st["simulations"] == 0, st
assert st["routes"] == 26 and st["ui_assets"] == 3 and st["shared_ui_assets"] >= 1, st
assert st["active_snapshot"]["version"] == "embedded-fixture-1"
assert st["active_snapshot"]["sha256"] == cards_sha
assert len(st["fixture_hashes"]) == 5
assert any(h["name"] == "fixtures/cards.json" and h["sha256"] == cards_sha for h in st["fixture_hashes"])
assert "clean-room" in st["attribution"].lower()
assert st["supported"]["fetchlands"] and st["supported"]["chained_to_the_rocks"]
assert st["supported"]["lines_of_play"] and st["supported"]["trial_aggregation"]

assert load("bench.json") == json.load(open(fixture_bench))
bench_txt = open(f"{smoke}/bench.txt").read()
assert "Stats for a 60 card deck that has 24 basic lands." in bench_txt
assert "CMC 4:" in bench_txt and "84.4%" in bench_txt

ps = load("parse_sample.json")
assert ps["object"] == "deck_parse" and ps["deck_size"] == 60 and ps["unique_cards"] == 18
assert ps["land_count"] == 32 and ps["nonland_count"] == 28
pf = load("parse_fetch.json")
assert pf["deck_size"] == 60 and pf["land_count"] == 32
src = load("sources_sample.json")
assert src["object"] == "mana_sources" and src["deck_size"] == 60 and src["land_count"] == 32
assert src["mana_source_count"] == 10 and src["mana_rock_count"] == 2
assert src["total_mana_sources"] == 36 and src["has_urborg"] and src["has_ramp"]
assert src["colored_sources"] == {"W": 18, "U": 2, "B": 12, "R": 6, "G": 22}, src["colored_sources"]
fetch_row = next(r for r in src["sources"] if r["name"] == "Windswept Heath")
assert "fetch:Forest" in fetch_row["effects"] and "fetch:Plains" in fetch_row["effects"]

r1 = load("run1.json")
assert r1 == load("run2.json"), "seeded run view is not deterministic"
assert r1["deck_name"] == "sample" and r1["trials"] == 250 and r1["maxturns"] == 4
assert r1["on_the_play"] is True and r1["on_the_draw"] is False and r1["mulligans"] is True
assert sum(r1["hand_sizes"].values()) == 250
assert "lines" not in r1
assert len(r1["cards"]) == 10
rhino = next(c for c in r1["cards"] if c["card"] == "Siege Rhino")
assert rhino["cmc"] == 4 and rhino["drawn"] > 0
assert all(rhino["casts_by_turn"][i] <= rhino["casts_by_turn"][i + 1] for i in range(3))
assert all(p is None or 0.0 <= p <= 1.0 for p in rhino["probabilities"])
rd = load("run_draw.json")
assert rd["on_the_draw"] is True and rd["trials"] == 150 and sum(rd["hand_sizes"].values()) == 150
rf = load("run_fetch.json")
assert rf["deck_name"] == "fetch" and rf["trials"] == 120 and len(rf["cards"]) == 8
lines = load("lines.json")
assert lines["lines"] and any("Opening hand:" in l for l in lines["lines"])
assert any("Turn 1:" in l for l in lines["lines"])
assert any(l.startswith("Cast ") for l in lines["lines"])

rep = load("report.json")
assert rep["deck_name"] == "sample" and rep["trials"] == 500 and rep["maxturns"] == 4, rep["trials"]
assert sum(rep["hand_sizes"].values()) == 500
assert any(c["card"] == "Siege Rhino" for c in rep["cards"])
reptxt = open(f"{smoke}/report.txt").read()
assert "Finished running sample - On the Play. Ran 500 trials." in reptxt
assert "Kept " in reptxt and "Siege Rhino" in reptxt and "Cast by 1:" in reptxt
assert "???" not in reptxt, "placeholder CI marker must never be emitted"
rephtml = open(f"{smoke}/report.html").read()
assert "<table>" in rephtml and "Siege Rhino" in rephtml and "Turn1" in rephtml
assert "&plusmn;" in rephtml and "lang=\"en\"" in rephtml, "HTML report must carry CI markers"
repmd = open(f"{smoke}/report.md").read()
assert "| Turn 1" in repmd and "Siege Rhino" in repmd
assert "±" in repmd, "Reddit report must carry CI markers"
cmp_md = open(f"{smoke}/compare.md").read()
assert "The following percentages are for casts **on curve**" in cmp_md
assert "Spell | sample | fetch" in cmp_md
assert "Lightning Bolt | " in cmp_md and "Siege Rhino | " in cmp_md
assert "%±" in cmp_md, cmp_md
assert "Wingmate Roc" not in cmp_md and "Mantis Rider" not in cmp_md, "comparison must intersect shared spells"
cmp_json = load("compare.json")
assert cmp_json["object"] == "comparison" and cmp_json["decks"] == ["sample", "fetch"]
cmp_names = [s["card"] for s in cmp_json["spells"]]
assert "Lightning Bolt" in cmp_names and "Siege Rhino" in cmp_names
bolt_cmp = next(s for s in cmp_json["spells"] if s["card"] == "Lightning Bolt")
assert len(bolt_cmp["values"]) == 2 and all(v is None or 0.0 <= v <= 1.0 for v in bolt_cmp["values"])

cards = load("cards.json")
assert cards["count"] == 29 and len(cards["cards"]) == 29
cards_q = load("cards_q.json")
assert cards_q["count"] == 1 and cards_q["cards"][0]["name"] == "Lightning Bolt"
assert load("decks.json")["count"] >= 3
assert load("simulations.json")["count"] >= 4
sim1 = load("simulation1.json")
assert sim1["id"] == 1 and sim1["deck_name"] == "sample" and sim1["result"]["trials"] == 250

state = load("state.json")
assert state["schema"] == "port-p27-manabase.state.v1"
assert state["active_snapshot"]["sha256"] == cards_sha
arch = next(d for d in state["decks"] if d["name"] == "arch")
assert len(arch["archives"]) == 1 and arch["archives"][0]["deck_sha256"] != arch["deck_sha256"]
assert arch["meta"]["trials"] == 30 and arch["meta"]["maxturns"] == 2
sample_state = next(d for d in state["decks"] if d["name"] == "sample")
assert sample_state["meta"]["trials"] == 500

imp = load("import_cards.json")
assert imp["object"] == "card_snapshot" and imp["cards"] == 3 and imp["sha256"] == custom_sha
assert imp["version"] == "smoke-v2" and imp["source"] == "smoke:custom" and imp["active"] is True
snaps = load("snapshots.json")
assert snaps["count"] == 2 and snaps["active_id"] == 2
snap2 = load("snapshot2.json")
assert snap2["id"] == 2 and snap2["card_count"] == 3 and snap2["active"] is True and snap2["sha256"] == custom_sha
sti = load("status_import.json")
assert sti["cards"] == 3 and sti["card_snapshots"] == 2 and sti["active_snapshot"]["version"] == "smoke-v2"
prov_imp = load("provenance_import.json")
assert prov_imp["count"] >= 2
sources = [e.get("source") for e in prov_imp["entries"]]
assert "embedded:fixtures/cards.json" in sources and "smoke:custom" in sources
assert any(e.get("sha256") == cards_sha for e in prov_imp["entries"])
assert any(e.get("sha256") == custom_sha for e in prov_imp["entries"])
state_imp = load("state_import.json")
assert state_imp["active_snapshot"]["sha256"] == custom_sha and state_imp["active_snapshot"]["version"] == "smoke-v2"

imst = load("import_state.json")
assert imst["object"] == "state_import" and imst["imported"] is True and imst["kind"] == "state-snapshot"
assert imst["source"] == "smoke:state" and imst["decks"] >= 4
assert load("report_restored.json")["trials"] == 500
st_state = load("status_state.json")
assert st_state["cards"] == 29 and st_state["active_snapshot"]["sha256"] == cards_sha
assert st_state["decks"] >= 4 and st_state["simulations"] >= 5

gi = load("global_import.json")
assert gi["object"] == "card_snapshot" and gi["cards"] == 3 and gi["active"] is True
assert gi["source"].startswith("file:") and gi["sha256"] == custom_sha
assert load("global_export_meta.json")["exported"] is True

prov_lines = open(os.path.join(smoke, "data", "provenance.jsonl")).read().strip().splitlines()
assert len(prov_lines) >= 1
assert os.stat(os.path.join(smoke, "data")).st_mode & 0o777 == 0o700
assert os.stat(os.path.join(smoke, "data", "port.sqlite3")).st_mode & 0o777 == 0o600
print("CLI smoke PASS (parse, sources, benchmarks, run/lines/report, aggregation/archive, snapshots, state import/export, provenance, exit codes)")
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
python3 - "$PORT" "$SMOKE_DIR" "$FIXTURE_DECK" "$FIXTURE_FETCH" "$FIXTURE_BENCH" "$CUSTOM_SHA" <<'PY'
import json, sys, time, urllib.error, urllib.parse, urllib.request
port, smoke, fixture_deck, fixture_fetch, fixture_bench, custom_sha = sys.argv[1:7]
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
        resp = urllib.request.urlopen(r, timeout=30)
        status, payload, ctype = resp.status, resp.read(), resp.headers.get("Content-Type", "")
    except urllib.error.HTTPError as e:
        status, payload, ctype = e.code, e.read(), e.headers.get("Content-Type", "")
    if status != code:
        raise SystemExit(f"{method} {path}: HTTP {status} expected {code}: {payload[:400]!r}")
    if raw:
        return payload, ctype
    return json.loads(payload), ctype

health, ct = req("/healthz")
assert health["status"] == "ok" and health["port"] == "p27-manabase", health
assert health["runtime"] == "rust-single-binary" and health["ui_assets"] == 3 and health["shared_ui_assets"] >= 1
assert health["cards"] == 29 and health["card_snapshots"] == 1 and health["simulations"] == 0
assert health["routes"] == 26 and len(health["fixture_hashes"]) == 5

status, _ = req("/api/status")
assert status["cards"] == 29 and status["active_snapshot"]["version"] == "embedded-fixture-1"
assert status["attribution"] and status["assumptions"] and status["supported"]["urborg"]

index_bytes, index_ct = req("/", raw=True)
assert "text/html" in index_ct
index = index_bytes.decode()
assert "Manabase" in index and 'id="deck-code"' in index and 'id="run-btn"' in index
assert 'id="bench-lands"' in index and 'id="compare-btn"' in index and 'id="report-tab-html"' in index
assert 'class="skip-link"' in index and 'id="results-empty"' in index
assert 'href="/about"' in index and "http://" not in index and "https://" not in index
about_bytes, _ = req("/about", raw=True)
about = about_bytes.decode()
assert "Assumptions" in about and "Mulligan rule" in about and "Acknowledgments" in about
appjs_bytes, appjs_ct = req("/static/app.js", raw=True)
assert "javascript" in appjs_ct and "/api/run" in appjs_bytes.decode()
assert "http://" not in appjs_bytes.decode() and "https://" not in appjs_bytes.decode()
css_bytes, css_ct = req("/static/style.css", raw=True)
assert "text/css" in css_ct and "@media" in css_bytes.decode()

sample, _ = req("/api/sample-deck")
assert sample["code"] == open(fixture_deck).read()
fetch_sample, _ = req("/api/sample-fetch-deck")
assert fetch_sample["code"] == open(fixture_fetch).read()

bench, _ = req("/api/benchmarks?deck_size=60&lands=24")
assert bench == json.load(open(fixture_bench))
badbench, _ = req("/api/benchmarks?lands=61", code=400)
assert badbench["error"] == "bad_query"

cards, _ = req("/api/cards")
assert cards["count"] == 29
parse, _ = req("/api/parse", method="POST", body={"code": sample["code"]})
assert parse["deck_size"] == 60 and parse["land_count"] == 32
sources, _ = req("/api/sources", method="POST", body={"code": sample["code"]})
assert sources["colored_sources"] == {"W": 18, "U": 2, "B": 12, "R": 6, "G": 22}
assert sources["total_mana_sources"] == 36

run_body = {"code": sample["code"], "trials": 120, "maxturns": 3, "seed": 11, "name": "http-smoke", "on_the_play": True}
run1, _ = req("/api/run", method="POST", body=run_body)
run2, _ = req("/api/run", method="POST", body=run_body)
assert run1 == run2, "HTTP seeded run is not deterministic"
assert run1["deck_name"] == "http-smoke" and run1["trials"] == 120 and run1["on_the_play"] is True
assert sum(run1["hand_sizes"].values()) == 120 and len(run1["cards"]) == 10
rd, _ = req("/api/run", method="POST", body={"code": sample["code"], "trials": 60, "maxturns": 3, "seed": 11, "name": "http-draw", "on_the_draw": True})
assert rd["on_the_draw"] is True and sum(rd["hand_sizes"].values()) == 60
lines, _ = req("/api/lines", method="POST", body={"code": sample["code"], "maxturns": 3, "seed": 4})
assert lines["trials"] == 1 and lines["lines"] and any("Opening hand:" in l for l in lines["lines"])

bad, _ = req("/api/run", method="POST", body={}, code=400)
assert bad["error"] == "bad_query"
bad, _ = req("/api/run", method="POST", body=b"{", code=400)
assert bad["error"] == "bad_request"
bad, _ = req("/api/run", method="POST", body={"code": "1 Not A Real Card", "trials": 10}, code=400)
assert bad["error"] == "bad_query"
bad, _ = req("/api/run", method="POST", body={"code": sample["code"], "trials": 0}, code=400)
assert bad["error"] == "bad_query"

rep, _ = req("/api/report?name=http-smoke")
assert rep["object"] == "report" and rep["trials"] == 240 and rep["maxturns"] == 3
assert sum(rep["hand_sizes"].values()) == 240 and len(rep["cards"]) == 10
assert "Finished running http-smoke - On the Play. Ran 240 trials." in rep["text"]
assert "<table>" in rep["html"] and "| Turn 1" in rep["reddit"]
assert "???" not in rep["text"], "text report must not emit placeholder CI markers"
assert "&plusmn;" in rep["html"] and "±" in rep["reddit"], "report formats must carry CI markers"
cmp, _ = req("/api/compare?names=http-smoke,http-draw")
assert cmp["object"] == "comparison" and cmp["decks"] == ["http-smoke", "http-draw"]
assert cmp["spells"] and "The following percentages are for casts **on curve**" in cmp["reddit"]
assert "Spell | http-smoke | http-draw" in cmp["reddit"] and "%±" in cmp["reddit"]
bolt_cmp = next(s for s in cmp["spells"] if s["card"] == "Lightning Bolt")
assert len(bolt_cmp["values"]) == 2
bad, _ = req("/api/compare?names=http-smoke", code=400)
assert bad["error"] == "bad_query"
bad, _ = req("/api/compare", code=400)
assert bad["error"] == "bad_query"
bad, _ = req("/api/compare?names=http-smoke,nope", code=404)
assert bad["error"] == "deck_not_found"
bad, _ = req("/api/report?name=nope", code=404)
assert bad["error"] == "deck_not_found"
bad, _ = req("/api/report", code=400)
assert bad["error"] == "bad_query"

decks, _ = req("/api/decks")
assert decks["count"] >= 2
sims, _ = req("/api/simulations")
assert sims["count"] >= 3
sim1, _ = req("/api/simulations/1")
assert sim1["id"] == 1 and sim1["result"]["trials"] == 120
bad, _ = req("/api/simulations/999", code=404)
assert bad["error"] == "simulation_not_found"
snaps, _ = req("/api/snapshots")
assert snaps["count"] == 1 and snaps["active_id"] == 1
snap1, _ = req("/api/snapshots/1")
assert snap1["active"] is True and snap1["version"] == "embedded-fixture-1"
bad, _ = req("/api/snapshots/999", code=404)
assert bad["error"] == "snapshot_not_found"

raw_custom = open(f"{smoke}/custom-cards.json", "rb").read()
imp, _ = req("/api/import-cards", method="POST", body=raw_custom)
assert imp["object"] == "card_snapshot" and imp["cards"] == 3 and imp["sha256"] == custom_sha
exported, _ = req("/api/export-cards", raw=True)
assert exported == raw_custom
snaps2, _ = req("/api/snapshots")
assert snaps2["count"] == 2 and snaps2["active_id"] == 2
prov, _ = req("/api/provenance")
assert prov["count"] >= 2 and any(e.get("source") == "http:import-cards" for e in prov["entries"])
state, _ = req("/api/export")
assert state["schema"] == "port-p27-manabase.state.v1" and state["active_snapshot"]["sha256"] == custom_sha
assert len(state["decks"]) >= 2 and len(state["simulations"]) >= 3
bad, _ = req("/api/import", method="POST", body={"schema": "nope"}, code=400)
assert bad["error"] == "bad_request"
imst, _ = req("/api/import", method="POST", body=state)
assert imst["imported"] is True and imst["kind"] == "state-snapshot" and imst["cards"] == 3
bad, _ = req("/api/cards/nope", code=404)
assert bad["error"] == "not_found"
bad, _ = req("/static/nope.js", code=404)
assert bad["error"] == "not_found"
shared, shared_ct = req("/assets/README.txt", raw=True)
assert "text/plain" in shared_ct and len(shared) > 0
health2, _ = req("/healthz")
assert health2["cards"] == 3 and health2["card_snapshots"] == 3 and health2["simulations"] >= 3
print("HTTP smoke PASS (health, UI/about/assets, cards, parse, sources, benchmarks, run/lines/report, errors, import/export/state, 404)")
PY
kill "$SERVER_PID" 2>/dev/null || true
wait "$SERVER_PID" 2>/dev/null || true
SERVER_PID=""

# Restart persistence check on the same server data dir.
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
    return json.loads(urllib.request.urlopen(base + path + ("&" if "?" in path else "?") + "smoke=restart", timeout=10).read())
health = get("/healthz")
assert health["cards"] == 3 and health["card_snapshots"] == 3 and health["simulations"] >= 3, health
exported = urllib.request.urlopen(base + "/api/export-cards?smoke=restart", timeout=10).read()
assert exported == open(f"{smoke}/custom-cards.json", "rb").read()
assert hashlib.sha256(exported).hexdigest() == custom_sha
print("HTTP restart persistence PASS")
PY
kill "$SERVER_PID" 2>/dev/null || true
wait "$SERVER_PID" 2>/dev/null || true
SERVER_PID=""

echo "== mutation battery =="
bash "$ROOT/scripts/mutate-p27-manabase.sh"

echo "P27 gate: PASS"
