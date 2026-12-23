#!/usr/bin/env bash
# P44 gate — clean-room Mage/XMage reference-oracle harness port.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

echo "== parity matrix =="
python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P44-mage-xmage.csv')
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
expected = [f'P44-{i:02d}' for i in range(1, 7)]
if ids != expected:
    sys.exit(f'expected 6 inventory rows P44-01..P44-06, got {ids}')
expected_status = {
    'P44-01': 'out-of-scope',
    'P44-02': 'out-of-scope',
    'P44-03': 'out-of-scope',
    'P44-04': 'pass',
    'P44-05': 'out-of-scope',
    'P44-06': 'pass',
}
for rid in expected:
    want = expected_status[rid]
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
  crates/port-p44-mage-xmage/fixtures/contracts.json \
  crates/port-p44-mage-xmage/migrations/0001_init.sql

echo "== unit tests =="
cargo test -p port-p44-mage-xmage --quiet

echo "== release build =="
cargo build --release -p port-p44-mage-xmage
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p44-mage-xmage"
test -x "$BIN"

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p44-smoke.XXXXXX")"
SERVER_PID=""
cleanup() {
  rm -rf "$SMOKE_DIR"
  if [ -n "$SERVER_PID" ]; then kill "$SERVER_PID" 2>/dev/null || true; wait "$SERVER_PID" 2>/dev/null || true; fi
}
trap cleanup EXIT

echo "== prepare synthetic harness self-test inputs (non-MTG, never XMage data) =="
python3 - "$SMOKE_DIR" <<'PY'
import json, pathlib, sys
d = pathlib.Path(sys.argv[1])
oracle_full = {
    "schema": "p44-oracle-snapshot-v1",
    "name": "synthetic-harness-selftest-oracle-full",
    "cases": [
        {"id": "t1", "surface": "rules_text", "expected": "alpha -> beta"},
        {"id": "i1", "surface": "card_interaction", "expected": {"phase": "declared", "count": 1}},
        {"id": "b1", "surface": "rules_behavior", "expected": {"step": "x"}},
    ],
}
oracle_min = {
    "schema": "p44-oracle-snapshot-v1",
    "name": "synthetic-harness-selftest-oracle-min",
    "cases": [
        {"id": "t1", "surface": "rules_text", "expected": "alpha -> beta"},
        {"id": "i1", "surface": "card_interaction", "expected": {"phase": "declared", "count": 1}},
    ],
}
engine_div = {
    "schema": "p44-engine-snapshot-v1",
    "name": "synthetic-harness-selftest-engine-divergent",
    "cases": [
        {"id": "t1", "surface": "rules_text", "actual": "alpha -> beta"},
        {"id": "i1", "surface": "card_interaction", "actual": {"phase": "declared", "count": 2}},
        {"id": "extra", "surface": "rules_text", "actual": "gamma"},
    ],
}
engine_match = {
    "schema": "p44-engine-snapshot-v1",
    "name": "synthetic-harness-selftest-engine-match",
    "cases": [
        {"id": "i1", "surface": "card_interaction", "actual": {"count": 1, "phase": "declared"}},
        {"id": "t1", "surface": "rules_text", "actual": "alpha -> beta"},
    ],
}
def dump(name, value):
    (d / name).write_text(json.dumps(value, indent=2) + "\n")
dump("oracle_full.json", oracle_full)
dump("oracle_min.json", oracle_min)
dump("engine_div.json", engine_div)
dump("engine_match.json", engine_match)
dump("bad_oracle_schema.json", {"schema": "wrong", "name": "x", "cases": [{"id": "a", "surface": "rules_text", "expected": "x"}]})
dump("bad_oracle_dup.json", {"schema": "p44-oracle-snapshot-v1", "name": "dup", "cases": [
    {"id": "dup", "surface": "rules_text", "expected": "x"},
    {"id": "dup", "surface": "rules_text", "expected": "y"},
]})
dump("bad_engine_actual.json", {"schema": "p44-engine-snapshot-v1", "name": "x", "cases": [{"id": "a", "surface": "rules_text"}]})
dump("bad_state.json", {"schema": "wrong"})
PY

echo "== CLI smoke (actual release binary) =="
"$BIN" --version | grep -q '^port-p44-mage-xmage '
DATA="$SMOKE_DIR/data"
"$BIN" --headless --data-dir "$DATA" status > "$SMOKE_DIR/status0.json"
"$BIN" --headless --data-dir "$DATA" fixtures > "$SMOKE_DIR/fixtures.json"
"$BIN" --headless --data-dir "$DATA" oracle-list > "$SMOKE_DIR/oracle0.json"
"$BIN" --headless --data-dir "$DATA" engine-list > "$SMOKE_DIR/engine0.json"
"$BIN" --headless --data-dir "$DATA" comparisons > "$SMOKE_DIR/comparisons0.json"
"$BIN" --headless --data-dir "$DATA" provenance > "$SMOKE_DIR/prov0.json"

