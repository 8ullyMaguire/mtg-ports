#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
PORT_ID="p28-mtgrecommender"
BIN_NAME="port-p28-mtgrecommender"
CRATE="crates/port-p28-mtgrecommender"

echo "== parity matrix =="
python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P28-mtgrecommender.csv')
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
expected = [f'P28-{i:02d}' for i in range(1, 11)]
if ids != expected:
    sys.exit(f'expected 10 inventory rows P28-01..P28-10, got {ids}')
counts = {s: sum(r['status'] == s for r in rows) for s in ('pass', 'blocked', 'out-of-scope')}
print(f"parity rows: {len(rows)}; pass={counts['pass']} blocked={counts['blocked']} out={counts['out-of-scope']}")
for r in rows:
    if r['status'] != 'pass':
        print(f"  {r['status']}: {r['id']} -> {r['evidence'][:160]}")
if counts['pass'] != len(rows):
    sys.exit('P28 gate requires every inventory row to pass')
PY

echo "== fixture hashes =="
sha256sum "$CRATE/fixtures/corpus.json" "$CRATE/fixtures/corpus-mini.json" \
  "$CRATE/fixtures/sample-deck.txt" "$CRATE/migrations/0001_init.sql"

echo "== unit tests =="
cargo test -p "$BIN_NAME" --quiet

echo "== release build =="
cargo build --release -p "$BIN_NAME"
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/$BIN_NAME"
test -x "$BIN"

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p28-smoke.XXXXXX")"
SERVER_PID=""
cleanup() {
  if [ -n "${SERVER_PID:-}" ]; then
    kill "$SERVER_PID" 2>/dev/null || true
    wait "$SERVER_PID" 2>/dev/null || true
  fi
  rm -rf "$SMOKE_DIR"
}
trap cleanup EXIT

echo "== CLI smoke (actual release binary) =="
python3 - "$BIN" "$SMOKE_DIR" "$CRATE" <<'PY'
import hashlib, json, os, stat, subprocess, sys
from pathlib import Path

bin_path, smoke_s, crate_s = sys.argv[1], sys.argv[2], sys.argv[3]
smoke = Path(smoke_s)
crate = Path(crate_s)
data = smoke / "data"
fixture_corpus = crate / "fixtures/corpus.json"
fixture_mini = crate / "fixtures/corpus-mini.json"
fixture_sample = crate / "fixtures/sample-deck.txt"
fixture_json = json.loads(fixture_corpus.read_text())
fixture_bytes = fixture_corpus.read_bytes()
mini_json = json.loads(fixture_mini.read_text())
mini_bytes = fixture_mini.read_bytes()
sample_text = fixture_sample.read_text()

def sha_bytes(b):
    return hashlib.sha256(b).hexdigest()

def sha_file(p):
    return sha_bytes(Path(p).read_bytes())

fixture_sha = sha_file(fixture_corpus)
mini_sha = sha_file(fixture_mini)

def run_bytes(args, data_dir=data, check=True, stdin=None):
    cp = subprocess.run(
        [bin_path, "--data-dir", str(data_dir)] + args,
        input=stdin, capture_output=True,
    )
    if check and cp.returncode != 0:
        raise AssertionError(f"command failed {args}: rc={cp.returncode}\nstdout={cp.stdout[:500]!r}\nstderr={cp.stderr[:500]!r}")
    return cp

def run(args, data_dir=data):
    return run_bytes(args, data_dir).stdout.decode()

def jsonrun(args, data_dir=data):
    return json.loads(run(args, data_dir))

def save_json(name, value):
    (smoke / name).write_text(json.dumps(value, sort_keys=True))

def expect_err(args, code, needle, data_dir=data):
    cp = run_bytes(args, data_dir, check=False)
    err = cp.stderr.decode()
    if cp.returncode == 0:
        raise AssertionError(f"expected failure for {args}, got rc=0: {cp.stdout[:200]!r}")
    if code not in err or needle not in err:
        raise AssertionError(f"expected {code!r}/{needle!r} in stderr for {args}, got: {err}")

# version / help / seeded status
ver = subprocess.check_output([bin_path, "--version"], text=True).strip()
assert ver.startswith("port-p28-mtgrecommender "), ver
help_txt = subprocess.check_output([bin_path, "--help"], text=True)
for cmd in ["serve", "recommend-cards", "recommend-decks", "clusters", "eval", "export-model"]:
    assert cmd in help_txt, f"help missing {cmd}"

stats0 = jsonrun(["--headless", "status"])
assert stats0["port"] == "p28-mtgrecommender", stats0
assert stats0["runtime"] == "rust-single-binary" and stats0["single_binary"] is True
assert stats0["python_runtime"] is False and stats0["numpy_required"] is False
assert stats0["network"] == "disabled" and stats0["scraping"] == "refused"
assert stats0["local_corpus_only"] is True
assert stats0["decks"] == 16 and stats0["cards"] == 39, stats0
assert stats0["corpora"] == 1 and stats0["models"] == 1 and stats0["evaluations"] == 0
assert stats0["routes"] == 30 and stats0["ui_assets"] == 3 and stats0["shared_ui_assets"] >= 1
assert stats0["active_corpus"]["version"] == "cleanroom-fixture-1"
assert stats0["active_corpus"]["sha256"] == fixture_sha
assert stats0["active_corpus"]["source"] == "embedded:fixtures/corpus.json"
assert stats0["active_model"]["clusters"] == 4 and stats0["active_model"]["seed"] == 42
assert stats0["attribution"] and "clean-room" in stats0["attribution"].lower()
assert any(h["name"] == "fixtures/corpus.json" and h["sha256"] == fixture_sha for h in stats0["fixture_hashes"])

