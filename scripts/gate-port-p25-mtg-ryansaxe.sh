#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
PORT_ID="p25-mtg-ryansaxe"
BIN_NAME="port-p25-mtg-ryansaxe"
CRATE="crates/port-p25-mtg-ryansaxe"

echo "== parity matrix =="
python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P25-mtg-ryansaxe.csv')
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
expected = [f'P25-{i:02d}' for i in range(1, 13)]
if ids != expected:
    sys.exit(f'expected 12 inventory rows P25-01..P25-12, got {ids}')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out={sum(r["status"]=="out-of-scope" for r in rows)}')
for r in rows:
    if r['status'] != 'pass':
        print(f'  {r["status"]}: {r["id"]} -> {r["evidence"][:120]}')
PY

echo "== fixture hashes =="
sha256sum "$CRATE/fixtures/expansion.json" "$CRATE/fixtures/draft-data.csv" "$CRATE/fixtures/game-data.csv" "$CRATE/fixtures/ratings.csv" "$CRATE/migrations/0001_init.sql"

echo "== unit tests =="
cargo test -p "$BIN_NAME" --quiet

echo "== release build =="
cargo build --release -p "$BIN_NAME"
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/$BIN_NAME"
test -x "$BIN"

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p25-smoke.XXXXXX")"
cleanup() {
  rm -rf "$SMOKE_DIR"
}
trap cleanup EXIT

echo "== CLI smoke (actual release binary) =="
python3 - "$BIN" "$SMOKE_DIR" "$CRATE" <<'PY'
import hashlib, json, os, stat, subprocess, sys
from pathlib import Path

bin_path, smoke, crate = sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3])
data = smoke / "data"
fixture_expansion = crate / "fixtures/expansion.json"
fixture_draft = crate / "fixtures/draft-data.csv"
fixture_game = crate / "fixtures/game-data.csv"
fixture_ratings = crate / "fixtures/ratings.csv"