"$BIN" --headless --data-dir "$DATA" oracle-import "$SMOKE_DIR/oracle_full.json" --source fixture:selftest-oracle-full > "$SMOKE_DIR/oracle_import1.json"
"$BIN" --headless --data-dir "$DATA" oracle-import "$SMOKE_DIR/oracle_min.json" --source fixture:selftest-oracle-min > "$SMOKE_DIR/oracle_import2.json"
"$BIN" --headless --data-dir "$DATA" engine-import "$SMOKE_DIR/engine_div.json" --source fixture:selftest-engine-div > "$SMOKE_DIR/engine_import1.json"
"$BIN" --headless --data-dir "$DATA" engine-import "$SMOKE_DIR/engine_match.json" --source fixture:selftest-engine-match > "$SMOKE_DIR/engine_import2.json"
"$BIN" --headless --data-dir "$DATA" oracle-list > "$SMOKE_DIR/oracle_list.json"
"$BIN" --headless --data-dir "$DATA" engine-list > "$SMOKE_DIR/engine_list.json"
"$BIN" --headless --data-dir "$DATA" oracle-show 1 > "$SMOKE_DIR/oracle_show1.json"
"$BIN" --headless --data-dir "$DATA" engine-show 1 > "$SMOKE_DIR/engine_show1.json"
"$BIN" --headless --data-dir "$DATA" compare --oracle 1 --engine 1 > "$SMOKE_DIR/compare_div.json"
"$BIN" --headless --data-dir "$DATA" compare --oracle 2 --engine 2 > "$SMOKE_DIR/compare_match.json"
"$BIN" --headless --data-dir "$DATA" compare --oracle 2 --engine 2 --surface card_interaction > "$SMOKE_DIR/compare_surface.json"
"$BIN" --headless --data-dir "$DATA" comparisons > "$SMOKE_DIR/comparisons.json"
"$BIN" --headless --data-dir "$DATA" provenance > "$SMOKE_DIR/prov_after.json"
"$BIN" --headless --data-dir "$DATA" export "$SMOKE_DIR/state.json" > "$SMOKE_DIR/export_summary.json"
"$BIN" --headless --data-dir "$DATA" --export "$SMOKE_DIR/global_state.json" > "$SMOKE_DIR/global_export.json"
DATA2="$SMOKE_DIR/data2"
"$BIN" --headless --data-dir "$DATA2" --import "$SMOKE_DIR/global_state.json" > "$SMOKE_DIR/global_import.json"
"$BIN" --headless --data-dir "$DATA2" oracle-list > "$SMOKE_DIR/oracle_list2.json"
"$BIN" --headless --data-dir "$DATA2" engine-list > "$SMOKE_DIR/engine_list2.json"
"$BIN" --headless --data-dir "$DATA2" compare --oracle 2 --engine 2 > "$SMOKE_DIR/compare_after_import.json"

for bad in bad_oracle_schema bad_oracle_dup; do
  if "$BIN" --headless --data-dir "$DATA" oracle-import "$SMOKE_DIR/$bad.json" > "$SMOKE_DIR/$bad.out" 2> "$SMOKE_DIR/$bad.err"; then
    echo "$bad oracle import should have failed" >&2
    exit 1
  fi
  grep -q 'bad_snapshot' "$SMOKE_DIR/$bad.err"
done
if "$BIN" --headless --data-dir "$DATA" engine-import "$SMOKE_DIR/bad_engine_actual.json" > "$SMOKE_DIR/bad_engine.out" 2> "$SMOKE_DIR/bad_engine.err"; then
  echo "bad engine import should have failed" >&2
  exit 1
fi
grep -q 'bad_snapshot' "$SMOKE_DIR/bad_engine.err"
if "$BIN" --headless --data-dir "$DATA" compare --oracle 2 --engine 2 --surface bogus > "$SMOKE_DIR/bad_surface.out" 2> "$SMOKE_DIR/bad_surface.err"; then
  echo "bogus surface compare should have failed" >&2
  exit 1
fi
grep -q 'bad_query' "$SMOKE_DIR/bad_surface.err"
if "$BIN" --headless --data-dir "$DATA" compare --oracle 999 --engine 1 > "$SMOKE_DIR/missing_oracle.out" 2> "$SMOKE_DIR/missing_oracle.err"; then
  echo "missing oracle compare should have failed" >&2
  exit 1
