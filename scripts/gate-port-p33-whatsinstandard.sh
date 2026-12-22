#!/usr/bin/env bash
# P33 gate — clean-room What's in Standard rotation calendar + API v6 port.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

echo "== parity matrix =="
python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P33-whatsinstandard.csv')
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
expected = [f'P33-{i:02d}' for i in range(1, 11)]
if ids != expected:
    sys.exit(f'expected 10 inventory rows P33-01..P33-10, got {ids}')
expected_status = {'P33-08': 'out-of-scope'}
for rid in expected:
    want = expected_status.get(rid, 'pass')
    got = next(r['status'] for r in rows if r['id'] == rid)
    if got != want:
        sys.exit(f'{rid} expected status {want}, got {got}')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out={sum(r["status"]=="out-of-scope" for r in rows)}')
for r in rows:
    if r['status'] != 'pass':
        print(f'  {r["status"]}: {r["id"]} -> {r["evidence"][:120]}')
PY

echo "== fixture hashes =="
sha256sum \
  crates/port-p33-whatsinstandard/fixtures/internal.json \
  crates/port-p33-whatsinstandard/fixtures/schema.json \
  crates/port-p33-whatsinstandard/fixtures/standard.expected.json \
  crates/port-p33-whatsinstandard/migrations/0001_init.sql

echo "== unit tests =="
cargo test -p port-p33-whatsinstandard --quiet

echo "== release build =="
cargo build --release -p port-p33-whatsinstandard
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p33-whatsinstandard"
test -x "$BIN"

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p33-smoke.XXXXXX")"
SERVER_PID=""
cleanup() {
  rm -rf "$SMOKE_DIR"
  if [ -n "$SERVER_PID" ]; then kill "$SERVER_PID" 2>/dev/null || true; wait "$SERVER_PID" 2>/dev/null || true; fi
}
trap cleanup EXIT

FIXTURE_DIR="crates/port-p33-whatsinstandard/fixtures"
FIXTURE_INTERNAL="$FIXTURE_DIR/internal.json"
FIXTURE_STANDARD="$FIXTURE_DIR/standard.expected.json"
FIXTURE_SCHEMA="$FIXTURE_DIR/schema.json"

echo "== CLI smoke (actual release binary) =="
"$BIN" --version | grep -q '^port-p33-whatsinstandard '
DATA="$SMOKE_DIR/data"
"$BIN" --headless --data-dir "$DATA" standard > "$SMOKE_DIR/standard.json"
cmp "$SMOKE_DIR/standard.json" "$FIXTURE_STANDARD"
"$BIN" --headless --data-dir "$DATA" export-api --out "$SMOKE_DIR/export-api.json" > "$SMOKE_DIR/export-api-summary.json"
cmp "$SMOKE_DIR/export-api.json" "$FIXTURE_STANDARD"
"$BIN" --headless --data-dir "$DATA" schema > "$SMOKE_DIR/schema.json"
cmp "$SMOKE_DIR/schema.json" "$FIXTURE_SCHEMA"
"$BIN" --headless --data-dir "$DATA" status > "$SMOKE_DIR/status0.json"
"$BIN" --headless --data-dir "$DATA" snapshot > "$SMOKE_DIR/snapshot.json"
"$BIN" --headless --data-dir "$DATA" snapshots > "$SMOKE_DIR/snapshots0.json"
"$BIN" --headless --data-dir "$DATA" provenance > "$SMOKE_DIR/prov0.json"
NOW="2026-12-22T00:00:00.000"
"$BIN" --headless --data-dir "$DATA" sets --status standard --now "$NOW" > "$SMOKE_DIR/sets_standard.json"
"$BIN" --headless --data-dir "$DATA" sets --status dropped --now "$NOW" > "$SMOKE_DIR/sets_dropped.json"
"$BIN" --headless --data-dir "$DATA" sets --status unreleased --now "$NOW" > "$SMOKE_DIR/sets_unreleased.json"
"$BIN" --headless --data-dir "$DATA" rounds --now "$NOW" > "$SMOKE_DIR/rounds.json"
"$BIN" --headless --data-dir "$DATA" rotation --now "$NOW" > "$SMOKE_DIR/rotation.json"
"$BIN" --headless --data-dir "$DATA" bans --now "$NOW" > "$SMOKE_DIR/bans.json"

