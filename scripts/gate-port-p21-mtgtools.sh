#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

echo "== parity matrix =="
python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P21-mtgtools.csv')
rows = list(csv.DictReader(p.open()))
required = ['id','upstream','surface','behavior','test','status','evidence']
if not rows:
    sys.exit('empty parity file')
if list(rows[0].keys()) != required:
    sys.exit(f'bad columns: {list(rows[0].keys())}')
allowed = {'pass','blocked','out-of-scope'}
for r in rows:
    for k in required:
        if not (r.get(k) or '').strip():
            sys.exit(f'empty {k} in {r.get("id")}')
    if r['status'] not in allowed:
        sys.exit(f'bad status in {r["id"]}: {r["status"]}')
    if r['status'] == 'pass' and ('todo' in r['test'].lower() or 'todo' in r['evidence'].lower()):
        sys.exit(f'todo marker in pass row {r["id"]}')
ids = [r['id'] for r in rows]
expected = [f'P21-{i:02d}' for i in range(1, 15)]
if ids != expected:
    sys.exit(f'expected 14 inventory rows P21-01..P21-14, got {ids}')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out={sum(r["status"]=="out-of-scope" for r in rows)}')
for r in rows:
    if r['status'] != 'pass':
        print(f'  {r["status"]}: {r["id"]} -> {r["evidence"][:140]}')
PY

