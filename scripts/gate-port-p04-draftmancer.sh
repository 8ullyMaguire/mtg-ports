#!/usr/bin/env bash
# P04 Draftmancer gate: parity CSV contract, tests, release build, actual-binary
# CLI/HTTP/WS smoke walk, and mutation battery.
set -euo pipefail
cd "$(dirname "$0")/.."
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"

ROOT="$PWD"
CRATE="crates/port-p04-draftmancer"

echo "== parity contract: $CRATE =="
python3 - <<'PY'
import csv, re, pathlib
root = pathlib.Path(".")
csv_path = root / "parity/P04-draftmancer.csv"
rows = list(csv.DictReader(csv_path.open(newline="", encoding="utf-8")))
cols = ["id", "upstream", "surface", "behavior", "test", "status", "evidence"]
assert list(rows[0].keys()) == cols, f"columns mismatch: {list(rows[0].keys())}"
assert len(rows) == 33, f"expected 33 P04 rows, got {len(rows)}"
ids = [r["id"] for r in rows]
assert ids == [str(i) for i in range(1, 34)], f"row ids not 1..33: {ids}"
tests_src = (root / "crates/port-p04-draftmancer/src/tests.rs").read_text(encoding="utf-8")
for r in rows:
    for c in cols:
        assert r[c].strip(), f"empty cell {c} in row {r['id']}"
    assert r["status"] in {"pass", "blocked", "out-of-scope"}, f"bad status in row {r['id']}: {r['status']}"
    if r["status"] == "pass":
        for tok in [t.strip() for t in r["test"].split(",")]:
            assert tok, f"empty test token in row {r['id']}"
            if tok.startswith("p04_"):
                assert re.search(r"\bfn\s+" + re.escape(tok) + r"\b", tests_src), f"missing test fn {tok} in tests.rs"
            else:
                assert tok.startswith("smoke:"), f"pass row {r['id']} test token must be p04_* or smoke:*: {tok}"
assert not any("todo" in r["status"].lower() for r in rows)
print(f"parity: {len(rows)} rows, columns OK, statuses OK, all referenced tests present")
PY

echo "== cargo test -p port-p04-draftmancer =="
cargo test -p port-p04-draftmancer --quiet

echo "== cargo build --release -p port-p04-draftmancer =="
cargo build --release -p port-p04-draftmancer --quiet
BIN="$CARGO_TARGET_DIR/release/port-p04-draftmancer"
test -x "$BIN"

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/p04-gate.XXXXXX")"
SERVER_PID=""
cleanup() {
  if [ -n "$SERVER_PID" ]; then
    kill "$SERVER_PID" 2>/dev/null || true
    wait "$SERVER_PID" 2>/dev/null || true
  fi
  rm -rf "$SMOKE_DIR"
}
trap cleanup EXIT

echo "== CLI smoke (actual release binary) =="
"$BIN" --version | grep -q "port-p04-draftmancer"
"$BIN" --version | grep -q "0.1.0"
"$BIN" --help | grep -q -- "--data-dir"
"$BIN" --help | grep -q -- "--headless"
"$BIN" --help | grep -q "serve"

SMOKE_BIN="$BIN" SMOKE_CLI_DATA="$SMOKE_DIR/cli" SMOKE_FIXTURE="$ROOT/$CRATE/fixtures/draftmancer-log-v2.1.json" python3 - <<'PY'
import json, os, subprocess, sys, pathlib
BIN = os.environ["SMOKE_BIN"]
DATA = os.environ["SMOKE_CLI_DATA"]
FIXTURE = pathlib.Path(os.environ["SMOKE_FIXTURE"])

def run(*args, expect=0):
    p = subprocess.run([BIN, "--data-dir", DATA, *args], capture_output=True, text=True)
    assert p.returncode == expect, f"{args} rc={p.returncode}\nstdout={p.stdout}\nstderr={p.stderr}"
    try:
        return json.loads(p.stdout) if p.stdout.strip() else {}
    except json.JSONDecodeError as e:
        raise AssertionError(f"non-JSON output for {args}: {p.stdout!r}") from e

prov = run("provenance")
assert prov["port"] == "p04-draftmancer"
assert prov["no_node_runtime"] is True and prov["no_external_bot_services"] is True and prov["no_network_calls"] is True
assert len(prov["provenance"]) == 7
assert all(len(x["sha256"]) == 64 and x["bytes"] > 0 for x in prov["provenance"])
assert prov["counts"]["cards"] == 32

