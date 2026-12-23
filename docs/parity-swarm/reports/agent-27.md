# Agent 27 — P30 MTG Hunter parity close

- Port: **P30** (MTG Hunter, upstream PAK90/mtg-hunter), crate `port-p30-mtg-hunter`
- Worktree: `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p30-mtg-hunter`
- Branch: `parity/p30-mtg-hunter` (committed, not merged/pushed)
- Commit: `17cf262a70d8f0cede0ddae0e60d1e4dca564a82`
- Gate: `scripts/gate-port-p30-mtg-hunter.sh` → **P30 gate PASS** (11/11 mutations killed)
- Server used for re-drive: `127.0.0.1:18300` (stopped before finishing)

## Original observation (strictly black box)

- Live `https://mtg-hunter.com/` is a static **"down for refurbishment"** page (curl: HTTP 200,
  2127 bytes, `Last-Modified 2021-07-07`) — not usable as the app.
- Observed the original app through the Wayback Machine in headless Chromium (`browser_exec`,
  session `swarm-p30`): `https://web.archive.org/web/20171019042635/http://mtg-hunter.com/`
  rendered the React/Searchkit app — title `🐴 MtG: Hunter`, brand `MtG:Hunter` /
  `Made with Searchkit`, `Donate` + `About`, search placeholder `Search card names. Use AND, OR
  and NOT e.g. (fire OR ice) AND a* NOT "sword of"`, 21 filter panels in the rendered DOM,
  14-option sort select, `Clear all filters`, `0 results found in 0ms`, `Loading, please
  wait...`, Wizards footer. Computed tokens: top bar `rgb(42,68,102)` height 60, canvas
  `rgb(51,51,51)`, `Open Sans`. `About` was clicked → rendered dialog text observed.
- 2016 capture renders an empty `#app`; archived Elasticsearch backend is dead, so live result
  cards/facet execution/artwork of the original could not be observed. The 2017-10-19 replay
  intermittently returned Wayback 503 for `static/index.js`, so **after-orig** reference shots
  were captured from `https://web.archive.org/web/20170508034404/http://mtg-hunter.com/`
  (same-era app: 21 panels, same tokens, `sw=cw=1280` desktop, `sw=cw=980` mobile).
- No upstream source, checkout, bundle or asset was read/grepped/copied. Desktop
  `computer_use`/X11 was unavailable; all captures used `browser_exec` headless Chromium +
  CDP `Emulation.setDeviceMetricsOverride` at 1280x900 and 390x844.

## Gaps found and fixed

| ID | Sev | Type | Gap | Fix |
|---|---|---|---|---|
| P30-G1 | P2 | visual | Local navy/gold theme vs archived slate-blue `#2a4466` topbar over `#333`, `MtG:Hunter` brand tile, centred footer | Clean-room CSS restyle to observed palette/typography; 3px `#ffd166` focus ring, AA contrast |
| P30-G2 | P1 | functional | Original has `Power` and `Toughness` filter panels; local had 13 facet groups without them | Added `powers/toughnesses` + `power_op/toughness_op` end-to-end: SearchQuery validation/matching, facet buckets, CLI `--power/--toughness`, HTTP params, sidebar checkboxes, tests, gate assertions, 3 new mutations |
| P30-G3 | P2 | missing UI | Original `About` button + dialog; local had none | Added accessible About dialog (clean-room text), Escape/backdrop/close, focus management |
| P30-G4 | P2 | layout | Mobile 390x844 page 7524px tall (all filters always expanded); panels not collapsible | Native `<details>` panels named like the original, open-state preserved on re-render, mobile collapses sidebar behind `Filters` disclosure (page 4329px, results meta y=381) |
| P30-G5 | P2 | overflow | Deals view `sw=554` at 390px (tables not wrapped) | `.table-wrap{overflow-x:auto}` around deals / card-detail printings / search table mode; all views `sw=390` |
| P30-G6 | P3 | copy/control | `12 cards · page 1 of 1 · limit 12` + `Reset filters` in form; text/range inputs in top form | `N results found in Nms` + `Clear all filters` link in results toolbar; Rules/Flavour/Type text + min/max panels in sidebar with observed placeholders; sort/order/limit moved to toolbar |
| P30-G7 | P3 | security | SQLite `-wal`/`-shm` were 0644 in baseline data dir | `harden_sqlite_sidecars()` chmods both to 0600; unit test + gate assertion |

