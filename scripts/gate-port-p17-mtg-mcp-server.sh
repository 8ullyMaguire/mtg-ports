#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
unset MTG_MCP_ENABLE_17LANDS MTG_MCP_ENABLE_EDHREC MTG_MCP_ENABLE_MOXFIELD MTG_MCP_ENABLE_SPICERACK \
      MTG_MCP_ENABLE_GOLDFISH MTG_MCP_ENABLE_BULK_DATA MTG_MCP_ENABLE_RULES MTG_MCP_DISABLE_CACHE \
      MTG_MCP_HTTP_PORT MTG_PORTS_DATA_DIR || true

python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P17-mtg-mcp-server.csv')
rows = list(csv.DictReader(p.open()))
required = ['id','upstream','surface','behavior','test','status','evidence']
if not rows:
    sys.exit('empty parity file')
if list(rows[0].keys()) != required:
    sys.exit(f'bad columns: {list(rows[0].keys())}')
allowed = {'pass','blocked','out-of-scope'}
for i, r in enumerate(rows, 1):
    for k in required:
        if not (r.get(k) or '').strip():
            sys.exit(f'empty {k} in {r.get("id")}')
    if r['status'] not in allowed:
        sys.exit(f'bad status in {r["id"]}: {r["status"]}')
    if r['id'] != f'P17-{i:02d}':
        sys.exit(f'expected P17-{i:02d}, got {r["id"]}')
    if r['status'] == 'blocked' and 'Missing input:' not in r['evidence']:
        sys.exit(f'blocked row {r["id"]} lacks exact missing input')
if len(rows) != 26:
    sys.exit(f'expected 26 parity rows (one per P17 inventory row), got {len(rows)}')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out={sum(r["status"]=="out-of-scope" for r in rows)}')
PY
echo "cards fixture sha256: $(sha256sum crates/port-p17-mtg-mcp-server/fixtures/cards.jsonl | awk '{print $1}')"
echo "notice sha256: $(sha256sum crates/port-p17-mtg-mcp-server/NOTICE.md | awk '{print $1}')"
cargo test -p port-p17-mtg-mcp-server --quiet
cargo build --release -p port-p17-mtg-mcp-server
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p17-mtg-mcp-server"
test -x "$BIN"
SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p17-smoke.XXXXXX")"
SERVER_PID=""
cleanup() {
  if [ -n "$SERVER_PID" ]; then kill "$SERVER_PID" 2>/dev/null || true; wait "$SERVER_PID" 2>/dev/null || true; fi
  rm -rf "$SMOKE_DIR"
}
trap cleanup EXIT

