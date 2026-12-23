#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
CRATE="crates/port-p19-mtgdesktopcompanion"
BIN="$CARGO_TARGET_DIR/release/port-p19-mtgdesktopcompanion"
FIX="$CRATE/fixtures"
PARITY="parity/P19-mtgdesktopcompanion.csv"
SMOKE="$(mktemp -d "${TMPDIR:-/tmp}/p19-gate.XXXXXX")"
DATA="$SMOKE/data"
CLI="$SMOKE/cli"
mkdir -p "$DATA" "$CLI"
SERVER_PID=""
cleanup() {
  if [ -n "${SERVER_PID:-}" ]; then
    kill "$SERVER_PID" 2>/dev/null || true
    wait "$SERVER_PID" 2>/dev/null || true
  fi
  rm -rf "$SMOKE"
}
trap cleanup EXIT
fail() { echo "P19 gate FAIL: $*" >&2; exit 1; }
step() { echo "== $*"; }

step "parity matrix validation"
python3 - "$PARITY" "$CRATE/src/tests.rs" <<'PY'
import csv, re, sys
parity_path, tests_path = sys.argv[1], sys.argv[2]
with open(parity_path, newline="") as f:
    rows = list(csv.reader(f))
header = rows[0]
expected_header = ["id", "upstream", "surface", "behavior", "test", "status", "evidence"]
assert header == expected_header, f"bad header: {header}"
body = rows[1:]
assert len(body) == 17, f"expected 17 inventory rows, got {len(body)}"
expected_ids = [f"P19-{i:02d}" for i in range(1, 18)]
assert [r[0] for r in body] == expected_ids, "ids must be P19-01..P19-17 in order"
tests_src = open(tests_path).read()
test_fns = set(re.findall(r"fn (p19_[a-z0-9_]+)\s*\(", tests_src))
statuses = {}
for row in body:
    assert len(row) == 7, f"{row[0]} does not have 7 columns"
    assert all(c.strip() for c in row), f"{row[0]} has empty column"
    rid, upstream, surface, behavior, test, status, evidence = row
    assert status in {"pass", "blocked", "out-of-scope"}, f"{rid} bad status {status}"
    statuses[rid] = status
    assert "todo" not in " ".join(row).lower(), f"{rid} mentions todo"
    refs = re.findall(r"p19_[a-z0-9_]+", test)
    assert refs, f"{rid} has no test reference"
    for t in refs:
        assert t in test_fns, f"{rid} references missing test fn {t}"
    if status == "blocked":
        assert evidence.lower().startswith("blocked:"), f"{rid} blocked evidence must name exact blocker"
assert statuses["P19-17"] == "out-of-scope", "P19-17 (undefined plugin import API) is clean-room out-of-scope"
assert sum(1 for s in statuses.values() if s == "pass") == 16, "expected 16 pass rows"
print(f"parity rows: {len(body)} (pass={sum(1 for s in statuses.values() if s=='pass')}, blocked={sum(1 for s in statuses.values() if s=='blocked')}, out-of-scope={sum(1 for s in statuses.values() if s=='out-of-scope')})")
PY

step "cargo test -p port-p19-mtgdesktopcompanion"
cargo test -p port-p19-mtgdesktopcompanion --quiet

step "release build"
cargo build --release -p port-p19-mtgdesktopcompanion
test -x "$BIN" || fail "release binary missing at $BIN"

step "CLI smoke walk (fresh --data-dir)"
"$BIN" --version > "$CLI/version.txt"
"$BIN" --headless --data-dir "$DATA" collection import "$FIX/collection-sample.csv" --source smoke:collection > "$CLI/coll_import.json"
"$BIN" --headless --data-dir "$DATA" collection add "Sol Ring" --set C21 --collector 263 --foil --condition LP --quantity 2 --purchase-price-cents 240 > "$CLI/coll_add.json"
"$BIN" --headless --data-dir "$DATA" collection export "$SMOKE/collection_export.csv" > "$CLI/coll_export.json"

"$BIN" --headless --data-dir "$DATA" deck import "$FIX/deck-mtga.txt" "Gate Deck" --format auto --mode constructed --deck-format modern --source smoke:deck > "$CLI/deck_import.json"
"$BIN" --headless --data-dir "$DATA" deck list > "$CLI/deck_list.json"
"$BIN" --headless --data-dir "$DATA" deck stats 1 > "$CLI/deck_stats.json"
"$BIN" --headless --data-dir "$DATA" deck legality 1 --format modern > "$CLI/deck_legality.json"
"$BIN" --headless --data-dir "$DATA" deck export 1 --format mtga > "$CLI/deck_export.txt"

