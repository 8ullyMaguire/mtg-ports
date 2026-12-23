#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P05-edhrec.csv')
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
if len(rows) != 18:
    sys.exit(f'expected 18 parity rows, got {len(rows)}')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out={sum(r["status"]=="out-of-scope" for r in rows)}')
PY
echo "fixture corpus sha256: $(sha256sum crates/port-p05-edhrec/fixtures/corpus.json | awk '{print $1}')"
cargo test -p port-p05-edhrec --quiet
cargo build --release -p port-p05-edhrec
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p05-edhrec"
test -x "$BIN"
SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p05-smoke.XXXXXX")"
SERVER_PID=""
cleanup() { rm -rf "$SMOKE_DIR"; if [ -n "$SERVER_PID" ]; then kill "$SERVER_PID" 2>/dev/null || true; fi; }
trap cleanup EXIT

# --- CLI smoke on the actual release binary ---
"$BIN" --version | grep -q '^port-p05-edhrec '
DATA="$SMOKE_DIR/data"
"$BIN" --headless --data-dir "$DATA" commanders > "$SMOKE_DIR/commanders.json"
"$BIN" --headless --data-dir "$DATA" commander atraxa-praetors-voice > "$SMOKE_DIR/commander.json"
"$BIN" --headless --data-dir "$DATA" cards atraxa-praetors-voice --type creatures > "$SMOKE_DIR/cards.json"
"$BIN" --headless --data-dir "$DATA" card hardened-scales > "$SMOKE_DIR/card.json"
"$BIN" --headless --data-dir "$DATA" similar hardened-scales --kind card > "$SMOKE_DIR/similar.json"
"$BIN" --headless --data-dir "$DATA" similar-commanders atraxa-praetors-voice > "$SMOKE_DIR/similar_cmds.json"
"$BIN" --headless --data-dir "$DATA" average-deck atraxa-praetors-voice --format decklist > "$SMOKE_DIR/average.txt"
"$BIN" --headless --data-dir "$DATA" tags > "$SMOKE_DIR/tags.json"
"$BIN" --headless --data-dir "$DATA" tag infect > "$SMOKE_DIR/tag_infect.json"
"$BIN" --headless --data-dir "$DATA" top-cards > "$SMOKE_DIR/top_cards.json"
"$BIN" --headless --data-dir "$DATA" top-commanders > "$SMOKE_DIR/top_commanders.json"
"$BIN" --headless --data-dir "$DATA" high-synergy --commander atraxa-praetors-voice > "$SMOKE_DIR/high_synergy.json"
"$BIN" --headless --data-dir "$DATA" combos > "$SMOKE_DIR/combos.json"
"$BIN" --headless --data-dir "$DATA" decks --commander atraxa-praetors-voice > "$SMOKE_DIR/decks.json"
"$BIN" --headless --data-dir "$DATA" deck d-a1 > "$SMOKE_DIR/deck.json"
"$BIN" --headless --data-dir "$DATA" search atraxa > "$SMOKE_DIR/search.json"
"$BIN" --headless --data-dir "$DATA" autocomplete sol > "$SMOKE_DIR/auto.json"
"$BIN" --headless --data-dir "$DATA" stats > "$SMOKE_DIR/stats.json"
"$BIN" --headless --data-dir "$DATA" provenance > "$SMOKE_DIR/prov.json"
"$BIN" --headless --data-dir "$DATA" export "$SMOKE_DIR/export.json" > "$SMOKE_DIR/export_out.json"
test -s "$SMOKE_DIR/export.json"
test -s "$DATA/provenance.jsonl"
FIX_SHA="$(sha256sum crates/port-p05-edhrec/fixtures/corpus.json | awk '{print $1}')"
grep -q "$FIX_SHA" "$DATA/provenance.jsonl"
grep -q 'embedded:fixtures/corpus.json' "$DATA/provenance.jsonl"