# corpus output (parsed equality) and raw byte equality
assert jsonrun(["corpus"]) == fixture_json
assert run_bytes(["export-corpus"]).stdout == fixture_bytes
assert run_bytes(["sample-corpus"]).stdout == fixture_bytes
corpora = jsonrun(["corpora"])
assert corpora["count"] == 1 and corpora["active_id"] == 1
assert corpora["corpora"][0]["version"] == "cleanroom-fixture-1"
assert corpora["corpora"][0]["active"] is True
snap1 = jsonrun(["corpus-snapshot", "1"])
assert snap1["id"] == 1 and snap1["active"] is True and snap1["deck_count"] == 16 and snap1["card_count"] == 39
assert snap1["sha256"] == fixture_sha

# feature pipeline
features = jsonrun(["features"])
save_json("features.json", features)
assert features["object"] == "features"
assert features["deck_count"] == 16 and features["card_count"] == 39
assert features["total_copies"] == 669 and features["feature_dim"] == 39 and features["cluster_feature_dim"] == 4
assert len(features["vocab"]) == 39 and len(features["deck_vectors"]) == 16
assert all(len(v["values"]) == 39 for v in features["deck_vectors"])
bolt = next(c for c in features["card_features"] if c["card"] == "Lightning Bolt")
assert bolt["decks_present"] == 5 and bolt["total_copies"] == 18
lava_co = next(p for p in bolt["top_cooccurrence"] if p["card"] == "Lava Spike")
assert lava_co["co_decks"] == 4
assert abs(lava_co["jaccard"] - 0.8) < 1e-12
assert abs(lava_co["lift"] - 3.2) < 1e-12
assert features["cooccurrence_top"]
print("CLI features PASS (16x39 deck vectors, co-occurrence Jaccard/lift)")

# clustering
clusters = jsonrun(["clusters"])
save_json("clusters.json", clusters)
assert clusters["object"] == "clusters"
assert clusters["params"] == {"clusters": 4, "seed": 42, "iterations": 100}
assert len(clusters["deck_clusters"]) == 4
assert sum(c["size"] for c in clusters["deck_clusters"]) == 16
assert sorted(c["size"] for c in clusters["deck_clusters"]) == [4, 4, 4, 4]
assert len(clusters["deck_assignments"]) == 16 and len(clusters["card_assignments"]) == 39
assert len(clusters["card_clusters"]) == 4
assert sum(c["size"] for c in clusters["card_clusters"]) == 39
assert len(clusters["model_sha256"]) == 64
assert clusters["deck_inertia"] > 0 and clusters["card_inertia"] > 0
assert run_bytes(["clusters"]).stdout == run_bytes(["clusters"]).stdout  # deterministic same process model
assert run_bytes(["clusters"]).stdout.decode() == run_bytes(["clusters"]).stdout.decode()
clusters_seed7 = jsonrun(["clusters", "--clusters", "4", "--seed", "7", "--iterations", "25"])
save_json("clusters_seed7.json", clusters_seed7)
assert clusters_seed7["params"] == {"clusters": 4, "seed": 7, "iterations": 25}
assert sum(c["size"] for c in clusters_seed7["deck_clusters"]) == 16
print("CLI clusters PASS (deterministic 4x4 deck clusters, card clusters, seed variants)")

# card similarity / versatility
similar = jsonrun(["similar", "--card", "Lightning Bolt", "--limit", "5"])
save_json("similar.json", similar)
assert similar["object"] == "card_similarity" and similar["card"] == "Lightning Bolt"
assert similar["metric"] == "euclidean_apparition_ratio"
assert similar["count"] == 5 and len(similar["similar"]) == 5
assert all(r["card"] != "Lightning Bolt" for r in similar["similar"])
assert similar["similar"][0]["card"] in {"Lava Spike", "Monastery Swiftspear", "Rift Bolt"}
dists = [r["distance"] for r in similar["similar"]]
assert dists == sorted(dists)
assert abs(dists[0] - 0.28284271247461906) < 1e-9, dists
assert jsonrun(["similar", "--card", "lightning bolt", "--limit", "2"])["card"] == "Lightning Bolt"
versatile = jsonrun(["versatile", "--limit", "5"])
save_json("versatile.json", versatile)
assert versatile["object"] == "versatile_cards" and versatile["count"] == 5
spots = [r["clusters_present"] for r in versatile["versatile"]]
assert spots == sorted(spots, reverse=True) and spots[0] >= 1
print("CLI similarity/versatile PASS (apparition-ratio distance 0.2828, cluster spread)")