"$BIN" --headless --data-dir "$DATA" search "type:creature cmc<=3" --limit 50 > "$CLI/search_query.json"
"$BIN" --headless --data-dir "$DATA" card "Sol Ring" --set C21 > "$CLI/card.json"
"$BIN" --headless --data-dir "$DATA" sealed generate --seed 42 --set M21 --boosters 6 > "$CLI/sealed_gen.json"
"$BIN" --headless --data-dir "$DATA" sealed build --seed 42 --set M21 --boosters 6 "Gate Sealed" > "$CLI/sealed_build.json"

"$BIN" --headless --data-dir "$DATA" dashboard > "$CLI/dashboard.json"
"$BIN" --headless --data-dir "$DATA" alerts create "Sol Ring" --set C21 --vendor tcgplayer --direction above --threshold-cents 300 > "$CLI/alert_create.json"
"$BIN" --headless --data-dir "$DATA" alerts evaluate > "$CLI/alert_eval0.json"
"$BIN" --headless --data-dir "$DATA" prices set "Sol Ring" --set C21 --vendor tcgplayer --price-cents 350 --currency USD --finish normal > "$CLI/price_set.json"
"$BIN" --headless --data-dir "$DATA" alerts evaluate > "$CLI/alert_eval1.json"
"$BIN" --headless --data-dir "$DATA" alerts evaluate > "$CLI/alert_eval2.json"

"$BIN" --headless --data-dir "$DATA" providers list > "$CLI/providers.json"
"$BIN" --headless --data-dir "$DATA" providers run fixture-cache > "$CLI/provider_cache.json"
"$BIN" --headless --data-dir "$DATA" providers run local-notifications --message "gate notice" > "$CLI/provider_notify.json"
if "$BIN" --headless --data-dir "$DATA" providers enable remote-scryfall > "$CLI/err_provider.txt" 2> "$CLI/err_provider.err"; then
  fail "enabling network provider remote-scryfall should fail"
fi

"$BIN" --headless --data-dir "$DATA" accounts create alice --display-name "Alice" > "$CLI/accounts_alice.json"
"$BIN" --headless --data-dir "$DATA" accounts create bob > "$CLI/accounts_bob.json"
if "$BIN" --headless --data-dir "$DATA" accounts create alice > "$CLI/err_account.txt" 2> "$CLI/err_account.err"; then
  fail "duplicate account username should fail"
fi
"$BIN" --headless --data-dir "$DATA" wishlist add "Brazen Borrower" --set ELD --collector 39 --quantity 1 --target-cents 800 --notes gate > "$CLI/wishlist_add.json"
"$BIN" --headless --data-dir "$DATA" wishlist list > "$CLI/wishlist_list.json"
"$BIN" --headless --data-dir "$DATA" stock add "Sol Ring" --set C21 --collector 263 --quantity 2 --ask-cents 300 --condition NM > "$CLI/stock_add.json"
"$BIN" --headless --data-dir "$DATA" store list > "$CLI/store0.json"
"$BIN" --headless --data-dir "$DATA" store buy --account 1 --stock-id 1 --quantity 1 > "$CLI/store_buy.json"
"$BIN" --headless --data-dir "$DATA" store list > "$CLI/store1.json"
"$BIN" --headless --data-dir "$DATA" store orders --account 1 > "$CLI/orders.json"
"$BIN" --headless --data-dir "$DATA" trades propose --from 1 --to 2 --offer "Sol Ring:1" --request "Opt:1" > "$CLI/trade_propose.json"
"$BIN" --headless --data-dir "$DATA" trades list > "$CLI/trades_list.json"
"$BIN" --headless --data-dir "$DATA" trades accept 1 > "$CLI/trade_accept.json"

"$BIN" --headless --data-dir "$DATA" export "$SMOKE/snapshot.json" > "$CLI/snapshot_export.json"
"$BIN" --headless --data-dir "$DATA" provenance > "$CLI/provenance.json"
"$BIN" --headless --data-dir "$DATA" stats > "$CLI/stats.json"