fi
grep -q 'oracle_not_found' "$SMOKE_DIR/missing_oracle.err"
if "$BIN" --headless --data-dir "$DATA2" import "$SMOKE_DIR/bad_state.json" > "$SMOKE_DIR/bad_state.out" 2> "$SMOKE_DIR/bad_state.err"; then
  echo "bad state import should have failed" >&2
  exit 1
fi
grep -q 'bad_request' "$SMOKE_DIR/bad_state.err"

python3 - "$SMOKE_DIR" "$ROOT" <<'PY'
import hashlib, json, pathlib, sys
smoke = pathlib.Path(sys.argv[1])
root = pathlib.Path(sys.argv[2])
def load(name):
    return json.loads((smoke / name).read_text())
contract_bytes = (root / 'crates/port-p44-mage-xmage/fixtures/contracts.json').read_bytes()
contract_sha = hashlib.sha256(contract_bytes).hexdigest()
migration_sha = hashlib.sha256((root / 'crates/port-p44-mage-xmage/migrations/0001_init.sql').read_bytes()).hexdigest()

status = load('status0.json')
assert status['port'] == 'p44-mage-xmage'
assert status['runtime'] == 'rust-single-binary'
assert status['reference_only'] is True and status['java_runtime'] is False
assert status['routes'] == 16
assert status['ui_assets'] == 3 and status['shared_ui_assets'] >= 1
assert status['counts'] == {'oracle_snapshots': 0, 'engine_snapshots': 0, 'comparisons': 0}
assert status['blocked_rows'] == ['P44-03', 'P44-05']
assert len(status['blocked_inputs']) == 2
assert {h['name']: h['sha256'] for h in status['fixture_hashes']} == {
    'fixtures/contracts.json': contract_sha,
    'migrations/0001_init.sql': migration_sha,
}

fixtures = load('fixtures.json')
assert fixtures['contracts']['schema'] == 'p44-harness-contracts-v1'
assert fixtures['contracts']['reference_only'] is True
assert [b['row'] for b in fixtures['contracts']['blocked_inputs']] == ['P44-03', 'P44-05']
assert len(fixtures['fixture_hashes']) == 2

assert load('oracle0.json')['count'] == 0
assert load('engine0.json')['count'] == 0
assert load('comparisons0.json')['count'] == 0
prov0 = load('prov0.json')
assert prov0['count'] == 1
assert prov0['entries'][0]['source'] == 'embedded:fixtures/contracts.json'
assert prov0['entries'][0]['sha256'] == contract_sha

assert load('oracle_import1.json')['case_count'] == 3
assert load('oracle_import1.json')['surfaces'] == {'card_interaction': 1, 'rules_behavior': 1, 'rules_text': 1}
assert load('oracle_import2.json')['case_count'] == 2
assert load('engine_import1.json')['case_count'] == 3
assert load('engine_import2.json')['case_count'] == 2
assert load('oracle_list.json')['count'] == 2
assert load('engine_list.json')['count'] == 2
show = load('oracle_show1.json')
assert show['case_count'] == 3 and len(show['cases']) == 3
assert all('expected' in c and 'id' in c and 'surface' in c for c in show['cases'])
eshow = load('engine_show1.json')
assert eshow['case_count'] == 3 and all('actual' in c for c in eshow['cases'])

div = load('compare_div.json')
assert div['verdict'] == 'divergent'
assert div['counts'] == {'total': 4, 'match_count': 1, 'mismatch_count': 1, 'missing_engine_count': 1, 'extra_engine_count': 1}, div['counts']
by_id = {c['id']: c for c in div['cases']}
assert by_id['t1']['status'] == 'match'
assert by_id['i1']['status'] == 'mismatch'
assert any(d.startswith('.count') for d in by_id['i1']['diff']), by_id['i1']['diff']
assert by_id['b1']['status'] == 'missing_engine'
assert by_id['extra']['status'] == 'extra_engine'

match = load('compare_match.json')
assert match['verdict'] == 'parity'
assert match['counts'] == {'total': 2, 'match_count': 2, 'mismatch_count': 0, 'missing_engine_count': 0, 'extra_engine_count': 0}
assert all(c['status'] == 'match' for c in match['cases'])
surface = load('compare_surface.json')
assert surface['verdict'] == 'parity' and surface['counts']['total'] == 1
assert surface['surface'] == 'card_interaction'
assert load('comparisons.json')['count'] == 3
assert load('prov_after.json')['count'] == 5