# card recommendations from deck text and commander
rec_cards = jsonrun(["recommend-cards", "--deck", sample_text, "--limit", "5"])
save_json("rec_cards_deck.json", rec_cards)
assert rec_cards["object"] == "card_recommendations" and rec_cards["source"] == "deck"
assert rec_cards["count"] == 5 and len(rec_cards["seeds"]) == 4
seed_names = {s["name"] for s in rec_cards["seeds"]}
for r in rec_cards["recommendations"]:
    assert r["card"] not in seed_names
    reasons = r["reasons"]
    assert len(reasons) == 3
    assert [x["type"] for x in reasons] == ["co_occurrence", "profile_similarity", "cluster_affinity"]
    assert abs(sum(x["contribution"] for x in reasons) - r["score"]) < 1e-9, r
assert rec_cards["recommendations"][0]["card"] == "Monastery Swiftspear", rec_cards["recommendations"][0]
assert rec_cards["recommendations"][0]["score"] > 0.9

rec_cmdr = jsonrun(["recommend-cards", "--commander", "Omnath, Locus of Rage", "--limit", "5"])
save_json("rec_cards_commander.json", rec_cmdr)
assert rec_cmdr["source"] == "commander" and rec_cmdr["count"] == 5
cmdr_names = [r["card"] for r in rec_cmdr["recommendations"]]
assert "Rampant Growth" in cmdr_names and "Cultivate" in cmdr_names, cmdr_names
assert "Omnath, Locus of Rage" not in cmdr_names
assert all(r["score"] == 1.0 for r in rec_cmdr["recommendations"]), rec_cmdr["recommendations"]

mixed = jsonrun(["recommend-cards", "--cards", "4 Lightning Bolt\n1 Nonexistent Card", "--limit", "3"])
assert mixed["ignored_seed_cards"] == ["Nonexistent Card"], mixed
print("CLI recommend-cards PASS (deck + commander, explainable contributions, ignored seeds)")

# deck recommendations
rec_decks = jsonrun(["recommend-decks", "--cards", "4 Lightning Bolt\n4 Lava Spike", "--limit", "4"])
save_json("rec_decks_cards.json", rec_decks)
assert rec_decks["object"] == "deck_recommendations" and rec_decks["source"] == "cards"
assert rec_decks["count"] == 4
assert rec_decks["recommendations"][0]["deck_id"].startswith("burn-")
assert rec_decks["recommendations"][0]["archetype"] == "burn"
for r in rec_decks["recommendations"]:
    assert abs(sum(x["contribution"] for x in r["reasons"]) - r["score"]) < 1e-9, r
    assert [x["type"] for x in r["reasons"]] == ["quantity_cosine", "seed_containment", "jaccard_overlap"]
    assert r["shared_cards"] and r["suggested_cards"]

rec_decks_sample = jsonrun(["recommend-decks", "--deck", sample_text, "--limit", "4"])
assert rec_decks_sample["recommendations"][0]["deck_id"] == "burn-1"
assert rec_decks_sample["recommendations"][0]["shared_count"] == 4
assert abs(rec_decks_sample["recommendations"][0]["containment"] - 1.0) < 1e-12
assert abs(rec_decks_sample["recommendations"][0]["jaccard"] - 4.0 / 7.0) < 1e-12

rec_self = jsonrun(["recommend-decks", "--deck-id", "burn-1", "--limit", "5"])
assert rec_self["source"] == "deck_id" and rec_self["exclude_deck_id"] == "burn-1"
ids = [r["deck_id"] for r in rec_self["recommendations"]]
assert "burn-1" not in ids and len(ids) == 5
assert ids[:3] == sorted(ids[:3]) or all(i.startswith("burn-") for i in ids[:3])
assert all(i.startswith("burn-") for i in ids[:3]), ids
print("CLI recommend-decks PASS (ranked overlap, explanations, exclude-self)")

# model train / offline artefact export / import
trained = jsonrun(["train", "--clusters", "4", "--seed", "42", "--iterations", "100", "--name", "smoke-trained"])
assert trained["object"] == "model" and trained["id"] == 2
assert trained["artifact"]["schema"] == "port-p28-mtgrecommender.model.v1"
assert trained["artifact"]["port"] == "p28-mtgrecommender"
assert trained["artifact"]["corpus_sha256"] == fixture_sha
assert len(trained["artifact"]["vocab"]) == 39
assert len(trained["artifact"]["deck_kmeans"]["centroids"]) == 4
assert len(trained["artifact"]["card_profiles"]) == 39
assert len(trained["sha256"]) == 64
trained_sha = trained["sha256"]
models = jsonrun(["models"])
assert models["count"] == 2 and models["active_id"] == 2
assert models["models"][1]["name"] == "smoke-trained"
model2 = jsonrun(["model", "2"])
assert model2["id"] == 2 and model2["artifact"]["params"]["seed"] == 42
model_path = smoke / "model.json"
export_meta = jsonrun(["export-model", "--out", str(model_path)])
assert export_meta["exported"] is True and export_meta["model_sha256"] == trained_sha
assert export_meta["sha256"] == sha_file(model_path)
model_doc = json.loads(model_path.read_text())
assert model_doc == model2["artifact"]
imported_model = jsonrun(["import-model", str(model_path), "--name", "imported-roundtrip"])
assert imported_model["object"] == "model_import" and imported_model["imported"] is True
assert imported_model["sha256"] == trained_sha and imported_model["active"] is True
assert imported_model["model_id"] == 3 and imported_model["clusters"] == 4
assert jsonrun(["model"])["id"] == 3
assert jsonrun(["models"])["count"] == 3
print("CLI model PASS (train, deterministic artefact, export/import round-trip)")

