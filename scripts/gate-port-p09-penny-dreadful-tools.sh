#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P09-penny-dreadful-tools.csv')
with p.open(newline='') as fh:
    reader = csv.DictReader(fh)
    required = ['id','upstream','surface','behavior','test','status','evidence']
    if reader.fieldnames != required:
        sys.exit(f'bad columns: {reader.fieldnames}')
    rows = list(reader)
if len(rows) != 20:
    sys.exit(f'expected 20 parity rows, got {len(rows)}')
allowed = {'pass','blocked','out-of-scope'}
for r in rows:
    for k in required:
        if not (r.get(k) or '').strip():
            sys.exit(f'empty {k} in {r.get("id")}')
    if r['status'] not in allowed:
        sys.exit(f'bad status in {r["id"]}: {r["status"]}')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out={sum(r["status"]=="out-of-scope" for r in rows)}')
PY

echo "fixture hashes:"
sha256sum crates/port-p09-penny-dreadful/fixtures/* crates/port-p09-penny-dreadful/assets/* crates/port-p09-penny-dreadful/migrations/*
LOGHASH="$(sha256sum crates/port-p09-penny-dreadful/fixtures/mtgo-fixture.log | awk '{print $1}')"
test "$LOGHASH" = "a11582fda6394328a94d4eca5697aa986e80e9aa62c55f9416b7fa4583793c7b" || { echo "log fixture hash drift: $LOGHASH" >&2; exit 1; }

cargo test -p port-p09-penny-dreadful --quiet
cargo build --release -p port-p09-penny-dreadful
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p09-penny-dreadful"
test -x "$BIN"

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p09-smoke.XXXXXX")"
PORT="$(python3 - <<'PY'
import socket
s=socket.socket(); s.bind(('127.0.0.1',0)); print(s.getsockname()[1]); s.close()
PY
)"
SERVER_PID=""
cleanup() { rm -rf "$SMOKE_DIR"; if [ -n "$SERVER_PID" ]; then kill "$SERVER_PID" 2>/dev/null || true; fi; }
trap cleanup EXIT

DATA="$SMOKE_DIR/data"
FIX="crates/port-p09-penny-dreadful/fixtures/mtgo-fixture.log"

# ---- CLI smoke (real release binary, empty --data-dir) ----
"$BIN" --version > "$SMOKE_DIR/version.txt"
"$BIN" --headless --data-dir "$DATA" status > "$SMOKE_DIR/status.json"
"$BIN" --headless --data-dir "$DATA" seasons > "$SMOKE_DIR/seasons.json"
"$BIN" --headless --data-dir "$DATA" season 44 > "$SMOKE_DIR/season44.json"
"$BIN" --headless --data-dir "$DATA" legal "Lightning Bolt" --season 44 > "$SMOKE_DIR/legal_bolt.json"
"$BIN" --headless --data-dir "$DATA" legal "Hymn to Tourach" --season 44 > "$SMOKE_DIR/legal_hymn.json"
"$BIN" --headless --data-dir "$DATA" history Brainstorm > "$SMOKE_DIR/history.json"
"$BIN" --headless --data-dir "$DATA" rotation --date 2026-12-22 > "$SMOKE_DIR/rotation.json"
"$BIN" --headless --data-dir "$DATA" rotation-changes > "$SMOKE_DIR/rotation_changes.json"
"$BIN" --headless --data-dir "$DATA" leaderboard > "$SMOKE_DIR/leaderboard.json"
"$BIN" --headless --data-dir "$DATA" trophies > "$SMOKE_DIR/trophies.json"
"$BIN" --headless --data-dir "$DATA" metagame > "$SMOKE_DIR/metagame.json"
"$BIN" --headless --data-dir "$DATA" matchups > "$SMOKE_DIR/matchups.json"
"$BIN" --headless --data-dir "$DATA" person JakeAlmighty > "$SMOKE_DIR/person.json"
"$BIN" --headless --data-dir "$DATA" achievements > "$SMOKE_DIR/achievements.json"
"$BIN" --headless --data-dir "$DATA" analyze-log "$FIX" > "$SMOKE_DIR/analyze.json"
"$BIN" --headless --data-dir "$DATA" import-log "$FIX" > "$SMOKE_DIR/import_log.json"
"$BIN" --headless --data-dir "$DATA" submit-deck --person SmokeTester --name "Smoke Red" --cards "Mountain,Shock,Lightning Bolt" --competition 1 > "$SMOKE_DIR/deck.json"
DECK_ID="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["id"])' "$SMOKE_DIR/deck.json")"
"$BIN" --headless --data-dir "$DATA" vote "$DECK_ID" --person SmokeVoter > "$SMOKE_DIR/vote.json"
"$BIN" --headless --data-dir "$DATA" comment "$DECK_ID" --person SmokeVoter --body "smoke comment" > "$SMOKE_DIR/comment.json"
"$BIN" --headless --data-dir "$DATA" bot legal "Lightning Bolt" > "$SMOKE_DIR/bot_legal.json"
"$BIN" --headless --data-dir "$DATA" bot rotation > "$SMOKE_DIR/bot_rotation.json"
"$BIN" --headless --data-dir "$DATA" search bolt > "$SMOKE_DIR/search.json"
"$BIN" --headless --data-dir "$DATA" formats > "$SMOKE_DIR/formats.json"
"$BIN" --headless --data-dir "$DATA" export "$SMOKE_DIR/export.json" > "$SMOKE_DIR/export_result.json"
"$BIN" --headless --data-dir "$DATA" admin ban --season 45 --card "Cut Down" --actor smoke-admin > "$SMOKE_DIR/admin_ban.json"
"$BIN" --headless --data-dir "$DATA" legal "Cut Down" --season 45 > "$SMOKE_DIR/legal_cut.json"
"$BIN" --headless --data-dir "$DATA" admin actions > "$SMOKE_DIR/admin_actions.json"
"$BIN" --headless --data-dir "$DATA" --import "$SMOKE_DIR/export.json" > "$SMOKE_DIR/import_snapshot.json"

python3 - "$SMOKE_DIR" <<'PY'
import json, sys
d = sys.argv[1]
def load(name):
    return json.load(open(f"{d}/{name}"))
assert open(f"{d}/version.txt").read().strip().startswith("port-p09-penny-dreadful ")
status = load("status.json")
assert status["port"] == "p09-penny-dreadful" and status["seasons"] == 6, status
seasons = load("seasons.json")
assert seasons["count"] == 6 and seasons["seasons"][0]["code"] == "TLA", seasons
s44 = load("season44.json")
assert s44["season"]["code"] == "TRK"
legal = s44["legal"]
assert len(legal["hash"]) == 64 and legal["count"] > 0
cards = {c["name"]: c["because"] for c in legal["cards"]}
assert cards["Lightning Bolt"] == "printing:FDN" and cards["Brainstorm"] == "addition", cards
bolt = load("legal_bolt.json")
assert bolt["legal"] is True and bolt["because"] == "printing:FDN", bolt
hymn = load("legal_hymn.json")
assert hymn["legal"] is False and hymn["because"] == "not_in_legal_pool", hymn
hist = load("history.json")
assert hist["card"] == "Brainstorm" and len(hist["seasons"]) == 6 and hist["changes"] >= 2, hist
rot = load("rotation.json")
assert rot["current"]["code"] == "TRK" and rot["next"]["code"] == "NAU" and rot["days_until_next"] == 45, rot
rc = load("rotation_changes.json")
assert any(c["name"] == "Lightning Bolt" for c in rc["added"]), rc
lb = load("leaderboard.json")
assert lb["rows"][0]["person"] == "JakeAlmighty" and lb["rows"][0]["trophies"] == 1 and lb["rows"][0]["points"] == 21, lb
tr = load("trophies.json")
assert tr["count"] == 1 and tr["entries"][0]["record"] == "5-0", tr
meta = load("metagame.json")
assert meta["decks_total"] == 9 and any(a["id"] == "mono-black-control" and a["decks"] == 4 for a in meta["archetypes"]), meta
mu = load("matchups.json")
cell = mu["matrix"]["mono-black-control"]["red-burn"]
assert cell["wins"] == 6 and cell["losses"] == 0 and cell["win_rate"] == 1.0, cell
person = load("person.json")
assert person["record"]["wins"] == 7 and len(person["trophies"]) == 1
assert any(a["key"] == "trophy_winner" and a["unlocked"] for a in person["achievements"])
ach = load("achievements.json")
assert len(ach["definitions"]) == 8
analyze = load("analyze.json")
assert len(analyze["matches"]) == 1 and analyze["matches"][0]["winner"] == "JakeAlmighty"
assert analyze["stats"]["games"] == 3 and analyze["stats"]["cards_cast"]["Lightning Bolt"] == 3, analyze["stats"]
imp_log = load("import_log.json")
assert imp_log["duplicate"] is True and imp_log["inserted"] == 0, imp_log
deck = load("deck.json")
assert deck["archetype_id"] == "red-burn" and deck["person"] == "SmokeTester", deck
vote = load("vote.json")
assert vote["votes"] == 1, vote
comment = load("comment.json")
assert comment["body"] == "smoke comment", comment
bot_legal = load("bot_legal.json")
assert "is legal in Penny Dreadful" in bot_legal["response"], bot_legal
bot_rot = load("bot_rotation.json")
assert "TRK" in bot_rot["response"], bot_rot
search = load("search.json")
assert any(c["name"] == "Lightning Bolt" for c in search["results"]["cards"]), search
formats = load("formats.json")
assert formats["count"] == 1 and formats["formats"][0]["id"] == "penny-dreadful"
export_result = load("export_result.json")
assert export_result["exported"] is True
exported = json.load(open(f"{d}/export.json"))
assert exported["port"] == "p09-penny-dreadful" and len(exported["seasons"]) == 6
ban = load("admin_ban.json")
assert ban["card"] == "Cut Down" and ban["season_id"] == 45 and len(ban["hash"]) == 64
cut = load("legal_cut.json")
assert cut["legal"] is False and cut["because"] == "banned", cut
actions = load("admin_actions.json")
assert actions["count"] >= 1
snap = load("import_snapshot.json")
assert snap["imported"] is True and snap["kind"] == "state-snapshot", snap
prov = open(f"{d}/data/provenance.jsonl").read()
assert "embedded:fixtures/mtgo-fixture.log" in prov and "a11582fda6394328a94d4eca5697aa986e80e9aa62c55f9416b7fa4583793c7b" in prov
print("CLI smoke: status/seasons/legal/history/rotation/leaderboard/trophies/metagame/matchups/person/achievements/logs/bot/search/formats/export/import/admin/deck/vote/comment PASS")
PY

# ---- HTTP smoke walk ----
"$BIN" --data-dir "$DATA" serve --addr "127.0.0.1:$PORT" > "$SMOKE_DIR/server.log" 2>&1 &
SERVER_PID=$!
python3 - "$PORT" "$SMOKE_DIR" "$FIX" <<'PY'
import json, sys, time, urllib.request, urllib.error
port, smoke, fix = sys.argv[1], sys.argv[2], sys.argv[3]
base = f"http://127.0.0.1:{port}"

def wait():
    for _ in range(150):
        try:
            urllib.request.urlopen(base + "/healthz", timeout=1).read()
            return
        except Exception:
            time.sleep(0.1)
    raise SystemExit("server did not start")
wait()

def request(path, method="GET", body=None, headers=None, code=200):
    data = None
    hdrs = dict(headers or {})
    if body is not None:
        if isinstance(body, (dict, list)):
            data = json.dumps(body).encode()
            hdrs.setdefault("Content-Type", "application/json")
        elif isinstance(body, str):
            data = body.encode()
            hdrs.setdefault("Content-Type", "text/plain")
        else:
            data = body
    req = urllib.request.Request(base + path, data=data, headers=hdrs, method=method)
    try:
        r = urllib.request.urlopen(req, timeout=8)
        status, raw = r.status, r.read()
    except urllib.error.HTTPError as e:
        status, raw = e.code, e.read()
    if status != code:
        raise SystemExit(f"{method} {path}: HTTP {status} expected {code}: {raw[:300]!r}")
    return raw

def jget(path, code=200, **kw):
    return json.loads(request(path, code=code, **kw))

health = jget("/healthz")
assert health["status"] == "ok" and health["port"] == "p09-penny-dreadful" and health["runtime"] == "rust-single-binary", health
assert health["ui_assets"] >= 1 and health["shared_ui_assets"] >= 1
assert any(h["sha256"] == "a11582fda6394328a94d4eca5697aa986e80e9aa62c55f9416b7fa4583793c7b" for h in health["fixture_hashes"])

assert jget("/api/status")["seasons"] == 6
seasons = jget("/api/seasons")
assert seasons["count"] == 6 and seasons["seasons"][0]["code"] == "TLA"
s44 = jget("/api/seasons/44")
assert s44["season"]["code"] == "TRK"
assert jget("/api/seasons/44/legal")["count"] == s44["legal"]["count"]
bolt = jget("/api/legal/Lightning%20Bolt?season=44")
assert bolt["legal"] is True and bolt["because"] == "printing:FDN"
hymn = jget("/api/legal/Hymn%20to%20Tourach?season=44")
assert hymn["legal"] is False
assert len(jget("/api/history/Brainstorm")["seasons"]) == 6
rot = jget("/api/rotation?date=2026-12-22")
assert rot["current"]["code"] == "TRK" and rot["next"]["code"] == "NAU" and rot["days_until_next"] == 45
assert jget("/api/rotation/changes")["code"] == "TRK"

assert jget("/api/leagues")["count"] == 2
league1 = jget("/api/leagues/1")
jake = next(e for e in league1["entries"] if e["person"] == "JakeAlmighty")
assert jake["wins"] == 5 and jake["points"] == 15 and jake["trophy"] is True, jake
lb = jget("/api/leaderboard")
assert lb["rows"][0]["person"] == "JakeAlmighty" and lb["rows"][0]["trophies"] == 1
assert jget("/api/trophies")["count"] == 1
assert jget("/api/scoreboard")["recent_matches"]
assert len(jget("/api/matches?season=44")["matches"]) == 14
assert jget("/api/match/1")["left_person"] == "JakeAlmighty"
assert jget("/api/match/999", code=404)["error"] == "match_not_found"

meta = jget("/api/metagame")
assert meta["decks_total"] == 10, meta
red = next(a for a in meta["archetypes"] if a["id"] == "red-burn")
assert red["decks"] == 4 and abs(red["share"] - 0.4) < 1e-9, red
assert jget("/api/archetypes")["count"] == 3
assert jget("/api/archetypes/blue-control")["archetype"]["id"] == "blue-control"
assert jget("/api/archetypes/nope", code=404)["error"] == "archetype_not_found"
mu = jget("/api/matchups")
assert mu["matrix"]["mono-black-control"]["red-burn"]["wins"] == 6
assert mu["matrix"]["mono-black-control"]["red-burn"]["win_rate"] == 1.0

people = jget("/api/people")
assert any(p["name"] == "JakeAlmighty" and p["trophies"] == 1 for p in people["people"])
person = jget("/api/person/JakeAlmighty")
assert person["record"]["wins"] == 7
pa = jget("/api/person/JakeAlmighty/achievements")
assert any(a["key"] == "trophy_winner" and a["unlocked"] for a in pa["achievements"])
assert jget("/api/person/Nobody", code=404)["error"] == "person_not_found"
assert len(jget("/api/achievements")["definitions"]) == 8

decks = jget("/api/decks")
smoke_deck = next(d for d in decks["decks"] if d["person"] == "SmokeTester")
assert smoke_deck["archetype_id"] == "red-burn"
created = jget("/api/decks", method="POST", body={"person": "HttpTester", "name": "Smoke Blue", "cards": ["Island", "Brainstorm", "Counterspell"], "competition_id": 1})
http_deck_id = created["id"]
assert created["archetype_id"] == "blue-control" and created["votes"] == 0, created
voted = jget(f"/api/decks/{http_deck_id}/vote", method="POST", body={"person": "HttpVoter"})
assert voted["votes"] == 1, voted
comment = jget(f"/api/decks/{http_deck_id}/comments", method="POST", body={"person": "HttpVoter", "body": "nice deck"})
comment_id = comment["id"]
assert comment["body"] == "nice deck"
assert jget(f"/api/decks/{http_deck_id}/comments")["count"] == 1
assert jget("/api/decks/999", code=404)["error"] == "deck_not_found"
bad = jget("/api/decks", method="POST", body={"person": "", "name": "x", "cards": ["Swamp"]}, code=400)
assert bad["error"] == "bad_request"

# admin auth + moderation
unauth = jget("/api/admin/ban", method="POST", body={"season": 45, "card": "Lightning Bolt"}, code=401)
assert unauth["error"] == "unauthorized"
admin_headers = {"x-admin-token": "pdt-admin-local"}
ban = jget("/api/admin/ban", method="POST", body={"season": 45, "card": "Lightning Bolt"}, headers=admin_headers)
assert ban["action"] == "ban_card"
assert jget("/api/legal/Lightning%20Bolt?season=45")["legal"] is False
deleted = jget("/api/admin/delete-comment", method="POST", body={"comment_id": comment_id}, headers=admin_headers)
assert deleted["deleted"] is True
assert jget(f"/api/decks/{http_deck_id}/comments")["count"] == 0
retired = jget("/api/admin/retire-deck", method="POST", body={"deck_id": http_deck_id}, headers=admin_headers)
assert retired["status"] == "retired"
assert jget("/api/admin/actions")["count"] >= 4

logs = jget("/api/logs/matches")
assert logs["count"] == 1, logs
lm = logs["matches"][0]
assert lm["winner"] == "JakeAlmighty" and lm["score"] == "2-1" and lm["game_count"] == 3, lm
assert jget("/api/logs/matches/1")["games"][0]["winner"] == "ManaDork"
stats = jget("/api/logs/stats")
assert stats["matches"] == 1 and stats["games"] == 3
assert stats["game_wins"]["JakeAlmighty"] == 2 and stats["game_wins"]["ManaDork"] == 1
assert stats["cards_cast"]["Lightning Bolt"] == 3 and stats["cards_cast"]["Duress"] == 2
assert stats["lands_played"]["Swamp"] == 3 and stats["lands_played"]["Mountain"] == 3
lp = jget("/api/logs/players/JakeAlmighty")
assert lp["game_wins"] == 2 and lp["mulligans"] == 2 and lp["cards_cast"]["Shock"] == 1
extra_log = "***** Match #2 Game #1 *****\nAlice rolled 12.\nBob rolled 4.\nAlice plays Island.\nAlice casts Brainstorm.\nAlice wins the game.\nAlice has won the match 1-0.\n"
imp = jget("/api/logs/import", method="POST", body=extra_log)
assert imp["inserted"] == 1 and imp["stats"]["matches"] == 1, imp
imp2 = jget("/api/logs/import", method="POST", body=extra_log)
assert imp2["duplicate"] is True and imp2["inserted"] == 0, imp2
assert jget("/api/logs/matches")["count"] == 2

verbs = jget("/api/bot/verbs")
assert verbs["count"] >= 40 and "legal" in verbs["verbs"] and "rotation" in verbs["verbs"]
bot = jget("/api/bot/command", method="POST", body={"verb": "legal", "args": ["Lightning Bolt"]})
assert "is legal in Penny Dreadful" in bot["response"], bot
bro = jget("/api/bot/command", method="POST", body={"verb": "rotation", "args": []})
assert "TRK" in bro["response"]
badbot = jget("/api/bot/command", method="POST", body={"verb": "not_a_verb"}, code=400)
assert badbot["error"] == "unknown_verb"

search = jget("/api/search?q=bolt")
assert any(c["name"] == "Lightning Bolt" for c in search["results"]["cards"])
assert jget("/api/search", code=400)["error"] == "bad_query"
fmts = jget("/api/formats")
assert fmts["count"] == 1 and fmts["formats"][0]["id"] == "penny-dreadful"
fmt = jget("/api/formats/penny-dreadful")
assert fmt["current_season"]["code"] == "TRK" and fmt["legal_count"] > 0
assert jget("/api/formats/vintage", code=404)["error"] == "format_not_found"
exported = jget("/api/export")
assert exported["port"] == "p09-penny-dreadful" and len(exported["seasons"]) == 6
imported = jget("/api/import?source=smoke", method="POST", body={"season_id": 43, "bans": []})
assert imported["imported"] is True and imported["kind"] == "legality-snapshot", imported
assert jget("/api/legal/Lightning%20Bolt?season=43")["legal"] is True
assert jget("/api/nope", code=404)["error"] == "not_found"

# UI routes and embedded assets
for path in ["/", "/seasons", "/season/44", "/rotation", "/rotation/changes", "/league", "/league/1",
             "/leaderboard", "/trophies", "/metagame", "/archetypes", "/archetype/red-burn", "/matchups",
             "/people", "/person/JakeAlmighty", "/achievements", "/decks", "/deck/1", "/submit", "/search",
             "/search?q=bolt", "/formats", "/formats/penny-dreadful", "/logs", "/logs/1", "/bot", "/admin"]:
    html = request(path).decode()
    assert "<html" in html and "/static/app.css" in html, f"bad UI page {path}"
home = request("/").decode()
assert "<form" in home and "Penny Dreadful" in home
deckpage = request(f"/deck/{http_deck_id}").decode()
assert "vote()" in deckpage and "comment()" in deckpage
css = request("/static/app.css").decode()
assert "color-scheme" in css and "@media" in css and "--accent" in css and "--bg" in css and "overflow-wrap" in css
assert ".banner" in css and ".sidebar" in css and ".hero" in css and "grid-template-columns" in css
assert 'class="banner"' in home and 'class="sidebar"' in home and 'class="hero"' in home and 'aria-label="Primary"' in home
assert 'class="banner-search"' in home and 'placeholder="Search"' in home
# Penny Dreadful Magic shell parity (clean-room): intro card, icon rail, theme/nav controls, home sections and footer.
assert 'class="intro-card"' in home and 'onclick="dismissIntro(event)"' in home
assert 'id="theme-toggle"' in home and 'aria-label="Dark mode"' in home
assert 'id="nav-toggle"' in home and 'aria-controls="primary-sidebar"' in home
assert 'class="site-footer"' in home and 'class="utility-bar"' in home
assert 'src="/static/app.js"' in home
for marker in ["Recent Top League Decks", "Latest Tournament Top 8", "Latest Decks", "Top Cards",
               "League &amp; Tournaments", "Recent Activity", "Community Stats", "Season 44", "Mono Black Control"]:
    assert marker in home, f"home missing {marker}"
for href in ["/seasons", "/decks", "/archetypes", "/people", "/matchups", "/rotation", "/formats",
             "/logs", "/search", "/bot", "/achievements", "/admin", "/submit", "/leaderboard", "/trophies", "/league"]:
    assert f'href="{href}"' in home, f"home nav/footer missing {href}"
app_js = request("/static/app.js").decode()
assert "pd-theme" in app_js and "pd-intro-dismissed" in app_js and "dismissIntro" in app_js and "aria-expanded" in app_js
meta_page = request("/metagame").decode()
assert 'class="archetype-grid"' in meta_page and 'class="archetype-card"' in meta_page and 'class="mana-bar"' in meta_page
assert '[data-theme="dark"]' in css and ".intro-card" in css and ".archetype-card" in css and ".site-footer" in css
assert "rust-embed" in request("/assets/README.txt").decode()
print("HTTP smoke: health/seasons/legal/rotation/leagues/leaderboard/metagame/matchups/people/person/achievements/decks/vote/comments/admin/logs/bot/search/formats/import-export/UI/assets/404 PASS")
PY

kill "$SERVER_PID" 2>/dev/null || true
wait "$SERVER_PID" 2>/dev/null || true
SERVER_PID=""

bash "$ROOT/scripts/mutate-p09-penny-dreadful-tools.sh"
echo "P09 gate: PASS"