if "$BIN" --headless --data-dir "$DATA" search "bogus:value" > "$CLI/err_search.txt" 2> "$CLI/err_search.err"; then
  fail "invalid search field should fail"
fi
if "$BIN" --headless --data-dir "$DATA" stock add "Opt" --set ELD --collector 59 --quantity 0 > "$CLI/err_stock.txt" 2> "$CLI/err_stock.err"; then
  fail "zero stock quantity should fail"
fi
if "$BIN" --headless --data-dir "$DATA" deck add 1 "Not A Card" > "$CLI/err_deck_add.txt" 2> "$CLI/err_deck_add.err"; then
  fail "unknown card add should fail"
fi
if "$BIN" --headless --data-dir "$DATA" trades accept 1 > "$CLI/err_trade.txt" 2> "$CLI/err_trade.err"; then
  fail "accepting an already accepted trade should fail"
fi
if "$BIN" --headless --data-dir "$DATA" prices set "Sol Ring" --set C21 --vendor tcgplayer --price-cents 100 --finish bogus > "$CLI/err_price.txt" 2> "$CLI/err_price.err"; then
  fail "invalid finish should fail"
fi

python3 - "$CLI" "$SMOKE" <<'PY'
import json, sys
cli, smoke = sys.argv[1], sys.argv[2]
def load(name):
    with open(f"{cli}/{name}", "rb") as f:
        raw = f.read()
    try:
        return json.loads(raw)
    except Exception:
        return raw.decode()
def need(cond, msg):
    if not cond:
        raise SystemExit("CLI smoke assertion failed: " + msg)

version = open(f"{cli}/version.txt").read()
need("port-p19-mtgdesktopcompanion" in version, "version output")
need("0.1.0" in version, "version number")

c = load("coll_import.json")
need(c["rows"] == 6 and c["total_copies"] == 19 and c["foil_rows"] == 1, f"collection fixture import {c}")
need(c["sha256"] and c["source"] == "smoke:collection", "collection import provenance fields")
a = load("coll_add.json")
need(a["item"]["condition"] == "LP" and a["item"]["foil"] is True and a["item"]["quantity"] == 2, f"collection add {a}")
need(a["item"]["purchase_price_cents"] == 240, "purchase price")
exp = open(f"{smoke}/collection_export.csv").read()
need(exp.startswith("name,set_code,collector_number,foil,etched,condition,quantity\n"), "collection export header")
need("Sol Ring,C21,263,true,false,LP,2" in exp, "collection export LP foil row")
need(len([l for l in exp.splitlines() if l.strip()]) == 8, "collection export 7 rows + header")

di = load("deck_import.json")
need(di["deck_id"] == 1 and di["detected_format"] == "mtga" and di["total_cards"] == 50 and di["card_lines"] == 13, f"deck import {di}")
dl = load("deck_list.json")
need(dl["total"] == 1 and dl["decks"][0]["main_count"] == 46, f"deck list {dl}")
ds = load("deck_stats.json")
need(ds["stats"]["main_count"] == 46 and ds["stats"]["sideboard_count"] == 4, "deck stats counts")
need(len(ds["stats"]["curve"]) == 8 and ds["stats"]["average_cmc"] > 0, "deck stats curve/avg")
lg = load("deck_legality.json")
need(lg["report"]["legal"] is False, "modern legality should be false")
codes = {i["code"] for i in lg["report"]["issues"]}
need("banned" in codes and any(i.get("card") == "Lightning Bolt" for i in lg["report"]["issues"]), "banned Lightning Bolt")
need("deck_size" in codes, "deck size issue")
dex = open(f"{cli}/deck_export.txt").read()
need("Deck\n" in dex and "4 Lightning Bolt (M10) 146" in dex and "2 Path to Exile (MH2) 27" in dex, "deck export content")

sq = load("search_query.json")
need(sq["total"] == 8 and all(x["cmc"] <= 3 for x in sq["cards"]), "search creature cmc<=3")
need(any(x["name"] == "Grizzly Bears" for x in sq["cards"]), "search includes Grizzly Bears")
card = load("card.json")
need(card["card"]["name"] == "Sol Ring" and len(card["prices"]) >= 3, "card detail prices")

