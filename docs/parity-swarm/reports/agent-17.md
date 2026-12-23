# Agent 17 — P10 Gatherling parity-close report

- Port: P10 · crate `port-p10-gatherling` · branch `parity/p10-gatherling`
- Commit: `3eff64adec9062ef0f481d56207103ae6d7498b2` (not merged/pushed)
- Original: live https://gatherling.com/ (v6.0.4, `6f61c8c`) observed strictly black-box in `browser_exec` headless Chromium session `swarm-p10` at 1280x900 and 390x844. X11 `computer_use` unavailable (no reachable X11 display); recorded tooling constraint. No login, no upstream source/PHP/CSS/art/fixtures read or copied.
- Original surfaces walked: index/home, series.php, eventreport.php (Event List + event=Penny Dreadful Mondays 44.04 + active Pre-FIRE League 7.04), profile.php?player=JhowRod1991, ratings.php, decksearch.php, deck.php?mode=view&event=..., register.php, login.php, player.php.

## Gaps

| ID | Sev | Type | Evidence before | Fix | Status |
|---|---|---|---|---|---|
| P10-G1 | P1 | visual/UX | Local `/` was a 215-line dark form/JSON dump (inline `#14151a`/`#a33b2a`, button tabs); original has flame banner + wordmark, two rows of dark rounded orange-text nav, centred charcoal panels and two-column home. | Clean-room rewrite: authored flame SVG emblem, wordmark/subtitle, two-row `.site-nav` with `aria-current`, `assets/site.css` charcoal+orange tokens, ~960px wrap, focus-visible ring. After shots `P10-after-local-home-{desktop,mobile}.png`. | fixed |
| P10-G2 | P1 | functional/visual | Home had no Active/Upcoming Events, statistics, login or Recent Winners, and no `/api/stats`. Original renders all of them. | `core::site_stats` + `GET /api/stats`; home panels hydrate events + stats, API-key login via whoami, recent winners with deck links. Test asserts counters incl. verified=1 after verify. | fixed |
| P10-G3 | P1 | functional/visual | Legacy pages were minimal shells/JSON (before-local eventreport/event/deck/player/series shots); no event report, deck database, full profile, series/ratings/decksearch/register pages. | Server-rendered routes: `/eventreport.php`, `/event.php`, `/deck.php`, `/player.php`, `/profile.php`, `/series.php`, `/ratings.php`, `/decksearch.php`, `/register.php`, `/login.php`, `/forgot.php`, `/report.php`; core helpers `event_metagame`, `deck_mana_stats`, `deck_matchups`, `deck_other_plays`, `player_summary`, `ratings_leaderboard`, `deck_search`. After screenshots captured for each. | fixed |
| P10-G4 | P1 | functional | No archetype %/breakdown, finalists vs registered privacy split, 3-decimal OMW/PGW/OGW standings or Tiebreakers Explained. | `event_page_body` renders summary, TOP N finalists or Registered Players privacy note, Metagame Stats/Breakdown, Current Standings, Tiebreakers Explained, Pairings/Entries tables. Test asserts 2/4 = 50%; gate asserts markers incl. active-event privacy note. | fixed |
| P10-G5 | P2 | functional/visual | Cards lacked `mana_cost`/`cmc`; deck surface lacked grouped maindeck, matchups, mana totals, cost curve/Avg CMC, other plays, comments. | Additive `migrations/0002_cards_mana.sql` seeded/imported from existing fixture fields; deck page groups Creatures/Spells/Lands, sideboard, matchups (Win/Loss), mana chips + Total, curve + Avg CMC, other plays, comments. Test asserts U=15 W=8 B=4 G=4 total 31, curve 3/4/8, avg 2.33; gate asserts `Avg CMC: 2.33`, `Total: 31`. | fixed |
| P10-G6 | P2 | functional/visual | No series directory/ratings/decksearch/register pages; re-drive found decksearch duplicate name+player rows, series Most Recent picked future PDM 1.03, `0:00:00` time and missing detail rows. | `deck_search` aggregates same name+player (`/api/decks` → 4 rows: alice 2, bob 2, carol 1, dave 1); `ratings_leaderboard` latest per player DESC ranks; `format_time` → `12:00am`; series directory/detail show Most Recent (prefers active/finalized → PDM 1.02) and Next (PDM 1.03, 4 January 2027); register/login/forgot wired. | fixed |
| P10-G7 | P2 | a11y/mobile | (Re-drive verification) | a11y home PASS issues=0; targeted a11y 15 legacy routes PASS 0 issues each; audit.js desktop sw=cw=1280, mobile sw=cw=390, bad=[]; one h1, viewport, main, labelled controls, focus outlines. Evidence `P10-a11y-after.json`, `P10-visual-after-metrics.json`. | fixed |
| P10-G8 | P3 | visual/policy | Original character/wordmark art, series logos, Discord OAuth, password-reset email and historical 'highest ever / 20+ matches' aggregates need upstream art/OAuth/SMTP/large dataset. | Authored clean-room flame SVG; API-key login; forgot.php documents no local email (aligns SMTP out-of-scope row P10-11); no original art/fonts/CSS/markup copied. Accepted documented limit, not faked. | open (accepted) |