# --- CLI smoke on the actual release binary ---
"$BIN" --version | grep -q '^port-p17-mtg-mcp-server '
DATA="$SMOKE_DIR/data"
"$BIN" --headless --data-dir "$DATA" tools > "$SMOKE_DIR/tools.json"
"$BIN" --headless --data-dir "$DATA" tools --provider scryfall > "$SMOKE_DIR/tools_scryfall.json"
"$BIN" --headless --data-dir "$DATA" prompts > "$SMOKE_DIR/prompts.json"
"$BIN" --headless --data-dir "$DATA" resources > "$SMOKE_DIR/resources.json"
"$BIN" --headless --data-dir "$DATA" call ping --args '{}' > "$SMOKE_DIR/ping.json"
"$BIN" --headless --data-dir "$DATA" call scryfall_card_details --args '{"name":"The Darkhold"}' > "$SMOKE_DIR/details.json"
"$BIN" --headless --data-dir "$DATA" call bulk_format_legality --args '{"cards":["Abrupt Decay","Not A Real Card"],"format":"modern"}' > "$SMOKE_DIR/legality.json"
"$BIN" --headless --data-dir "$DATA" call rules_lookup --args '{"query":"702.19"}' > "$SMOKE_DIR/rules.json"
"$BIN" --headless --data-dir "$DATA" call spellbook_estimate_bracket --args '{"commanders":["Doctor Doom, King of Latveria"],"decklist":["Whir of Invention","Pteramander","Mesa Enchantress","Abrupt Decay"]}' > "$SMOKE_DIR/bracket.json"
"$BIN" --headless --data-dir "$DATA" call deck_validate --args '{"format":"modern","decklist":["4 Pteramander","4 Whir of Invention","4 Abrupt Decay","4 Mesa Enchantress","4 Swarmyard","40 Mountain"]}' > "$SMOKE_DIR/validate.json"
"$BIN" --headless --data-dir "$DATA" call draft_card_ratings --args '{"set_code":"demo","limit":3}' > "$SMOKE_DIR/draft.json"
"$BIN" --headless --data-dir "$DATA" call suggest_cuts --args '{"commander_name":"Doctor Doom, King of Latveria","decklist":["Whir of Invention","Pteramander","Abrupt Decay","Mesa Enchantress"],"num_cuts":2}' > "$SMOKE_DIR/cuts.json"
"$BIN" --headless --data-dir "$DATA" call goldfish_deck_price --args '{"format":"modern","archetype":"Doom Control"}' > "$SMOKE_DIR/price.json"
"$BIN" --headless --data-dir "$DATA" call rules_interaction --args '{"mechanic_a":"deathtouch","mechanic_b":"trample"}' > "$SMOKE_DIR/interaction.json"
"$BIN" --headless --data-dir "$DATA" prompt rules_question --args '{"question":"How does trample interact with deathtouch?"}' > "$SMOKE_DIR/prompt.json"
"$BIN" --headless --data-dir "$DATA" resource 'mtg://scryfall/card/The%20Darkhold' > "$SMOKE_DIR/resource_card.json"
"$BIN" --headless --data-dir "$DATA" resource 'mtg://rules/702.19' > "$SMOKE_DIR/resource_rule.json"
"$BIN" --headless --data-dir "$DATA" health > "$SMOKE_DIR/health.json"
"$BIN" --headless --data-dir "$DATA" config > "$SMOKE_DIR/config.json"
"$BIN" --headless --data-dir "$DATA" provenance > "$SMOKE_DIR/provenance.json"
"$BIN" --headless --data-dir "$DATA" stats > "$SMOKE_DIR/stats.json"
"$BIN" --headless --data-dir "$DATA" export "$SMOKE_DIR/export.json" > "$SMOKE_DIR/export_out.json"
test -s "$SMOKE_DIR/export.json"
test -s "$DATA/provenance.jsonl"
FIX_SHA="$(sha256sum crates/port-p17-mtg-mcp-server/fixtures/cards.jsonl | awk '{print $1}')"
grep -q "$FIX_SHA" "$DATA/provenance.jsonl"
grep -q 'embedded:fixtures/cards.jsonl' "$DATA/provenance.jsonl"
python3 - "$SMOKE_DIR" "$ROOT" <<'PY'
import hashlib, json, sys
from pathlib import Path
smoke, root = Path(sys.argv[1]), Path(sys.argv[2])
def load(name):
    return json.loads((smoke / name).read_text())