sg = load("sealed_gen.json")
need(sg["total_cards"] == 90 and len(sg["boosters"]) == 6 and all(len(b) == 15 for b in sg["boosters"]), "sealed generate 6x15")
need(len(sg["cards"]) > 0 and sum(x["qty"] for x in sg["cards"]) == 90, "sealed pool copies")
sb = load("sealed_build.json")
need(sb["deck_id"] == 2 and sb["plan"]["total_cards"] == 40, f"sealed build {sb}")
need(sum(x["qty"] for x in sb["plan"]["main"]) == 40, "sealed build main 40")

dash = load("dashboard.json")
byv = {v["vendor"]: v for v in dash["collection"]["by_vendor"]}
need(len(byv) == 3, "dashboard three vendor columns")
need(byv["tcgplayer"]["total_cents"] == 4360 and byv["tcgplayer"]["missing"] == [], f"dashboard tcg total {byv['tcgplayer']}")
need(byv["cardkingdom"]["total_cents"] is None, "cardkingdom missing foil must not be zero-costed")
need(any(m["name"] == "Sol Ring" and m["finish"] == "foil" for m in byv["cardkingdom"]["missing"]), "cardkingdom missing foil listed")

ac = load("alert_create.json")
need(ac["alert"]["id"] == 1 and ac["alert"]["triggered"] is False, "alert create")
ae0 = load("alert_eval0.json")
need(ae0["evaluated"] == 1 and len(ae0["fired"]) == 0, f"alert eval at 250 {ae0}")
ps = load("price_set.json")
need(ps["object"] == "price_entry" and ps["entry"]["price_cents"] == 350, f"price set {ps}")
ae1 = load("alert_eval1.json")
need(len(ae1["fired"]) == 1 and ae1["fired"][0]["id"] == 1 and ae1["fired"][0]["current_price_cents"] == 350, f"alert fire at 350 {ae1}")
ae2 = load("alert_eval2.json")
need(len(ae2["fired"]) == 0, "alert must not refire while staying above")

pr = load("providers.json")
need(pr["total"] == 7 and pr["network"] == "disabled" and len(pr["kinds"]) == 5, f"providers {pr}")
pc = load("provider_cache.json")
need(pc["action"] == "cache_refresh" and len(pc["sha256"]) == 64, f"provider cache run {pc}")
pn = load("provider_notify.json")
need(pn["recorded_id"] >= 1, f"provider notification {pn}")
perr = open(f"{cli}/err_provider.err").read()
need("source_refused" in perr, "provider refusal message missing source_refused")

al = load("accounts_alice.json")
need(al["account"]["id"] == 1 and al["account"]["username"] == "alice" and len(al["account"]["token"]) == 64, "alice account token")
bob = load("accounts_bob.json")
need(bob["account"]["id"] == 2 and bob["account"]["username"] == "bob", "bob account")
need("bad_request" in open(f"{cli}/err_account.err").read(), "duplicate account error code")

wl = load("wishlist_add.json")
need(wl["item"]["target_cents"] == 800 and wl["item"]["notes"] == "gate", "wishlist add")
wll = load("wishlist_list.json")
need(wll["total_rows"] == 1 and wll["total_copies"] == 1, "wishlist list")
sa = load("stock_add.json")
need(sa["item"]["id"] == 1 and sa["item"]["ask_cents"] == 300 and sa["item"]["quantity"] == 2, "stock add")
s0 = load("store0.json")
need(s0["total"] == 1 and s0["listings"][0]["price_cents"] == 300 and s0["listings"][0]["price_source"] == "ask", "store listing")
buy = load("store_buy.json")
need(buy["total_cents"] == 300 and buy["items"][0]["name"] == "Sol Ring", "store buy")
s1 = load("store1.json")
need(s1["total"] == 1 and s1["listings"][0]["quantity"] == 1, "stock decremented")
orders = load("orders.json")
need(orders["total"] == 1 and orders["orders"][0]["account_id"] == 1, "orders list")
tp = load("trade_propose.json")
need(tp["id"] == 1 and tp["status"] == "open" and tp["offer"][0]["name"] == "Sol Ring", "trade propose")
tl = load("trades_list.json")
need(tl["total"] == 1, "trades list")
ta = load("trade_accept.json")
need(ta["status"] == "accepted", "trade accept")
need("bad_request" in open(f"{cli}/err_trade.err").read(), "accepted trade re-accept error")
need("bad_query" in open(f"{cli}/err_search.err").read(), "search error code")
need("bad_request" in open(f"{cli}/err_stock.err").read(), "stock error code")
need("bad_query" in open(f"{cli}/err_deck_add.err").read() and "unknown_card" in open(f"{cli}/err_deck_add.err").read(), "deck add unknown_card")
need("bad_request" in open(f"{cli}/err_price.err").read(), "price finish error")