# evaluation harness
ev = jsonrun(["eval", "--clusters", "4", "--seed", "42", "--iterations", "100", "--k", "5"])
assert ev["object"] == "evaluation" and ev["evaluation_id"] == 1
assert ev["card_leave_one_out"]["cases"] == 138
assert ev["card_leave_one_out"]["k"] == 5
assert ev["card_leave_one_out"]["hit_rate_at_k"] >= 0.75
assert ev["card_leave_one_out"]["mrr"] >= 0.5
assert ev["deck_holdout"]["cases"] == 16
assert ev["deck_holdout"]["top1_accuracy"] >= 0.6
assert ev["deck_holdout"]["mrr"] >= 0.7
assert ev["clustering"]["deterministic_rebuild"] is True
save_json("eval_cli.json", ev)
ev2 = jsonrun(["eval", "--clusters", "4", "--seed", "42", "--iterations", "100", "--k", "5"])
assert ev2["evaluation_id"] == 2
for key in ["card_leave_one_out", "deck_holdout", "clustering", "params", "model_sha256", "corpus_sha256", "score_weights"]:
    assert ev2[key] == ev[key], key
evals = jsonrun(["evaluations"])
assert evals["count"] == 2
assert evals["evaluations"][0]["id"] == 1 and evals["evaluations"][0]["card_hit_rate_at_k"] >= 0.75
eval1 = jsonrun(["evaluation", "1"])
assert eval1["id"] == 1 and eval1["evaluation"]["card_leave_one_out"]["cases"] == 138
print("CLI eval PASS (138 card LOO cases, 16 deck holdout cases, deterministic + persisted)")

# provenance, state export/import, permissions
prov = jsonrun(["provenance"])
sources = [e["source"] for e in prov["entries"]]
assert prov["count"] >= 4, prov
assert "embedded:fixtures/corpus.json" in sources
assert "derived:model:cleanroom-fixture-1" in sources
assert "imported:model:imported-roundtrip" in sources
assert any(e["sha256"] == fixture_sha for e in prov["entries"])
assert any(e["sha256"] == trained_sha for e in prov["entries"])
state_path = smoke / "state.json"
exp_meta = jsonrun(["export", str(state_path)])
assert exp_meta["exported"] is True
state_doc = json.loads(state_path.read_text())
assert state_doc["schema"] == "port-p28-mtgrecommender.state.v1"
assert state_doc["active_corpus"]["version"] == "cleanroom-fixture-1"
assert state_doc["active_corpus"]["sha256"] == fixture_sha
assert state_doc["active_corpus"]["raw_json"] == fixture_bytes.decode()
assert len(state_doc["models"]) == 3
st_imp = jsonrun(["import", str(state_path), "--source", "smoke:state"])
assert st_imp["object"] == "state_import" and st_imp["imported"] is True
assert st_imp["kind"] == "state-corpus" and st_imp["version"] == "cleanroom-fixture-1"
assert st_imp["decks"] == 16 and st_imp["cards"] == 39 and st_imp["sha256"] == fixture_sha
assert jsonrun(["corpora"])["count"] == 2
prov2 = jsonrun(["provenance"])
assert "smoke:state" in [e["source"] for e in prov2["entries"]]
assert os.stat(data).st_mode & 0o777 == 0o700
assert os.stat(data / "port.sqlite3").st_mode & 0o777 == 0o600
assert os.stat(data / "provenance.jsonl").st_mode & 0o777 == 0o600
print("CLI provenance/state/permissions PASS")

# separate mini-corpus data dir: user import, snapshots, adapted default clusters
mini_data = smoke / "mini-data"
mini_summary = jsonrun([
    "import-corpus", str(fixture_mini), "--source", "file:mini", "--version", "smoke-mini"
], data_dir=mini_data)
assert mini_summary["object"] == "corpus_snapshot"
assert mini_summary["decks"] == 2 and mini_summary["cards"] == 4
assert mini_summary["version"] == "smoke-mini" and mini_summary["source"] == "file:mini"
assert mini_summary["sha256"] == mini_sha and mini_summary["active"] is True
assert mini_summary["model_id"] == 2 and len(mini_summary["model_sha256"]) == 64
mini_corpora = jsonrun(["corpora"], data_dir=mini_data)
assert mini_corpora["count"] == 2 and mini_corpora["active_id"] == 2
assert [c["version"] for c in mini_corpora["corpora"]] == ["cleanroom-fixture-1", "smoke-mini"]
assert jsonrun(["corpus-snapshot", "1"], data_dir=mini_data)["active"] is False
assert jsonrun(["corpus-snapshot", "2"], data_dir=mini_data)["active"] is True
mini_status = jsonrun(["status"], data_dir=mini_data)
assert mini_status["decks"] == 2 and mini_status["cards"] == 4
assert mini_status["active_corpus"]["source"] == "file:mini"
assert mini_status["active_model"]["clusters"] == 2
mini_features = jsonrun(["features"], data_dir=mini_data)
assert mini_features["deck_count"] == 2 and mini_features["card_count"] == 4
assert run_bytes(["export-corpus"], data_dir=mini_data).stdout == mini_bytes
mini_clusters = jsonrun(["clusters", "--clusters", "2", "--seed", "42", "--iterations", "50"], data_dir=mini_data)
assert len(mini_clusters["deck_clusters"]) == 2
assert sum(c["size"] for c in mini_clusters["deck_clusters"]) == 2
mini_rec = jsonrun(["recommend-cards", "--cards", "4 Lightning Bolt", "--limit", "3"], data_dir=mini_data)
assert mini_rec["count"] == 1 and mini_rec["recommendations"][0]["card"] == "Mountain"
mini_export = jsonrun(["export-model", "--out", str(smoke / "mini-model.json")], data_dir=mini_data)
assert mini_export["exported"] is True
print("CLI corpus import/snapshot/model PASS (mini fixture 2 decks/4 cards, adapted 2 clusters)")

