#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="$ROOT/target"
python3 - <<'PY'
import csv, sys
from pathlib import Path
p = Path('parity/P10-gatherling.csv')
rows = list(csv.DictReader(p.open()))
required = ['id','upstream','surface','behavior','test','status','evidence']
if not rows:
    sys.exit('empty parity file')
if list(rows[0].keys()) != required:
    sys.exit(f'bad columns: {list(rows[0].keys())}')
allowed = {'pass','blocked','out-of-scope'}
for r in rows:
    if None in r or None in r.values():
        sys.exit(f'extra columns or missing columns in {r.get("id")}: {r}')
    for k in required:
        if not (r.get(k) or '').strip():
            sys.exit(f'empty {k} in {r.get("id")}')
    if r['status'] not in allowed:
        sys.exit(f'bad status in {r["id"]}: {r["status"]}')
if len(rows) != 25:
    sys.exit(f'expected 25 P10 inventory rows, got {len(rows)}')
print(f'parity rows: {len(rows)}; pass={sum(r["status"]=="pass" for r in rows)} blocked={sum(r["status"]=="blocked" for r in rows)} out={sum(r["status"]=="out-of-scope" for r in rows)}')
PY
echo "fixture hashes:"
sha256sum crates/port-p10-gatherling/fixtures/cards.jsonl crates/port-p10-gatherling/fixtures/formats.json crates/port-p10-gatherling/assets/index.html crates/port-p10-gatherling/assets/site.css
cargo test -p port-p10-gatherling --quiet
cargo build --release -p port-p10-gatherling
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN="$TARGET_DIR/release/port-p10-gatherling"
test -x "$BIN"
SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mtg-ports-p10-smoke.XXXXXX")"
cleanup() { rm -rf "$SMOKE_DIR"; }
trap cleanup EXIT
PORT="$(python3 - <<'PY'
import socket
s=socket.socket(); s.bind(('127.0.0.1',0)); print(s.getsockname()[1]); s.close()
PY
)"
python3 - "$BIN" "$PORT" "$SMOKE_DIR" <<'PY'
import json, os, socket, subprocess, sys, time, urllib.error, urllib.parse, urllib.request
bin_path, port, smoke = sys.argv[1], sys.argv[2], sys.argv[3]
data = os.path.join(smoke, 'data')
DECK = "4 Whir of Invention\n4 Swarmyard\n4 Mesa Enchantress\n4 Abrupt Decay\n3 Pteramander"
SIDE = "1 Pteramander"

def cli(*args, expect=0):
    cmd = [bin_path, '--headless', '--data-dir', data, *args]
    proc = subprocess.run(cmd, capture_output=True, text=True)
    if proc.returncode != expect:
        raise SystemExit(f'CLI failed {cmd}: rc={proc.returncode} stdout={proc.stdout!r} stderr={proc.stderr!r}')
    return json.loads(proc.stdout) if proc.stdout.strip() else None

version = subprocess.run([bin_path, '--version'], capture_output=True, text=True, check=True).stdout
assert 'port-p10-gatherling' in version and '0.1.0' in version, version
print('CLI version ok:', version.strip())

# --- CLI walk: players, series, event, decks, start, reports, finalize ---
cli('player-register', 'root', '--password', 'pw', '--super')
for p in ['alice', 'bob', 'carol', 'dave', 'eve']:
    cli('player-register', p, '--password', 'pw', '--email', f'{p}@example.test', '--mtgo', f'mtgo_{p}')
root_key = cli('player-api-key', 'root')['key']
assert len(root_key) >= 16
series = cli('series-create', 'PDM', '--organizer', 'root', '--format', 'Modern', '--mtgo-room', 'smoke')
assert series['name'] == 'PDM' and series['organizers'] == ['root'], series
ev = cli('event-create', 'Smoke 1.01', '--series', 'PDM', '--season', '1', '--number', '1',
         '--format', 'Modern', '--host', 'root', '--mainrounds', '2', '--mainstruct', 'Swiss',
         '--start', '2030-01-01 18:00', '--player-reportable', '1')