def sha(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()

def run(args, check=True, data_dir=data):
    cp = subprocess.run([bin_path, "--data-dir", str(data_dir)] + args,
                        capture_output=True, text=True)
    if check and cp.returncode != 0:
        raise AssertionError(f"command failed {args}: rc={cp.returncode}\n{cp.stdout}\n{cp.stderr}")
    return cp

def jsonrun(args, data_dir=data):
    cp = run(args, data_dir=data_dir)
    return json.loads(cp.stdout)

# version / headless / initial seeded state
ver = subprocess.check_output([bin_path, "--version"], text=True).strip()
assert ver.startswith("port-p25-mtg-ryansaxe "), ver
stats0 = jsonrun(["--headless", "stats"])
assert stats0["cards"] == 31 and stats0["ratings"] == 28 and stats0["picks"] == 92, stats0
assert stats0["decks"] == 2 and stats0["models"] == 2 and stats0["imports"] == 0, stats0
assert stats0["feature_dim"] == 45 and stats0["scraping"] == "refused", stats0
assert stats0["python_runtime"] is False and stats0["offline"] is True, stats0
assert stats0["fixture_sha256"] == sha(fixture_expansion), stats0

# feature extraction CLI (JSON + CSV)
features = jsonrun(["features", "--format", "json"])
assert features["object"] == "features" and features["dim"] == 45 and features["count"] == 32, features.keys()
assert "gih_wr" in features["columns"] and "bias" in features["columns"], features["columns"]
for r in features["rows"]:
    assert len(r["values"]) == 45 and all(isinstance(v, (int, float)) and v == v for v in r["values"])
feat_csv = run(["features", "--format", "csv"]).stdout
assert feat_csv.startswith("idx,name,gih_wr"), feat_csv[:80]
assert len(feat_csv.strip().splitlines()) == 33
print("CLI features PASS (JSON dim=45 x 32 rows; CSV header+32 rows)")

cards = jsonrun(["cards"])
assert cards["total"] == 31 and cards["cards"][0]["name"] == "plains", cards["cards"][0]
assert any(c["flip"] > 0 for c in cards["cards"]), "flip feature missing"
ratings = jsonrun(["ratings"])
assert ratings["total"] == 28

explore = jsonrun(["explore", "--format", "json"])
assert explore["object"] == "explore" and len(explore["colors"]) == 5, explore["colors"]
assert explore["draft"]["pick_count"] == 92 and explore["draft"]["draft_count"] >= 2, explore["draft"]
assert explore["draft"]["importance_mean"] > 0, explore["draft"]
explore_txt = run(["explore", "--format", "text"]).stdout
assert "Ratings:" in explore_txt and "Draft picks:" in explore_txt
print("CLI explore PASS (json + text, 92 picks, 5 colors)")

# visualisation
svg = run(["viz", "--chart", "colors", "--format", "svg"]).stdout
assert svg.startswith("<svg xmlns=") and svg.strip().endswith("</svg>"), svg[:80]
ascii_art = run(["viz", "--chart", "cmc", "--format", "ascii"]).stdout
assert ascii_art.strip(), "empty ascii chart"
out_path = smoke / "viz.json"
vmeta = jsonrun(["viz", "--chart", "picks", "--format", "json", "--out", str(out_path)])
assert vmeta["object"] == "viz_written" and out_path.exists() and json.loads(out_path.read_text())["chart"] == "picks", vmeta
assert (out_path.stat().st_mode & 0o777) == 0o600, oct(out_path.stat().st_mode)
print("CLI viz PASS (svg/ascii/json file 0600)")

# draft recommendation + deterministic simulation
rec = jsonrun(["recommend", "--pack", "Opt,Shock,Lightning Strike,Divination", "--pool", "Shock,Lightning Strike", "--position", "2"])
assert rec["object"] == "recommendation" and rec["pack_size"] == 4, rec
assert rec["recommended"] in {"opt", "shock", "lightning strike", "divination"}, rec
scores = [r["score"] for r in rec["ranked"]]
assert scores == sorted(scores, reverse=True), scores
rec_infer = jsonrun(["infer", "--pack", "Opt,Shock,Lightning Strike,Divination", "--pool", "Shock,Lightning Strike", "--position", "2"])
assert rec == rec_infer, "alias infer differs from recommend"
sim1 = jsonrun(["draft-sim", "--seed", "42", "--seats", "8", "--packs", "3", "--picks-per-pack", "14"])
sim2 = jsonrun(["draft-sim", "--seed", "42", "--seats", "8", "--packs", "3", "--picks-per-pack", "14"])
assert sim1 == sim2, "draft-sim not deterministic"
assert sim1["object"] == "draft_sim" and sim1["total_picks"] == 336 and len(sim1["final_pools"]) == 8, sim1.keys()
assert all(sum(c["count"] for c in p["cards"]) == p["size"] == 42 for p in sim1["final_pools"])
print("CLI recommend/draft-sim PASS (deterministic, 336 picks, 8 pools)")

# deckbuilder helper: draft-id, inline pool, pool file
bd1 = jsonrun(["build-deck", "--draft-id", "d1"])
assert bd1["object"] == "deck_build" and bd1["total"] == 40 and bd1["spells"] == 23 and bd1["basics"] == 17, bd1
assert bd1["text"].startswith("DECK\n\n") and "\nSIDEBOARD\n\n" in bd1["text"]
pool_file = smoke / "pool.txt"
pool_file.write_text("2 Lightning Strike\n2 Shock\n2 Opt\n2 Divination\n2 Tarmogoyf\n2 Abrupt Decay\n")
bd2 = jsonrun(["build-deck", "--pool", "2 Shock, 2 Lightning Strike, 2 Opt, 2 Divination, 2 Tarmogoyf, 2 Abrupt Decay"])
bd3 = jsonrun(["build-deck", "--pool-file", str(pool_file)])
assert bd2["total"] == 40 and bd3["total"] == 40, (bd2["total"], bd3["total"])
deck_out = smoke / "deck.txt"
bd4 = jsonrun(["build-deck", "--draft-id", "d1", "--out", str(deck_out)])
assert deck_out.read_text() == bd4["text"]
print("CLI build-deck PASS (draft-id/pool/pool-file, 40 cards: 23 spells + 17 basics)")

# eval deterministic
ev1 = jsonrun(["eval"])
ev2 = jsonrun(["eval"])
assert ev1 == ev2, "eval not deterministic"
assert ev1["object"] == "eval" and ev1["drafter"]["top1"] > 0 and ev1["builder"]["evaluated"] == 2, ev1
assert ev1["runtime"] == "rust-inference-only" and ev1["deterministic"] is True

# training CLI determinism and model artifacts
m1_path, m2_path = smoke / "draft_model_1.json", smoke / "draft_model_2.json"
td1 = jsonrun(["train-drafter", "--epochs", "1", "--model_name", str(m1_path)])
td2 = jsonrun(["train-drafter", "--epochs", "1", "--model_name", str(m2_path)])
assert td1["object"] == "train_drafter" and td1["weights"] == 26, td1
assert td1["sha256"] == td2["sha256"] and m1_path.read_bytes() == m2_path.read_bytes(), "train-drafter not deterministic"
assert td1["metrics"]["top1"] > 0 and td1["metadata"]["runtime"] == "rust-inference-only"
assert (m1_path.stat().st_mode & 0o777) == 0o600
b1_path, b2_path = smoke / "builder_model_1.json", smoke / "builder_model_2.json"
tb1 = jsonrun(["train-builder", "--epochs", "1", "--model_name", str(b1_path)])
tb2 = jsonrun(["train-builder", "--epochs", "1", "--model_name", str(b2_path)])
assert tb1["object"] == "train_builder" and tb1["weights"] == 26, tb1
assert tb1["sha256"] == tb2["sha256"] and b1_path.read_bytes() == b2_path.read_bytes(), "train-builder not deterministic"
assert tb1["metrics"]["evaluated"] == 2 and tb1["metadata"]["runtime"] == "rust-inference-only"
# trained model can be loaded back via --model
rec_model = jsonrun(["recommend", "--pack", "Opt,Shock", "--pool", "", "--model", str(m1_path)])
assert rec_model["recommended"] in {"opt", "shock"}, rec_model
bd_model = jsonrun(["build-deck", "--draft-id", "d1", "--model", str(b1_path)])
assert bd_model["total"] == 40
print("CLI training/eval PASS (deterministic models, sha256 equal, 0600 artifacts, --model reload)")

# preprocess artifact
artifact = smoke / "expansion.json"
pre = jsonrun(["preprocess", "--expansion", "p25", "--expansion_fname", str(artifact)])
assert pre["object"] == "preprocess" and pre["feature_dim"] == 45 and pre["cards"] == 31, pre
assert artifact.exists() and pre["sha256"] == sha(artifact)
art = json.loads(artifact.read_text())
assert art["schema"] == "port-p25-mtg-ryansaxe.expansion_artifact.v1" and art["schema"]
assert art["fixture_sha256"] == sha(fixture_expansion)
print("CLI preprocess PASS (JSON artifact, score artifact provenance)")

# sources / models / provenance
srcs = jsonrun(["sources"])
assert srcs["scraping"] == "refused" and srcs["network"] is False and srcs["python_runtime"] is False
by_name = {s["name"]: s for s in srcs["sources"]}
assert by_name["17lands_api"]["enabled"] is False and by_name["17lands_scrape"]["enabled"] is False
assert by_name["user_import"]["enabled"] is True and by_name["fixture"]["enabled"] is True
models = jsonrun(["models"])
assert models["total"] == 2 and {m["kind"] for m in models["models"]} == {"drafter", "builder"}, models
prov = jsonrun(["provenance"])
assert prov["object"] == "provenance" and prov["network"] is False
assert prov["embedded_fixture_sha256"] == sha(fixture_expansion)
assert prov["fixtures"]["draft-data.csv"] == sha(fixture_draft)
assert prov["fixtures"]["game-data.csv"] == sha(fixture_game)
assert prov["fixtures"]["ratings.csv"] == sha(fixture_ratings)
record_sources = {r["source"] for r in prov["records"]}
for expected in ["embedded:fixtures/expansion.json", "embedded:fixtures/draft-data.csv", "embedded:fixtures/game-data.csv", "embedded:fixtures/ratings.csv"]:
    assert expected in record_sources, (expected, record_sources)
assert "clean-room" in prov["notice"].lower(), prov["notice"][:120]
print("CLI sources/models/provenance PASS (4 embedded fixture hashes + notice)")

# permitted import + global --import/--export
user_ratings = smoke / "user-ratings.csv"
user_ratings.write_text("name,color,gih_wr,alsa,iwd,game_count\nOpt,U,0.561,5.9,0.021,21000\n")
imp = jsonrun(["import-data", str(user_ratings), "--kind", "auto", "--source", "user_import"])
assert imp["object"] == "import" and imp["kind"] == "ratings" and imp["rows"] == 1, imp
assert imp["sha256"] == sha(user_ratings)
gimp = jsonrun(["--headless", "--import", str(fixture_draft)])
assert gimp["kind"] == "draft" and gimp["rows"] == 8, gimp
exp_path = smoke / "export.json"
gmeta = jsonrun(["--headless", "--export", str(exp_path)])
assert gmeta["object"] == "export" and Path(exp_path).exists() and (Path(exp_path).stat().st_mode & 0o777) == 0o600
snapshot = json.loads(Path(exp_path).read_text())
assert snapshot["schema"] == "port-p25-mtg-ryansaxe.export.v1", snapshot["schema"]
assert len(snapshot["cards"]) == 31 and len(snapshot["ratings"]) == 28 and len(snapshot["picks"]) == 92 and len(snapshot["decks"]) == 2 and len(snapshot["models"]) == 2
exp2 = smoke / "export2.json"
exmeta = jsonrun(["export", str(exp2)])
assert exmeta["exported"] == {"cards": 31, "ratings": 28, "picks": 92, "decks": 2, "models": 2}, exmeta
stats1 = jsonrun(["stats"])
assert stats1["imports"] == 2, stats1
prov1 = jsonrun(["provenance"])
assert prov1["imports"] == 2, prov1["imports"]
assert any("draft-data.csv" in r["source"] for r in prov1["records"])
print("CLI import/export PASS (ratings user import, global --import/--export, provenance, stats)")

# error exit codes: 1 for runtime/validation/refusal, 2 for usage
set_codes = []
for args in [
    ["import-data", str(smoke / "missing.csv")],
    ["import-data", str(user_ratings), "--source", "17lands_api"],
    ["import-data", str(user_ratings), "--source", "17lands_scrape"],
    ["--headless", "--import", "https://www.17lands.com/data/draft?draft_id=abc"],
    ["features", "--format", "bogus"],
    ["viz", "--chart", "bogus", "--format", "svg"],
    ["build-deck", "--draft-id", "nope"],
]:
    cp = run(args, check=False)
    assert cp.returncode == 1, (args, cp.returncode, cp.stderr)
    if "17lands" in " ".join(args) or "https://" in " ".join(args):
        assert "source_refused" in cp.stderr, (args, cp.stderr)
usage = subprocess.run([bin_path, "--definitely-bogus-flag"], capture_output=True, text=True)
assert usage.returncode == 2, usage.returncode
print("CLI exit codes PASS (0 success; 1 validation/refusal; 2 usage)")

# persistence across process restart (new process, same --data-dir)
stats_re = jsonrun(["stats"])
assert stats_re["imports"] == 2 and stats_re["models"] == 2 and stats_re["cards"] == 31
print("CLI sqlite persistence PASS")

# mutation-proof markers expected in provenance.jsonl
prov_text = (data / "provenance.jsonl").read_text()
assert "embedded:fixtures/draft-data.csv" in prov_text
assert "network" not in prov_text or "http" not in prov_text.lower()
PY

echo "== HTTP smoke (actual release binary, UI/assets/API/restart) =="
python3 - "$BIN" "$SMOKE_DIR" "$CRATE" <<'PY'
import hashlib, json, socket, subprocess, sys, time, urllib.request, urllib.error
from pathlib import Path

bin_path, smoke, crate = sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3])
data = smoke / "http-data"
fixture_expansion = (crate / "fixtures/expansion.json").read_bytes()
fixture_draft = (crate / "fixtures/draft-data.csv").read_bytes()
fixture_sha = hashlib.sha256(fixture_expansion).hexdigest()