cards = run("cards")
assert cards["total_cards"] == 32
assert len(cards["data"]) == 32

room = run("room-create", "CLI Smoke", "--owner", "alice", "--id", "cliroom", "--bots", "1",
           "--boosters-per-player", "1", "--cards-per-booster", "4", "--max-timer", "60",
           "--tournament-timer", "--allow-spectators", "--review-timer", "15")
assert room["id"] == "cliroom" and room["owner"] == "alice"
assert room["options"]["bots"] == 1 and room["options"]["maxTimer"] == 60
assert room["options"]["tournamentTimer"] is True and room["options"]["reviewTimer"] == 15

run("join", "cliroom", "bob")
run("join", "cliroom", "carol", "--role", "spectator")
info = run("room-info", "cliroom", "--viewer", "alice")
assert len(info["seats"]) == 3, info["seats"]
assert len(info["spectators"]) == 1
run("set-bots", "cliroom", "alice", "2")
info = run("room-info", "cliroom", "--viewer", "alice")
assert len(info["seats"]) == 4

opts = run("set-options", "cliroom", "alice", "--json", '{"hidePicks": true, "personalLogs": false}')
assert opts["options"]["hidePicks"] is True and opts["options"]["personalLogs"] is False
run("ready", "cliroom", "bob", "Ready")
rc = run("ready-check", "cliroom", "alice")
assert rc["ready_states"]["bob"] == "Ready" and rc["all_ready"] is False

started = run("start", "cliroom", "alice", "--mode", "booster", "--boosters", "1", "--seed", "7")
assert started["drafting"] is True and started["draftState"]["mode"] == "booster"
assert started["timers"]["tournamentTimer"] is True
sug = run("suggest", "cliroom", "alice")
assert sug["botSource"] == "local_simple_bot" and sug["externalServices"] is False
assert len(sug["scores"]) == len(sug["cards"])
picked = run("pick", "cliroom", "alice", "--index", "0")
assert picked["draftState"]["players"]["alice"]["poolCount"] >= 1

log = run("log", "cliroom", "--user", "alice", "--format", "draftmancer")
log_obj = json.loads(log["content"])
assert log_obj["version"] == "2.1" and log_obj["sessionID"] == "cliroom"
stats = run("stats", "cliroom")
assert stats["userCount"] == 4 and stats["totalPicks"] >= 1

# import the embedded Draftmancer log v2.1 fixture, then re-export it byte-exactly
imp = run("log-import", str(FIXTURE))
assert imp["sessionID"] == "fixture-session"
exported = run("log", "fixture-session", "--user", "alice", "--format", "draftmancer")
expected = FIXTURE.read_text(encoding="utf-8").rstrip("\n")
assert exported["content"] == expected, "CLI log-import/export roundtrip was not byte-exact"

# deck export through the CLI
run("set-decklist", "cliroom", "alice", "--main", "m21-01,m21-01,m21-09", "--side", "dom-11", "--lands", "W:2")
mtga = run("deck-export", "cliroom", "alice", "--format", "mtga", "--sideboard-basics", "1")
assert "2 Alpine Watchdog (M21) 1" in mtga["content"] and "Sideboard" in mtga["content"]
mtgo = run("deck-export", "cliroom", "alice", "--format", "mtgo")
assert "<Card CatID=\"100001\" Quantity=\"2\"" in mtgo["content"]

# deterministic seating / takeover / pause-resume CLI surface
run("pause", "cliroom", "alice")
run("resume", "cliroom", "alice")
run("events", "cliroom")
print("cli smoke: ok (provenance, cards, room flow, options, ready, start, suggest, pick, log/import byte-exact, stats, deck exports, pause/resume)")
PY

echo "== HTTP + WebSocket smoke (actual release binary) =="
PORT="$(python3 - <<'PY'
import socket
s = socket.socket()
s.bind(("127.0.0.1", 0))
print(s.getsockname()[1])
s.close()
PY
)"
"$BIN" --data-dir "$SMOKE_DIR/http" serve --addr "127.0.0.1:$PORT" >"$SMOKE_DIR/server.log" 2>&1 &
SERVER_PID=$!
READY=0
for _ in $(seq 1 80); do
  if curl -fsS "http://127.0.0.1:$PORT/healthz" >/dev/null 2>&1; then
    READY=1
    break
  fi
  sleep 0.15
done
if [ "$READY" -ne 1 ]; then
  echo "server failed to start; log:" >&2
  cat "$SMOKE_DIR/server.log" >&2
  exit 1