"$BIN" --headless --data-dir "$DATA" import "$FIXTURE_INTERNAL" --version cli-internal --source fixture:internal > "$SMOKE_DIR/import1.json"
"$BIN" --headless --data-dir "$DATA" import "$FIXTURE_STANDARD" --version cli-v6 --source fixture:v6 > "$SMOKE_DIR/import2.json"
"$BIN" --headless --data-dir "$DATA" standard > "$SMOKE_DIR/standard_after_import.json"
cmp "$SMOKE_DIR/standard_after_import.json" "$FIXTURE_STANDARD"
"$BIN" --headless --data-dir "$DATA" snapshots > "$SMOKE_DIR/snapshots_after.json"
"$BIN" --headless --data-dir "$DATA" export "$SMOKE_DIR/state.json" > "$SMOKE_DIR/export_summary.json"
"$BIN" --headless --data-dir "$DATA" provenance > "$SMOKE_DIR/prov_after.json"

printf '{"sets":[],"bans":[]}' > "$SMOKE_DIR/bad-snapshot.json"
if "$BIN" --headless --data-dir "$DATA" import "$SMOKE_DIR/bad-snapshot.json" > "$SMOKE_DIR/bad.out" 2> "$SMOKE_DIR/bad.err"; then
  echo "bad snapshot import should have failed" >&2
  exit 1
fi
grep -q 'bad_snapshot' "$SMOKE_DIR/bad.err"
if "$BIN" --headless --data-dir "$DATA" sets --now nonsense > /dev/null 2> "$SMOKE_DIR/badnow.err"; then
  echo "invalid --now should have failed" >&2
  exit 1
fi
grep -q 'bad_query' "$SMOKE_DIR/badnow.err"

python3 - "$SMOKE_DIR" "$FIXTURE_INTERNAL" "$FIXTURE_STANDARD" <<'PY'
import hashlib, json, pathlib, sys
smoke = pathlib.Path(sys.argv[1])
fixture_internal = pathlib.Path(sys.argv[2]).read_bytes()
fixture_standard = pathlib.Path(sys.argv[3]).read_bytes()
def load(name):
    return json.loads((smoke / name).read_text())
sha = lambda b: hashlib.sha256(b).hexdigest()

status = load('status0.json')
assert status['port'] == 'p33-whatsinstandard', status
assert status['runtime'] == 'rust-single-binary'
assert status['sets'] == 58 and status['bans'] == 28 and status['snapshots'] == 1
assert status['api'] == '/api/v6/standard.json'
assert status['api_schema_url'] == 'https://whatsinstandard.com/api/v6/schema.json'
assert status['routes'] == 19
assert status['ui_assets'] == 3 and status['shared_ui_assets'] >= 1
assert len(status['fixture_hashes']) == 3
assert status['active_snapshot']['version'] == 'embedded-fixture-1'
assert status['active_snapshot']['sha256'] == sha(fixture_internal)

snap = load('snapshot.json')
assert snap['object'] == 'snapshot' and snap['set_count'] == 58 and snap['ban_count'] == 28
assert snap['sha256'] == sha(fixture_internal)
snaps0 = load('snapshots0.json')
assert snaps0['count'] == 1 and snaps0['active_id'] == 1
prov0 = load('prov0.json')
assert prov0['count'] == 1
assert prov0['entries'][0]['source'] == 'embedded:fixtures/internal.json'
assert prov0['entries'][0]['sha256'] == sha(fixture_internal)

standard = load('sets_standard.json')
codes = {s['code'] for s in standard['sets']}
assert standard['status'] == 'standard' and standard['count'] == len(standard['sets'])
assert {'WOE', 'BLB', 'FDN'} <= codes, codes
assert 'KLD' not in codes and 'NAU' not in codes
dropped_codes = {s['code'] for s in load('sets_dropped.json')['sets']}
assert 'KLD' in dropped_codes
unreleased_names = {s['name'] for s in load('sets_unreleased.json')['sets']}
assert 'Nauctis: The Sunken Realm' in unreleased_names

rounds = load('rounds.json')
assert rounds['count'] == len(rounds['rounds']) and rounds['count'] >= 2
assert rounds['dropped_count'] >= 1 and len(rounds['dropped']) == rounds['dropped_count']
exit_roughs = [r['exitDate']['rough'] for r in rounds['rounds']]
assert 'Q1 2029' in exit_roughs and 'Q1 2030' in exit_roughs, exit_roughs
assert exit_roughs.index('Q1 2029') < exit_roughs.index('Q1 2030')
for r in rounds['rounds']:
    assert r['sets'] and r['humanizedExitDate'] and r['internalId']