tools = load("tools.json")["tools"]
assert len(tools) == 69 and len({t["name"] for t in tools}) == 69
assert load("tools_scryfall.json")["tools"] and all(t["_meta"]["provider"] == "scryfall" for t in load("tools_scryfall.json")["tools"])
assert len(load("tools_scryfall.json")["tools"]) == 6
assert len(load("prompts.json")["prompts"]) == 19
res = load("resources.json")
assert len(res["resources"]) == 2 and len(res["resourceTemplates"]) == 19
assert [r["uri"] for r in res["resources"]] == ["mtg://rules/keywords", "mtg://rules/sections"]
assert all(r["mimeType"] == "text/plain" for r in res["resources"])
tpls = sorted(t["uriTemplate"] for t in res["resourceTemplates"])
assert tpls == sorted([
    "mtg://scryfall/set/{code}", "mtg://scryfall/card/{name}", "mtg://scryfall/card/{name}/rulings",
    "mtg://spellbook/combo/{combo_id}", "mtg://draft/draft/{set_code}/ratings",
    "mtg://edhrec/commander/{name}/staples", "mtg://moxfield/moxfield/{deck_id}",
    "mtg://bulk/format/{format}/legal-cards", "mtg://bulk/format/{format}/banned",
    "mtg://bulk/card/{name}/formats", "mtg://bulk/card/{name}/similar", "mtg://bulk/card-data/{name}",
    "mtg://spicerack/tournament/{event_format}/recent", "mtg://goldfish/metagame/{format}",
    "mtg://rules/{number}", "mtg://rules/glossary/{term}", "mtg://theme/{theme}",
    "mtg://tribe/{tribe}/staples", "mtg://draft/{set_code}/signals",
])
assert all(t["mimeType"] == "text/plain" for t in res["resourceTemplates"])
ping = load("ping.json")
assert not ping["is_error"] and ping["structured"]["result"] == "pong" and ping["text"].startswith("pong")
det = load("details.json")
assert det["structured"]["name"] == "The Darkhold" and det["structured"]["prices"]["usd"] == "99.99"
assert det["structured"]["_provenance"]["provider"] == "scryfall" and det["structured"]["_provenance"]["network"] is False
assert "Data Sources:" in det["text"]
leg = load("legality.json")["structured"]
assert leg["total_cards"] == 2 and leg["results"][0]["legal"] is True and leg["results"][1]["legality"] == "not_found"
rules_cli = load("rules.json")["structured"]
assert rules_cli["query"] == "702.19" and rules_cli["rule"]["number"] == "702.19" and rules_cli["section"] is None
assert load("bracket.json")["structured"]["bracket"] == 4
val = load("validate.json")["structured"]
assert val["valid"] is True and val["main_count"] == 60
draft = load("draft.json")["structured"]
assert draft["total_cards"] == 8 and len(draft["data"]) == 3
cuts = load("cuts.json")["structured"]
assert len(cuts["cuts"]) == 2 and "whir of invention" in cuts["protected_combo_pieces"]
assert not any(c["name"] == "Whir of Invention" for c in cuts["cuts"])
assert load("price.json")["structured"]["estimated_total_usd"] > 0
assert "1 damage" in load("interaction.json")["structured"]["interaction_notes"][0]
assert "How does trample interact" in load("prompt.json")["messages"][0]["content"]["text"]
assert load("resource_card.json")["resource"]["name"] == "The Darkhold"
assert load("resource_rule.json")["resource"]["number"] == "702.19"
h = load("health.json")
assert h["status"] == "ok" and h["port"] == "p17-mtg-mcp-server" and h["runtime"] == "rust-single-binary"
assert h["tools"] == 69 and h["prompts"] == 19 and h["resources"] == 21 and h["network"] is False and h["ui_assets"] >= 1
cards_sha = hashlib.sha256((root / "crates/port-p17-mtg-mcp-server/fixtures/cards.jsonl").read_bytes()).hexdigest()
assert h["fixture_sha256"] == cards_sha
cfg = load("config.json")
assert cfg["feature_flags"]["MTG_MCP_ENABLE_17LANDS"] is True and cfg["tool_count"] == 69
prov = load("provenance.json")
assert len(prov["fixtures"]) == 10 and prov["imports"] and prov["cards_fixture_sha256"] == cards_sha
notice_sha = hashlib.sha256((root / "crates/port-p17-mtg-mcp-server/NOTICE.md").read_bytes()).hexdigest()
assert prov["notice_sha256"] == notice_sha and "clean-room" in prov["attribution"].lower()
stats = load("stats.json")
assert stats["counts"]["cards"] == 11 and stats["tools"] == 69 and stats["prompts"] == 19 and stats["resources"] == 21
assert load("export_out.json")["exported"] == 11
print("CLI smoke: p17 release binary 21 headless commands + export + provenance PASS")

# --import a user-supplied permitted card into a fresh data dir (driven by bash below)
PY
DATA2="$SMOKE_DIR/data2"
python3 - "$SMOKE_DIR/import.json" <<'PY'
import json, sys
card = {
  "id": "gate-probe-1", "name": "Gate Probe Card", "set": "tst", "collector_number": "1",
  "mana_cost": "{1}", "type_line": "Artifact", "oracle_text": "Imported local probe card.",
  "rarity": "common", "prices": {"usd": "1.25"}, "legalities": {"modern": "legal"},
  "color_identity": [], "colors": [], "keywords": []
}
open(sys.argv[1], "w").write(json.dumps({"cards": [card]}))
PY
"$BIN" --headless --data-dir "$DATA2" --import "$SMOKE_DIR/import.json" call bulk_card_lookup --args '{"name":"Gate Probe Card"}' > "$SMOKE_DIR/imported.json" 2> "$SMOKE_DIR/import.log"
python3 - "$SMOKE_DIR" <<'PY'
import hashlib, json, sys
from pathlib import Path
smoke = Path(sys.argv[1])
d = json.loads((smoke / "imported.json").read_text())
assert d["structured"]["name"] == "Gate Probe Card" and d["structured"]["prices"]["usd"] == "1.25"
prov = (smoke / "data2" / "provenance.jsonl").read_text()
sha = hashlib.sha256((smoke / "import.json").read_bytes()).hexdigest()
assert "file:" in prov and sha in prov, prov
print("--import smoke: user-supplied permitted card lookup + provenance PASS")
PY