# error contract / exit codes
expect_err(["similar", "--card", "Nope"], "card_not_found", "unknown card")
expect_err(["clusters", "--clusters", "99"], "bad_query", "clusters must be between 1 and 16")
expect_err(["clusters", "--clusters", "0"], "bad_query", "clusters must be between 1 and 16")
expect_err(["import-corpus", str(fixture_mini), "--source", "https://example.com/decks"], "bad_query", "network sources are refused")
expect_err(["import-corpus", str(fixture_mini), "--source", "http://example.com/decks"], "bad_query", "network sources are refused")
bad_json = smoke / "bad.json"
bad_json.write_text("{not json")
expect_err(["import-corpus", str(bad_json)], "bad_corpus", "invalid corpus JSON")
expect_err(["import", str(bad_json), "--source", "smoke:bad"], "bad_corpus", "invalid corpus JSON")
expect_err(["import-model", str(bad_json)], "bad_model", "invalid model JSON")
expect_err(["import-model", str(smoke / "mini-model.json")], "model_mismatch", "does not match active corpus")
expect_err(["model", "999"], "model_not_found", "no model 999")
expect_err(["evaluation", "999"], "evaluation_not_found", "no evaluation 999")
expect_err(["corpus-snapshot", "999"], "corpus_not_found", "no corpus 999")
expect_err(["recommend-cards", "--limit", "3"], "bad_query", "provide --deck")
expect_err(["recommend-cards", "--cards", "1 Nowhere Card", "--limit", "3"], "bad_query", "no known seed cards")
expect_err(["recommend-decks", "--deck-id", "nope", "--limit", "3"], "deck_not_found", "no deck nope")
expect_err(["similar", "--card", "Lightning Bolt", "--limit", "0"], "bad_query", "limit must be at least 1")
# Failed imports must not replace the active corpus.
assert jsonrun(["status"])["decks"] == 16
print("CLI error contract PASS (bad_query/card_not_found/corpus/model/eval errors, exit 1)")
print("CLI smoke PASS (status, corpus, features, clusters, similarity, recommend-cards/decks, model, eval, provenance, import, errors)")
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
python3 - "$PORT" "$SMOKE_DIR" "$CRATE" <<'PY'
import hashlib, json, os, sys, time, urllib.error, urllib.parse, urllib.request
from pathlib import Path

port, smoke_s, crate_s = sys.argv[1], sys.argv[2], sys.argv[3]
smoke = Path(smoke_s)
crate = Path(crate_s)
base = f"http://127.0.0.1:{port}"
fixture_corpus = crate / "fixtures/corpus.json"
fixture_mini = crate / "fixtures/corpus-mini.json"
fixture_sample = crate / "fixtures/sample-deck.txt"
fixture_json = json.loads(fixture_corpus.read_text())
fixture_bytes = fixture_corpus.read_bytes()
mini_json = json.loads(fixture_mini.read_text())
mini_bytes = fixture_mini.read_bytes()
sample_text = fixture_sample.read_text()

def sha_bytes(b):
    return hashlib.sha256(b).hexdigest()

fixture_sha = sha_bytes(fixture_bytes)
mini_sha = sha_bytes(mini_bytes)

for _ in range(150):
    try:
        urllib.request.urlopen(base + "/healthz", timeout=1).read()
        break
    except Exception:
        time.sleep(0.1)
else:
    raise SystemExit("server did not start")

def load(name):
    return json.loads((smoke / name).read_text())

def req(path, code=200, method="GET", body=None, raw=False, cachebust=True):
    data = body if isinstance(body, (bytes, type(None))) else json.dumps(body).encode()
    hdrs = {}
    if body is not None:
        hdrs["Content-Type"] = "application/json"
    url = base + path
    if method == "GET" and cachebust:
        url += ("&" if "?" in url else "?") + "smoke=" + urllib.parse.quote(path)
    r = urllib.request.Request(url, data=data, method=method, headers=hdrs)
    try:
        resp = urllib.request.urlopen(r, timeout=15)
        status, payload, ctype = resp.status, resp.read(), resp.headers.get("Content-Type", "")
    except urllib.error.HTTPError as e:
        status, payload, ctype = e.code, e.read(), e.headers.get("Content-Type", "")
    if status != code:
        raise SystemExit(f"{method} {path}: HTTP {status} expected {code}: {payload[:500]!r}")
    if raw:
        return payload, ctype
    return json.loads(payload), ctype