def free_port():
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    p = s.getsockname()[1]
    s.close()
    return p

class Server:
    def __init__(self):
        self.port = free_port()
        self.log = open(smoke / f"server-{self.port}.log", "w")
        self.proc = subprocess.Popen(
            [bin_path, "--headless", "--data-dir", str(data), "serve", "--addr", f"127.0.0.1:{self.port}"],
            stdout=self.log, stderr=subprocess.STDOUT)
        deadline = time.time() + 20
        while time.time() < deadline:
            try:
                st, _, _ = self.req("/healthz")
                if st == 200:
                    return
            except Exception:
                time.sleep(0.15)
        self.close()
        raise RuntimeError("server did not start: " + (smoke / f"server-{self.port}.log").read_text()[-2000:])

    def req(self, path, method="GET", body=None):
        url = f"http://127.0.0.1:{self.port}{path}"
        data_bytes = None
        headers = {}
        if body is not None:
            data_bytes = json.dumps(body).encode()
            headers["Content-Type"] = "application/json"
        req = urllib.request.Request(url, data=data_bytes, headers=headers, method=method)
        try:
            with urllib.request.urlopen(req, timeout=15) as r:
                return r.status, r.headers.get("Content-Type", ""), r.read()
        except urllib.error.HTTPError as e:
            return e.code, e.headers.get("Content-Type", ""), e.read()

    def json(self, path, method="GET", body=None, expect=200):
        st, ct, raw = self.req(path, method, body)
        assert st == expect, (path, st, raw[:200])
        assert "application/json" in ct, (path, ct)
        return json.loads(raw)

    def close(self):
        if self.proc and self.proc.poll() is None:
            self.proc.terminate()
            try:
                self.proc.wait(timeout=5)
            except Exception:
                self.proc.kill()
        self.log.close()