# --- stdio MCP JSON-RPC smoke on the actual release binary ---
python3 - "$BIN" "$DATA" <<'PY'
import json, os, subprocess, sys
binp, data = sys.argv[1], sys.argv[2]
env = {k: v for k, v in os.environ.items() if not k.startswith("MTG_MCP_")}
reqs = [
  {"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"gate","version":"1"}}},
  {"jsonrpc":"2.0","method":"notifications/initialized"},
  {"jsonrpc":"2.0","id":2,"method":"tools/list"},
  {"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"ping","arguments":{}}},
  {"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"scryfall_card_details","arguments":{"name":"The Darkhold"}}},
  {"jsonrpc":"2.0","id":5,"method":"prompts/list"},
  {"jsonrpc":"2.0","id":6,"method":"prompts/get","params":{"name":"rules_question","arguments":{"question":"How does trample work?"}}},
  {"jsonrpc":"2.0","id":7,"method":"resources/list"},
  {"jsonrpc":"2.0","id":8,"method":"resources/templates/list"},
  {"jsonrpc":"2.0","id":9,"method":"resources/read","params":{"uri":"mtg://rules/702.19"}},
  {"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"no_such_tool","arguments":{}}},
  {"jsonrpc":"2.0","id":11,"method":"bogus/method"},
]
proc = subprocess.Popen([binp, "--data-dir", data, "stdio"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env=env)
out, err = proc.communicate("\n".join(json.dumps(r) for r in reqs) + "\n", timeout=30)
assert proc.returncode == 0, (proc.returncode, err)
responses = [json.loads(l) for l in out.splitlines() if l.strip()]
assert len(responses) == 11, f"expected 11 responses (notification produces none), got {len(responses)}: {out[:300]}"
by_id = {r["id"]: r for r in responses}
assert by_id[1]["result"]["serverInfo"]["name"] == "port-p17-mtg-mcp-server"
assert by_id[1]["result"]["capabilities"]["tools"]["listChanged"] is True
assert by_id[1]["result"]["capabilities"]["prompts"]["listChanged"] is True
assert by_id[1]["result"]["capabilities"]["resources"]["listChanged"] is True
assert len(by_id[2]["result"]["tools"]) == 69
assert by_id[3]["result"]["isError"] is False and by_id[3]["result"]["content"][0]["text"].startswith("pong")
assert by_id[4]["result"]["structuredContent"]["name"] == "The Darkhold"
assert len(by_id[5]["result"]["prompts"]) == 19
assert "How does trample work?" in by_id[6]["result"]["messages"][0]["content"]["text"]
assert len(by_id[7]["result"]["resources"]) == 2
assert len(by_id[8]["result"]["resourceTemplates"]) == 19
inner = json.loads(by_id[9]["result"]["contents"][0]["text"])
assert inner["number"] == "702.19"
assert by_id[10]["result"]["isError"] is True and by_id[10]["result"]["content"][0]["text"] == "Unknown tool: 'no_such_tool'"
assert by_id[11]["error"]["code"] == -32602 and by_id[11]["error"]["message"] == "Invalid request parameters" and by_id[11]["error"]["data"] == ""
# Provider feature flag over stdio: 17Lands disabled -> JSON-RPC -32001 error.
env2 = dict(env); env2["MTG_MCP_ENABLE_17LANDS"] = "false"
proc2 = subprocess.Popen([binp, "--data-dir", data, "stdio"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env=env2)
out2, err2 = proc2.communicate(json.dumps({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"draft_card_ratings","arguments":{"set_code":"demo"}}}) + "\n", timeout=30)
assert proc2.returncode == 0, (proc2.returncode, err2)
r2 = json.loads(out2.strip().splitlines()[0])
assert r2["error"]["code"] == -32001 and "17Lands is disabled" in r2["error"]["message"], r2
print("stdio smoke: p17 release binary initialize/tools/prompts/resources/read/errors + disabled-provider flag PASS")
PY

# --- Release binary HTTP smoke ---
PORT="$(python3 - <<'PY'
import socket
s=socket.socket(); s.bind(('127.0.0.1',0)); print(s.getsockname()[1]); s.close()
PY
)"
"$BIN" --data-dir "$DATA" serve --addr "127.0.0.1:$PORT" > "$SMOKE_DIR/server.log" 2>&1 &
SERVER_PID=$!
python3 - "$PORT" "$SMOKE_DIR" "$ROOT" <<'PY'
import hashlib, json, sys, time, urllib.request, urllib.error
port, smoke, root = sys.argv[1], sys.argv[2], sys.argv[3]
base = f"http://127.0.0.1:{port}"
for _ in range(100):
    try:
        urllib.request.urlopen(base + "/healthz", timeout=1).read(); break
    except Exception:
        time.sleep(0.1)
else:
    raise SystemExit("server did not start")

def req(path, code=200, method="GET", data=None, headers=None):
    r = urllib.request.Request(base + path, data=data, method=method, headers=headers or {})
    try:
        resp = urllib.request.urlopen(r, timeout=5)
        status, body, ctype = resp.status, resp.read(), resp.headers.get("Content-Type", "")
    except urllib.error.HTTPError as e:
        status, body, ctype = e.code, e.read(), e.headers.get("Content-Type", "")
    if status != code:
        raise SystemExit(f"{path}: HTTP {status} expected {code}: {body[:300]!r}")
    return body, ctype

def jget(path, code=200, headers=None):
    body, _ = req(path, code, headers=headers)
    return json.loads(body)

def rpc(method, params=None, id=1):
    payload = {"jsonrpc": "2.0", "method": method}
    if id is not None:
        payload["id"] = id
    if params is not None:
        payload["params"] = params
    body, _ = req("/mcp", method="POST", data=json.dumps(payload).encode(), headers={"Content-Type": "application/json", "Accept": "application/json"})
    return json.loads(body)

health = jget("/healthz")
assert health["status"] == "ok" and health["port"] == "p17-mtg-mcp-server" and health["runtime"] == "rust-single-binary", health
assert health["tools"] == 69 and health["prompts"] == 19 and health["resources"] == 21, health
assert health["cards"] == 11 and health["network"] is False and health["ui_assets"] >= 1
cards_sha = hashlib.sha256(open(f"{root}/crates/port-p17-mtg-mcp-server/fixtures/cards.jsonl", "rb").read()).hexdigest()
assert health["fixture_sha256"] == cards_sha
prov = jget("/provenance")
assert len(prov["fixtures"]) == 10 and prov["imports"] and prov["cards_fixture_sha256"] == cards_sha
notice_sha = hashlib.sha256(open(f"{root}/crates/port-p17-mtg-mcp-server/NOTICE.md", "rb").read()).hexdigest()
assert prov["notice_sha256"] == notice_sha and prov["licence"] == "GPL-3.0-only"
assert jget("/config")["feature_flags"]["MTG_MCP_ENABLE_EDHREC"] is True
assert jget("/stats")["counts"]["cards"] == 11
assert len(jget("/api/tools")["tools"]) == 69
assert len(jget("/api/prompts")["prompts"]) == 19
api_res = jget("/api/resources")
assert len(api_res["resources"]) == 2 and len(api_res["resourceTemplates"]) == 19

init = rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "gate", "version": "1"}})
assert init["result"]["serverInfo"]["name"] == "port-p17-mtg-mcp-server"
assert init["result"]["capabilities"]["resources"]["listChanged"] is True
assert init["result"]["capabilities"]["tools"]["listChanged"] is True
# notification -> 202 with empty body
nbody, _ = req("/mcp", code=202, method="POST", data=json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}).encode(), headers={"Content-Type": "application/json"})
assert nbody == b""
assert len(rpc("tools/list")["result"]["tools"]) == 69
ping = rpc("tools/call", {"name": "ping", "arguments": {}})
assert ping["result"]["isError"] is False and ping["result"]["content"][0]["text"].startswith("pong")
det = rpc("tools/call", {"name": "scryfall_card_details", "arguments": {"name": "The Darkhold"}})
assert det["result"]["structuredContent"]["name"] == "The Darkhold"
assert det["result"]["structuredContent"]["_provenance"]["network"] is False
cuts = rpc("tools/call", {"name": "suggest_cuts", "arguments": {"commander_name": "Doctor Doom, King of Latveria", "decklist": ["Whir of Invention", "Pteramander", "Abrupt Decay", "Mesa Enchantress"], "num_cuts": 2}})
assert cuts["result"]["isError"] is False and len(cuts["result"]["structuredContent"]["cuts"]) == 2
ev = rpc("tools/call", {"name": "sideboard_matrix", "arguments": {"format": "modern", "decklist": ["4 Abrupt Decay"], "sideboard": ["2 Pteramander"], "matchups": ["Doom Control", "Aggro"]}})
assert ev["result"]["isError"] is False and ev["result"]["structuredContent"]["rows"][0]["cells"]["Aggro"] in ("IN", "FLEX", "OUT")
bad = rpc("tools/call", {"name": "nope"})
assert bad["result"]["isError"] is True and bad["result"]["content"][0]["text"] == "Unknown tool: 'nope'"
rl = rpc("tools/call", {"name": "rules_lookup", "arguments": {"query": "702.19"}})
assert rl["result"]["isError"] is False and rl["result"]["structuredContent"]["rule"]["number"] == "702.19"
assert rl["result"]["structuredContent"]["query"] == "702.19"
lgl = rpc("tools/call", {"name": "bulk_format_legality", "arguments": {"cards": ["Abrupt Decay"], "format": "modern"}})
assert lgl["result"]["isError"] is False and lgl["result"]["structuredContent"]["results"][0]["legal"] is True
badm = rpc("bogus/method")
assert badm["error"]["code"] == -32602 and badm["error"]["message"] == "Invalid request parameters" and badm["error"]["data"] == ""
unknown_res = rpc("resources/read", {"uri": "mtg://rules/999.9"})
assert unknown_res["error"]["code"] == -32002
assert len(rpc("prompts/list")["result"]["prompts"]) == 19
pg = rpc("prompts/get", {"name": "draft_strategy", "arguments": {"set_code": "demo"}})
assert "demo" in pg["result"]["messages"][0]["content"]["text"]
assert len(rpc("resources/list")["result"]["resources"]) == 2
assert len(rpc("resources/templates/list")["result"]["resourceTemplates"]) == 19
rr = rpc("resources/read", {"uri": "mtg://bulk/card/Abrupt%20Decay/formats"})
assert rr["result"]["contents"][0]["mimeType"] == "text/plain"
inner = json.loads(rr["result"]["contents"][0]["text"])
assert inner["formats"]["modern"] == "legal"
rr2 = rpc("resources/read", {"uri": "mtg://scryfall/card/The%20Darkhold"})
assert json.loads(rr2["result"]["contents"][0]["text"])["name"] == "The Darkhold"
rr3 = rpc("resources/read", {"uri": "mtg://rules/keywords"})
assert len(json.loads(rr3["result"]["contents"][0]["text"])["keywords"]) == 6
batch = {"jsonrpc":"2.0","id":20,"method":"ping"}
b1, _ = req("/mcp", method="POST", data=json.dumps([batch, {"jsonrpc":"2.0","id":21,"method":"tools/list"}]).encode(), headers={"Content-Type": "application/json"})
arr = json.loads(b1)
assert isinstance(arr, list) and len(arr) == 2 and len(arr[1]["result"]["tools"]) == 69
ui, ctype = req("/")
ui_text = ui.decode()
assert "text/html" in ctype and "port-p17-mtg-mcp-server" in ui_text and "/mcp" in ui_text and 'aria-label="Tool name"' in ui_text and 'aria-label="Arguments JSON"' in ui_text and "name=\"viewport\"" in ui_text and "@media" in ui_text and "overflow-wrap" in ui_text
assert "19 resource templates" in ui_text and "2 static resources" in ui_text and "Resources and templates" in ui_text
assert "http://" not in ui_text and "https://" not in ui_text
nf = jget("/does-not-exist", 404)
assert nf["code"] == "not_found" and nf["status"] == 404
print("HTTP smoke: p17 release binary /healthz /provenance /config /stats /api/* /mcp JSON-RPC /errors UI PASS")
PY

bash "$ROOT/scripts/mutate-p17-mtg-mcp-server.sh"
echo "P17 gate: PASS"