echo "== fixture hashes =="
sha256sum crates/port-p21-mtgtools/fixtures/scryfall-snapshot.json \
          crates/port-p21-mtgtools/fixtures/deck-sample.txt \
          crates/port-p21-mtgtools/fixtures/images/*.png \
          crates/port-p21-mtgtools/fixtures/images/*.jpg \
          crates/port-p21-mtgtools/migrations/0001_init.sql
FIXTURE_JSON="crates/port-p21-mtgtools/fixtures/scryfall-snapshot.json"
FIXTURE_DECK="crates/port-p21-mtgtools/fixtures/deck-sample.txt"
FIXTURE_SHA="$(sha256sum "$FIXTURE_JSON" | awk '{print $1}')"
IMAGE_SHA="$(sha256sum crates/port-p21-mtgtools/fixtures/images/normal.jpg | awk '{print $1}')"

echo "== unit tests =="
cargo test -p port-p21-mtgtools --quiet

echo "== release build =="
cargo build --release -p port-p21-mtgtools
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p21-mtgtools"
test -x "$BIN"

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p21-smoke.XXXXXX")"
SERVER_PID=""
stop_server() {
  if [ -n "$SERVER_PID" ]; then
    kill "$SERVER_PID" 2>/dev/null || true
    wait "$SERVER_PID" 2>/dev/null || true
    SERVER_PID=""
  fi
}
cleanup() {
  stop_server
  rm -rf "$SMOKE_DIR"
}
trap cleanup EXIT

wait_health() {
  python3 - "$1" <<'PY'
import json, sys, time, urllib.request
port = sys.argv[1]
for _ in range(120):
    try:
        with urllib.request.urlopen(f"http://127.0.0.1:{port}/healthz", timeout=1) as r:
            if json.load(r).get("status") == "ok":
                sys.exit(0)
    except Exception:
        time.sleep(0.1)
sys.exit("server did not become healthy")
PY
}

free_port() {
  python3 - <<'PY'
import socket
s = socket.socket()
s.bind(("127.0.0.1", 0))
print(s.getsockname()[1])
s.close()
PY
}

echo "== CLI smoke (actual release binary) =="
"$BIN" --version | grep -q '^port-p21-mtgtools '
DATA="$SMOKE_DIR/data"
DATA2="$SMOKE_DIR/data2"

"$BIN" --headless --data-dir "$DATA" stats > "$SMOKE_DIR/stats0.json"
"$BIN" --headless --data-dir "$DATA" cards --where name=were --sort name > "$SMOKE_DIR/cards_were.json"
"$BIN" --headless --data-dir "$DATA" cards --where name=Werebear --where set=ody > "$SMOKE_DIR/cards_union.json"
"$BIN" --headless --data-dir "$DATA" cards --exactly name=Werebear --exactly set=ody > "$SMOKE_DIR/cards_exact.json"
"$BIN" --headless --data-dir "$DATA" cards --where name=Werebear --invert > "$SMOKE_DIR/cards_invert.json"
"$BIN" --headless --data-dir "$DATA" cards --exactly "name=Infectious Curse" > "$SMOKE_DIR/cards_faces0.json"
"$BIN" --headless --data-dir "$DATA" cards --exactly "name=Infectious Curse" --all-faces > "$SMOKE_DIR/cards_faces1.json"
"$BIN" --headless --data-dir "$DATA" cards --where name=Werebear --group color > "$SMOKE_DIR/cards_group.json"
"$BIN" --headless --data-dir "$DATA" cards --where colors=R --sort name > "$SMOKE_DIR/cards_red.json"
"$BIN" --headless --data-dir "$DATA" card fix-001 > "$SMOKE_DIR/card_one.json"
"$BIN" --headless --data-dir "$DATA" sets --where set_type=core --sort code > "$SMOKE_DIR/sets_core.json"
"$BIN" --headless --data-dir "$DATA" deck-parse "$FIXTURE_DECK" > "$SMOKE_DIR/deck_parse.json"
"$BIN" --headless --data-dir "$DATA" deck-export "$FIXTURE_DECK" --group-by type > "$SMOKE_DIR/deck_export_type.json"
"$BIN" --headless --data-dir "$DATA" deck-export "$FIXTURE_DECK" --group-by none --no-set-codes --out "$SMOKE_DIR/export.txt" > "$SMOKE_DIR/deck_export_out.json"
"$BIN" --headless --data-dir "$DATA" decks save sample "$FIXTURE_DECK" > "$SMOKE_DIR/decks_save.json"
"$BIN" --headless --data-dir "$DATA" decks list > "$SMOKE_DIR/decks_list.json"
"$BIN" --headless --data-dir "$DATA" decks show sample > "$SMOKE_DIR/decks_show.json"
"$BIN" --headless --data-dir "$DATA" random sample --num 3 --seed 42 > "$SMOKE_DIR/random_sample.json"
"$BIN" --headless --data-dir "$DATA" random card --seed 9 > "$SMOKE_DIR/random_card1.json"
"$BIN" --headless --data-dir "$DATA" random card --seed 9 > "$SMOKE_DIR/random_card2.json"
"$BIN" --headless --data-dir "$DATA" random pack --commons 2 --uncommons 1 --rares 2 --seed 42 > "$SMOKE_DIR/random_pack.json"
"$BIN" --headless --data-dir "$DATA" images download --type normal --out "$SMOKE_DIR/img" > "$SMOKE_DIR/images1.json"
"$BIN" --headless --data-dir "$DATA" images download --type normal --out "$SMOKE_DIR/img" --no-overwrite > "$SMOKE_DIR/images2.json"
"$BIN" --headless --data-dir "$DATA" proxies create --text '1 Lightning Bolt [m10]' --out "$SMOKE_DIR/prox" --scaling-factor 0.05 --margins 8,10 > "$SMOKE_DIR/proxies.json"

# Global import/export: backup round-trip into a fresh data dir.
"$BIN" --headless --data-dir "$DATA" --export "$SMOKE_DIR/backup.json" > "$SMOKE_DIR/export_global.json"
"$BIN" --headless --data-dir "$DATA2" --import "$SMOKE_DIR/backup.json" > "$SMOKE_DIR/import_global.json"
"$BIN" --headless --data-dir "$DATA2" stats > "$SMOKE_DIR/stats2.json"
"$BIN" --headless --data-dir "$DATA2" decks show sample > "$SMOKE_DIR/decks_show2.json"
"$BIN" --headless --data-dir "$DATA2" provenance > "$SMOKE_DIR/provenance2.json"

# Remote image URLs inside a snapshot are refused (no scraping/network).
cat > "$SMOKE_DIR/remote.json" <<'JSON'
{"schema":"port-p21-mtgtools.snapshot.v1","source":"scryfall","sets":[{"code":"rmt","name":"Remote Test Set","card_count":1}],"cards":[{"id":"r1","name":"Remote Card","set":"rmt","image_uris":{"large":"https://example.invalid/card.jpg"}}]}
JSON
"$BIN" --headless --data-dir "$DATA" update "$SMOKE_DIR/remote.json" > "$SMOKE_DIR/update_remote.json"
if "$BIN" --headless --data-dir "$DATA" images download --type large --out "$SMOKE_DIR/remote_img" > "$SMOKE_DIR/remote_out.json" 2> "$SMOKE_DIR/remote_err.txt"; then
  echo "remote image download unexpectedly succeeded" >&2
  exit 1
fi
grep -q 'network_disabled' "$SMOKE_DIR/remote_err.txt"
test ! -e "$SMOKE_DIR/remote_img/Remote Card.jpg"
"$BIN" --headless --data-dir "$DATA" update "$FIXTURE_JSON" > "$SMOKE_DIR/update_restore.json"
"$BIN" --headless --data-dir "$DATA" stats > "$SMOKE_DIR/stats_restored.json"

python3 - "$SMOKE_DIR" "$FIXTURE_SHA" "$IMAGE_SHA" "$FIXTURE_DECK" <<'PY'
import json, pathlib, sys, hashlib
smoke = pathlib.Path(sys.argv[1])
fsha, image_sha, deck_path = sys.argv[2], sys.argv[3], sys.argv[4]
def load(name):
    return json.loads((smoke / name).read_text())
def ids(cards):
    return [c["id"] for c in cards]

s = load("stats0.json")
assert s["object"] == "stats" and s["cards"] == 35 and s["sets"] == 9, s
assert s["lists"] == 0 and s["decks"] == 0 and s["routes"] == 28
assert s["network"] == "disabled" and s["image_types"] == 6 and s["fixture_sha256"] == fsha

w = load("cards_were.json")
assert w["total"] == 2 and ids(w["cards"]) == ["fix-009", "fix-010"], w
assert all(c["name"] == "Werebear" for c in w["cards"])
u = load("cards_union.json")
assert u["total"] == 5 and ids(u["cards"]) == ["fix-009", "fix-010", "fix-012", "fix-013", "fix-033"]
e = load("cards_exact.json")
assert e["total"] == 1 and ids(e["cards"]) == ["fix-009"]
inv = load("cards_invert.json")
assert inv["total"] == 33 and "fix-009" not in ids(inv["cards"])
assert load("cards_faces0.json")["total"] == 0
f1 = load("cards_faces1.json")
assert f1["total"] == 1 and ids(f1["cards"]) == ["fix-022"]
g = load("cards_group.json")
assert g["group_by"] == "color" and g["total"] == 2 and list(g["groups"].keys()) == ["G"]
assert len(g["groups"]["G"]) == 2
red = load("cards_red.json")
assert red["total"] == 6 and all("R" in (c.get("colors") or []) for c in red["cards"])
assert load("card_one.json")["card"]["name"] == "Lightning Bolt"

sets = load("sets_core.json")
assert sets["total"] == 3 and [x["code"] for x in sets["sets"]] == ["m10", "m19", "m21"]

p = load("deck_parse.json")
assert p["object"] == "deck_parse" and p["card_count"] == 14 and p["sideboard_count"] == 3
assert p["lines_parsed"] == 8 and p["lines_skipped"] == 0 and p["warnings"] == [] and p["unique_cards"] == 6
assert [c["id"] for c in p["sideboard"]] == ["fix-014", "fix-014", "fix-023"]

expected_type = """// Creatures (1)
1 Werebear [ody]

// Lands (2)
2 Forest [m21]

// Artifacts (1)
1 Sol Ring [c21]

// Instants (10)
4 Lightning Bolt [m10]
4 Shock [m21]
2 Opt [eld]

// Sideboard (3)
SB: 2 Counterspell [ema]
SB: 1 Forest [m21]

"""
de = load("deck_export_type.json")
assert de["object"] == "deck_export" and de["card_count"] == 14 and de["sideboard_count"] == 3
assert de["deck_str"] == expected_type, repr(de["deck_str"])

expected_none = """4 Lightning Bolt
4 Shock
2 Opt
1 Sol Ring
1 Werebear
2 Forest

SB: 2 Counterspell
SB: 1 Forest

"""
do = load("deck_export_out.json")
assert do["add_set_codes"] is False and do["out"].endswith("export.txt")
assert (smoke / "export.txt").read_text() == expected_none

ds = load("decks_save.json")
assert ds["saved"]["name"] == "sample" and ds["saved"]["card_count"] == 14 and ds["saved"]["sideboard_count"] == 3
assert ds["saved"]["unique_cards"] == 6 and ds["saved"]["replaced"] is False
dl = load("decks_list.json")
assert dl["total"] == 1 and dl["items"][0]["name"] == "sample" and dl["items"][0]["card_count"] == 14
dshow = load("decks_show.json")
assert dshow["name"] == "sample" and len(dshow["cards"]) == 14 and len(dshow["sideboard"]) == 3

rs = load("random_sample.json")
assert rs["count"] == 3 and len(rs["cards"]) == 3 and len({c["id"] for c in rs["cards"]}) == 3
assert load("random_card1.json")["card"]["id"] == load("random_card2.json")["card"]["id"]
rp = load("random_pack.json")
assert rp["counts"]["total"] == 5 and rp["counts"]["commons"] == 2 and rp["counts"]["uncommons"] == 1 and rp["counts"]["rares"] == 2
assert len(rp["cards"]) == 5 and len(rp["commons"]) == 2 and len(rp["uncommons"]) == 1 and len(rp["rares"]) == 2
assert all(c["rarity"] == "common" for c in rp["commons"])
assert all(c["rarity"] == "uncommon" for c in rp["uncommons"])
assert all(c["rarity"] in ("rare", "mythic") for c in rp["rares"])

im1 = load("images1.json")
assert im1["image_type"] == "normal" and im1["file_count"] == 35 and im1["missing"] == []
bolt = next(f for f in im1["files"] if f["file"] == "Lightning Bolt.jpg")
assert bolt["sha256"] == image_sha and pathlib.Path(bolt["path"]).exists()
assert bolt["bytes"] == pathlib.Path(bolt["path"]).stat().st_size
im2 = load("images2.json")
assert im2["file_count"] == 35
names2 = {f["file"] for f in im2["files"]}
assert "Lightning Bolt (1).jpg" in names2 and "Lightning Bolt.jpg" not in names2
assert (smoke / "img" / "Lightning Bolt.jpg").exists()

pr = load("proxies.json")
assert pr["object"] == "proxies" and pr["page_count"] == 1 and pr["cards"] == 1
page = pr["pages"][0]
assert page["file"] == "proxies1.png" and pathlib.Path(page["path"]).exists()
raw = pathlib.Path(page["path"]).read_bytes()
assert raw[:8] == b"\x89PNG\r\n\x1a\n" and int.from_bytes(raw[16:20], "big") == 2480 and int.from_bytes(raw[20:24], "big") == 3508
assert len(raw) == page["bytes"] and page["bytes"] > 1000000

eg = load("export_global.json")
assert eg["object"] == "export" and eg["cards"] == 35 and eg["sets"] == 9 and eg["saved_lists"] == 1
assert (smoke / "backup.json").exists()
ig = load("import_global.json")
assert ig["object"] == "snapshot_import" and ig["cards"] == 35 and ig["sets"] == 9 and ig["saved_lists_restored"] == 1
s2 = load("stats2.json")
assert s2["cards"] == 35 and s2["sets"] == 9 and s2["decks"] == 1
d2 = load("decks_show2.json")
assert d2["name"] == "sample" and len(d2["cards"]) == 14 and len(d2["sideboard"]) == 3
pv2 = load("provenance2.json")
sources2 = {r["source"] for r in pv2["records"]}
assert "embedded:fixtures/scryfall-snapshot.json" in sources2
assert "file:" + str(smoke / "backup.json") in sources2
assert "saved:deck:sample" in sources2
assert any(r["sha256"] == fsha for r in pv2["records"])
assert pv2["embedded_fixture_sha256"] == fsha and pv2["network"] == "disabled"
assert "clean-room" in pv2["attribution"].lower()

ur = load("update_remote.json")
assert ur["cards"] == 1 and ur["sets"] == 1
assert "network_disabled" in (smoke / "remote_err.txt").read_text()
sr = load("stats_restored.json")
assert sr["cards"] == 35 and sr["sets"] == 9
print("CLI smoke assertions: PASS")
PY

echo "== HTTP smoke (actual release binary) =="
PORT="$(free_port)"
"$BIN" --headless --data-dir "$DATA" serve --addr "127.0.0.1:$PORT" > "$SMOKE_DIR/server1.log" 2>&1 &
SERVER_PID=$!
wait_health "$PORT"

python3 - "$SMOKE_DIR" "$PORT" "$FIXTURE_SHA" "$IMAGE_SHA" "$FIXTURE_DECK" <<'PY'
import json, pathlib, sys, urllib.request, urllib.error, urllib.parse
smoke = pathlib.Path(sys.argv[1]); port = sys.argv[2]; fsha = sys.argv[3]; image_sha = sys.argv[4]; deck_path = sys.argv[5]
base = f"http://127.0.0.1:{port}"

def call(path, method="GET", body=None, raw=False, expect=None):
    data = None if body is None else json.dumps(body).encode()
    headers = {"Content-Type": "application/json"} if data is not None else {}
    req = urllib.request.Request(base + path, data=data, method=method, headers=headers)
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            payload = r.read(); status = r.status; ctype = r.headers.get("Content-Type", "")
    except urllib.error.HTTPError as e:
        payload = e.read(); status = e.code; ctype = e.headers.get("Content-Type", "")
    if expect is not None:
        assert status == expect, (path, status, payload[:300])
    if raw:
        return status, ctype, payload
    try:
        return status, json.loads(payload)
    except Exception:
        raise AssertionError(f"non-json response from {path}: {payload[:200]!r}")

st, h = call("/healthz", expect=200)
assert h["status"] == "ok" and h["port"] == "p21-mtgtools" and h["cards"] == 35 and h["sets"] == 9
assert h["decks"] == 1 and h["lists"] == 0 and h["routes"] == 28 and h["network"] == "disabled"
assert h["fixture_sha256"] == fsha

st, pv = call("/provenance", expect=200)
assert pv["object"] == "provenance" and pv["embedded_fixture_sha256"] == fsha
sources = {r["source"] for r in pv["records"]}
assert "embedded:fixtures/scryfall-snapshot.json" in sources and "saved:deck:sample" in sources
assert "clean-room" in pv["attribution"].lower() and pv["network"] == "disabled"

st, stt = call("/stats", expect=200)
assert stt["cards"] == 35 and stt["sets"] == 9 and stt["decks"] == 1 and stt["routes"] == 28
st, stt2 = call("/api/stats", expect=200)
assert stt2["cards"] == 35

st, w = call("/api/cards?name=were&sort=name", expect=200)
assert w["total"] == 2 and [c["id"] for c in w["cards"]] == ["fix-009", "fix-010"]
st, e = call("/api/cards?name=Werebear&set=ody&mode=exact", expect=200)
assert e["total"] == 1 and e["cards"][0]["id"] == "fix-009"
st, red = call("/api/cards?colors=R&mode=exact", expect=200)
assert red["total"] == 6
st, inv = call("/api/cards?name=Werebear&invert=true", expect=200)
assert inv["total"] == 33
st, faces0 = call("/api/cards?name=" + urllib.parse.quote("Infectious Curse") + "&mode=exact", expect=200)
assert faces0["total"] == 0
st, faces1 = call("/api/cards?name=" + urllib.parse.quote("Infectious Curse") + "&mode=exact&all_faces=true", expect=200)
assert faces1["total"] == 1 and faces1["cards"][0]["id"] == "fix-022"
st, grouped = call("/api/cards?group=type", expect=200)
assert grouped["group_by"] == "type" and grouped["total"] == 35 and "creatures" in grouped["groups"]
st, lim = call("/api/cards?limit=1", expect=200)
assert lim["total"] == 1 and len(lim["cards"]) == 1
for bad in ["/api/cards?mode=bogus", "/api/cards?sort=bogus", "/api/cards?invert=maybe", "/api/cards?limit=x"]:
    st, err = call(bad, expect=400)
    assert err["code"] == "bad_query", (bad, err)
st, one = call("/api/cards/fix-001", expect=200)
assert one["card"]["name"] == "Lightning Bolt"
st, missing = call("/api/cards/nope", expect=404)
assert missing["code"] == "not_found"

st, sc = call("/api/sets?set_type=core&mode=exact&sort=code", expect=200)
assert sc["total"] == 3 and [x["code"] for x in sc["sets"]] == ["m10", "m19", "m21"]
st, sc2 = call("/api/sets?type=core", expect=200)
assert sc2["total"] == 3
st, m21 = call("/api/sets/m21", expect=200)
assert m21["set"]["code"] == "m21" and len(m21["cards"]) >= 1 and m21["card_count"] == len(m21["cards"])
st, ns = call("/api/sets/nope", expect=404)
assert ns["code"] == "not_found"

st, decks = call("/api/decks", expect=200)
assert decks["total"] == 1 and decks["items"][0]["name"] == "sample" and decks["items"][0]["card_count"] == 14
st, sample = call("/api/decks/sample", expect=200)
assert len(sample["cards"]) == 14 and len(sample["sideboard"]) == 3
st, nd = call("/api/decks/missing", expect=404)
assert nd["code"] == "not_found"
st, created = call("/api/decks", "POST", {"name": "http-deck", "text": pathlib.Path(deck_path).read_text()}, expect=200)
assert created["name"] == "http-deck" and created["card_count"] == 14 and created["sideboard_count"] == 3
st, shown = call("/api/decks/http-deck", expect=200)
assert len(shown["cards"]) == 14 and len(shown["sideboard"]) == 3
st, lcreated = call("/api/lists", "POST", {"name": "http-list", "cards": ["fix-001", "fix-001"], "sideboard": ["fix-003"]}, expect=200)
assert lcreated["card_count"] == 2 and lcreated["unique_cards"] == 1 and lcreated["sideboard_count"] == 1
st, lists = call("/api/lists", expect=200)
assert lists["total"] == 1 and lists["items"][0]["name"] == "http-list"
st, lget = call("/api/lists/http-list", expect=200)
assert len(lget["cards"]) == 2 and len(lget["sideboard"]) == 1
st, ldel = call("/api/lists/http-list", "DELETE", expect=200)
assert ldel["object"] == "saved_deleted" and ldel["name"] == "http-list"
st, lgone = call("/api/lists/http-list", expect=404)
assert lgone["code"] == "not_found"
st, badc = call("/api/decks", "POST", {"name": "bad"}, expect=400)
assert badc["code"] == "bad_request"
st, badc2 = call("/api/decks", "POST", {"name": "bad", "cards": ["nope"]}, expect=400)
assert badc2["code"] == "bad_query"

st, parsed = call("/api/deck/parse", "POST", {"text": pathlib.Path(deck_path).read_text()}, expect=200)
assert parsed["card_count"] == 14 and parsed["sideboard_count"] == 3 and parsed["warnings"] == []
st, parsed_bad = call("/api/deck/parse", "POST", {"text": "1 Not A Card\n"}, expect=200)
assert parsed_bad["card_count"] == 0 and parsed_bad["lines_skipped"] == 1 and len(parsed_bad["warnings"]) == 1
st, noparse = call("/api/deck/parse", "POST", {}, expect=400)
assert noparse["code"] == "bad_request"
st, exported = call("/api/deck/export", "POST", {"text": pathlib.Path(deck_path).read_text(), "group_by": "none", "add_set_codes": False}, expect=200)
assert "4 Lightning Bolt\n" in exported["deck_str"] and "SB: 2 Counterspell\n" in exported["deck_str"] and "[m10]" not in exported["deck_str"]
st, badgroup = call("/api/deck/export", "POST", {"text": "4 Opt", "group_by": "bogus"}, expect=400)
assert badgroup["code"] == "bad_query"

st, r1 = call("/api/random/sample", "POST", {"num": 3, "seed": 42}, expect=200)
assert r1["count"] == 3 and len({c["id"] for c in r1["cards"]}) == 3
st, r1b = call("/api/random/sample", "POST", {"num": 3, "seed": 42}, expect=200)
assert [c["id"] for c in r1["cards"]] == [c["id"] for c in r1b["cards"]]
st, rdup = call("/api/random/sample", "POST", {"num": 100, "duplicates": True, "seed": 1, "card_ids": ["fix-001"]}, expect=200)
assert len(rdup["cards"]) == 100 and all(c["id"] == "fix-001" for c in rdup["cards"])
st, rbad = call("/api/random/sample", "POST", {"seed": 1}, expect=400)
assert rbad["code"] == "bad_request"
st, rbad2 = call("/api/random/sample", "POST", {"num": "x"}, expect=400)
assert rbad2["code"] == "bad_request"
st, rc = call("/api/random/card?seed=9", expect=200)
assert isinstance(rc["card"]["id"], str)
st, rc2 = call("/api/random/card?seed=9", expect=200)
assert rc2["card"]["id"] == rc["card"]["id"]
st, rc_bad = call("/api/random/card?seed=bad", expect=400)
assert rc_bad["code"] == "bad_request"
st, pack = call("/api/random/pack", "POST", {"commons": 2, "uncommons": 1, "rares": 2, "seed": 42}, expect=200)
assert pack["counts"]["total"] == 5 and len(pack["cards"]) == 5 and len(pack["rares"]) == 2
st, pack_def = call("/api/random/pack", "POST", {}, expect=200)
assert pack_def["counts"]["total"] == 15 and len(pack_def["cards"]) == 15
st, pack_bad = call("/api/random/pack", "POST", {"commons": 1, "uncommons": 0, "rares": 1, "card_ids": ["fix-001"]}, expect=400)
assert pack_bad["code"] == "bad_query"

st, img = call("/api/images/download", "POST", {"image_type": "normal", "card_ids": ["fix-001"]}, expect=200)
assert img["file_count"] == 1 and img["files"][0]["file"] == "Lightning Bolt.jpg" and img["files"][0]["sha256"] == image_sha
assert pathlib.Path(img["files"][0]["path"]).exists() and "/images/normal/" in img["files"][0]["path"]
st, img2 = call("/api/images/download", "POST", {"image_type": "normal", "card_ids": ["fix-001"], "overwrite": False}, expect=200)
assert img2["files"][0]["file"] == "Lightning Bolt (1).jpg"
st, imgbad = call("/api/images/download", "POST", {"image_type": "bogus"}, expect=400)
assert imgbad["code"] == "bad_query"

st, prox = call("/api/proxies", "POST", {"text": "1 Lightning Bolt [m10]", "scaling_factor": 0.05, "margins": [8, 10], "file_names": "http-sheet"}, expect=200)
assert prox["page_count"] == 1 and prox["pages"][0]["file"] == "http-sheet1.png"
praw = pathlib.Path(prox["pages"][0]["path"]).read_bytes()
assert praw[:8] == b"\x89PNG\r\n\x1a\n" and int.from_bytes(praw[16:20], "big") == 2480 and int.from_bytes(praw[20:24], "big") == 3508
st, proxbad = call("/api/proxies", "POST", {"text": "1 Lightning Bolt [m10]", "image_format": "jpeg"}, expect=400)
assert proxbad["code"] == "bad_request"
st, proxbad2 = call("/api/proxies", "POST", {}, expect=400)
assert proxbad2["code"] == "bad_request"

st, ctype, sdeck = call("/api/sample-deck", raw=True, expect=200)
assert ctype.startswith("text/plain") and sdeck.decode() == pathlib.Path(deck_path).read_text()

st, exp = call("/api/export", expect=200)
assert exp["schema"] == "port-p21-mtgtools.snapshot.v1" and len(exp["cards"]) == 35 and len(exp["sets"]) == 9 and len(exp["saved_lists"]) >= 1
st, imp = call("/api/import", "POST", {"sets": [{"code": "usr", "name": "User Set", "card_count": 1}], "cards": [{"id": "u1", "name": "User Card", "set": "usr", "cmc": 2}]}, expect=200)
assert imp["cards"] == 1 and imp["sets"] == 1
st, uc = call("/api/cards?name=User", expect=200)
assert uc["total"] == 1 and uc["cards"][0]["id"] == "u1"
backup = json.loads((smoke / "backup.json").read_text())
st, imp2 = call("/api/import", "POST", backup, expect=200)
assert imp2["cards"] == 35 and imp2["sets"] == 9 and imp2["saved_lists_restored"] >= 1
st, back = call("/api/cards?name=Werebear&mode=exact", expect=200)
assert back["total"] == 2
st, back_deck = call("/api/decks/sample", expect=200)
assert len(back_deck["cards"]) == 14
st, pv2 = call("/provenance", expect=200)
assert any(r["source"] == "api:import" for r in pv2["records"])

st, ctype, index = call("/", raw=True, expect=200)
assert ctype.startswith("text/html")
html = index.decode()
for needle in ["P21 mtgtools local port", "<form", "<label", "/app.js", "/style.css", "Offline clean-room mtgtools port", "class=\"skip-link\"", "id=\"query-cmc\"", "id=\"images-form\"", "id=\"proxy-form\"", "id=\"list-form\"", "id=\"import-form\""]:
    assert needle in html, needle
assert "http://" not in html and "https://" not in html
st, ctype, js = call("/app.js", raw=True, expect=200)
js = js.decode()
for needle in ["/api/cards", "/api/deck/parse", "/api/random/pack", "/api/images/download", "/api/proxies", "/api/lists", "/api/export", "/api/import", "table-wrap"]:
    assert needle in js, needle
assert "http://" not in js and "https://" not in js
st, ctype, css = call("/style.css", raw=True, expect=200)
css = css.decode()
assert ctype.startswith("text/css") and "focus-visible" in css and "http://" not in css and "https://" not in css
assert ".table-wrap" in css and ".skip-link" in css
st, na = call("/no-such-asset", expect=404)
assert na["code"] == "not_found"
st, np = call("/api/nope", expect=404)
assert np["code"] == "not_found"
st, post404 = call("/nope", "POST", {}, expect=404)
assert post404["code"] == "not_found"
print("HTTP smoke assertions: PASS")
PY

stop_server

# Restart persistence: saved decks/cards survive a fresh server process.
PORT2="$(free_port)"
"$BIN" --headless --data-dir "$DATA" serve --addr "127.0.0.1:$PORT2" > "$SMOKE_DIR/server2.log" 2>&1 &
SERVER_PID=$!
wait_health "$PORT2"
python3 - "$PORT2" "$FIXTURE_SHA" <<'PY'
import json, sys, urllib.request
port, fsha = sys.argv[1], sys.argv[2]
base = f"http://127.0.0.1:{port}"
def get(path):
    with urllib.request.urlopen(base + path, timeout=10) as r:
        return json.load(r)
h = get("/healthz")
assert h["status"] == "ok" and h["cards"] == 35 and h["sets"] == 9 and h["decks"] >= 2
assert h["fixture_sha256"] == fsha
deck = get("/api/decks/sample")
assert len(deck["cards"]) == 14 and len(deck["sideboard"]) == 3
decks = get("/api/decks")
assert decks["total"] >= 2 and any(i["name"] == "http-deck" for i in decks["items"])
print("restart persistence assertions: PASS")
PY
stop_server

echo "== mutation battery =="
bash "$ROOT/scripts/mutate-p21-mtgtools.sh"

echo "P21 gate: PASS"