meta = load("snapshot_export.json")
need(meta["object"] == "snapshot_export", f"snapshot export meta {meta}")
snap = json.load(open(f"{smoke}/snapshot.json"))
need(snap["schema"] == "port-p19-mtgdesktopcompanion.snapshot.v1", "snapshot schema")
need(len(snap["cards"]) == 33 and len(snap["providers"]) == 7 and len(snap["prices"]) == 101, "snapshot contents")

prov = load("provenance.json")
need(prov["imports"] >= 2 and len(prov["records"]) >= 6, f"provenance imports {prov.get('imports')}")
need(len(prov["fixtures"]) == 4 and len(prov["embedded_fixture_sha256"]) == 64, "provenance fixtures")
need("clean-room" in prov["notice"] and "No scraping" in prov["notice"], "notice text in provenance")

st = load("stats.json")
need(st["cards"] == 33 and st["prices"] == 101 and st["formats"] == 3 and st["providers"] == 7, f"stats {st}")
need(st["collection_rows"] == 7 and st["collection_copies"] == 21 and st["decks"] == 2 and st["accounts"] == 2 and st["trades"] == 1 and st["alerts"] == 1, f"stats counts {st}")
need(st["routes"] == 47 and st["stock_rows"] == 1 and st["wishlist_rows"] == 1 and st["orders"] == 1, f"stats routes/aux {st}")
need(st["cache_entries"] == 1 and st["notifications"] == 1, f"stats cache/notifications {st}")
print("CLI smoke assertions: PASS")
PY

step "HTTP smoke walk + restart persistence"
PORT="$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1]); s.close()')"
"$BIN" serve --data-dir "$DATA" --addr "127.0.0.1:$PORT" > "$SMOKE/server1.log" 2>&1 &
SERVER_PID=$!
for _ in $(seq 1 60); do
  curl -fsS "http://127.0.0.1:$PORT/healthz" >/dev/null 2>&1 && break
  kill -0 "$SERVER_PID" 2>/dev/null || fail "server exited early: $(tail -5 "$SMOKE/server1.log")"
  sleep 0.1
done
curl -fsS "http://127.0.0.1:$PORT/healthz" >/dev/null || fail "server did not become healthy"

python3 - "$PORT" "$FIX/deck-mtga.txt" "$SMOKE/http_probe.out" <<'PY'
import json, sys, urllib.request, urllib.error
port, deck_file, out_file = sys.argv[1], sys.argv[2], sys.argv[3]
base = "http://127.0.0.1:" + port
def req(method, path, body=None, raw=False):
    data = None
    headers = {}
    if body is not None:
        data = json.dumps(body).encode()
        headers["Content-Type"] = "application/json"
    r = urllib.request.Request(base + path, data=data, headers=headers, method=method)
    try:
        with urllib.request.urlopen(r) as resp:
            b = resp.read()
            return resp.status, (b.decode() if raw else json.loads(b))
    except urllib.error.HTTPError as e:
        b = e.read()
        try:
            parsed = json.loads(b)
        except Exception:
            parsed = b.decode()
        return e.code, (parsed if not raw else str(parsed))
def need(cond, msg):
    if not cond:
        raise SystemExit("HTTP smoke assertion failed: " + msg)
def ok(method, path, body=None, raw=False):
    s, b = req(method, path, body, raw)
    need(s == 200, f"{method} {path} -> {s}: {str(b)[:300]}")
    return b
def err(method, path, body=None, expect_code=None, expect_status=None):
    s, b = req(method, path, body)
    need(expect_status is None or s == expect_status, f"{method} {path} status {s} != {expect_status}: {b}")
    need(expect_code is None or (isinstance(b, dict) and b.get("code") == expect_code), f"{method} {path} code {b}")
    return b

lines = []
def note(msg):
    lines.append(msg)
    print(msg)

