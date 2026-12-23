#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

echo "== parity matrix =="
python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P18-deckscraper.csv')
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
expected = [f'P18-{i:02d}' for i in range(1, 20)]
if ids != expected:
    sys.exit(f'expected 19 inventory rows P18-01..P18-19, got {ids}')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out={sum(r["status"]=="out-of-scope" for r in rows)}')
for r in rows:
    if r['status'] != 'pass':
        print(f'  {r["status"]}: {r["id"]} -> {r["evidence"][:120]}')
PY

echo "== fixture hashes =="
sha256sum crates/port-p18-deckscraper/fixtures/corpus.json crates/port-p18-deckscraper/fixtures/collection-sample.csv crates/port-p18-deckscraper/migrations/0001_init.sql

echo "== unit tests =="
cargo test -p port-p18-deckscraper --quiet

echo "== release build =="
cargo build --release -p port-p18-deckscraper
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p18-deckscraper"
test -x "$BIN"

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p18-smoke.XXXXXX")"
SERVER_PID=""
cleanup() {
  rm -rf "$SMOKE_DIR"
  if [ -n "$SERVER_PID" ]; then kill "$SERVER_PID" 2>/dev/null || true; fi
}
trap cleanup EXIT

echo "== CLI smoke (actual release binary) =="
"$BIN" --version | grep -q '^port-p18-deckscraper '
DATA="$SMOKE_DIR/data"
FIXTURE_CSV="crates/port-p18-deckscraper/fixtures/collection-sample.csv"
FIXTURE_JSON="crates/port-p18-deckscraper/fixtures/corpus.json"
FIXTURE_SHA="$(sha256sum "$FIXTURE_JSON" | awk '{print $1}')"
CSV_SHA="$(sha256sum "$FIXTURE_CSV" | awk '{print $1}')"

"$BIN" --headless --data-dir "$DATA" collections > "$SMOKE_DIR/collections0.json"
"$BIN" --headless --data-dir "$DATA" import-collection "$FIXTURE_CSV" > "$SMOKE_DIR/import_collection.json"
"$BIN" --headless --data-dir "$DATA" collections > "$SMOKE_DIR/collections1.json"
"$BIN" --headless --data-dir "$DATA" decks > "$SMOKE_DIR/decks.json"
"$BIN" --headless --data-dir "$DATA" cubes > "$SMOKE_DIR/cubes.json"
"$BIN" --headless --data-dir "$DATA" stats > "$SMOKE_DIR/stats.json"
"$BIN" --headless --data-dir "$DATA" sources > "$SMOKE_DIR/sources.json"
"$BIN" --headless --data-dir "$DATA" reverse --own "$FIXTURE_CSV" --format json > "$SMOKE_DIR/reverse.json"
"$BIN" --headless --data-dir "$DATA" reverse --own "$FIXTURE_CSV" --include-average --format json > "$SMOKE_DIR/reverse_avg.json"
"$BIN" --headless --data-dir "$DATA" report --own "$FIXTURE_CSV" --include-average > "$SMOKE_DIR/report.txt"
"$BIN" --headless --data-dir "$DATA" reverse --own "$FIXTURE_CSV" --include-average --format csv --out "$SMOKE_DIR/report.csv" > "$SMOKE_DIR/report_meta.json"
"$BIN" --headless --data-dir "$DATA" reverse --own "$FIXTURE_CSV" --min-owned-pct 80 --format json > "$SMOKE_DIR/min80.json"
"$BIN" --headless --data-dir "$DATA" reverse --own "$FIXTURE_CSV" --max-missing 1 --budget-cents 800 --commander "Krenko, Mob Boss" --format json > "$SMOKE_DIR/filtered.json"
"$BIN" --headless --data-dir "$DATA" reverse --own "$FIXTURE_CSV" --budget-cents 799 --format json > "$SMOKE_DIR/budget799.json"
"$BIN" --headless --data-dir "$DATA" reverse --own "$FIXTURE_CSV" --kind cubes --cube-visibility public --format json > "$SMOKE_DIR/cubes_public.json"
"$BIN" --headless --data-dir "$DATA" reverse --own "$FIXTURE_CSV" --kind cubes --cube-visibility all --format json > "$SMOKE_DIR/cubes_all.json"
"$BIN" --headless --data-dir "$DATA" average --own "$FIXTURE_CSV" > "$SMOKE_DIR/average.json"
"$BIN" --headless --data-dir "$DATA" reverse --collection-id 1 --format json > "$SMOKE_DIR/reverse_by_id.json"
"$BIN" --headless --data-dir "$DATA" export "$SMOKE_DIR/export.json" > "$SMOKE_DIR/export_meta.json"
"$BIN" --headless --data-dir "$DATA" provenance > "$SMOKE_DIR/provenance.json"
"$BIN" --headless --data-dir "$DATA" cache > "$SMOKE_DIR/cache0.json"
"$BIN" --headless --data-dir "$DATA" cache --refresh fixture > "$SMOKE_DIR/cache_refresh.json"
"$BIN" --headless --data-dir "$DATA" cache > "$SMOKE_DIR/cache1.json"
"$BIN" --headless --data-dir "$DATA" cache --clear > "$SMOKE_DIR/cache_clear.json"
test -s "$SMOKE_DIR/export.json"
test -s "$SMOKE_DIR/report.csv"
grep -q "$FIXTURE_SHA" "$DATA/provenance.jsonl"
grep -q 'embedded:fixtures/corpus.json' "$DATA/provenance.jsonl"
grep -q "$CSV_SHA" "$DATA/provenance.jsonl"

