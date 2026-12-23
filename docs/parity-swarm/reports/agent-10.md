# Agent 10 — P03 CubeCobra parity-close report

- Port: P03 · crate `port-p03-cubecobra` · branch `parity/p03-cubecobra`
- Commit: `e8f964d98dbb74d92e7c11ad47052748d1024936` (not merged/pushed)
- Original: live https://cubecobra.com/ (landing, `/search?order=pop`, `/cube/list/HIAZ`, `/tool/p1p1/daily`) observed strictly black-box in `browser_exec` headless Chromium session `swarm-p03` at 1280x900 and 390x844. X11 `computer_use` unavailable (no reachable X11 display); consent overlay dismissed with Accept; no login; no upstream source/assets/CSS/fixtures read or copied.

## Gaps

| ID | Sev | Type | Evidence before | Fix | Status |
|---|---|---|---|---|---|
| P03-G1 | P1 | visual/UX | Local `/` was a 3077px (desktop) / 8251px (mobile) single dark form dump; no landing hero, search hero or featured cube cards. Original landing has brand nav, hero search + Try chips, FEATURED CUBES cards. | Clean-room UI rewrite in `crates/port-p03-cubecobra/assets/index.html`: dark nav, green hero search, Try chips, featured cube cards from `/api/cubes`, accessible collapsible tool sections; gate markers added in `scripts/gate-port-p03-cubecobra.sh`. After: 1584px desktop; 2253px initial mobile; sw=cw=390. | fixed |
| P03-G2 | P1 | functional/UX | Any form action only updated `#out` at page bottom (top=2679px vs 900 viewport) so no visible feedback. | Sticky Result sidebar on desktop; fixed bottom toast on <=1024px with click jump to result; hero `role=status`; verified toast visible after Add card and jump puts result top=385 within 844 viewport. | fixed |
| P03-G3 | P2 | visual/functional | Browse only pill links; Show cube raw JSON. Original cube page has green cube banner, board tabs, color columns. | Featured cards (tags, likes, card_count, author, description, View cube/Use id); `#cube-view` banner + Mainboard/Maybeboard/Considering ARIA tabs + tinted color columns with clickable rows into Edit card. Verified cols White(1), Multicolored(1), Lands(1); Maybeboard -> Green(1); row fill cube=fixture-cube row_id=2. | fixed |
| P03-G4 | P2 | visual/functional | Analytics/Legality/Pick stats raw JSON only. | Stat tiles, scaled mana-curve bars, color chips, 12 legality rows, pick-stat numeric tiles. Verified 3 total / 1 creature / 1 land and 3 bars; Modern 3 legal, Pauper 0 legal/3 not legal. | fixed |
| P03-G5 | P2 | functional/visual | Sample/Daily pack raw JSON; Vote with blank optional Voter failed `user is required`. | `#pack-view` card grid, aria-pressed selectable tiles fill Vote card, live status; Vote defaults voter to `local`, validates blank card, updates vote count. Verified 3 tiles, selection Swarmyard, vote 200, meta 0->1 vote(s), total_votes 1. | fixed |
| P03-G6 | P2 | a11y/mobile | Re-drive: a11y FAIL 40 unnamed buttons from closed `<details>`; mobile hero form 483px tall (Query 260px) from flex-basis leak. | Accessible `<h2><button aria-expanded aria-controls>` accordions + `.tool-body[hidden]`; mobile `.hero form label.q/.o` flex 0 0 auto. After: a11y PASS 0 issues (14 headings, 155 focusables); mobile form 194px, inputs 35px. | fixed |
| P03-G7 | P3 | visual/UX | Filter/Category tree/Tags/Changelog/Compare raw JSON. | Rendered lists/timeline/tiles: category tree 6 paths; 8 tag cards; changelog after card add shows 1 entry ("Version 2 • local / Mainboard: Added: Abrupt Decay"); compare 5 count tiles; filter 1 matching card. | fixed |
| P03-G8 | P3 | visual/policy | Original licensed hero art/emblem and mobile menu not reproducible clean-room. | Stylized green/charcoal gradient hero, "C" badge, wrapped mobile nav; no original art/CSS copied. | open (accepted) |

## Gates (exact outputs)

```
$ bash scripts/gate-port-p03-cubecobra.sh
parity rows: 28; pass=21 blocked=0 out=7
fixtures:
6dd378540dacb92f95b7bc1fac74589a2ac3c7a05f1a5d9df075a99ccd0c5fcf  crates/port-p03-cubecobra/fixtures/cards.jsonl
5db69f4a89ffba8615df867a7732f73a2eafb74a87f3c67040500ad256b1c953  crates/port-p03-cubecobra/fixtures/cube.json
3c299cb6d78ae09bd4d2ed27b68af8510779bceb89ce71104455ac082c1b64f7  crates/port-p03-cubecobra/fixtures/fixture-cube.csv
d9b00b8ef1f0ed19ccf3868039e45692d7d6a26ceb69849d54c2db4217ad8b46  crates/port-p03-cubecobra/assets/index.html
running 12 tests ... test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.28s
port-p03-cubecobra 0.1.0
smoke: CLI walk PASS
smoke: HTTP walk PASS
mutation kills: 5/5
P03 gate: PASS

$ bash scripts/check-parity.sh
parity ok: 46 files, 814 rows, pass=676 blocked=2 out-of-scope=136

$ SERVERS=p03-servers.json OUT_DIR=p03-final-a11y node scripts/visual-audit/a11y.js
PASS port-p03-cubecobra issues=0
AUDITED 1 passed=1 failed=0

$ SERVERS=p03-servers.json OUT_DIR=p03-final-audit node scripts/visual-audit/audit.js
PASS port-p03-cubecobra
AUDITED 1 passed=1 failed=0
desktop {'sw': 1280, 'cw': 1280, 'bad': 0}; mobile {'sw': 390, 'cw': 390, 'bad': 0}
```

## Files changed

- `crates/port-p03-cubecobra/assets/index.html` — clean-room CubeCobra-style embedded UI rewrite (hero/search, featured cards, cube view, pack grid, analytics/legality, tags, history, compare, toasts/sticky result, accessible accordions).
- `scripts/gate-port-p03-cubecobra.sh` — added parity-close UI marker assertions.
- `docs/visual-pass/parity-close-2026-12-23/P03-*.png`, `P03-a11y-final.json`, `P03-visual-final.json` — paired before/after and final gate evidence (copied to workspace `shots/`).

## Blocked / escalation

None blocked. Escalation: none. Constraint noted: desktop `computer_use` unavailable (X11), used `browser_exec` headless Chromium; live original reachable. Parity rows changed: 0 (28 P03 rows unchanged).