assert ev['name'] == 'Smoke 1.01' and ev['mainrounds'] == 2 and ev['active'] == 0, ev
for p in ['alice', 'bob', 'carol', 'dave']:
    reg = cli('event-register', 'Smoke 1.01', p, '--decklist', DECK, '--sideboard', SIDE, '--archetype', 'Smoke', '--deck-name', f'Deck {p}')
    assert reg['success'] is True and reg['deck']['valid'] is True, reg
    assert reg['deck']['maindeck_count'] == 19 and reg['deck']['sideboard_count'] == 1, reg
bad = cli('event-register', 'Smoke 1.01', 'eve', '--decklist', '5 Whir of Invention\n1 Not A Real Card\n4 The Darkhold')
assert bad['deck']['valid'] is False
bad_errors = '\n'.join(bad['deck']['errors'])
for needle in ['Could not find card in database', 'No more than four of any card', 'is banned in Modern']:
    assert needle in bad_errors, bad_errors
cli('event-remove-player', 'Smoke 1.01', 'eve')
started = cli('event-start', 'Smoke 1.01')
assert started['active'] == 1 and started['current_round'] == 1, started
m1 = cli('match-list', 'Smoke 1.01', '--round', '1')['matches']
assert len(m1) == 2 and all(m['result'] == 'P' for m in m1), m1
# Verify first match only -> round still unresolved.
r = cli('match-report', str(m1[0]['id']), 'a', 'W20')
assert r['verified'] is False, r
assert cli('event-show', 'Smoke 1.01')['current_round'] == 1
r = cli('match-report', str(m1[0]['id']), 'b', 'L20')
assert r['verified'] is True and r['match']['result'] == 'A', r
assert cli('event-show', 'Smoke 1.01')['current_round'] == 1
r = cli('match-report', str(m1[1]['id']), 'a', 'W21')
r = cli('match-report', str(m1[1]['id']), 'b', 'L21')
assert r['verified'] is True, r
ev2 = cli('event-show', 'Smoke 1.01')
assert ev2['current_round'] == 2 and ev2['active'] == 1, ev2
standings = cli('standings', 'Smoke 1.01', '--recalculate')['standings']
assert standings[0]['score'] == 3 and len(standings) == 4, standings
winners = [s for s in standings if s['score'] == 3]
assert len(winners) == 2 and all(abs(s['OP_Match'] - 0.33) < 1e-6 for s in winners), standings
losers = [s for s in standings if s['score'] == 0]
assert len(losers) == 2 and all(abs(s['OP_Match'] - 1.0) < 1e-6 for s in losers), standings
m2 = cli('match-list', 'Smoke 1.01', '--round', '2')['matches']
assert len(m2) == 2, m2
cli('match-report', str(m2[0]['id']), 'a', 'W20')
cli('match-report', str(m2[0]['id']), 'b', 'L20')
cli('match-report', str(m2[1]['id']), 'a', 'W20')
failed = cli('match-report', str(m2[1]['id']), 'b', 'W20')
assert failed['match']['verification'] == 'failed', failed
fixed = cli('match-report', str(m2[1]['id']), 'b', 'L20')
assert fixed['verified'] is True, fixed
final = cli('event-show', 'Smoke 1.01')
assert final['active'] == 0 and final['finalized'] == 1, final
assert final['finalists'] and final['finalists'][0]['medal'] == '1st', final['finalists']
assert final['decks'] and len(final['decks']) == 4, len(final.get('decks', []))
rounds = cli('rounds', 'Smoke 1.01')
assert rounds['total_rounds'] == 2 and len(rounds['rounds']) == 2, rounds
deck_id = final['entries'][0]['deck']
deck = cli('deck-show', str(deck_id))
assert deck['found'] == 1 and deck['maindeck']['Whir of Invention'] == 4, deck
assert cli('deck-validate', str(deck_id))['valid'] is True
# Exports
out_csv = os.path.join(smoke, 'standings.csv')
ex = cli('export', 'Smoke 1.01', '--kind', 'standings', '--format', 'csv', '--out', out_csv)
assert ex['bytes'] > 20 and os.path.exists(out_csv)
assert open(out_csv).read().startswith('rank,player,score,omw,pgw,ogw')
out_text = os.path.join(smoke, 'pairings.txt')
cli('export', 'Smoke 1.01', '--kind', 'pairings', '--format', 'text', '--out', out_text)
assert 'Round 1:' in open(out_text).read() and 'Round 2:' in open(out_text).read()
out_decks = os.path.join(smoke, 'decks.json')
cli('export', 'Smoke 1.01', '--kind', 'decks', '--format', 'json', '--out', out_decks)
assert len(json.load(open(out_decks))['decks']) == 4
# Ratings + series season standings
ratings = cli('ratings-show', '--event', 'Smoke 1.01', '--format', 'Composite')['ratings']
assert len(ratings) == 4 and any(r['rating'] != 1600 for r in ratings), ratings
assert len(cli('ratings-show', '--event', 'Smoke 1.01', '--format', 'Modern')['ratings']) == 4
cli('series-season-points', 'PDM', '1', 'Smoke 1.01', 'alice', '2', '--reason', 'smoke bonus')
ss = cli('series-standings', 'PDM', '1')
assert ss['series'] == 'PDM' and ss['standings'], ss
# Judge, timer, coverage, invite, imports, provenance
call = cli('judge-call', 'Smoke 1.01', '--round', '2', '--player', 'alice', 'slow play report')
assert call['status'] == 'open', call
assert cli('judge-list', '--event', 'Smoke 1.01', '--status', 'open')['count'] >= 1
resolved = cli('judge-resolve', str(call['id']), 'warning issued')
assert resolved['status'] == 'resolved' and resolved['resolution'] == 'warning issued'
assert cli('timer-start', 'Smoke 1.01', '--round', '2', '--minutes', '50')['running'] is True
assert cli('timer-status', 'Smoke 1.01')['remaining_seconds'] > 2900
assert cli('timer-pause', 'Smoke 1.01')['paused'] is True
cli('timer-resume', 'Smoke 1.01')
assert cli('timer-stop', 'Smoke 1.01')['stopped'] is True
assert cli('coverage-add', 'Smoke 1.01', '--kind', 'feature', '--player', 'alice', 'feature match note')['kind'] == 'feature'
assert cli('coverage-list', 'Smoke 1.01')['count'] == 1
inv = cli('invite', 'Smoke 1.01', 'alice', '--message', 'please join next week')
assert inv['success'] is True and inv['smtp_delivery'] is False, inv
assert os.path.exists(os.path.join(data, 'mail.outbox.jsonl'))
assert 'please join next week' in open(os.path.join(data, 'mail.outbox.jsonl')).read()
assert cli('invitations', 'Smoke 1.01')['count'] == 1
extra = os.path.join(smoke, 'extra_cards.jsonl')
open(extra, 'w').write(json.dumps({'name': 'Imported Smoke Card', 'id': 'smoke-1', 'type_line': 'Instant', 'rarity': 'common', 'set': 'smk', 'legalities': {'modern': 'legal'}}) + '\n')
imp = cli('import-cards', extra)
assert imp['imported'] == 1 and imp['provenance_recorded'] is True, imp
assert len(cli('cards-list')['cards']) == 12
prov = open(os.path.join(data, 'provenance.jsonl')).read()
assert 'embedded:fixtures/cards.jsonl' in prov and 'import-cards:' in prov, prov
print('CLI walk PASS (players, series, event, decks, pairings, reports, standings, finalize, exports, ratings, judge, timer, coverage, invite, imports, provenance)')