# All seven collection CSV shapes through the real binary.
python3 - "$SMOKE_DIR" "$BIN" "$DATA" <<'PY'
import json, subprocess, sys
smoke, bin_path, data = sys.argv[1], sys.argv[2], sys.argv[3]
shapes = {
 'deckbox': '"Count","Tradelist Count","Name","Edition","Card Number","Condition","Foil"\n1,0,"Sol Ring","C21","263","Near Mint","false"\n2,0,"Cultivate","M21","176","Near Mint","false"\n',
 'deckstats': 'Quantity,Name,Set,Collector Number,Foil,Rarity\n1,Sol Ring,C21,263,false,Uncommon\n2,Arcane Signet,ELD,331,false,Common\n',
 'manabox': 'Name,Set code,Set name,Collector number,Foil,Rarity,Quantity,ManaBox ID,Scryfall ID,Purchase price,Misprint,Altered,Condition,Language,Purchase price currency\nSol Ring,C21,Commander 2021,263,false,Uncommon,1,MB1,SF1,1.50,false,false,Near Mint,English,USD\nOpt,ELD,Throne of Eldraine,46,false,Common,4,MB2,SF2,0.10,false,false,Near Mint,English,USD\n',
 'moxfield': open('crates/port-p18-deckscraper/fixtures/collection-sample.csv').read(),
 'mtggoldfish': 'Count,Name,Set Code,Collector Number,Foil\n1,Sol Ring,C21,263,false\n3,Shock,M21,168,false\n',
 'tappedout': 'Qty,Name,Edition,Collector Number,Foil\n2,Sol Ring,C21,263,false\n',
 'generic': 'Quantity,card_name,set_code,collector_number\n3,Lightning Bolt,M10,146\n',
}
for fmt, body in shapes.items():
    path = f'{smoke}/collection-{fmt}.csv'
    open(path, 'w').write(body)
    out = subprocess.check_output([bin_path, '--headless', '--data-dir', data, 'import-collection', path, '--format', 'auto'], text=True)
    got = json.loads(out)
    assert got['format'] == fmt, (fmt, got)
    assert got['unique_cards'] >= 1 and got['total_copies'] >= 1, got
gen2 = f'{smoke}/collection-generic2.csv'
open(gen2, 'w').write('Amount,Card\n2,Shock\n4,Opt\n')
got = json.loads(subprocess.check_output([bin_path, '--headless', '--data-dir', data, 'import-collection', gen2], text=True))
assert got['format'] == 'generic' and got['total_copies'] == 6, got
plain = f'{smoke}/collection-plain.txt'
open(plain, 'w').write('4 Opt\n2x Shock\nSol Ring 1\n')
got = json.loads(subprocess.check_output([bin_path, '--headless', '--data-dir', data, 'import-collection', plain], text=True))
assert got['format'] == 'generic' and got['total_copies'] == 7, got
print('CLI collection shapes PASS (deckbox, deckstats, manabox, moxfield, mtggoldfish, tappedout, generic + aliases/plain)')
PY

# Exit codes: 0 success, 1 runtime/validation/source refusal, 2 usage.
set +e
"$BIN" --headless --data-dir "$DATA" reverse --own "$FIXTURE_CSV" --format bogus > /dev/null 2> "$SMOKE_DIR/err_format.txt"
rc_format=$?
"$BIN" --headless --data-dir "$DATA" import-collection "$SMOKE_DIR/missing.csv" > /dev/null 2> "$SMOKE_DIR/err_missing.txt"
rc_missing=$?
"$BIN" --bogus-flag > /dev/null 2> "$SMOKE_DIR/err_usage.txt"
rc_usage=$?
"$BIN" --headless --data-dir "$DATA" cache --refresh edhrec > "$SMOKE_DIR/edhrec_out.json" 2> "$SMOKE_DIR/edhrec_err.txt"
rc_edhrec=$?
"$BIN" --headless --data-dir "$DATA" cache --refresh cubecobra > "$SMOKE_DIR/cubecobra_out.json" 2> "$SMOKE_DIR/cubecobra_err.txt"
rc_cubecobra=$?
set -e
test "$rc_format" -eq 1
test "$rc_missing" -eq 1
test "$rc_usage" -eq 2
test "$rc_edhrec" -eq 1
test "$rc_cubecobra" -eq 1
grep -q 'source_refused' "$SMOKE_DIR/edhrec_err.txt"
grep -q 'source_refused' "$SMOKE_DIR/cubecobra_err.txt"
test ! -e "$DATA/cache/edhrec.json"
test ! -e "$DATA/cache/cubecobra.json"
echo "CLI exit codes PASS (0 success; 1 bad format/missing file/source_refused; 2 usage)"