h = ok("GET", "/healthz")
need(h["status"] == "ok" and h["port"] == "p19-mtgdesktopcompanion", "health port/status")
need(h["runtime"] == "rust-single-binary" and h["version"] == "0.1.0", "health runtime/version")
need(h["network"] == "disabled" and h["scraping"] == "disabled", "health policy flags")
need(h["routes"] == 47 and h["cards"] == 33 and h["prices"] == 101 and h["providers"] == 7, f"health catalogue {h}")
need(h["collection_rows"] == 7 and h["decks"] == 2 and h["accounts"] == 2 and h["trades"] == 1 and h["alerts"] == 1, f"health counts {h}")
need(h["ui_assets"] >= 3 and len(h["fixture_sha256"]) == 64, "health assets/fixture hash")
note("GET /healthz: ok (routes=47 cards=33 collection_rows=7 decks=2)")

html = ok("GET", "/", raw=True)
need("P19 MTG Desktop Companion" in html, "UI title")
need("<form" in html and "<label" in html and "aria-" in html, "UI forms/labels/aria")
need("Skip to main content" in html and "Keyboard workflow" in html, "UI accessibility/keyboard")
need("/app.js" in html and "/style.css" in html, "UI assets referenced")
js = ok("GET", "/app.js", raw=True)
css = ok("GET", "/style.css", raw=True)
for tok in ["/api/search", "/api/collection", "/api/decks", "/api/dashboard", "keydown", "Escape", "/api/trades", "/api/providers"]:
    need(tok in js, f"app.js missing {tok}")
need("focus-visible" in css and "skip-link" in css, "css focus/skip")
for asset in (html, js, css):
    need("http://" not in asset and "https://" not in asset, "external URL found in embedded asset")
for page in ["/collection", "/search", "/decks", "/prices", "/wishlist", "/stock", "/trades", "/shop", "/admin"]:
    p = ok("GET", page, raw=True)
    need("P19 MTG Desktop Companion" in p, f"section page {page}")
note("GET / + /app.js + /style.css + 9 section pages: ok (no external URLs)")

col = ok("GET", "/api/collection")
need(col["total_rows"] == 7 and col["total_copies"] == 21, f"collection counts {col['total_rows']}/{col['total_copies']}")
need(col["finishes"] == {"normal": 5, "foil": 2, "etched": 0}, f"collection finishes {col['finishes']}")
decks = ok("GET", "/api/decks")
need(decks["total"] == 2, "decks total before HTTP writes")
srch = ok("POST", "/api/search", {"q": "color:R cmc<=1", "limit": 50})
need([c["name"] for c in srch["cards"]] == ["Lightning Bolt", "Ragavan, Nimble Pilferer", "Shock"], f"search R cmc<=1 {srch['cards']}")
dash = ok("GET", "/api/dashboard")
byv = {v["vendor"]: v for v in dash["collection"]["by_vendor"]}
need(byv["tcgplayer"]["total_cents"] == 4460, f"dashboard tcg after CLI price update {byv['tcgplayer']}")
need(byv["cardkingdom"]["total_cents"] is None, "dashboard cardkingdom missing foil")
prov = ok("GET", "/api/providers")
need(prov["total"] == 7 and prov["network"] == "disabled", "providers HTTP")
need(ok("GET", "/api/plugins")["total"] == 7, "plugins alias")
sample = ok("GET", "/api/sample-deck", raw=True)
need("Lightning Bolt (M10) 146" in sample, "sample deck endpoint")
ok("GET", "/api/sample-collection", raw=True)

imp = ok("POST", "/api/collection/import", {"csv": "name,set_code,collector_number,foil,etched,condition,quantity\nOpt,ELD,59,false,false,NM,1\n", "source": "smoke:http"})
need(imp["rows"] == 1 and imp["total_copies"] == 1 and imp["unique_rows"] == 1, f"import Opt {imp}")
col = ok("GET", "/api/collection")
need(col["total_rows"] == 7 and col["total_copies"] == 22, "collection upsert merges Opt row")
err("POST", "/api/collection/import", {"csv": "bad,header\n1,2\n"}, "bad_query", 400)