## Gates (exact outputs)

```
$ bash scripts/gate-port-p10-gatherling.sh
parity rows: 25; pass=24 blocked=0 out=1
fixture hashes:
6dd378540dacb92f95b7bc1fac74589a2ac3c7a05f1a5d9df075a99ccd0c5fcf  crates/port-p10-gatherling/fixtures/cards.jsonl
fcba7d4280100ad912198881effed5870c5d53bc8bc1fa3c49ea36538419a477  crates/port-p10-gatherling/fixtures/formats.json
98aefc96a588f06ded88ad4f6b983e459df73c13243cb6df56b74de7de2ba8f9  crates/port-p10-gatherling/assets/index.html
b93540cc96f65c46c480971f3f7f081f8c85dc83e35a56074277755f2ccbe513  crates/port-p10-gatherling/assets/site.css

running 9 tests
.........
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.24s

CLI version ok: port-p10-gatherling 0.1.0
CLI walk PASS (players, series, event, decks, pairings, reports, standings, finalize, exports, ratings, judge, timer, coverage, invite, imports, provenance)
HTTP walk PASS (api.php actions, REST reads/writes/auth, pages, deck download, embedded UI, portal/stats/ratings/decksearch/register pages)
restart persistence PASS
smoke walk: p10-gatherling CLI + HTTP + /healthz + legacy pages + UI + restart restore PASS
mutation killed: tiebreak 0.33 floor removed
mutation killed: bye points changed 3 -> 2
mutation killed: report agreement check inverted
mutation killed: four-of limit relaxed 4 -> 5
mutation killed: match result winner letter flipped
mutation killed: verified player statistic inverted
mutation killed: ratings leaderboard sort flipped
mutation killed: metagame percentage denominator off by one
mutation killed: average CMC divides by spell count + 1
mutation battery: 9/9 killed
P10 gate: PASS

$ bash scripts/check-parity.sh
parity ok: 46 files, 823 rows, pass=685 blocked=2 out-of-scope=136

$ node scripts/visual-audit/a11y.js (servers-home.json)
PASS port-p10-gatherling issues=0
AUDITED 1 passed=1 failed=0

$ node scripts/visual-audit/audit.js (servers-home.json)
PASS port-p10-gatherling
AUDITED 1 passed=1 failed=0
desktop {'sw': 1280, 'cw': 1280, 'bad': []}; mobile {'sw': 390, 'cw': 390, 'bad': []}

$ targeted legacy a11y (a11y.js copy with per-page path, 15 routes)
PASS p10-home/eventreport-list/eventreport/eventreport-active/deck/profile/player/series-dir/series/ratings/decksearch/register/login/forgot/report issues=0 each
AUDITED 15 passed=15 failed=0
```

## Files changed

- `crates/port-p10-gatherling/assets/index.html` — clean-room home/tools UI rewrite (banner, two-row nav, stats/login/recent winners, Local Tools tabs wired to `/api/stats` + `/api/decks`).
- `crates/port-p10-gatherling/assets/site.css` — new clean-room charcoal+orange stylesheet (served at `/assets/site.css`).
- `crates/port-p10-gatherling/migrations/0002_cards_mana.sql` — additive `cards.mana_cost` / `cards.cmc` migration.
- `crates/port-p10-gatherling/src/core.rs` — mana columns in seed/import; `site_stats`, `ratings_leaderboard`, `deck_search`, `player_summary`, `event_metagame`, `deck_mana_stats`, `deck_matchups`, `deck_other_plays`; series most-recent prefers active/finalized.
- `crates/port-p10-gatherling/src/http.rs` — new legacy page routes + HTML renderers; `/api/stats`, `/api/decks`; `UiAssets` now embeds 2 assets.
- `crates/port-p10-gatherling/src/main.rs` — 2 new tests (portal stats/ratings leaderboard; metagame/deck mana/search/profile).
- `parity/P10-gatherling.csv` — added P10-19..P10-25 (18 → 25 rows).
- `scripts/gate-port-p10-gatherling.sh` — 25-row check, site.css hash print, page/API assertions, privacy/Avg CMC/Total markers.
- `scripts/mutate-p10-gatherling.sh` — 4 new mutations (verified stat, ratings sort, metagame denominator, Avg CMC divisor); 9 total.
- `docs/visual-pass/parity-close-2026-12-23/P10-*` — paired before/after screenshots + a11y/visual JSON evidence (key files copied to workspace `shots/`).

## Blocked / escalation

None blocked. Escalation: none. Constraint noted: X11 desktop `computer_use` unavailable; live original reachable and observed via headless Chromium. Parity rows changed: 7 added (P10-19..P10-25); existing rows unchanged in substance.