echo "== batch input/output folder workflow (actual release binary) =="
BATCH_DIR="$SMOKE_DIR/batch"
mkdir -p "$BATCH_DIR/input"
cp "$FIXTURE_CSV" "$BATCH_DIR/input/collection.csv"
cat > "$BATCH_DIR/application.properties" <<'PROPS'
# clean-room smoke config matching the observed original property keys
config.disableNormalDecks=false
config.normalDeckThreshold=80
config.averageDeckThreshold=80
config.cubeThreshold=75
config.minCubeCardCount=1
config.maxLands=60
PROPS
"$BIN" --headless --data-dir "$BATCH_DIR/data" batch \
  --input-dir "$BATCH_DIR/input" \
  --output-dir "$BATCH_DIR/output" \
  --config "$BATCH_DIR/application.properties" > "$BATCH_DIR/summary.json"
# Defaults: normal decks disabled, minCubeCardCount 120 -> average only.
"$BIN" --headless --data-dir "$BATCH_DIR/data-defaults" batch \
  --input-dir "$BATCH_DIR/input" --output-dir "$BATCH_DIR/output-defaults" > "$BATCH_DIR/summary_defaults.json"
mkdir -p "$BATCH_DIR/empty-input"
set +e
"$BIN" --headless --data-dir "$BATCH_DIR/data" batch --input-dir "$BATCH_DIR/empty-input" --output-dir "$BATCH_DIR/output-empty" > /dev/null 2> "$BATCH_DIR/empty_err.txt"
rc_empty=$?
set -e
test "$rc_empty" -eq 1
grep -q 'No files present in input directory:' "$BATCH_DIR/empty_err.txt"
python3 - "$BATCH_DIR" <<'PY'
import json, os, re, sys
base = sys.argv[1]
s = json.load(open(f'{base}/summary.json'))
assert s['object'] == 'batch'
assert s['counts'] == {'decks': 2, 'average': 1, 'cubes': 2}, s['counts']
assert s['config']['disableNormalDecks'] is False and s['config']['minCubeCardCount'] == 1
assert s['config_source'].endswith('application.properties')
assert s['collection']['format'] == 'moxfield' and s['collection']['unique_cards'] == 7
assert len(s['written']) == 5
out = f'{base}/output'
assert not os.path.exists(f'{out}/_cube/_popular')
for item in s['written']:
    assert os.path.isfile(item['path']), item
    body = open(item['path']).read()
    assert body.strip() and len(body) == item['bytes'], item
files = sorted(os.path.relpath(os.path.join(r, f), out) for r, _, fs in os.walk(out) for f in fs)
deck_files = [f for f in files if f.startswith("Atraxa, Praetors' Voice/") or f.startswith("Krenko, Mob Boss/")]
assert len(deck_files) == 2, files
assert all(re.match(r"^[^/]+/(100\.0|80\.0)_[0-9a-f]{64}\.txt$", f) for f in deck_files), deck_files
avg_files = [f for f in files if f.startswith('_average/')]
assert len(avg_files) == 1 and re.match(r"^_average/80\.0_Atraxa, Praetors' Voice_[0-9a-f]{64}\.txt$", avg_files[0]), avg_files
cube_files = [f for f in files if f.startswith('_cube/')]
assert len(cube_files) == 2, cube_files
assert '_cube/75.0_Public Sample Cube_cube-public-1.txt' in cube_files, cube_files
assert '_cube/75.0_Owned Sample Cube_cube-owned-1.txt' in cube_files, cube_files
cube_body = open(f'{out}/_cube/75.0_Public Sample Cube_cube-public-1.txt').read()
assert cube_body.count('Cube: Public Sample Cube') == 1, cube_body
assert '1x Opt [ELD] ($0.10)' in cube_body, cube_body
deck_body = open(f"{out}/Atraxa, Praetors' Voice/" + os.listdir(f"{out}/Atraxa, Praetors' Voice")[0]).read()
assert 'Deck: Atraxa Sample One' in deck_body and 'Owned: 100.0% (4/4 required non-basic cards)' in deck_body
assert 'Missing cards:\n  (none)' in deck_body, deck_body
d = json.load(open(f'{base}/summary_defaults.json'))
assert d['config_source'] == 'built-in defaults'
assert d['counts'] == {'decks': 0, 'average': 1, 'cubes': 0}, d['counts']
prov = open(f'{base}/data/provenance.jsonl').read()
assert 'batch:' in prov
print('batch folder workflow PASS (config keys, commander/_average/_cube tree, clean-room bodies, defaults, empty-input error)')
PY