srv = Server()
try:
    h = srv.json("/healthz")
    assert h["status"] == "ok" and h["port"] == "p25-mtg-ryansaxe" and h["runtime"] == "rust-single-binary", h
    assert h["cards"] == 31 and h["ratings"] == 28 and h["picks"] == 92 and h["decks"] == 2 and h["models"] == 2, h
    assert h["routes"] == 23 and h["ui_assets"] >= 4, h
    assert h["fixture_sha256"] == fixture_sha and h["scraping"] == "disabled", h
    assert h["offline"] is True and h["python_runtime"] is False, h

    # Embedded UI + assets
    st, ct, raw = srv.req("/")
    html = raw.decode()
    assert st == 200 and "text/html" in ct, (st, ct)
    for marker in ['id="recommend-form"', 'id="pack"', 'id="pool"', 'id="sim-form"', 'id="deck-form"', 'id="deck-source"', 'id="explore-button"', 'id="chart-kind"', 'id="import-form"', 'id="export-button"', 'id="features-button"', 'id="tools-form"', 'id="sources-button"', 'role="tablist"', 'src="/app.js"', 'href="/style.css"', 'class="sub"']:
        assert marker in html, marker
    assert "http://" not in html and "https://" not in html, "UI must not reference external URLs"
    assert "Live Arena draft application UI is out of scope" in html
    assert html.count("<h1") == 1, "UI must expose a single h1"
    st, ct, raw = srv.req("/app.js")
    assert st == 200 and "application/javascript" in ct and b"/api/recommend" in raw and b"/api/build-deck" in raw
    for endpoint in [b"/api/draft-sim", b"/api/explore", b"/api/viz", b"/api/import", b"/api/export", b"/api/features", b"/api/eval", b"/api/train-drafter", b"/api/train-builder", b"/api/preprocess", b"/api/models", b"/api/sources", b"/provenance"]:
        assert endpoint in raw, f"UI script does not wire {endpoint!r}"
    for renderer in [b"renderRecommendation", b"renderSimulation", b"renderDeck", b"renderExplore", b"renderStatus", b"activateTab"]:
        assert renderer in raw, f"UI script missing {renderer!r}"
    st, ct, raw = srv.req("/style.css")
    assert st == 200 and "text/css" in ct and b"focus-visible" in raw
    assert b"prefers-color-scheme: dark" in raw and b"@media (max-width: 820px)" in raw
    print("HTTP UI/assets PASS (embedded HTML/CSS/JS, labels/forms, no external URLs)")

    # stats / sources / provenance
    stats = srv.json("/api/stats")
    assert stats["cards"] == 31 and stats["imports"] == 0 and stats["scraping"] == "refused", stats
    srcs = srv.json("/api/sources")
    assert srcs["scraping"] == "refused" and srcs["network"] is False and srcs["python_runtime"] is False
    prov = srv.json("/provenance")
    assert prov["embedded_fixture_sha256"] == fixture_sha and prov["network"] is False
    assert "clean-room" in prov["notice"].lower() and prov["imports"] == 0
    assert len(prov["records"]) == 6

    # features/cards/ratings/explore/viz
    feats = srv.json("/api/features?format=json")
    assert feats["dim"] == 45 and feats["count"] == 32
    st, ct, raw = srv.req("/api/features?format=csv")
    assert st == 200 and "text/csv" in ct and raw.startswith(b"idx,name,gih_wr"), (st, ct, raw[:40])
    assert srv.json("/api/cards")["total"] == 31
    assert srv.json("/api/ratings")["total"] == 28
    exp = srv.json("/api/explore")
    assert exp["draft"]["pick_count"] == 92 and len(exp["colors"]) == 5
    st, ct, raw = srv.req("/api/viz?chart=colors&format=svg")
    assert st == 200 and "image/svg+xml" in ct and raw.startswith(b"<svg xmlns=") and raw.strip().endswith(b"</svg>")
    st, ct, raw = srv.req("/api/viz?chart=cmc&format=ascii")
    assert st == 200 and "text/plain" in ct and len(raw.strip()) > 0
    assert srv.json("/api/viz?chart=picks&format=json")["chart"] == "picks"
    err = srv.json("/api/viz?chart=nope", expect=400)
    assert err["code"] == "bad_query" and err["object"] == "error", err
    err = srv.json("/api/features?format=bogus", expect=400)
    assert err["code"] == "bad_query"

    # sample fixtures byte-identical to embedded files
    st, ct, raw = srv.req("/api/sample/draft-data")
    assert st == 200 and "text/csv" in ct and raw == fixture_draft
    st, ct, raw = srv.req("/api/sample/expansion")
    assert st == 200 and "application/json" in ct and raw == fixture_expansion
    print("HTTP data/explore/viz/sample PASS (byte-identical fixtures, structured 400s)")

    # POST endpoints
    rec = srv.json("/api/recommend", "POST", {"pack": ["Opt", "Shock", "Lightning Strike"], "pool": ["Shock"], "position": 1})
    assert rec["object"] == "recommendation" and rec["recommended"] in {"opt", "shock", "lightning strike"}
    sim1 = srv.json("/api/draft-sim", "POST", {"seed": 42, "seats": 8, "packs": 3, "picks_per_pack": 14})
    sim2 = srv.json("/api/draft-sim", "POST", {"seed": 42, "seats": 8, "packs": 3, "picks_per_pack": 14})
    assert sim1 == sim2 and sim1["total_picks"] == 336, sim1.keys()
    bd = srv.json("/api/build-deck", "POST", {"pool": "2 Shock, 2 Lightning Strike, 2 Opt, 2 Divination, 2 Tarmogoyf, 2 Abrupt Decay"})
    assert bd["object"] == "deck_build" and bd["total"] == 40, bd
    bd_draft = srv.json("/api/build-deck", "POST", {"draft_id": "d1"})
    assert bd_draft["total"] == 40 and bd_draft["spells"] == 23 and bd_draft["basics"] == 17
    ev = srv.json("/api/eval", "POST", {})
    assert ev["object"] == "eval" and ev["drafter"]["top1"] > 0 and ev["builder"]["evaluated"] == 2
    train = srv.json("/api/train-drafter", "POST", {"epochs": 1})
    assert train["object"] == "train_drafter" and train["weights"] == 26 and train["metadata"]["runtime"] == "rust-inference-only"
    tb = srv.json("/api/train-builder", "POST", {"epochs": 1})
    assert tb["object"] == "train_builder" and tb["weights"] == 26
    pre = srv.json("/api/preprocess", "POST", {})
    assert pre["object"] == "preprocess" and pre["feature_dim"] == 45
    models = srv.json("/api/models")
    assert models["total"] == 2 and {m["kind"] for m in models["models"]} == {"drafter", "builder"}
    export = srv.json("/api/export")
    assert export["schema"] == "port-p25-mtg-ryansaxe.export.v1" and len(export["cards"]) == 31
    print("HTTP POST PASS (recommend/draft-sim/build-deck/eval/train/preprocess)")

    # import refusal + permitted HTTP import
    err = srv.json("/api/import", "POST", {"content": "https://www.17lands.com/data/draft?draft_id=x", "source": "17lands_api"}, expect=400)
    assert err["code"] == "source_refused" and "source_refused" in err["details"]
    err = srv.json("/api/import", "POST", {"content": "name,gih_wr\nOpt,0.5\n", "source": "17lands_scrape"}, expect=400)
    assert err["code"] == "source_refused"
    imp = srv.json("/api/import", "POST", {"content": fixture_draft.decode(), "kind": "auto", "source": "user_import"})
    assert imp["object"] == "import" and imp["kind"] == "draft" and imp["rows"] == 8, imp
    prov_after = srv.json("/provenance")
    assert prov_after["imports"] == 1
    stats_after = srv.json("/api/stats")
    assert stats_after["imports"] == 1 and stats_after["picks"] == 92

    # error shapes
    err = srv.json("/api/recommend", "POST", {"pack": ["Not A Card"]}, expect=400)
    assert err["code"] == "bad_query"
    err = srv.json("/api/recommend", "POST", {}, expect=400)
    assert err["code"] == "bad_request"
    err = srv.json("/api/build-deck", "POST", {"draft_id": "missing"}, expect=404)
    assert err["code"] == "not_found"
    st, _, raw = srv.req("/api/nope")
    assert st == 404 and json.loads(raw)["code"] == "not_found"
    st, ct, raw = srv.req("/api/recommend", "POST", None)
    assert st == 400 and json.loads(raw)["code"] == "bad_request"
    print("HTTP import/refusal/errors PASS")
finally:
    srv.close()

# Restart persistence: same --data-dir, fresh process, fresh port.
srv2 = Server()
try:
    h2 = srv2.json("/healthz")
    assert h2["cards"] == 31 and h2["models"] == 2 and h2["imports"] == 1, h2
    stats2 = srv2.json("/api/stats")
    assert stats2["imports"] == 1 and stats2["cards"] == 31 and stats2["picks"] == 92, stats2
    prov2 = srv2.json("/provenance")
    assert prov2["imports"] == 1 and any(r["source"] == "user_import" for r in prov2["records"])
    print("HTTP restart persistence PASS (same data dir, import/provenance retained)")
finally:
    srv2.close()
PY

echo "== mutation battery =="
bash scripts/mutate-p25-mtg-ryansaxe.sh

echo "== P25 gate PASS =="