text = open(deck_file).read()
di = ok("POST", "/api/decks/import", {"name": "HTTP Deck", "format": "auto", "text": text, "mode": "constructed", "deck_format": "modern", "source": "smoke:http"})
need(di["deck_id"] == 3 and di["detected_format"] == "mtga" and di["total_cards"] == 50, f"HTTP deck import {di}")
d3 = ok("GET", "/api/decks/3")
need(len(d3["cards"]) == 13, "deck 3 cards")
need(ok("GET", "/api/decks/3/stats")["stats"]["main_count"] == 46, "deck 3 stats")
leg = ok("GET", "/api/decks/3/legality?format=modern")
need(leg["report"]["legal"] is False and any(i["code"] == "banned" for i in leg["report"]["issues"]), "deck 3 legality")
expo = ok("GET", "/api/decks/3/export?format=mtga")
need("Lightning Bolt (M10) 146" in expo["content"] and "Path to Exile (MH2) 27" in expo["content"] and expo["bytes"] > 0, "deck 3 export")
added = ok("POST", "/api/decks/3/cards", {"name": "Opt", "set": "ELD", "qty": 2, "board": "main"})
need(added["card"]["name"] == "Opt" and added["card"]["qty"] == 2, f"deck add card {added}")
removed = ok("DELETE", "/api/decks/3/cards?name=Opt&board=main")
need(removed["removed"] == 1, f"deck remove card {removed}")
note("HTTP deck import/stats/legality/export/add/remove: ok")

o0 = ok("POST", "/api/alerts", {"card_name": "Opt", "set_code": "ELD", "vendor": "tcgplayer", "direction": "below", "threshold_cents": 15})
need(o0["alert"]["id"] == 2 and o0["alert"]["direction"] == "below", "HTTP alert create")
ev0 = ok("POST", "/api/alerts/evaluate", {})
need(ev0["evaluated"] == 2 and len(ev0["fired"]) == 0, f"HTTP alert eval before price {ev0}")
ok("POST", "/api/prices", {"card_name": "Opt", "set_code": "ELD", "vendor": "tcgplayer", "price_cents": 10, "currency": "USD", "finish": "normal"})
ev1 = ok("POST", "/api/alerts/evaluate", {})
need(len(ev1["fired"]) == 1 and ev1["fired"][0]["card_name"] == "Opt", f"HTTP alert fires below {ev1}")
ev2 = ok("POST", "/api/alerts/evaluate", {})
need(len(ev2["fired"]) == 0, "HTTP alert no refire")
note("HTTP alerts below-threshold crossing + price set: ok")

sg = ok("POST", "/api/sealed/generate", {"seed": "42", "set_code": "M21", "boosters": 1})
need(sg["total_cards"] == 15 and len(sg["boosters"]) == 1, "HTTP sealed generate")
sbuild = ok("POST", "/api/sealed/build", {"seed": "42", "set_code": "M21", "boosters": 6, "name": "HTTP Sealed"})
need(sbuild["deck_id"] == 4 and sbuild["plan"]["total_cards"] == 40, f"HTTP sealed build {sbuild}")
need(ok("GET", "/api/decks")["total"] == 4, "decks after HTTP sealed build")

stk = ok("POST", "/api/stock", {"name": "Opt", "set_code": "ELD", "collector_number": "59", "quantity": 1, "ask_cents": 25, "condition": "NM"})
need(stk["item"]["id"] == 2, f"HTTP stock add {stk}")
store = ok("GET", "/api/store")
need(store["total"] == 2, f"store listings {store['total']}")
order = ok("POST", "/api/store/orders", {"account_id": 1, "items": [{"stock_id": 1, "quantity": 1}]})
need(order["total_cents"] == 300 and order["account_id"] == 1, f"HTTP store order {order}")
store = ok("GET", "/api/store")
need(store["total"] == 1 and store["listings"][0]["name"] == "Opt" and store["listings"][0]["price_cents"] == 25, "store after depletion")
orders = ok("GET", "/api/store/orders")
need(orders["total"] == 2, "orders total after HTTP order")
err("POST", "/api/store/orders", {"account_id": 1, "items": [{"stock_id": 1, "quantity": 1}]}, "not_found", 404)

acc = ok("POST", "/api/accounts", {"username": "carol"})
need(acc["account"]["id"] == 3 and acc["account"]["username"] == "carol", "HTTP account create")
need(ok("GET", "/api/accounts")["total"] == 3, "accounts total")
err("POST", "/api/accounts", {"username": "carol"}, "bad_request", 400)
tr = ok("POST", "/api/trades", {"from_account_id": 1, "to_account_id": 3, "offer": "Sol Ring:1", "request": "Opt:1"})
need(tr["id"] == 2 and tr["status"] == "open", f"HTTP trade {tr}")
tacc = ok("POST", "/api/trades/2/accept", {})
need(tacc["status"] == "accepted", "HTTP trade accept")
err("POST", "/api/trades/2/accept", {}, "bad_request", 400)
need(ok("GET", "/api/trades")["total"] == 2, "trades total")