# Custom user corpus import + global --import/--export in a separate data dir.
IMPORT_DATA="$SMOKE_DIR/import-data"
python3 - "$SMOKE_DIR" <<'PY'
import json, sys
smoke = sys.argv[1]
corpus = {
  "schema": "port-p18-deckscraper.corpus.v1",
  "attribution": "smoke user corpus",
  "prices": {"Opt": [{"set": "ELD", "price_cents": 10}]},
  "decks": [
    {"id": "u-deck", "name": "User Deck", "commander": "Krenko, Mob Boss", "source": "user",
     "cards": [{"name": "Opt", "qty": 2}, {"name": "Mountain", "qty": 5}]}
  ],
  "cubes": [
    {"id": "u-cube", "name": "User Public Cube", "visibility": "public", "source": "user",
     "cards": [{"name": "Opt", "qty": 1}]}
  ]
}
open(f"{smoke}/user_corpus.json", "w").write(json.dumps(corpus))
open(f"{smoke}/user_collection.csv", "w").write("Count,Name\n2,Opt\n")
PY
"$BIN" --headless --data-dir "$IMPORT_DATA" import-corpus "$SMOKE_DIR/user_corpus.json" > "$SMOKE_DIR/import_corpus.json"
"$BIN" --headless --data-dir "$IMPORT_DATA" --import "$SMOKE_DIR/user_collection.csv" > "$SMOKE_DIR/global_import.json"
"$BIN" --headless --data-dir "$IMPORT_DATA" reverse --collection-id 1 --kind all --format json > "$SMOKE_DIR/user_reverse.json"
"$BIN" --headless --data-dir "$IMPORT_DATA" cache --refresh user_import > "$SMOKE_DIR/cache_user_import.json"
test "$(wc -l < "$IMPORT_DATA/provenance.jsonl")" -ge 3
test -s "$IMPORT_DATA/cache/user_import.json"

# Global --import of corpus JSON (fresh data dir, no command).
IMPORT_DATA2="$SMOKE_DIR/import-data2"
"$BIN" --headless --data-dir "$IMPORT_DATA2" --import "$SMOKE_DIR/user_corpus.json" > "$SMOKE_DIR/global_corpus_import.json"
python3 - "$SMOKE_DIR" "$DATA" "$IMPORT_DATA" "$FIXTURE_SHA" <<'PY'
import csv, hashlib, json, os, stat, sys
smoke, data, import_data, fixture_sha = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
def load(path):
    return json.load(open(path))
imp = load(f'{smoke}/import_collection.json')
assert imp['object'] == 'collection' and imp['format'] == 'moxfield'
assert imp['unique_cards'] == 7 and imp['total_copies'] == 8, imp
assert imp['sha256'] == hashlib.sha256(open('crates/port-p18-deckscraper/fixtures/collection-sample.csv','rb').read()).hexdigest()
assert load(f'{smoke}/collections0.json')['total'] == 0
assert load(f'{smoke}/collections1.json')['total'] == 1
assert load(f'{smoke}/decks.json')['total'] == 5
assert load(f'{smoke}/cubes.json')['total'] == 3
stats = load(f'{smoke}/stats.json')
assert stats['decks'] == 5 and stats['cubes'] == 3 and stats['prices'] == 13 and stats['collections'] == 1, stats
assert stats['fixture_sha256'] == fixture_sha
assert load(f'{smoke}/sources.json')['scraping'] == 'refused'