Also updated `NOTICE.md` to state the visual/behavior reference is the archived rendered site
and public docs only (no upstream checkout), and appended a P30 section to
`docs/visual-pass/parity-close-2026-12-23/README.md`.

## Verified evidence

- **Gate** (`scratch/parity-close-2026-12-23/p30-gate-final.log`): exit 0 — parity rows 11
  (`pass=9 blocked=0 out=2`), fixture hashes OK, `cargo test` 11 passed / 0 failed, release
  build OK, CLI smoke PASS, CLI import/export/provenance/errors/permissions smoke PASS,
  HTTP health/UI/search/facets/card/deals/alerts/import/export/provenance/errors smoke PASS,
  `mutation battery: 11/11 killed`, `P30 gate PASS`.
  New mutations killed: power filter ignored, toughness filter ignored, power facet buckets dropped.
- **a11y** (`P30-a11y/latest.json`): `PASS port-p30-mtg-hunter issues=0` — 23 visible headings,
  150 focusables, 3px solid outline on first 8 tab stops. Extra DOM probes: all visible
  inputs/selects/buttons labelled in default, About-open and detail-open states; no heading
  skips; all views no horizontal overflow at 390x844
- **Visual audit** (`P30-audit/metrics.json`): `PASS port-p30-mtg-hunter`, desktop
  `sw=cw=1280`, mobile `sw=cw=390`, `bg=rgb(51,51,51)`, `h1=MtG:Hunter`, `bad=[]`.
- **check-parity**: `parity ok: 46 files, 833 rows, pass=695 blocked=2 out-of-scope=136`
  (CSV rows for P30-02/P30-09/P30-10 evidence/test/behavior updated; no rows added/removed).
- Functional browser walk: 12 results on load; Power=2 → 1 result `Grizzly Bears`, meta
  `1 result found in 4ms`; Clear all filters → 12; About and card-detail dialogs open/close;
  Deals 20 rows; mobile filters disclosure 0/21 inner panels open until clicked; table mode
  and modals no overflow.

## Screenshots

Worktree `docs/visual-pass/parity-close-2026-12-23/` (copy in scratch `shots/`):

- Before local: `P30-before-local-{search-desktop,search-mobile,carddetail-desktop,deals-desktop,alerts-desktop,import-desktop}.png`
- Before orig (Wayback 2017-10-19): `P30-before-orig-{search-desktop,search-mobile,about-desktop}.png`
- After local: `P30-after-local-{search-desktop,search-mobile,filters-open-mobile,about-desktop,about-mobile,search-power-filter-desktop,carddetail-desktop,deals-desktop,deals-mobile,alerts-desktop,import-desktop}.png`
- After orig (Wayback 2017-05-08, same app): `P30-after-orig-{search-desktop,search-mobile,about-desktop}.png`
- Audits: `P30-a11y/latest.json`, `P30-audit/metrics.json`, `P30-audit/port-p30-mtg-hunter-{desktop,mobile}.png`

## Residual gaps / blocked

- Card artwork (P30-04) and upstream Elasticsearch index (P30-11) stay out-of-scope/blocked.
- Original live results, artwork, pagination and filter execution unobservable (dead ES in
  archive); sidebar panels exist in archived DOM but are not painted while loading.
- `Cycles` facet and slider-style range controls not implemented (no cycle data; min/max number
  inputs used); sort is Sort + Order selects covering the original's fields plus Rating.
- Local-only Deals / Hunter alerts / Import / card-detail views kept as documented extensions
  (archived original exposed only the search page).
- No merge/push performed; local server on 18300 stopped.