wl = ok("POST", "/api/wishlist", {"name": "Shock", "set_code": "M21", "quantity": 1})
need(wl["item"]["id"] == 2 and wl["item"]["name"] == "Shock", "HTTP wishlist add")
need(ok("GET", "/api/wishlist")["total_rows"] == 2, "wishlist total")
run = ok("POST", "/api/providers/local-notifications/run", {"message": "http notice"})
need(run["recorded_id"] >= 1, f"HTTP provider notify {run}")
prun = ok("POST", "/api/providers/fixture-cache/run", {})
need(len(prun["sha256"]) == 64, f"HTTP provider cache run {prun}")
err("POST", "/api/providers/remote-scryfall/toggle", {"enabled": True}, "source_refused", 400)

err("POST", "/api/search", {"q": "bogus:value"}, "bad_query", 400)
err("GET", "/api/nope", None, "not_found", 404)
err("GET", "/api/decks/999", None, "not_found", 404)
err("POST", "/api/sealed/generate", {"seed": "42", "set_code": "M21", "boosters": 13}, "bad_query", 400)
err("POST", "/api/stock", {"name": "Opt", "quantity": 0}, "bad_request", 400)

note("HTTP stock/store/accounts/trades/wishlist/providers/errors: ok")

h2 = ok("GET", "/healthz")
need(h2["collection_rows"] == 7 and h2["decks"] == 4 and h2["accounts"] == 3 and h2["trades"] == 2 and h2["alerts"] == 2, f"health after HTTP writes {h2}")
open(out_file, "w").write("\n".join(lines) + "\n")
print("HTTP smoke assertions: PASS")
PY

kill "$SERVER_PID" 2>/dev/null || true
wait "$SERVER_PID" 2>/dev/null || true
SERVER_PID=""
step "restart persistence check"
"$BIN" serve --data-dir "$DATA" --addr "127.0.0.1:$PORT" > "$SMOKE/server2.log" 2>&1 &
SERVER_PID=$!
for _ in $(seq 1 60); do
  curl -fsS "http://127.0.0.1:$PORT/healthz" >/dev/null 2>&1 && break
  kill -0 "$SERVER_PID" 2>/dev/null || fail "restart server exited early: $(tail -5 "$SMOKE/server2.log")"
  sleep 0.1
done
python3 - "$PORT" <<'PY'
import json, sys, urllib.request
base = "http://127.0.0.1:" + sys.argv[1]
def get(path):
    with urllib.request.urlopen(base + path) as r:
        return json.loads(r.read())
def need(c, m):
    if not c: raise SystemExit("restart assertion failed: " + m)
h = get("/healthz")
need(h["status"] == "ok" and h["collection_rows"] == 7 and h["decks"] == 4, f"health after restart {h}")
need(h["accounts"] == 3 and h["trades"] == 2 and h["alerts"] == 2 and h["cards"] == 33 and h["routes"] == 47, f"health counts after restart {h}")
col = get("/api/collection")
need(col["total_rows"] == 7 and col["total_copies"] == 22, f"collection persisted {col['total_rows']}/{col['total_copies']}")
store = get("/api/store")
need(store["total"] == 1 and store["listings"][0]["name"] == "Opt", "store listing persisted")
orders = get("/api/store/orders")
need(orders["total"] == 2, "orders persisted")
wl = get("/api/wishlist")
need(wl["total_rows"] == 2, "wishlist persisted")
decks = get("/api/decks")
need(decks["total"] == 4, "decks persisted")
trades = get("/api/trades")
need(trades["total"] == 2 and all(t["status"] == "accepted" for t in trades["trades"]), "trades persisted accepted")
print("restart persistence assertions: PASS")
PY
kill "$SERVER_PID" 2>/dev/null || true
wait "$SERVER_PID" 2>/dev/null || true
SERVER_PID=""

step "mutation battery"
MUT_OUT="$(bash "$ROOT/scripts/mutate-p19-mtgdesktopcompanion.sh")"
echo "$MUT_OUT"
echo "$MUT_OUT" | grep -q "mutation battery: 10/10 killed" || fail "mutation battery did not kill all 10 mutants"

step "done"
echo "parity: $PARITY (17 rows: 16 pass, 1 blocked P19-17)"
echo "P19 gate: PASS"