rev = load(f'{smoke}/reverse.json')
assert rev['object'] == 'reverse_search'
assert rev['collection']['format'] == 'moxfield' and rev['collection']['unique_cards'] == 7
assert rev['total_candidates'] == {'decks': 5, 'cubes': 3}, rev['total_candidates']
assert rev['matched'] == {'decks': 5, 'average': 0, 'cubes': 2}, rev['matched']
names = [d['name'] for d in rev['decks']]
assert names == ['Atraxa Sample One', 'Krenko Sample Two', 'Atraxa Sample Two', 'Krenko Sample One', 'Krenko Unpriced Sample'], names
a1 = next(d for d in rev['decks'] if d['name'] == 'Atraxa Sample One')
assert a1['owned_pct'] == 100.0 and a1['required'] == 4 and a1['owned_required'] == 4 and a1['missing'] == 0 and a1['basics_excluded'] == 4 and a1['complete'] is True, a1
a2 = next(d for d in rev['decks'] if d['name'] == 'Atraxa Sample Two')
assert a2['owned_pct'] == 75.0 and a2['missing'] == 1 and a2['basics_excluded'] == 2 and a2['total_cents'] == 75 and a2['total_usd'] == '0.75', a2
k1 = next(d for d in rev['decks'] if d['name'] == 'Krenko Sample One')
assert k1['owned_pct'] == 60.0 and k1['missing'] == 2 and k1['basics_excluded'] == 20 and k1['total_cents'] == 850, k1
unp = next(d for d in rev['decks'] if d['name'] == 'Krenko Unpriced Sample')
assert unp['owned_pct'] == 30.0 and unp['missing'] == 7 and unp['priced'] is False and unp['total_cents'] is None and unp['unpriced'] == ['Mana Crypt'], unp
assert rev['groups']['Atraxa, Praetors\' Voice'] == ['Atraxa Sample One', 'Atraxa Sample Two']
assert rev['groups']['Krenko, Mob Boss'] == ['Krenko Sample Two', 'Krenko Sample One', 'Krenko Unpriced Sample']

avg = load(f'{smoke}/reverse_avg.json')
assert len(avg['_average']) == 2, avg['_average']
aa = avg['_average'][0]
assert aa['commander'] == "Atraxa, Praetors' Voice" and aa['owned_pct'] == 80.0 and aa['required'] == 5 and aa['owned_required'] == 4 and aa['missing'] == 1 and aa['total_cents'] == 75 and aa['deck_count'] == 2, aa
kk = avg['_average'][1]
assert kk['commander'] == 'Krenko, Mob Boss' and kk['owned_pct'] == 66.7 and kk['missing'] == 2 and kk['total_cents'] == 175 and kk['deck_count'] == 3, kk
assert len(avg['_cube']) == 2 and [c['name'] for c in avg['_cube']] == ['Public Sample Cube', 'Owned Sample Cube']
assert avg['_cube'][0]['owned_pct'] == 75.0 and avg['_cube'][0]['basics_excluded'] == 1 and avg['_cube'][0]['total_cents'] == 10

report = open(f'{smoke}/report.txt').read()
assert 'Collection: moxfield (7 cards, 8 copies)' in report, report[:300]
assert 'Decks: 5' in report
assert '[Atraxa, Praetors\' Voice]' in report
assert '100.0% owned | 4/4 | missing 0 | basics excluded 4 | $0.00 | Atraxa Sample One' in report
assert '  [Atraxa, Praetors\' Voice] 80.0% owned | 4/5 | missing 1 | basics excluded 4 | $0.75 | decks 2' in report
assert '_Average: 2' in report and '_Cube: 2' in report
assert '75.0% owned | 3/4 | missing 1 | basics excluded 1 | $0.10 | Public Sample Cube [public]' in report
csv_bytes = open(f'{smoke}/report.csv').read()
rows = list(csv.DictReader(csv_bytes.splitlines()))
header = next(csv.reader([csv_bytes.splitlines()[0]]))
assert header == ['kind','group','name','owned_pct','required','owned_required','missing','basics_excluded','complete','priced','total_cents','total_usd','commander','visibility'], header
assert len(rows) == 9, len(rows)
deck_row = next(r for r in rows if r['kind'] == 'deck' and r['name'] == 'Atraxa Sample One')
assert deck_row['group'] == "Atraxa, Praetors' Voice" and deck_row['owned_pct'] == '100.0' and deck_row['basics_excluded'] == '4' and deck_row['complete'] == 'true' and deck_row['total_usd'] == '0.00', deck_row
avg_row = next(r for r in rows if r['kind'] == 'average')
assert avg_row['owned_pct'] == '80.0' and avg_row['group'] == "Atraxa, Praetors' Voice", avg_row
cube_row = next(r for r in rows if r['kind'] == 'cube' and r['name'] == 'Public Sample Cube')
assert cube_row['owned_pct'] == '75.0' and cube_row['visibility'] == 'public', cube_row
assert load(f'{smoke}/report_meta.json')['bytes'] == len(csv_bytes)