# health, status
health, _ = req("/healthz")
assert health["status"] == "ok" and health["port"] == "p28-mtgrecommender", health
assert health["runtime"] == "rust-single-binary" and health["ui_assets"] == 3 and health["shared_ui_assets"] >= 1
assert health["decks"] == 16 and health["cards"] == 39 and health["corpora"] == 1 and health["models"] == 1
assert health["evaluations"] == 0 and health["routes"] == 30
assert any(h["name"] == "fixtures/corpus.json" and h["sha256"] == fixture_sha for h in health["fixture_hashes"])
status, _ = req("/api/status")
assert status["port"] == "p28-mtgrecommender" and status["python_runtime"] is False and status["numpy_required"] is False
assert status["single_binary"] is True and status["network"] == "disabled" and status["scraping"] == "refused"
assert status["active_corpus"]["version"] == "cleanroom-fixture-1"
assert status["attribution"] and status["fixture_hashes"]

# embedded UI and shared assets
index_bytes, index_ct = req("/", raw=True)
assert "text/html" in index_ct
index = index_bytes.decode()
for needle in ['id="rec-cards-form"', 'id="rec-decks-form"', 'id="similar-form"',
               'id="clusters-form"', 'id="eval-submit"', 'id="status-summary"',
               'id="corpus-file"', 'id="rec-cards-result"', 'id="rec-decks-result"',
               'id="similar-result"', 'id="versatile-result"', 'id="clusters-result"',
               'id="eval-result"', 'id="models-result"', 'id="data-result"',
               'id="about"', 'href="#about"', 'download="p28-state.json"',
               'overrides the decklist above', '<details class="raw">',
               'aria-label="Primary"', "Skip to content", "MTG Recommender"]:
    assert needle in index, f"index missing {needle}"
assert "Raw response" not in index
assert index.count('<details class="raw">') >= 6
assert "http://" not in index and "https://" not in index
about_bytes, _ = req("/about", raw=True)
assert about_bytes == index_bytes
appjs_bytes, appjs_ct = req("/static/app.js", raw=True)
assert "javascript" in appjs_ct
appjs = appjs_bytes.decode()
for needle in ["/api/recommend-cards", "/api/recommend-decks", "/api/similar", "/api/versatile",
               "/api/clusters", "/api/train", "/api/eval", "/api/import-corpus", "/api/status",
               "encodeURIComponent", "Content-Type", "renderCardRecommendations",
               "renderDeckRecommendations", "renderSimilarCards", "renderVersatile",
               "renderClusters", "renderEvaluation", "renderModelList", "clearResult",
               "aria-busy", "Working…", "pathname === \"/about\"", "replaceChildren"]:
    assert needle in appjs, f"app.js missing {needle}"
assert "innerHTML" not in appjs
assert "http://" not in appjs and "https://" not in appjs
css_bytes, css_ct = req("/static/style.css", raw=True)
assert "text/css" in css_ct
css = css_bytes.decode()
assert "@media (max-width: 820px)" in css and "@media (max-width: 520px)" in css
for needle in ["--bg: #fdf0d5", "--heading: #af1d21", "--accent: #c72026",
               ".rank-item", ".metric-table", "details.raw",
               "outline: 3px solid var(--focus)", "prefers-reduced-motion"]:
    assert needle in css, f"style.css missing {needle}"
assert "http://" not in css and "https://" not in css
shared_bytes, _ = req("/assets/README.txt", raw=True)
assert shared_bytes, "shared port-ui asset missing"
print("HTTP UI/assets PASS (root, about, app.js, style.css, shared asset, no external URLs)")

# corpus + sample + byte-identical export
sample, _ = req("/api/sample-corpus")
assert sample["corpus"] == fixture_json and sample["mini"] == mini_json
assert sample["sample_deck"] == sample_text
export_bytes, export_ct = req("/api/export-corpus", raw=True)
assert export_bytes == fixture_bytes and "json" in export_ct
corpus, _ = req("/api/corpus")
assert corpus["object"] == "corpus" and corpus["id"] == 1
assert corpus["version"] == "cleanroom-fixture-1" and corpus["sha256"] == fixture_sha
assert corpus["deck_count"] == 16 and corpus["card_count"] == 39 and corpus["corpus"] == fixture_json

# features/clusters/similar/versatile exact equality with CLI outputs
features, _ = req("/api/features")
assert features == load("features.json")
clusters_get, _ = req("/api/clusters")
assert clusters_get == load("clusters.json")
clusters_post, _ = req("/api/clusters", method="POST", body={"clusters": 4, "seed": 7, "iterations": 25})
assert clusters_post == load("clusters_seed7.json")
similar, _ = req("/api/similar?card=" + urllib.parse.quote("Lightning Bolt") + "&limit=5")
assert similar == load("similar.json")
versatile, _ = req("/api/versatile?limit=5")
assert versatile == load("versatile.json")
print("HTTP features/clusters/similarity PASS (exact equality with CLI JSON)")