assert rounds['rounds'][exit_roughs.index('Q1 2029')]['humanizedExitDate'] == 'early 2029'

rotation = load('rotation.json')
rot_codes = {s['code'] for s in rotation['sets']['standard']}
assert rot_codes == codes
rot_ban_names = {b['cardName'] for b in rotation['bans']}
assert 'Hopeless Nightmare' in rot_ban_names
assert 'Rampaging Ferocidon' not in rot_ban_names
assert rotation['counts']['sets_total'] == 58
assert rotation['counts']['bans_total'] == 28
assert rotation['counts']['standard'] == standard['count']
assert rotation['counts']['bans_current'] == 13
assert rotation['recentlyDropped'] is not None
assert any(r['exitDate']['rough'] == 'Q1 2029' and r['humanizedExitDate'] == 'early 2029' for r in rotation['rounds'])

bans = load('bans.json')
assert bans['count'] == 13 and bans['total_bans'] == 28
assert {b['cardName'] for b in bans['bans']} == rot_ban_names

imp1 = load('import1.json')
assert imp1['imported'] and imp1['sets'] == 58 and imp1['bans'] == 28 and imp1['active']
assert imp1['version'] == 'cli-internal' and imp1['source'] == 'fixture:internal'
imp2 = load('import2.json')
assert imp2['version'] == 'cli-v6' and imp2['source'] == 'fixture:v6' and imp2['snapshot_id'] == 3
snaps_after = load('snapshots_after.json')
assert snaps_after['count'] == 3 and snaps_after['active_id'] == 3
assert [s['version'] for s in snaps_after['snapshots']] == ['embedded-fixture-1', 'cli-internal', 'cli-v6']

state = load('state.json')
assert state['schema'] == 'port-p33-whatsinstandard.state.v1'
assert state['active_snapshot']['raw_json'] == fixture_standard.decode()
assert state['counts'] == {'sets': 58, 'bans': 28}
prov_after = load('prov_after.json')
assert prov_after['count'] == 3
assert [e['source'] for e in prov_after['entries']] == [
    'embedded:fixtures/internal.json', 'fixture:internal', 'fixture:v6'
]
assert prov_after['entries'][1]['sha256'] == sha(fixture_internal)
assert prov_after['entries'][2]['sha256'] == sha(fixture_standard)

export_summary = load('export_summary.json')
assert export_summary['exported'] is True and export_summary['bytes'] > 1000
assert len(export_summary['sha256']) == 64
print('CLI smoke PASS (standard bytes, schema, status, sets/rounds/rotation/bans, import/export, provenance, errors)')
PY

echo "== HTTP smoke (actual release binary) =="
SERVER_DATA="$SMOKE_DIR/server-data"
PORT="$(python3 - <<'PY'
import socket
s = socket.socket(); s.bind(('127.0.0.1', 0)); print(s.getsockname()[1]); s.close()
PY
)"
"$BIN" --data-dir "$SERVER_DATA" serve --addr "127.0.0.1:$PORT" > "$SMOKE_DIR/server.log" 2>&1 &
SERVER_PID=$!
python3 - "$PORT" "$SMOKE_DIR" "$FIXTURE_INTERNAL" "$FIXTURE_STANDARD" "$FIXTURE_SCHEMA" <<'PY'
import hashlib, json, os, stat, sys, time, urllib.error, urllib.request
port, smoke, f_internal, f_standard, f_schema = sys.argv[1:6]
base = f"http://127.0.0.1:{port}"
fixture_internal = open(f_internal, 'rb').read()
fixture_standard = open(f_standard, 'rb').read()
fixture_schema = open(f_schema, 'rb').read()
sha = lambda b: hashlib.sha256(b).hexdigest()

for _ in range(150):
    try:
        urllib.request.urlopen(base + "/healthz", timeout=1).read()
        break
    except Exception:
        time.sleep(0.1)
else:
    raise SystemExit("server did not start: " + open(f"{smoke}/server.log").read())