min80 = load(f'{smoke}/min80.json')
assert [d['name'] for d in min80['decks']] == ['Atraxa Sample One', 'Krenko Sample Two'], [d['name'] for d in min80['decks']]
assert min80['decks'][1]['owned_pct'] == 80.0
filt = load(f'{smoke}/filtered.json')
assert [d['name'] for d in filt['decks']] == ['Krenko Sample Two'], filt['decks']
b799 = load(f'{smoke}/budget799.json')
assert 'Krenko Sample Two' not in [d['name'] for d in b799['decks']]
cube_pub = load(f'{smoke}/cubes_public.json')
assert cube_pub['decks'] == [] and [c['name'] for c in cube_pub['_cube']] == ['Public Sample Cube']
cube_all = load(f'{smoke}/cubes_all.json')
assert len(cube_all['_cube']) == 3 and cube_all['_cube'][2]['name'] == 'Private Sample Cube' and cube_all['_cube'][2]['owned_pct'] == 50.0
avg_cmd = load(f'{smoke}/average.json')
assert avg_cmd['object'] == 'reverse_average' and len(avg_cmd['_average']) == 2
by_id = load(f'{smoke}/reverse_by_id.json')
assert [d['name'] for d in by_id['decks']] == names and by_id['matched'] == rev['matched']

prov = load(f'{smoke}/provenance.json')
assert prov['embedded_fixture'] == 'embedded:fixtures/corpus.json'
assert prov['embedded_fixture_sha256'] == fixture_sha
assert prov['imports'] >= 1
assert any(r.get('source') == 'embedded:fixtures/corpus.json' for r in prov['records'])
assert 'Never scrapes' in open('crates/port-p18-deckscraper/NOTICE.md').read() or 'never scrapes' in prov['attribution']

assert load(f'{smoke}/cache0.json')['entries'] == []
cr = load(f'{smoke}/cache_refresh.json')
assert cr['source'] == 'fixture' and cr['sha256'] == fixture_sha and cr['bytes'] > 0
assert load(f'{smoke}/cache1.json')['entries'][0]['source'] == 'fixture'
assert load(f'{smoke}/cache_clear.json')['cleared_entries'] == 1
assert not os.path.exists(f'{data}/cache/fixture.json')

um = load(f'{smoke}/import_corpus.json')
assert um['object'] == 'corpus_import' and um['decks'] == 1 and um['cubes'] == 1 and um['prices'] == 1, um
gi = load(f'{smoke}/global_import.json')
assert gi['object'] == 'collection' and gi['id'] == 1
gci = load(f'{smoke}/global_corpus_import.json')
assert gci['object'] == 'corpus_import' and gci['decks'] == 1
ur = load(f'{smoke}/user_reverse.json')
assert ur['total_candidates'] == {'decks': 6, 'cubes': 4}, ur['total_candidates']
ud = next(d for d in ur['decks'] if d['name'] == 'User Deck')
assert ud['owned_pct'] == 100.0 and ud['required'] == 2 and ud['basics_excluded'] == 5 and ud['missing'] == 0, ud
uc = next(c for c in ur['_cube'] if c['name'] == 'User Public Cube')
assert uc['owned_pct'] == 100.0 and uc['required'] == 1, uc
assert load(f'{smoke}/cache_user_import.json')['source'] == 'user_import'
assert os.stat(f'{data}/port.sqlite3').st_mode & 0o777 == 0o600
assert os.stat(data).st_mode & 0o777 == 0o700
print('CLI smoke PASS (collection shapes, corpus import/export, reverse/average/report text+CSV, filters, cache, provenance, exit codes)')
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
python3 - "$PORT" "$SMOKE_DIR" "$FIXTURE_SHA" "$CSV_SHA" <<'PY'
import hashlib, json, sys, time, urllib.error, urllib.request
port, smoke, fixture_sha, csv_sha = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
base = f"http://127.0.0.1:{port}"
for _ in range(120):
    try:
        urllib.request.urlopen(base + "/healthz", timeout=1).read(); break
    except Exception:
        time.sleep(0.1)
else:
    raise SystemExit("server did not start")

def req(path, code=200, method="GET", body=None, headers=None, raw=False):
    data = body if isinstance(body, (bytes, type(None))) else json.dumps(body).encode()
    hdrs = {"Content-Type": "application/json"} if body is not None and not isinstance(body, bytes) else {}
    hdrs.update(headers or {})
    r = urllib.request.Request(base + path, data=data, method=method, headers=hdrs)
    try:
        resp = urllib.request.urlopen(r, timeout=5)
        status, payload, ctype = resp.status, resp.read(), resp.headers.get("Content-Type", "")
    except urllib.error.HTTPError as e:
        status, payload, ctype = e.code, e.read(), e.headers.get("Content-Type", "")
    if status != code:
        raise SystemExit(f"{path}: HTTP {status} expected {code}: {payload[:300]!r}")
    if raw:
        return payload, ctype
    return json.loads(payload), ctype