state = load('state.json')
assert load('export_summary.json')['exported'] is True
assert load('global_export.json')['exported'] is True
assert state['schema'] == 'p44-state-v1'
assert len(state['oracle_snapshots']) == 2 and len(state['engine_snapshots']) == 2
assert load('global_import.json')['oracle_snapshots'] == 2
assert load('global_import.json')['engine_snapshots'] == 2
assert load('oracle_list2.json')['count'] == 2
assert load('engine_list2.json')['count'] == 2
assert load('compare_after_import.json')['verdict'] == 'parity'
print('CLI smoke assertions: PASS')
PY

echo "== HTTP + UI smoke (actual release binary) =="
PORT="$(python3 - <<'PY'
import socket
s = socket.socket()
s.bind(('127.0.0.1', 0))
print(s.getsockname()[1])
s.close()
PY
)"
DATA_HTTP="$SMOKE_DIR/data-http"
"$BIN" --headless --data-dir "$DATA_HTTP" serve --addr "127.0.0.1:$PORT" > "$SMOKE_DIR/server.log" 2>&1 &
SERVER_PID=$!
python3 - "$PORT" <<'PY'
import sys, time, urllib.request
port = sys.argv[1]
url = f'http://127.0.0.1:{port}/healthz'
deadline = time.time() + 15
last = None
while time.time() < deadline:
    try:
        with urllib.request.urlopen(url, timeout=1) as r:
            if r.status == 200:
                print('server ready')
                sys.exit(0)
    except Exception as e:
        last = e
    time.sleep(0.2)
sys.exit(f'server did not become ready: {last}')
PY

python3 - "$PORT" "$SMOKE_DIR" <<'PY'
import json, pathlib, sys, urllib.error, urllib.parse, urllib.request
port = sys.argv[1]
smoke = pathlib.Path(sys.argv[2])
base = f'http://127.0.0.1:{port}'

def request(method, path, body=None, expect=200, raw_body=None):
    data = raw_body
    headers = {}
    if body is not None:
        data = json.dumps(body).encode()
        headers['Content-Type'] = 'application/json'
    req = urllib.request.Request(base + path, data=data, headers=headers, method=method)
    try:
        with urllib.request.urlopen(req, timeout=5) as r:
            status = r.status
            text = r.read().decode()
            ctype = r.headers.get('Content-Type', '')
    except urllib.error.HTTPError as e:
        status = e.code
        text = e.read().decode()
        ctype = e.headers.get('Content-Type', '')
    if status != expect:
        raise AssertionError(f'{method} {path}: expected {expect}, got {status}: {text[:300]}')
    if 'json' in ctype or text.startswith('{'):
        return json.loads(text)
    return text

oracle_full = (smoke / 'oracle_full.json').read_text()
oracle_min = (smoke / 'oracle_min.json').read_text()
engine_div = (smoke / 'engine_div.json').read_text()
engine_match = (smoke / 'engine_match.json').read_text()

health = request('GET', '/healthz')
assert health['status'] == 'ok' and health['port'] == 'p44-mage-xmage'
assert health['runtime'] == 'rust-single-binary' and health['reference_only'] is True
assert health['oracle_snapshots'] == 0 and health['engine_snapshots'] == 0 and health['comparisons'] == 0
assert health['routes'] == 16 and health['ui_assets'] == 3 and health['shared_ui_assets'] >= 1
assert len(health['fixture_hashes']) == 2

status = request('GET', '/api/status')
assert status['port'] == 'p44-mage-xmage' and status['reference_only'] is True
assert status['blocked_rows'] == ['P44-03', 'P44-05']
assert status['counts'] == {'oracle_snapshots': 0, 'engine_snapshots': 0, 'comparisons': 0}
fixtures = request('GET', '/api/fixtures')
assert fixtures['contracts']['schema'] == 'p44-harness-contracts-v1'
assert [b['row'] for b in fixtures['contracts']['blocked_inputs']] == ['P44-03', 'P44-05']

assert request('GET', '/api/oracle')['count'] == 0
assert request('GET', '/api/engine')['count'] == 0
assert request('GET', '/api/comparisons')['count'] == 0