# recommendations exact equality with CLI outputs
rec_cards, _ = req("/api/recommend-cards", method="POST", body={"deck": sample_text, "limit": 5})
assert rec_cards == load("rec_cards_deck.json")
rec_cmdr, _ = req("/api/recommend-cards", method="POST", body={"commander": "Omnath, Locus of Rage", "limit": 5})
assert rec_cmdr == load("rec_cards_commander.json")
rec_decks, _ = req("/api/recommend-decks", method="POST", body={"cards": "4 Lightning Bolt\n4 Lava Spike", "limit": 4})
assert rec_decks == load("rec_decks_cards.json")
print("HTTP recommendations PASS (exact equality with CLI deck/card/commander JSON)")

# evaluation
ev, _ = req("/api/eval", method="POST", body={"clusters": 4, "seed": 42, "iterations": 100, "k": 5})
assert ev["object"] == "evaluation" and ev["evaluation_id"] == 1
cli_ev = load("eval_cli.json")
for key in ["card_leave_one_out", "deck_holdout", "clustering", "params", "model_sha256", "corpus_sha256", "score_weights", "attribution"]:
    assert ev[key] == cli_ev[key], key
assert ev["card_leave_one_out"]["cases"] == 138 and ev["deck_holdout"]["cases"] == 16
evals, _ = req("/api/evaluations")
assert evals["count"] == 1 and evals["evaluations"][0]["id"] == 1
eval1, _ = req("/api/evaluations/1")
assert eval1["id"] == 1 and eval1["evaluation"]["card_leave_one_out"]["cases"] == 138
print("HTTP eval PASS (metrics equal CLI, persisted evaluation id 1)")

# model endpoints + train/import
model1, _ = req("/api/model")
assert model1["object"] == "model" and model1["id"] == 1
assert model1["artifact"]["schema"] == "port-p28-mtgrecommender.model.v1"
assert len(model1["sha256"]) == 64
models, _ = req("/api/models")
assert models["count"] == 1 and models["active_id"] == 1
model1_by_id, _ = req("/api/models/1")
assert model1_by_id["id"] == 1 and model1_by_id["artifact"] == model1["artifact"]
export_model_bytes, export_model_ct = req("/api/export-model", raw=True)
assert "json" in export_model_ct
assert export_model_bytes == (smoke / "model.json").read_bytes(), "HTTP export-model differs from CLI export-model bytes"
trained, _ = req("/api/train", method="POST", body={"clusters": 4, "seed": 7, "iterations": 30, "name": "http-trained"})
assert trained["object"] == "model" and trained["id"] == 2
assert trained["artifact"]["params"] == {"clusters": 4, "seed": 7, "iterations": 30}
models, _ = req("/api/models")
assert models["count"] == 2 and models["active_id"] == 2
imported_model, _ = req("/api/import-model", method="POST", body=(smoke / "model.json").read_bytes())
assert imported_model["object"] == "model_import" and imported_model["imported"] is True
assert imported_model["sha256"] == model1["sha256"] and imported_model["model_id"] == 3
models, _ = req("/api/models")
assert models["count"] == 3 and models["active_id"] == 3
print("HTTP model PASS (detail/list, byte-identical artefact, train, import)")

# import mini corpus via HTTP, then state restore via HTTP
mini_summary, _ = req("/api/import-corpus", method="POST", body=mini_bytes)
assert mini_summary["object"] == "corpus_snapshot"
assert mini_summary["version"] == "cleanroom-mini-1" and mini_summary["decks"] == 2 and mini_summary["cards"] == 4
assert mini_summary["sha256"] == mini_sha and mini_summary["active"] is True
assert mini_summary["model_id"] == 4
corpus, _ = req("/api/corpus")
assert corpus["version"] == "cleanroom-mini-1" and corpus["deck_count"] == 2 and corpus["card_count"] == 4
export_mini, _ = req("/api/export-corpus", raw=True)
assert export_mini == mini_bytes, "HTTP export-corpus mini not byte-identical to fixture"
mini_features, _ = req("/api/features")
assert mini_features["deck_count"] == 2 and mini_features["card_count"] == 4
mini_rec, _ = req("/api/recommend-cards", method="POST", body={"cards": "4 Lightning Bolt", "limit": 3})
assert mini_rec["count"] == 1 and mini_rec["recommendations"][0]["card"] == "Mountain"
status, _ = req("/api/status")
assert status["decks"] == 2 and status["cards"] == 4
assert status["active_corpus"]["version"] == "cleanroom-mini-1"
assert status["active_model"]["id"] == 4 and status["active_model"]["clusters"] == 2
assert status["corpora"] == 2 and status["models"] == 4
state_doc = json.loads((smoke / "state.json").read_text())
restored, _ = req("/api/import", method="POST", body=state_doc)
assert restored["object"] == "state_import" and restored["kind"] == "state-corpus"
assert restored["version"] == "cleanroom-fixture-1" and restored["decks"] == 16 and restored["sha256"] == fixture_sha
status, _ = req("/api/status")
assert status["decks"] == 16 and status["cards"] == 39 and status["corpora"] == 3
assert status["active_corpus"]["version"] == "cleanroom-fixture-1"
restored_bytes, _ = req("/api/export-corpus", raw=True)
assert restored_bytes == fixture_bytes
print("HTTP corpus import/state restore PASS (mini bytes exact, state round-trip)")