health, ct = req("/healthz")
assert health["status"] == "ok" and health["port"] == "p18-deckscraper", health
assert health["runtime"] == "rust-single-binary" and health["ui_assets"] >= 3, health
assert health["decks"] == 5 and health["cubes"] == 3 and health["prices"] == 13, health
assert health["fixture_sha256"] == fixture_sha and health["scraping"] == "disabled", health
assert health["routes"] == 18, health
prov, _ = req("/provenance")
assert prov["embedded_fixture"] == "embedded:fixtures/corpus.json"
assert prov["embedded_fixture_sha256"] == fixture_sha and prov["records"], prov
assert "Never scrapes" in prov["notice"] or "never scrapes" in prov["attribution"]
stats, _ = req("/api/stats"); assert stats["decks"] == 5 and stats["collections"] == 0
sources, _ = req("/api/sources"); assert sources["scraping"] == "refused" and "edhrec" in sources["disabled_sources"]
decks, _ = req("/api/decks"); assert decks["total"] == 5
cubes, _ = req("/api/cubes"); assert cubes["total"] == 3
exported, _ = req("/api/export"); assert exported["schema"] == "port-p18-deckscraper.corpus.v1" and len(exported["decks"]) == 5
sample_bytes, sample_ct = req("/api/sample-collection", raw=True)
fixture_bytes = open("crates/port-p18-deckscraper/fixtures/collection-sample.csv", "rb").read()
assert sample_bytes == fixture_bytes, "sample collection not byte-identical to fixture"
assert "text/csv" in sample_ct

fixture_csv = fixture_bytes.decode()
body = {"own": fixture_csv, "format": "auto", "min_owned_pct": 0, "max_missing": None, "budget_cents": None,
        "commander": None, "kind": "all", "cube_visibility": "public_owned", "include_average": True}
rev, _ = req("/api/reverse", method="POST", body=body)
cli_rev = json.load(open(f"{smoke}/reverse_avg.json"))
assert json.dumps(rev["decks"], sort_keys=True) == json.dumps(cli_rev["decks"], sort_keys=True)
assert json.dumps(rev["_average"], sort_keys=True) == json.dumps(cli_rev["_average"], sort_keys=True)
assert json.dumps(rev["_cube"], sort_keys=True) == json.dumps(cli_rev["_cube"], sort_keys=True)
assert json.dumps(rev["groups"], sort_keys=True) == json.dumps(cli_rev["groups"], sort_keys=True)
assert rev["matched"] == cli_rev["matched"] == {"decks": 5, "average": 2, "cubes": 2}
filt, _ = req("/api/reverse", method="POST", body={"own": fixture_csv, "min_owned_pct": 80})
assert [d["name"] for d in filt["decks"]] == ["Atraxa Sample One", "Krenko Sample Two"]
assert filt["_average"] == [], "include_average false should omit average rows"
budget, _ = req("/api/reverse", method="POST", body={"own": fixture_csv, "budget_cents": 800, "kind": "decks"})
assert "Krenko Sample Two" in [d["name"] for d in budget["decks"]] and "Krenko Sample One" not in [d["name"] for d in budget["decks"]]
commander, _ = req("/api/reverse", method="POST", body={"own": fixture_csv, "commander": "Krenko, Mob Boss", "kind": "decks"})
assert [d["name"] for d in commander["decks"]] == ["Krenko Sample Two", "Krenko Sample One", "Krenko Unpriced Sample"]
ca, _ = req("/api/average", method="POST", body={"own": fixture_csv})
assert ca["object"] == "reverse_average" and len(ca["_average"]) == 2

col, _ = req("/api/collection", method="POST", body={"csv": fixture_csv, "source": "api:smoke"})
assert col["id"] == 1 and col["format"] == "moxfield" and col["unique_cards"] == 7 and col["sha256"] == csv_sha, col
cols, _ = req("/api/collections"); assert cols["total"] == 1
by_id, _ = req("/api/reverse", method="POST", body={"collection_id": 1})
assert [d["name"] for d in by_id["decks"]] == [d["name"] for d in rev["decks"]]

cache0, _ = req("/api/cache"); assert cache0["entries"] == []
cr, _ = req("/api/cache/refresh", method="POST", body={"source": "fixture"})
assert cr["source"] == "fixture" and cr["sha256"] == fixture_sha
cache1, _ = req("/api/cache"); assert cache1["entries"][0]["source"] == "fixture"
err, _ = req("/api/cache/refresh", 400, method="POST", body={"source": "edhrec"})
assert err["code"] == "source_refused" and "source_refused" in err["details"], err
err, _ = req("/api/cache/refresh", 400, method="POST", body={"source": "cubecobra"})
assert err["code"] == "source_refused", err