def raw_req(path, method="GET", body=None, code=200):
    data = None
    if body is not None:
        data = body.encode() if isinstance(body, str) else json.dumps(body).encode()
    req = urllib.request.Request(base + path, data=data, method=method)
    if body is not None:
        req.add_header("Content-Type", "application/json")
    try:
        resp = urllib.request.urlopen(req, timeout=5)
        status, raw = resp.status, resp.read()
    except urllib.error.HTTPError as e:
        status, raw = e.code, e.read()
    assert status == code, (path, status, code, raw[:300])
    return raw

def jreq(path, method="GET", body=None, code=200):
    raw = raw_req(path, method, body, code)
    return json.loads(raw)

q = "?now=2026-12-22T00:00:00.000"
health = jreq("/healthz")
assert health['status'] == 'ok' and health['port'] == 'p33-whatsinstandard'
assert health['runtime'] == 'rust-single-binary'
assert health['sets'] == 58 and health['bans'] == 28 and health['snapshots'] == 1
assert health['routes'] == 19 and health['ui_assets'] == 3 and health['shared_ui_assets'] >= 1
assert len(health['fixture_hashes']) == 3

assert raw_req("/api/v6/standard.json") == fixture_standard
assert raw_req("/api/v6/schema.json") == fixture_schema
assert raw_req("/api/export-api") == fixture_standard

status = jreq("/api/status")
assert status['sets'] == 58 and status['bans'] == 28 and status['snapshots'] == 1
assert status['active_snapshot']['sha256'] == sha(fixture_internal)

rotation = jreq("/api/rotation" + q)
assert rotation['counts']['sets_total'] == 58 and rotation['counts']['bans_total'] == 28
assert rotation['counts']['bans_current'] == 13 and rotation['counts']['standard'] > 0
rot_ban_names = {b['cardName'] for b in rotation['bans']}
assert 'Hopeless Nightmare' in rot_ban_names
assert 'Rampaging Ferocidon' not in rot_ban_names
assert rotation['recentlyDropped'] is not None
exit_roughs = [r['exitDate']['rough'] for r in rotation['rounds']]
assert exit_roughs.index('Q1 2029') < exit_roughs.index('Q1 2030')
assert 'standardBans' in rotation and isinstance(rotation['standardBans'], list)

standard_sets = jreq("/api/sets?status=standard" + "&now=2026-12-22T00:00:00.000")
codes = {s['code'] for s in standard_sets['sets']}
assert {'WOE', 'BLB', 'FDN'} <= codes and 'KLD' not in codes and 'NAU' not in codes
assert standard_sets['count'] == rotation['counts']['standard']
dropped_sets = jreq("/api/sets?status=dropped&now=2026-12-22T00:00:00.000")
assert 'KLD' in {s['code'] for s in dropped_sets['sets']}
rounds = jreq("/api/rounds" + q)
assert rounds['count'] == len(rotation['rounds'])
bans = jreq("/api/bans" + q)
assert bans['count'] == 13 and bans['total_bans'] == 28
assert {b['cardName'] for b in bans['bans']} == rot_ban_names

snapshot = jreq("/api/snapshot")
assert snapshot['id'] == 1 and snapshot['set_count'] == 58 and snapshot['sha256'] == sha(fixture_internal)
snapshots = jreq("/api/snapshots")
assert snapshots['count'] == 1 and snapshots['active_id'] == 1
prov = jreq("/api/provenance")
assert prov['count'] == 1 and prov['entries'][0]['source'] == 'embedded:fixtures/internal.json'
state = jreq("/api/export")
assert state['schema'] == 'port-p33-whatsinstandard.state.v1'

# UI + embedded assets.
root = raw_req("/").decode()
about = raw_req("/about").decode()
assert root == about
for needle in [
    "What's in Standard?",
    'aria-controls="recently-dropped"',
    'aria-expanded="false"',
    "Toggle recently dropped",
    "See rules change log",
    "Banned cards",
    "/static/app.js",
    "/static/style.css",
    "What <em>is</em> Standard?",
]:
    assert needle in root, f"UI root missing {needle!r}"
app_js = raw_req("/static/app.js").decode()
for needle in [
    "fetch('/api/rotation'",
    "No cards are banned from Standard right now.",
    "Illegal since ",
    "Legal until ",
    "Could not load Standard data",
    "renderBans",
]:
    assert needle in app_js, f"app.js missing {needle!r}"
style_css = raw_req("/static/style.css").decode()
assert "round-date" in style_css and ":focus-visible" in style_css
assert raw_req("/assets/README.txt")