# --- HTTP walk ---
def http(method, path, body=None, headers=None, expect=200, base_port=None):
    url = f'http://127.0.0.1:{base_port or port}{path}'
    data = json.dumps(body).encode() if body is not None else None
    hdr = {'Content-Type': 'application/json'} if body is not None else {}
    if headers:
        hdr.update(headers)
    req = urllib.request.Request(url, data=data, headers=hdr, method=method)
    try:
        resp = urllib.request.urlopen(req, timeout=8)
        status, raw, rh = resp.status, resp.read(), resp.headers
    except urllib.error.HTTPError as e:
        status, raw, rh = e.code, e.read(), e.headers
    if status != expect:
        raise SystemExit(f'HTTP {method} {path}: expected {expect} got {status}: {raw[:500]!r}')
    if raw and raw[:1] in (b'{', b'['):
        return json.loads(raw)
    return raw

def wait_health(base_port):
    for _ in range(120):
        try:
            h = http('GET', '/healthz', base_port=base_port)
            if h.get('status') == 'ok':
                return h
        except Exception:
            pass
        time.sleep(0.1)
    raise SystemExit('server did not start')

port_probe = socket.socket(); port_probe.bind(('127.0.0.1', 0)); port = port_probe.getsockname()[1]; port_probe.close()
server = subprocess.Popen([bin_path, '--data-dir', data, 'serve', '--addr', f'127.0.0.1:{port}'],
                          stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
try:
    health = wait_health(port)
    assert health['port'] == 'p10-gatherling' and health['status'] == 'ok', health
    assert health['events'] >= 1 and health['players'] >= 5 and health['cards'] >= 12 and health['ui_assets'] >= 1, health
    assert health['api'] == '/api' and health['legacy_api'] == '/api.php', health
    q = urllib.parse.quote
    assert http('GET', '/api?action=api_version')['version'] == 2
    evi = http('GET', f'/api?action=eventinfo&event={q("Smoke 1.01")}')
    assert evi['name'] == 'Smoke 1.01' and evi['finalized'] == 1 and len(evi['standings']) == 4, evi
    assert 'error' in http('GET', '/api?action=eventinfo&event=DoesNotExist')
    assert http('GET', f'/api?action=deckinfo&deck={deck_id}')['found'] == 1
    assert http('GET', '/api?action=seriesinfo&series=PDM')['success'] is True
    assert len(http('GET', '/api?action=known_cards_catalog')) == 12
    assert http('GET', '/api?action=active_events') == {}
    assert 'Smoke 1.01' in http('GET', '/api?action=recent_events')
    assert http('GET', '/api?action=unknown_xyz', expect=400)['success'] is False
    assert http('GET', '/api/does-not-exist', expect=404)['error'] == 'not_found'
    assert http('GET', '/this-page-does-not-exist', expect=404)
    # REST reads
    assert len(http('GET', '/api/players')['players']) >= 5
    assert http('GET', '/api/players/alice')['name'] == 'alice'
    assert http('GET', '/api/series/PDM')['name'] == 'PDM'
    assert http('GET', '/api/series/PDM/standings?season=1')['series'] == 'PDM'
    assert http('GET', '/api/events')['count'] >= 1
    assert http('GET', f'/api/events/{q("Smoke 1.01")}')['finalized'] == 1
    assert len(http('GET', f'/api/events/{q("Smoke 1.01")}/matches')['matches']) == 4
    assert len(http('GET', f'/api/events/{q("Smoke 1.01")}/rounds')['rounds']) == 2
    assert http('GET', f'/api/events/{q("Smoke 1.01")}/export?kind=standings&format=csv')['content'].startswith('rank,player,score')
    assert http('GET', f'/api/decks/{deck_id}/validate')['valid'] is True
    dl = http('GET', f'/api/decks/{deck_id}/download')
    assert b'4 Whir of Invention' in dl and b'Sideboard' in dl
    assert len(http('GET', '/api/ratings?event=Smoke%201.01&format=Composite')['ratings']) == 4
    assert http('GET', '/api/cards')['total_cards'] == 12
    assert http('GET', f'/api/events/{q("Smoke 1.01")}/coverage')['count'] == 1
    assert http('GET', f'/api/events/{q("Smoke 1.01")}/invitations')['count'] == 1
    assert http('GET', f'/api/events/{q("Smoke 1.01")}/judge-calls')['count'] >= 1
    assert http('GET', f'/api/events/{q("Smoke 1.01")}/timer')['running'] is False
    assert len(http('GET', '/api/players/root')['name']) > 0
    # Auth enforcement on REST + api.php
    assert http('POST', '/api/events', {'series': 'PDM', 'format': 'Modern'}, expect=401)['success'] is False
    auth = {'X-Username': 'root', 'X-Apikey': root_key}
    created = http('POST', '/api/events', {'name': 'Smoke 1.02', 'series': 'PDM', 'format': 'Modern', 'host': 'root', 'season': 1, 'number': 2, 'mainrounds': 1, 'start': '2030-01-02 18:00'}, headers=auth)
    assert created['name'] == 'Smoke 1.02' and created['active'] == 0, created
    for p in ['alice', 'bob']:
        reg = http('POST', f'/api/events/{q("Smoke 1.02")}/register', {'player': p, 'decklist': DECK, 'sideboard': SIDE, 'archetype': 'REST'})
        assert reg['success'] is True and reg['deck']['valid'] is True, reg
    started2 = http('POST', f'/api/events/{q("Smoke 1.02")}/start', {})
    assert started2['active'] == 1 and started2['current_round'] == 1, started2
    match2 = http('GET', f'/api/events/{q("Smoke 1.02")}/matches')['matches'][0]
    assert http('POST', f'/api/match/{match2["id"]}/report', {'player': 'a', 'result': 'W20'})['verified'] is False
    rep = http('POST', f'/api/match/{match2["id"]}/report', {'player': 'b', 'result': 'L20'})
    assert rep['verified'] is True and rep['match']['result'] == 'A', rep
    fin2 = http('GET', f'/api/events/{q("Smoke 1.02")}')
    assert fin2['finalized'] == 1 and fin2['finalists'][0]['medal'] == '1st', fin2
    # api.php action writes: create_event + addplayer + start_event
    act = http('POST', '/api.php?action=create_event', {'series': 'PDM', 'format': 'Modern', 'name': 'Smoke 1.03', 'host': 'root', 'season': 1, 'number': 3, 'mainrounds': 1, 'start': '2030-01-03 18:00'}, headers=auth)
    assert act['success'] is True and act['event']['name'] == 'Smoke 1.03', act
    for p in ['alice', 'bob']:
        add = http('POST', '/api.php?action=addplayer', {'event': 'Smoke 1.03', 'addplayer': p, 'decklist': DECK.replace('\n', '|')}, headers=auth)
        assert add['success'] is True, add
    st3 = http('POST', '/api.php?action=start_event', {'event': 'Smoke 1.03'}, headers=auth)
    assert st3['active'] == 1 and st3['current_round'] == 1, st3
    # REST admin/extension writes on finalized event
    jc = http('POST', f'/api/events/{q("Smoke 1.01")}/judge-calls', {'round': 2, 'player': 'bob', 'reason': 'REST judge call'})
    assert jc['status'] == 'open'
    jr = http('POST', f'/api/judge-calls/{jc["id"]}/resolve', {'resolution': 'no action'})
    assert jr['status'] == 'resolved'
    tm = http('POST', f'/api/events/{q("Smoke 1.01")}/timer', {'round': 2, 'minutes': 40})
    assert tm['running'] is True
    assert http('POST', f'/api/events/{q("Smoke 1.01")}/timer/pause', {})['paused'] is True
    http('POST', f'/api/events/{q("Smoke 1.01")}/timer/resume', {})
    http('POST', f'/api/events/{q("Smoke 1.01")}/timer/stop', {})
    assert http('POST', f'/api/events/{q("Smoke 1.01")}/coverage', {'kind': 'match', 'note': 'REST coverage'})['id'] >= 1
    inv2 = http('POST', f'/api/events/{q("Smoke 1.01")}/invite', {'player': 'bob', 'message': 'REST invite'})
    assert inv2['success'] is True and inv2['smtp_delivery'] is False
    assert http('POST', '/api/players', {'name': 'frank', 'password': 'pw', 'email': 'frank@example.test'})['name'] == 'frank'
    assert http('POST', '/api/players/alice', {'mtga': 'alice_mtga'})['mtga_username'] == 'alice_mtga'
    # Portal statistics + deck search REST helpers.
    stats = http('GET', '/api/stats')
    assert stats['events'] >= 3 and stats['players'] >= 6 and stats['decks'] >= 8 and stats['matches'] >= 5, stats
    assert stats['unique_decks'] >= 4 and stats['formats'] == 11 and stats['series'] >= 1, stats
    ds_api = http('GET', '/api/decks?card=Whir&player=alice')
    assert ds_api['count'] >= 1 and any(d['name'].startswith('Deck ') for d in ds_api['decks']), ds_api
    assert http('GET', '/api/decks?player=nobodyatall')['count'] == 0
    qauth = http('GET', f'/api.php?action=whoami&username=root&apikey={q(root_key)}')
    assert qauth['name'] == 'root', qauth
    # HTML + embedded UI
    ui = http('GET', '/').decode()
    assert 'P10 Gatherling local port' in ui and '<form' in ui and 'eventForm' in ui and 'standingsOut' in ui, 'embedded UI missing expected forms'
    for needle in ['Gatherling Statistics', 'Login to Gatherling', 'Recent Winners', 'Active Events', 'Upcoming Events', 'Welcome to Gatherling!', 'site.css', '/ratings.php', '/decksearch.php', '/register.php', '/login.php']:
        assert needle in ui, f'home UI missing {needle}'
    assert ui.count('<h1') == 1, 'home must have a single h1'
    ev_html = http('GET', f'/event.php?name={q("Smoke 1.01")}').decode()
    assert 'Smoke 1.01' in ev_html and 'Standings' in ev_html and 'Schedule and Rules' in ev_html and 'Pairings / Matches' in ev_html, ev_html[:500]
    for needle in ['Event Report', 'Metagame Stats', 'Metagame Breakdown', 'Current Standings', 'Tiebreakers Explained', 'OMW %', 'TOP ', 'Match Points', '1st', 'Deck alice', 'site.css', 'name="viewport"', '<main', 'Started']:
        if needle == 'Started':
            continue
        assert needle in ev_html, f'event report missing {needle}'
    assert 'active=' not in ev_html.split('Schedule and Rules')[0], 'debug status line must not leak into event summary'
    assert ev_html.count('<h1') == 1, 'event page must have a single h1'
    assert 'Smoke 1.01' in http('GET', f'/event/{q("Smoke 1.01")}').decode()
    er_html = http('GET', '/eventreport.php').decode()
    assert 'Smoke 1.01' in er_html and 'Event Report' in er_html and 'Filter Events' in er_html and 'No. Players' in er_html and 'Host(s)' in er_html, er_html[:500]
    ev_rep = http('GET', f'/eventreport.php?event={q("Smoke 1.01")}').decode()
    assert 'Smoke 1.01' in ev_rep and 'Metagame Stats' in ev_rep and 'TOP ' in ev_rep, ev_rep[:500]
    active_rep = http('GET', f'/eventreport.php?event={q("Smoke 1.03")}').decode()
    assert 'Registered Players' in active_rep and 'Deck lists are not shown for privacy until event is finalized.' in active_rep, active_rep[:500]
    deck_html = http('GET', f'/deck.php?id={deck_id}').decode()
    assert 'Maindeck' in deck_html and 'Whir of Invention' in deck_html and 'Download .txt' in deck_html
    for needle in ['Deck Database', 'Matchups', 'Mana Symbols', 'Casting Costs', 'Avg CMC: 2.33', 'Total: 31', 'Creatures', 'Spells', 'Lands', 'This deck also played as', 'Comments', 'R1']:
        assert needle in deck_html, f'deck page missing {needle}'
    assert ('Win' in deck_html) or ('Loss' in deck_html), 'deck matchups must show outcomes'
    assert 'Maindeck' in http('GET', f'/deck/{deck_id}').decode()
    deckdl = http('GET', f'/deckdl.php?id={deck_id}')
    assert b'4 Whir of Invention' in deckdl and b'Sideboard' in deckdl
    player_html = http('GET', '/player.php?player=alice').decode()
    assert 'Events' in player_html and 'Ratings' in player_html and 'Smoke 1.01' in player_html, player_html[:500]
    for needle in ['Player Profile', 'Medal Winning Decks', 'Edit Player Information', 'Rating:', 'Matches Played:', 'Record:', 'Favorite Format:', 'Favorite Series:', 'Last Active:', 'Email:', 'Time Zone:']:
        assert needle in player_html, f'player page missing {needle}'
    assert 'Player alice' in http('GET', '/player/alice').decode()
    profile_html = http('GET', '/profile.php?player=alice').decode()
    assert 'Profile alice' in profile_html and 'Medal Winning Decks' in profile_html and 'Player Lookup' in profile_html
    series_html = http('GET', '/series.php?series=PDM').decode()
    assert 'PDM' in series_html and 'Smoke 1.01' in series_html and 'Organizers' in series_html, series_html[:500]
    for needle in ['Regular Time', 'Rules', 'Most Recent Event', 'Hosted by']:
        assert needle in series_html, f'series detail missing {needle}'
    series_dir = http('GET', '/series.php').decode()
    assert 'Series Events' in series_dir and 'PDM' in series_dir and 'Hosted by' in series_dir and 'Most Recent Event' in series_dir and 'Next Event' in series_dir, series_dir[:500]
    ratings_html = http('GET', '/ratings.php').decode()
    assert 'Ratings' in ratings_html and 'Select a rating to display:' in ratings_html and 'Rank' in ratings_html and 'alice' in ratings_html, ratings_html[:500]
    assert 'Modern' in http('GET', '/ratings.php?format=Modern').decode()
    decksearch_html = http('GET', '/decksearch.php').decode()
    assert 'Deck Search' in decksearch_html and 'Most Played Decks' in decksearch_html and 'Deck alice' in decksearch_html, decksearch_html[:500]
    ds_html = http('GET', '/decksearch.php?card=Whir&player=alice').decode()
    assert 'Search Results' in ds_html and 'Deck alice' in ds_html, ds_html[:500]
    reg_html = http('GET', '/register.php').decode()
    assert 'Passwords are required to be at least 8 characters long.' in reg_html and 'MTGO username' in reg_html and 'registerForm' in reg_html and 'Time Zone' in reg_html
    login_html = http('GET', '/login.php').decode()
    assert 'Gatherling Username' in login_html and 'Gatherling API Key' in login_html and 'Log In' in login_html and 'Forgot your password?' in login_html
    forgot_html = http('GET', '/forgot.php').decode()
    assert 'Forgot Password' in forgot_html and 'does not send email' in forgot_html and 'player-api-key' in forgot_html
    report_html = http('GET', f'/report.php?match_id={match2["id"]}').decode()
    assert 'Submit match result' in report_html and 'reportForm' in report_html
    assert 'Standings' in http('GET', f'/standings?event={q("Smoke 1.01")}').decode()
    ui10 = http('GET', '/assets/index.html')
    assert b'P10 Gatherling local port' in ui10
    assert b'name="viewport"' in ui10 and b'site.css' in ui10
    for needle in [b'role="tablist"', b'role="tab"', b'id="tab-home"', b'id="panel-events"', b'id="activeEvents"', b'id="upcomingEvents"', b'id="recentWinners"', b'class="portal-grid"']:
        assert needle in ui10, needle
    assert b'refreshPortal' in ui10
    css = http('GET', '/assets/site.css')
    assert b'@media' in css and b'#a33b2a' in css and b'.portal-grid' in css and b'.site-nav' in css
    print('HTTP walk PASS (api.php actions, REST reads/writes/auth, pages, deck download, embedded UI, portal/stats/ratings/decksearch/register pages)')
    # Restart and verify state persisted under --data-dir.
    server.terminate(); server.wait(timeout=10)
    probe = socket.socket(); probe.bind(('127.0.0.1', 0)); port2 = probe.getsockname()[1]; probe.close()
    server = subprocess.Popen([bin_path, '--data-dir', data, 'serve', '--addr', f'127.0.0.1:{port2}'],
                              stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
    health2 = wait_health(port2)
    assert health2['events'] >= 3, health2
    restored = http('GET', f'/api?action=eventinfo&event={q("Smoke 1.01")}', base_port=port2)
    assert restored['finalized'] == 1 and len(restored['standings']) == 4, restored
    restored3 = http('GET', f'/api/events/{q("Smoke 1.03")}', base_port=port2)
    assert restored3['active'] == 1, restored3
    print('restart persistence PASS')
finally:
    if server.poll() is None:
        server.terminate()
        try:
            server.wait(timeout=10)
        except Exception:
            server.kill()

print('smoke walk: p10-gatherling CLI + HTTP + /healthz + legacy pages + UI + restart restore PASS')
PY
bash "$ROOT/scripts/mutate-p10-gatherling.sh"
echo "P10 gate: PASS"