# Error envelopes and statuses.
err, _ = req("/api/reverse", 400, method="POST", body={"own": ""})
assert err["code"] == "bad_query", err
err, _ = req("/api/reverse", 400, method="POST", body={"own": fixture_csv, "min_owned_pct": 101})
assert err["code"] == "bad_request", err
err, _ = req("/api/reverse", 400, method="POST", body={"own": fixture_csv, "kind": "bogus"})
assert err["code"] == "bad_request", err
err, _ = req("/api/reverse", 400, method="POST", body={})
assert err["code"] == "bad_request", err
err, _ = req("/api/reverse", 404, method="POST", body={"collection_id": 999})
assert err["code"] == "not_found", err
err, _ = req("/api/collection", 400, method="POST", body={"csv": "not,a,collection\n1,2,3\n"})
assert err["code"] == "bad_query", err
err, _ = req("/api/cache/refresh", 400, method="POST", body={})
assert err["code"] == "bad_request", err
err, _ = req("/api/nope", 404)
assert err["code"] == "not_found", err
err, _ = req("/api/does-not-exist", 404, method="POST", body={})
assert err["code"] == "not_found", err

# Embedded UI + assets.
ui, ctype = req("/", raw=True)
ui_s = ui.decode()
assert "text/html" in ctype and "<form" in ui_s and "<label" in ui_s and "commander" in ui_s
assert "P18 deckscraper local port" in ui_s and "Never scrapes EDHREC or CubeCobra" in ui_s
assert "/app.js" in ui_s and "/style.css" in ui_s
assert 'id="csv-file"' in ui_s and 'id="clear-form"' in ui_s and 'class="skip-link"' in ui_s
assert 'aria-labelledby="decks-heading"' in ui_s and 'scope="col"' in ui_s and 'role="status"' in ui_s
assert "http://" not in ui_s and "https://" not in ui_s
js, js_ct = req("/app.js", raw=True)
assert "javascript" in js_ct and b"/api/reverse" in js and b"_average" in js and b"_cube" in js
assert b"csv-file" in js and b"clear-form" in js and b"missingText" in js and b"table-wrap" in js
assert b"http://" not in js and b"https://" not in js
css, css_ct = req("/style.css", raw=True)
assert b"@media" in css and b"max-width: 720px" in css and b"overflow-x: auto" in css
assert "text/css" in css_ct and b"focus-visible" in css
assert b"prefers-color-scheme" in css and b"prefers-reduced-motion" in css and b".sr-only" in css
assert b"http://" not in css and b"https://" not in css

# Corpus import via API, then restart persistence.
custom = {
  "schema": "port-p18-deckscraper.corpus.v1",
  "attribution": "http smoke corpus",
  "prices": {"Opt": [{"set": "ELD", "price_cents": 10}]},
  "decks": [{"id": "h-deck", "name": "HTTP Deck", "commander": "Krenko, Mob Boss", "source": "api",
             "cards": [{"name": "Opt", "qty": 2}, {"name": "Mountain", "qty": 3}]}],
  "cubes": [{"id": "h-cube", "name": "HTTP Cube", "visibility": "public", "source": "api",
             "cards": [{"name": "Opt", "qty": 1}]}]
}
ci, _ = req("/api/corpus", method="POST", body=custom)
assert ci["decks"] == 1 and ci["cubes"] == 1, ci
health2, _ = req("/healthz"); assert health2["decks"] == 6 and health2["cubes"] == 4, health2
prov2, _ = req("/provenance"); assert prov2["imports"] >= 1
print("HTTP smoke PASS (health, provenance, all API routes, CLI JSON equality, collection/corpus/cache, errors, UI, corpus import)")
PY

# Restart persistence.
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
python3 - "$PORT2" "$CSV_SHA" <<'PY'
import json, sys, time, urllib.request
port, csv_sha = sys.argv[1], sys.argv[2]
base = f"http://127.0.0.1:{port}"
for _ in range(120):
    try:
        urllib.request.urlopen(base + "/healthz", timeout=1).read(); break
    except Exception:
        time.sleep(0.1)
else:
    raise SystemExit("server did not restart")
def get(path):
    return json.loads(urllib.request.urlopen(base + path, timeout=5).read())
health = get("/healthz")
assert health["decks"] == 6 and health["cubes"] == 4 and health["collections"] == 1, health
cols = get("/api/collections")
assert cols["total"] == 1 and cols["collections"][0]["sha256"] == csv_sha
cache = get("/api/cache")
assert cache["entries"][0]["source"] == "fixture"
print("HTTP restart persistence PASS")
PY
kill "$SERVER_PID" 2>/dev/null || true
wait "$SERVER_PID" 2>/dev/null || true
SERVER_PID=""

echo "== mutation battery =="
bash "$ROOT/scripts/mutate-p18-deckscraper.sh"

echo "P18 gate: PASS"