# Error contract: JSON error envelopes and statuses.
err = jreq("/api/import", method="POST", body="not json", code=400)
assert err['error'] == 'bad_request', err
err = jreq("/api/import", method="POST", body={"schema": "wrong"}, code=400)
assert err['error'] == 'bad_request', err
err = jreq("/api/import", method="POST", body={"sets": [], "bans": []}, code=400)
assert err['error'] == 'bad_snapshot', err
err = jreq("/api/snapshots/999", code=404)
assert err['error'] == 'snapshot_not_found', err
err = jreq("/api/sets?status=nope", code=400)
assert err['error'] == 'bad_query', err
err = jreq("/api/sets?now=nonsense", code=400)
assert err['error'] == 'bad_query', err
err = jreq("/api/rounds?now=not-a-date", code=400)
assert err['error'] == 'bad_query', err
err = jreq("/static/nope.js", code=404)
assert err['error'] == 'not_found', err
err = jreq("/nope", code=404)
assert err['error'] == 'not_found', err

# Live import via HTTP (internal fixture and exported state), provenance updates.
imp = jreq("/api/import", method="POST", body=fixture_internal.decode())
assert imp['imported'] and imp['snapshot_id'] == 2 and imp['sets'] == 58 and imp['bans'] == 28
assert imp['source'] == 'http:import' and imp['sha256'] == sha(fixture_internal)
snapshots2 = jreq("/api/snapshots")
assert snapshots2['count'] == 2 and snapshots2['active_id'] == 2
assert jreq("/api/snapshots/2")['active'] is True
state2 = jreq("/api/export")
imp_state = jreq("/api/import", method="POST", body=state2)
assert imp_state['kind'] == 'state-snapshot' and imp_state['imported'] and imp_state['snapshot_id'] == 3
assert imp_state['sets'] == 58 and imp_state['bans'] == 28
snapshots3 = jreq("/api/snapshots")
assert snapshots3['count'] == 3 and snapshots3['active_id'] == 3
prov2 = jreq("/api/provenance")
assert prov2['count'] == 3
assert [e['source'] for e in prov2['entries']] == [
    'embedded:fixtures/internal.json', 'http:import', 'http:import'
]
assert prov2['entries'][1]['sha256'] == sha(fixture_internal)
assert raw_req("/api/v6/standard.json") == fixture_standard

# Data directory + SQLite permissions.
assert os.stat(f"{smoke}/server-data").st_mode & 0o777 == 0o700
assert os.stat(f"{smoke}/server-data/port.sqlite3").st_mode & 0o777 == 0o600
assert os.stat(f"{smoke}/server-data/provenance.jsonl").st_mode & 0o777 == 0o600
print("HTTP smoke PASS (API v6 bytes, schema, status, rotation, UI/assets, errors, import/state, provenance, perms)")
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
python3 - "$PORT2" "$SMOKE_DIR" "$FIXTURE_STANDARD" <<'PY'
import hashlib, json, sys, time, urllib.request
port, smoke, f_standard = sys.argv[1:4]
base = f"http://127.0.0.1:{port}"
fixture_standard = open(f_standard, 'rb').read()
for _ in range(150):
    try:
        urllib.request.urlopen(base + "/healthz", timeout=1).read()
        break
    except Exception:
        time.sleep(0.1)
else:
    raise SystemExit("server did not restart: " + open(f"{smoke}/server2.log").read())
def jget(path):
    return json.loads(urllib.request.urlopen(base + path + "?smoke=restart", timeout=5).read())
health = jget("/healthz")
assert health['sets'] == 58 and health['bans'] == 28 and health['snapshots'] == 3, health
snaps = jget("/api/snapshots")
assert snaps['count'] == 3 and snaps['active_id'] == 3
assert jget("/api/snapshots/3")['active'] is True
assert urllib.request.urlopen(base + "/api/v6/standard.json?smoke=restart", timeout=5).read() == fixture_standard
rot = jget("/api/rotation")
assert rot['counts']['sets_total'] == 58 and rot['rounds']
print("HTTP restart persistence PASS")
PY
kill "$SERVER_PID" 2>/dev/null || true
wait "$SERVER_PID" 2>/dev/null || true
SERVER_PID=""

echo "== mutation battery =="
bash "$ROOT/scripts/mutate-p33-whatsinstandard.sh"

echo "P33 gate: PASS"