# provenance + state export
prov, _ = req("/api/provenance")
sources = [e["source"] for e in prov["entries"]]
assert "embedded:fixtures/corpus.json" in sources and "http:import-corpus" in sources and "http:import" in sources, sources
assert any(e["sha256"] == fixture_sha for e in prov["entries"])
assert any(e["sha256"] == mini_sha for e in prov["entries"])
state_out, _ = req("/api/export")
assert state_out["schema"] == "port-p28-mtgrecommender.state.v1"
assert state_out["active_corpus"]["version"] == "cleanroom-fixture-1"
assert state_out["active_corpus"]["raw_json"] == fixture_bytes.decode()
print("HTTP provenance/state export PASS")

# error contract
err, _ = req("/api/similar", code=400)
assert err["error"] == "bad_query", err
err, _ = req("/api/similar?card=Nope", code=404)
assert err["error"] == "card_not_found", err
err, _ = req("/api/similar?card=Lightning%20Bolt&limit=abc", code=400)
assert err["error"] == "bad_query", err
err, _ = req("/api/versatile?limit=0", code=400)
assert err["error"] == "bad_query", err
err, _ = req("/api/recommend-cards", code=400, method="POST", body={})
assert err["error"] == "bad_query", err
err, _ = req("/api/recommend-cards", code=400, method="POST", body=b"{")
assert err["error"] == "bad_request", err
err, _ = req("/api/recommend-cards", code=400, method="POST", body={"cards": "1 Nope"})
assert err["error"] == "bad_query", err
err, _ = req("/api/recommend-decks", code=404, method="POST", body={"deck_id": "nope"})
assert err["error"] == "deck_not_found", err
err, _ = req("/api/clusters", code=400, method="POST", body={"clusters": 99})
assert err["error"] == "bad_query", err
err, _ = req("/api/import-corpus", code=400, method="POST", body={"raw": mini_bytes.decode(), "source": "https://example.com/x"})
assert err["error"] == "bad_query" and "network sources are refused" in err["detail"], err
err, _ = req("/api/import-corpus", code=400, method="POST", body=b"not json")
assert err["error"] == "bad_request", err
err, _ = req("/api/import-model", code=400, method="POST", body={"schema": "wrong"})
assert err["error"] == "bad_model", err
err, _ = req("/api/import", code=400, method="POST", body={"schema": "wrong"})
assert err["error"] == "bad_request", err
err, _ = req("/api/corpora/999", code=404)
assert err["error"] == "corpus_not_found", err
err, _ = req("/api/models/999", code=404)
assert err["error"] == "model_not_found", err
err, _ = req("/api/evaluations/999", code=404)
assert err["error"] == "evaluation_not_found", err
err, _ = req("/static/nope.js", code=404)
assert err["error"] == "not_found", err
err, _ = req("/assets/nope.txt", code=404)
assert err["error"] == "not_found", err
err, _ = req("/nope", code=404)
assert err["error"] == "not_found", err
status, _ = req("/api/status")
assert status["decks"] == 16 and status["cards"] == 39
assert os.stat(smoke / "server-data").st_mode & 0o777 == 0o700
assert os.stat(smoke / "server-data" / "port.sqlite3").st_mode & 0o777 == 0o600
assert os.stat(smoke / "server-data" / "provenance.jsonl").st_mode & 0o777 == 0o600
print("HTTP error contract PASS (400 bad_query/bad_request/bad_model, 404 *_not_found, permissions)")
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
python3 - "$PORT2" "$SMOKE_DIR" <<'PY'
import json, sys, time, urllib.request
port, smoke = sys.argv[1], sys.argv[2]
base = f"http://127.0.0.1:{port}"
for _ in range(150):
    try:
        urllib.request.urlopen(base + "/healthz", timeout=1).read()
        break
    except Exception:
        time.sleep(0.1)
else:
    raise SystemExit("server did not restart")
def get(path):
    return json.loads(urllib.request.urlopen(base + path + ("&" if "?" in path else "?") + "smoke=restart", timeout=5).read())
health = get("/healthz")
assert health["decks"] == 16 and health["cards"] == 39, health
assert health["corpora"] == 3 and health["models"] == 4 and health["evaluations"] == 1, health
ev = get("/api/evaluations/1")
assert ev["id"] == 1 and ev["evaluation"]["card_leave_one_out"]["cases"] == 138
models = get("/api/models")
assert models["count"] == 4
print("HTTP restart persistence PASS (SQLite corpus/models/evaluations survive restart)")
PY

kill "$SERVER_PID" 2>/dev/null || true
wait "$SERVER_PID" 2>/dev/null || true
SERVER_PID=""

echo "== mutation battery =="
bash "$ROOT/scripts/mutate-p28-mtgrecommender.sh"

echo "P28 gate: PASS"