fi

SMOKE_PORT="$PORT" python3 - <<'PY'
import base64, json, os, socket, struct, urllib.error, urllib.request

PORT = int(os.environ["SMOKE_PORT"])
BASE = f"http://127.0.0.1:{PORT}"

def req(method, path, body=None, expect=200):
    data = json.dumps(body).encode() if body is not None else None
    r = urllib.request.Request(BASE + path, data=data, method=method,
                               headers={"Content-Type": "application/json"})
    try:
        resp = urllib.request.urlopen(r, timeout=5)
        code = resp.status
        raw = resp.read().decode()
    except urllib.error.HTTPError as e:
        code = e.code
        raw = e.read().decode()
    assert code == expect, f"{method} {path} -> {code}, expected {expect}: {raw}"
    try:
        return code, json.loads(raw)
    except json.JSONDecodeError:
        return code, raw

_, health = req("GET", "/healthz")
assert health["status"] == "ok" and health["port"] == "p04-draftmancer"
assert health["version"] == "0.1.0" and health["runtime"] == "rust-single-binary"
assert health["storage"] == "sqlite" and health["fixtures"] == "embedded"
assert health["ui"] is True and health["websocket"] is True
assert health["external_bot_services"] is False and health["network_calls"] is False and health["node_runtime"] is False
assert health["draft_log_version"] == "2.1"
assert "solomon" in health["draft_formats"] and "jumpstart" in health["draft_formats"]
assert health["counts"]["cards"] == 32

code, body = req("GET", "/healthCheck")
assert code == 200 and body == "ok"

code, ui = req("GET", "/")
assert code == 200 and "Draftmancer port (P04)" in ui and "no Node runtime" in ui and "WS /ws" in ui
assert "--accent" in ui and "@media (max-width: 720px)" in ui and "viewport" in ui
# clean-room interactive draft client (observed original workflow): landmarks, labels,
# pack pick grid, suggestions, deck export, settings/log dialogs and WS live updates
for needle in [
    'role="banner"', '<main id="main"', 'Welcome to Draftmancer.com!', 'Your Pack',
    'Pick a card', 'Additional Session Settings', 'Game Logs', 'Bot Suggestions',
    'Deck (0 + 0)', 'Sideboard (0)', 'data-mode="booster"', 'data-mode="jumpstart"',
    'for="user-name"', 'for="session-id"', 'for="opt-hidepicks"', 'aria-live',
    'dblclick', '/api/rooms', '/pick', '/suggest', '/options', '/api/logs', '/ws?room=',
]:
    assert needle in ui, f"UI missing interactive client needle: {needle}"
assert "cards.scryfall.io" not in ui and "<script src" not in ui and "fonts.googleapis" not in ui
code, asset = req("GET", "/README.txt")
assert code == 200
code, nf = req("GET", "/api/does-not-exist", expect=404)
assert nf["code"] == "not_found"

# room flow over HTTP
_, room = req("POST", "/api/rooms", {
    "id": "http1", "name": "HTTP Smoke", "owner": "alice",
    "allowSpectators": True, "boostersPerPlayer": 1, "cardsPerBooster": 4,
    "maxTimer": 0, "hidePicks": True, "personalLogs": False,
    "draftLogRecipients": "owner"
})
assert room["id"] == "http1" and room["owner"] == "alice"
req("POST", "/api/rooms/http1/join", {"user": "bob"})
req("POST", "/api/rooms/http1/join", {"user": "carol", "role": "spectator"})
req("POST", "/api/rooms/http1/ready", {"user": "bob", "state": "Ready"})
_, rc = req("POST", "/api/rooms/http1/ready-check", {"actor": "alice"})
assert rc["ready_states"]["bob"] == "Ready"
_, started = req("POST", "/api/rooms/http1/start", {"actor": "alice", "mode": "booster", "seed": 7, "boosters": 1, "cardsPerBooster": 4})
assert started["drafting"] is True and started["draftState"]["mode"] == "booster"
_, sug = req("GET", "/api/rooms/http1/suggest?user=alice")
assert sug["botSource"] == "local_simple_bot" and sug["externalServices"] is False
_, picked = req("POST", "/api/rooms/http1/pick", {"user": "alice", "index": 0})
assert picked["draftState"]["players"]["alice"]["poolCount"] == 1