# --import a user-supplied permitted corpus into a fresh data dir
python3 - "$SMOKE_DIR" <<'PY'
import json, sys
smoke = sys.argv[1]
corpus = {
  "cards": [
    {"id":"u-cmd","name":"Sample Commander","type_line":"Legendary Creature — Wizard","oracle_text":"Whenever you cast a spell, proliferate.","mana_cost":"{2}{U}","cmc":3,"color_identity":["U"],"price_usd":2.0,"released_at":"2024-01-01","keywords":[]},
    {"id":"u-card","name":"Sample Spell","type_line":"Instant","oracle_text":"Draw a card.","mana_cost":"{U}","cmc":1,"color_identity":["U"],"price_usd":0.5,"released_at":"2024-01-01","keywords":[]}
  ],
  "commanders": [{"id":"u-cmd-rec","card_id":"u-cmd"}],
  "decks": [{"id":"u-deck","name":"User Sample Deck","commander":"sample-commander","saved_at":"2024-06-01","bracket":2,"budget_usd":150.0,"cards":[{"name":"Sample Spell","qty":2}]}]
}
open(smoke + "/user_corpus.json", "w").write(json.dumps(corpus))
PY
"$BIN" --headless --data-dir "$SMOKE_DIR/import-data" --import "$SMOKE_DIR/user_corpus.json" search "Sample Spell" > "$SMOKE_DIR/import_search.json"
test "$(wc -l < "$SMOKE_DIR/import-data/provenance.jsonl")" -eq 2
python3 - "$SMOKE_DIR" <<'PY'
import json, sys, hashlib
smoke = sys.argv[1]
def load(name):
    return json.load(open(f"{smoke}/{name}"))
commanders = load("commanders.json")
assert commanders["total_commanders"] == 4, commanders
assert commanders["commanders"][0]["name"] == "Atraxa, Praetors' Voice"
page = load("commander.json")
assert page["object"] == "edhrec_page" and page["num_decks"] == 4
assert page["tag_counts"]["infect"] == 1 and page["budget_counts"]["expensive"] == 2
cards = load("cards.json")
assert cards["lists"][0]["name"] == "Creatures" and cards["lists"][0]["cards"]
card = load("card.json")
assert card["card"]["slug"] == "hardened-scales" and card["salt_score"] == 0
assert load("similar.json")["similar"][0]["name"] == "Swords to Plowshares"
assert load("similar_cmds.json")["similar"][0]["name"] == "Muldrotha, the Gravetide"
avg = open(f"{smoke}/average.txt").read()
assert any(line.strip() == "1 Sol Ring" for line in avg.splitlines()), avg[:300]
assert load("tags.json")["total_tags"] >= 8
assert load("tag_infect.json")["num_decks"] == 4
assert load("top_cards.json")["cards"][0]["num_decks"] == 16
assert load("top_commanders.json")["commanders"][0]["name"] == "Atraxa, Praetors' Voice"
assert load("high_synergy.json")["items"]
assert load("combos.json")["items"]
assert load("decks.json")["total_decks"] == 4
assert load("deck.json")["deck"]["id"] == "d-a1"
search = load("search.json")
assert search["total"] > 0 and search["commanders"]
assert load("auto.json")["data"][0] == "Sol Ring"
stats = load("stats.json")
assert stats["cards"] == 64 and stats["decks"] == 16 and stats["commanders"] == 4
imports = load("import_search.json")
assert any(c["name"] == "Sample Spell" for c in imports["cards"])
sha = hashlib.sha256(open("crates/port-p05-edhrec/fixtures/corpus.json", "rb").read()).hexdigest()
assert load("prov.json")["embedded_fixture_sha256"] == sha
assert load("export_out.json")["exported"] == 64
print("CLI smoke: p05-edhrec 20 headless commands + --import + --export + provenance PASS")
PY

# --- Release binary HTTP smoke ---
PORT="$(python3 - <<'PY'
import socket
s=socket.socket(); s.bind(('127.0.0.1',0)); print(s.getsockname()[1]); s.close()
PY
)"
"$BIN" --data-dir "$DATA" serve --addr "127.0.0.1:$PORT" > "$SMOKE_DIR/server.log" 2>&1 &
SERVER_PID=$!
python3 - "$PORT" "$SMOKE_DIR" <<'PY'
import json, sys, time, urllib.request, urllib.error
port, smoke = sys.argv[1], sys.argv[2]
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
        raise SystemExit(f"{path}: HTTP {status} expected {code}: {body[:200]!r}")
    return body, ctype

def jget(path, code=200, headers=None):
    body, _ = req(path, code, headers=headers)
    return json.loads(body)