o1 = request('POST', '/api/oracle', raw_body=oracle_full.encode())
assert o1['id'] == 1 and o1['case_count'] == 3 and o1['source'] == 'http:oracle'
o2 = request('POST', '/api/oracle', raw_body=oracle_min.encode())
assert o2['id'] == 2 and o2['case_count'] == 2
e1 = request('POST', '/api/engine', raw_body=engine_div.encode())
assert e1['id'] == 1 and e1['case_count'] == 3 and e1['source'] == 'http:engine'
e2 = request('POST', '/api/engine', raw_body=engine_match.encode())
assert e2['id'] == 2 and e2['case_count'] == 2
assert request('GET', '/api/oracle')['count'] == 2
assert request('GET', '/api/engine')['count'] == 2
assert len(request('GET', '/api/oracle/2')['cases']) == 2
assert len(request('GET', '/api/engine/1')['cases']) == 3

cdiv = request('POST', '/api/compare', {'oracle_id': 1, 'engine_id': 1})
assert cdiv['verdict'] == 'divergent' and cdiv['counts']['total'] == 4
assert cdiv['counts']['mismatch_count'] == 1 and cdiv['counts']['missing_engine_count'] == 1
assert cdiv['counts']['extra_engine_count'] == 1
cmatch = request('POST', '/api/compare', {'oracle_id': 2, 'engine_id': 2})
assert cmatch['verdict'] == 'parity' and cmatch['counts']['match_count'] == 2
csurface = request('POST', '/api/compare', {'oracle_id': 2, 'engine_id': 2, 'surface': 'rules_text'})
assert csurface['verdict'] == 'parity' and csurface['counts']['total'] == 1
assert request('GET', '/api/comparisons')['count'] == 3

err = request('POST', '/api/compare', raw_body=b'not-json', expect=400)
assert err['error'] == 'bad_request'
err = request('POST', '/api/compare', {'oracle_id': 999, 'engine_id': 1}, expect=404)
assert err['error'] == 'oracle_not_found'
err = request('POST', '/api/oracle', raw_body=(smoke / 'bad_oracle_schema.json').read_bytes(), expect=400)
assert err['error'] == 'bad_snapshot'
err = request('POST', '/api/engine', raw_body=b'{"schema":"p44-engine-snapshot-v1","name":"x","cases":[]}', expect=400)
assert err['error'] == 'bad_snapshot'
err = request('GET', '/api/oracle/999', expect=404)
assert err['error'] == 'oracle_not_found'
err = request('POST', '/api/import', {'schema': 'wrong'}, expect=400)
assert err['error'] == 'bad_request'

prov = request('GET', '/api/provenance')
assert prov['count'] >= 5 and prov['port'] == 'p44-mage-xmage'
exp = request('GET', '/api/export')
assert exp['schema'] == 'p44-state-v1'
assert len(exp['oracle_snapshots']) == 2 and len(exp['engine_snapshots']) == 2
imp = request('POST', '/api/import', exp)
assert imp['imported'] is True and imp['oracle_snapshots'] == 2 and imp['engine_snapshots'] == 2
assert request('GET', '/api/oracle')['count'] == 4
assert request('GET', '/api/engine')['count'] == 4

html = request('GET', '/')
assert 'P44' in html and 'Mage/XMage' in html and 'id="oracle-form"' in html and 'label for="oracle-json"' in html
assert 'class="skip-link"' in html and 'id="main-content"' in html
assert 'id="oracle-status"' in html and 'id="engine-status"' in html and 'id="compare-status"' in html
assert 'id="provenance-list"' in html and 'id="comparison-list"' in html and 'id="compare-result"' in html
js = request('GET', '/static/app.js')
assert '/api/compare' in js and 'aria-live' in html
assert 'renderComparison' in js and 'caseTable' in js and '/api/${kind}/${snapshot.id}' in js
css = request('GET', '/static/style.css')
assert 'font-family' in css
assert '(max-width: 720px)' in css and 'outline' in css
assert '.skip-link' in css and '.table-wrap' in css and 'overflow-x: auto' in css
shared = request('GET', '/assets/README.txt')
assert isinstance(shared, str) and len(shared) > 0
for path in ['/nope', '/api/nope']:
    err = request('GET', path, expect=404)
    assert err['error'] == 'not_found' and err['code'] == 404
err = request('GET', '/static/missing.js', expect=404)
assert err['error'] == 'not_found'

final = request('GET', '/healthz')
assert final['status'] == 'ok' and final['oracle_snapshots'] == 4 and final['engine_snapshots'] == 4
assert final['comparisons'] == 3
print('HTTP + UI smoke assertions: PASS')
PY

if [ -n "$SERVER_PID" ]; then
  kill "$SERVER_PID" 2>/dev/null || true
  wait "$SERVER_PID" 2>/dev/null || true
  SERVER_PID=""
fi

echo "mutation battery:"
bash scripts/mutate-p44-mage-xmage.sh

echo "PASS"