# spectator view is live but redacted
_, spec = req("GET", "/api/rooms/http1?viewer=carol")
st = spec["draftState"]
assert st["spectator"] is True and st["viewerRole"] == "spectator"
assert st["players"]["alice"]["pool"] == [] and st["players"]["alice"]["picks"] == []
assert st["players"]["alice"]["pack"] is None and st["extra"] == {"redacted": True}
code, err = req("POST", "/api/rooms/http1/pick", {"user": "carol", "index": 0}, expect=403)
assert err["code"] == "forbidden"

_, log = req("GET", "/api/rooms/http1/log?user=alice&format=draftmancer")
log_obj = json.loads(log["content"])
assert log_obj["version"] == "2.1" and log_obj["sessionID"] == "http1"
_, csvlog = req("GET", "/api/rooms/http1/log?format=csv")
assert csvlog["content"].startswith("user_id,user_name,is_bot,replaced,pack_num,pick_num,card_id,card_name,auto\n")
_, stats = req("GET", "/api/rooms/http1/stats")
assert stats["totalPicks"] >= 1 and stats["userCount"] == 2
# WebSocket smoke: RFC6455 handshake, hello, ping/pong, live event, named unsupported action
def recv_exact(s, n):
    buf = b""
    while len(buf) < n:
        chunk = s.recv(n - len(buf))
        if not chunk:
            raise RuntimeError("socket closed")
        buf += chunk
    return buf

def read_frame(s):
    b1, b2 = recv_exact(s, 2)
    opcode = b1 & 0x0F
    ln = b2 & 0x7F
    if ln == 126:
        ln = struct.unpack(">H", recv_exact(s, 2))[0]
    elif ln == 127:
        ln = struct.unpack(">Q", recv_exact(s, 8))[0]
    masked = bool(b2 & 0x80)
    mask = recv_exact(s, 4) if masked else b""
    payload = recv_exact(s, ln) if ln else b""
    if masked:
        payload = bytes(payload[i] ^ mask[i % 4] for i in range(len(payload)))
    return opcode, payload

def send_text(s, text):
    data = text.encode()
    mask = os.urandom(4)
    header = bytearray([0x81])
    ln = len(data)
    if ln < 126:
        header.append(0x80 | ln)
    elif ln < 65536:
        header.append(0x80 | 126)
        header += struct.pack(">H", ln)
    else:
        header.append(0x80 | 127)
        header += struct.pack(">Q", ln)
    header += mask
    s.sendall(bytes(header) + bytes(b ^ mask[i % 4] for i, b in enumerate(data)))

def read_json(s):
    while True:
        op, payload = read_frame(s)
        if op == 1:
            return json.loads(payload.decode())

ws = socket.create_connection(("127.0.0.1", PORT), timeout=5)
key = base64.b64encode(os.urandom(16)).decode()
ws.sendall((f"GET /ws?room=http1&user=carol HTTP/1.1\r\n"
            f"Host: 127.0.0.1:{PORT}\r\n"
            "Upgrade: websocket\r\nConnection: Upgrade\r\n"
            f"Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n").encode())
header = b""
while b"\r\n\r\n" not in header:
    byte = ws.recv(1)
    if not byte:
        raise RuntimeError("ws handshake closed")
    header += byte
assert header.startswith(b"HTTP/1.1 101"), header
hello = read_json(ws)
assert hello["type"] == "hello" and hello["protocol"] == "p04-websocket-v1"
assert hello["room"] == "http1" and hello["user"] == "carol" and hello["spectator"] is True
assert "out of scope" in hello["note"]

send_text(ws, json.dumps({"action": "ping"}))
pong = read_json(ws)
assert pong["type"] == "pong" and pong["room"] == "http1" and pong["user"] == "carol"

# trigger a live pick over HTTP and read the broadcast on the WS
req("POST", "/api/rooms/http1/pick", {"user": "bob", "index": 0})
event = read_json(ws)
assert event["type"] == "event" and event["event"] == "pick" and event["room"] == "http1"

send_text(ws, json.dumps({"action": "draftmancerSocketMagic"}))
err = read_json(ws)
assert err["type"] == "error" and err["code"] == "ws_action_unsupported"
assert "row 29" in err["message"]
ws.close()
print("http+ws smoke: ok (healthz, healthCheck, UI/assets, named 404, room/pick/redaction, log/csv/stats/suggest, WS handshake/hello/ping-pong/event/named-unsupported)")
PY

echo "== mutation battery =="
bash "$ROOT/scripts/mutate-p04-draftmancer.sh"

echo "P04 gate: PASS"