health = jget("/healthz")
assert health["status"] == "ok" and health["port"] == "p05-edhrec", health
assert health["cards"] == 64 and health["commanders"] == 4 and health["decks"] == 16, health
assert health["runtime"] == "rust-single-binary" and health["ui_assets"] >= 3, health
prov = jget("/provenance")
assert prov["embedded_fixture"] == "embedded:fixtures/corpus.json" and prov["imports"], prov
import hashlib
fixture = json.load(open("crates/port-p05-edhrec/fixtures/corpus.json"))
assert prov["embedded_fixture_sha256"] == hashlib.sha256(open("crates/port-p05-edhrec/fixtures/corpus.json", "rb").read()).hexdigest()

page = jget("/pages/commanders/atraxa-praetors-voice.json")
assert page["object"] == "edhrec_page" and page["num_decks"] == 4, page["num_decks"]
jd = page["container"]["json_dict"]
assert isinstance(jd["cardlists"], list) and jd["card"]["name"] == "Atraxa, Praetors' Voice"
for key in ["tag_counts", "budget_counts", "bracket_counts", "savedate_counts", "similar"]:
    assert key in jd, key
assert page["tag_counts"]["infect"] == 1 and page["budget_counts"]["expensive"] == 2
assert page["bracket_counts"]["5"] == 1 and page["savedate_counts"]["2023-01"] == 1
enchant = next(l for l in jd["cardlists"] if l["name"] == "Enchantments")
hard = next(c for c in enchant["cards"] if c["name"] == "Hardened Scales")
assert hard["synergy"] == 0.375 and hard["lift"] == 4.0 and hard["num_decks"] == 2 and hard["potential_decks"] == 4, hard
assert hard["image_version"] is None and hard["url"] == "/cards/hardened-scales"
assert not any(c["name"] == "Atraxa, Praetors' Voice" for l in jd["cardlists"] for c in l["cards"])
cp = jget("/commanders/atraxa-praetors-voice")
assert cp["commander"]["color_identity"] == ["W", "U", "B", "G"] and len(cp["commander"]["themes"]) > 0
assert jget("/commanders")["total_commanders"] == 4
assert jget("/commanders?budget=expensive")["total_commanders"] == 3
assert all(c["slug"] != "krenko-mob-boss" for c in jget("/commanders?budget=expensive")["commanders"])
assert jget("/commanders?theme=infect")["total_commanders"] == 2
assert jget("/commanders?salt_min=2")["total_commanders"] == 2
assert jget("/commanders?color=R")["commanders"][0]["slug"] == "krenko-mob-boss"
cc = jget("/commanders/atraxa-praetors-voice/cards")
assert cc["object"] == "commander_cards" and len(cc["lists"]) >= 8
creatures = jget("/commanders/atraxa-praetors-voice/cards/creatures")
assert creatures["lists"][0]["name"] == "Creatures" and creatures["lists"][0]["cards"]
mid = jget("/commanders/atraxa-praetors-voice/cards?budget=middle")
flat = [c for l in mid["lists"] for c in l["cards"]]
sol = next(c for c in flat if c["name"] == "Sol Ring")
assert sol["num_decks"] == 1 and sol["potential_decks"] == 1
inf = jget("/commanders/atraxa-praetors-voice/cards?theme=infect")
flat_inf = [c for l in inf["lists"] for c in l["cards"]]
assert any(c["name"] == "Triumph of the Hordes" for c in flat_inf)
salted = jget("/commanders/atraxa-praetors-voice/cards?salt_min=1")
flat_salt = [c for l in salted["lists"] for c in l["cards"]]
assert flat_salt and all(c["salt_score"] >= 1 for c in flat_salt) and not any(c["name"] == "Sol Ring" for c in flat_salt)
assert jget("/commanders/atraxa-praetors-voice/tags")["tag_counts"]["tokens"] == 3
assert jget("/commanders/atraxa-praetors-voice/budgets")["budget_counts"]["expensive"] == 2
assert jget("/commanders/atraxa-praetors-voice/brackets")["bracket_counts"]["5"] == 1
assert jget("/commanders/atraxa-praetors-voice/savedates")["savedate_counts"]["2023-01"] == 1
assert jget("/commanders/atraxa-praetors-voice/similar")["similar"][0]["slug"] == "muldrotha-the-gravetide"
assert jget("/commanders/atraxa-praetors-voice/average-deck")["total_cards"] <= 99
avg_txt, avg_ct = req("/commanders/atraxa-praetors-voice/average-deck?format=decklist")
assert "1 Sol Ring" in avg_txt.decode() and "text/plain" in avg_ct
assert jget("/commanders/atraxa-praetors-voice/decks")["total_decks"] == 4
tabs = jget("/commanders/atraxa-praetors-voice/tabs")
assert len(tabs["tabs"]) == 9
assert jget("/commanders/atraxa-praetors-voice/high-synergy")["items"]
cardp = jget("/cards/hardened-scales")
assert cardp["object"] == "card_page" and cardp["card"]["slug"] == "hardened-scales"
assert any(c["slug"] == "atraxa-praetors-voice" for c in cardp["commanders"])
assert jget("/cards/hardened-scales/similar")["similar"][0]["name"] == "Swords to Plowshares"
assert jget("/pages/cards/hardened-scales.json")["object"] == "card_page"
assert len(jget("/cards/sol-ring")["commanders"]) == 4
decks = jget("/decks")
assert decks["total_decks"] == 16 and decks["aggregate"]["budget_counts"]["expensive"] == 4
assert jget("/decks?commander=krenko-mob-boss")["total_decks"] == 4
deck = jget("/decks/d-a1")
fixture_deck = next(d for d in fixture["decks"] if d["id"] == "d-a1")
exp_pairs = sorted((c["name"], c["qty"]) for c in fixture_deck["cards"])
got_pairs = sorted((c["name"], c["qty"]) for c in deck["cards"])
assert json.dumps(got_pairs) == json.dumps(exp_pairs), "deck d-a1 differs from fixture"
assert deck["deck"]["commander"] == fixture_deck["commander"] and deck["deck"]["bracket"] == fixture_deck["bracket"]
assert deck["deck"]["saved_at"] == fixture_deck["saved_at"] and deck["deck"]["budget_usd"] == fixture_deck["budget_usd"]
assert jget("/tags")["total_tags"] >= 8
tag = jget("/tags/infect")
assert tag["num_decks"] == 4 and tag["num_cards"] == 2
assert jget("/top/cards")["cards"][0]["num_decks"] == 16
assert jget("/top/commanders")["commanders"][0]["slug"] == "atraxa-praetors-voice"
top = jget("/top")
assert top["commanders"] and top["cards"]
hs = jget("/high-synergy?commander=atraxa-praetors-voice")
assert hs["items"] and all(hs["items"][i]["synergy"] >= hs["items"][i+1]["synergy"] for i in range(len(hs["items"])-1))
assert jget("/combos")["items"]
assert jget("/search?q=atraxa")["commanders"]
assert jget("/autocomplete?q=sol")["data"][0] == "Sol Ring"
assert jget("/stats")["decks"] == 16
assert jget("/search", 400)["code"] == "bad_query"
assert jget("/autocomplete?q=", 400)["code"] == "bad_query"
assert jget("/commanders/does-not-exist", 404)["code"] == "not_found"
assert jget("/cards/does-not-exist", 404)["code"] == "not_found"
assert jget("/decks/does-not-exist", 404)["code"] == "not_found"
assert jget("/commanders/atraxa-praetors-voice/cards/bogus", 404)["code"] == "not_found"
assert jget("/commanders?budget=cheap", 400)["code"] == "bad_request"
assert jget("/commanders/atraxa-praetors-voice/average-deck?format=bogus", 400)["code"] == "bad_request"
ui, ctype = req("/")
ui = ui.decode()
assert "text/html" in ctype and "<form" in ui and "<label" in ui and "EDHREC" in ui
assert "Never scrapes or ingests EDHREC" in ui and 'href="/commanders"' in ui and "/app.js" in ui
assert "http://" not in ui and "https://" not in ui
js, js_ct = req("/app.js")
assert "javascript" in js_ct and b"/commanders" in js and b"average-deck" in js
css, css_ct = req("/style.css")
assert "text/css" in css_ct and b"role=\"tab\"" in css and b"--accent" in css and b"@media" in css and b"#1f2933" in css
html_browser, html_ct = req("/commanders/atraxa-praetors-voice", headers={"Accept": "text/html"})
assert "text/html" in html_ct and b"<form" in html_browser
assert jget("/commanders/atraxa-praetors-voice")["object"] == "edhrec_page"
print("HTTP smoke: p05-edhrec health/provenance/pages/commanders/cards/decks/tags/top/filters/errors/UI PASS")
PY

bash "$ROOT/scripts/mutate-p05-edhrec.sh"
echo "P05 gate: PASS"
