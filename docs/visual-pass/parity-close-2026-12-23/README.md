# parity-close visual pass (2026-12-23)

## P44 — XMage

Port: `port-p44-mage-xmage` (branch `parity/p44-mage-xmage`). The port is a clean-room
reference-oracle harness for magefree/mage (XMage); the user-facing XMage client/server is
out of scope (P44-01), so XMage screenshots below are reference-only and prove the original
was observed as a black box.

### Original observation (black box, packaged release)

- Release: `mage-full_1.4.63-dev_2026-11-17_18-06.zip` from the `xmage_1.4.63V2` GitHub
  release (packaged client, no upstream source read).
- Launched under `Xvfb :99 -screen 0 1280x900x24` with
  `java -Xmx2000m -Dfile.encoding=UTF-8 -jar lib/mage-client-1.4.63.jar`.
- Surfaces captured: Connect to server dialog, Deck Editor panel, Card Viewer panel.
- Mobile viewport is not applicable to the desktop Swing client; no `P44-*-orig-*-mobile.png`
  exists on purpose. `computer_use` X11 desktop was unavailable; Xvfb + `import`/`xdotool`
  were used instead.
- The original was never signed into and no data was submitted.

### Local surfaces (before / after)

Captured in headless Chromium (session `swarm-p44`) at 1280x900 and 390x844.

| Surface | Before | After |
|---|---|---|
| Dashboard | `P44-before-local-dashboard-{desktop,mobile}.png` | `P44-after-local-dashboard-{desktop,mobile}.png` |
| Comparison result | — | `P44-after-local-results-{desktop,mobile}.png` |
| History / stored snapshots | — | `P44-after-local-history-{desktop,mobile}.png` |
| XMage connect dialog | `P44-before-orig-connect-desktop.png` | `P44-after-orig-connect-desktop.png` |
| XMage Deck Editor | `P44-before-orig-deck-editor-desktop.png` | `P44-after-orig-deck-editor-desktop.png` |
| XMage Card Viewer | `P44-before-orig-card-viewer-desktop.png` | `P44-after-orig-card-viewer-desktop.png` |

### Checks run against the fixed local UI

- `scripts/visual-audit/a11y.js` — `PASS port-p44-mage-xmage issues=0` (`a11y-latest.json`).
- `scripts/visual-audit/audit.js` — desktop 1280x900 and mobile 390x844 with no horizontal
  overflow (`visual-metrics.json`).
- Populated-state DOM check: no duplicate ids, no skipped heading levels, no dangling ARIA
  references, no unlabelled controls, tables have captions and scoped headers, skip link
  visible on focus.

## P08 — phase

Original observed strictly as a black box at https://phase-rs.dev/ in headless Chromium
(X11 desktop `computer_use` was unavailable; browser_exec + CDP device emulation used).
No upstream source was read or copied; local UI is clean-room HTML/CSS/JS.

Viewports: desktop 1280x900 and mobile 390x844.

### Pairs

- `P08-before-local-home-{desktop,mobile}.png` — embedded form-only page before the shell pass.
- `P08-before-orig-{home,play,online,draft,decks,whats-new}-{desktop,mobile}.png` — original phase.rs views (What's New modal included).
- `P08-after-local-{home,play,online,draft,decks,play-table,settings,whats-new}-{desktop,mobile}.png` — rebuilt local shell/views and dialogs.
- `P08-after-orig-home-{desktop,mobile}.png` — original unchanged.
- `a11y/latest.json` — `scripts/visual-audit/a11y.js` result for port-p08-phase (0 issues).
- `audit/metrics.json` + `audit/port-p08-phase-{desktop,mobile}.png` — `scripts/visual-audit/audit.js` (no overflow, no bad elements).

Functional walk: create game, join, state viewer, pass-priority action, codec delta, lobby,
replay share/open, draft contract fixture, card search/import, deck check, 24-card probe,
load-state/settings/What's New dialogs.


## P30 — MTG Hunter

Port: `port-p30-mtg-hunter` (branch `parity/p30-mtg-hunter`). Original observed strictly as a
black box: `https://mtg-hunter.com/` currently returns a static "down for refurbishment" page
(HTTP 200, 2127 bytes, `Last-Modified 2021-07-07`), so the rendered app was observed in the
Wayback snapshot `https://web.archive.org/web/20171019042635/http://mtg-hunter.com/`
(2016 snapshot renders an empty `#app`; the archived Elasticsearch backend is dead, so the
original shows "0 results found in 0ms" / "Loading, please wait..." and result cards/filters in
action could not be observed). No upstream source or checkout was read or copied. X11 desktop
`computer_use` was unavailable; headless Chromium via `browser_exec` (session `swarm-p30`) with
CDP device metrics was used at 1280x900 and 390x844.

### Original render observed (black box)

- Slate-blue top bar `#2a4466` (60px) with brand tile `#34547f` ("MtG:Hunter"), `About` button
  opening a centred dialog, search input (`Search card names. Use AND, OR and NOT e.g.
  (fire OR ice) AND a* NOT "sword of"`), `search` submit; dark grey canvas `#333`.
- 21 filter panels in the sidebar: Converted Cost, Paper Price, MTGO Price (min/max ranges),
  Rules text / Flavour text / Type text (placeholders `Use ~ for cardname`,
  `Search flavour text`, `E.g. Elf AND (spirit OR ally)`), Colours + Colour Identity (with Only
  checkboxes), Power, Toughness, Rarity, Set, Formats, Cycles, Supertype, Type, Subtype, Symbols,
  Mana Cost, Colour Count, Artist name; single sort select (Name/Relevance/Colour/CMC/Card
  number/Paper Price/MTGO Price ascending/descending); "Clear all filters"; centred legal footer.
- Archived backend dead: the desktop capture paints only the top bar, "0 results found in 0ms",
  "Clear all filters" and "Loading, please wait..." (the 21 filter panels exist in the rendered DOM with
  their labels/placeholders and were enumerated via DOM queries, but are not painted while loading);
  live card results, artwork and filter execution were unobservable and are reported as such.
- `P30-before-orig-*` came from `20171019042635`; `P30-after-orig-*` from `20170508034404` (same
  21-panel app, same tokens: top bar `rgb(42,68,102)` h=60, bg `rgb(51,51,51)`, Open Sans,
  desktop `sw=cw=1280`, mobile `sw=cw=980`).

### Local surfaces (before / after)

| Surface | Before | After |
|---|---|---|
| Search + facets (desktop) | `P30-before-local-search-desktop.png` | `P30-after-local-search-desktop.png` |
| Search + facets (mobile) | `P30-before-local-search-mobile.png` | `P30-after-local-search-mobile.png`, `P30-after-local-filters-open-mobile.png` |
| About dialog | (missing) | `P30-after-local-about-{desktop,mobile}.png` |
| Power facet filter result | (facet missing) | `P30-after-local-search-power-filter-desktop.png` |
| Card detail dialog | `P30-before-local-carddetail-desktop.png` | `P30-after-local-carddetail-desktop.png` |
| Deals | `P30-before-local-deals-desktop.png` | `P30-after-local-deals-{desktop,mobile}.png` |
| Hunter alerts | `P30-before-local-alerts-desktop.png` | `P30-after-local-alerts-desktop.png` |
| Import | `P30-before-local-import-desktop.png` | `P30-after-local-import-desktop.png` |
| Original (Wayback 2017-10-19) | `P30-before-orig-search-{desktop,mobile}.png`, `P30-before-orig-about-desktop.png` | `P30-after-orig-search-{desktop,mobile}.png`, `P30-after-orig-about-desktop.png` (re-captured from the 2017-05-08 capture; the 2017-10-19 replay returned Wayback 503 for `static/index.js` at that moment) |

### Changes landed

- Restyled embedded UI to the observed palette/structure: `#2a4466` top bar + brand tile,
  `#333` canvas, `#1e1e1e` panels, Open Sans system stack, lowercase `search` submit, centred
  footer, 3px `#ffd166` focus outline.
- Sidebar rebuilt as collapsible panels named like the original (Converted Cost, Paper Price,
  MTGO Price, Rules text, Flavour text, Type text, Colours, Colour Identity, Power, Toughness,
  Rarity, Set, Formats, Banned / restricted, Supertype, Type, Subtype, Symbols, Mana Cost,
  Colour Count, Artist name); "Only selected colours / colour identity" checkboxes live in
  their panels; mobile collapses filters behind a single `Filters` disclosure (page height
  7524px -> 4329px, results start at y=381px instead of y~1100px).
- New `Power` and `Toughness` facets end-to-end: `SearchQuery.powers/toughnesses` +
  `power_op/toughness_op` with validation, CLI `--power/--toughness`, HTTP `power`/`toughness`
  params, `/api/facets` `powers`/`toughnesses` buckets, sidebar checkboxes and AND/OR selects.
- `About` button + dialog (clean-room text); results line now `N results found in Nms` with
  `Clear all filters` link; sort/order/page-size moved to the results toolbar; Enter in sidebar
  inputs runs the search; facet open/closed state survives re-render; tables wrapped in a
  horizontal scroll container (fixes mobile Deals overflow `sw=554 -> 390`).
- SQLite `-wal`/`-shm` sidecars hardened to 0600 alongside the 0600 database.

### Checks run

- `scripts/gate-port-p30-mtg-hunter.sh` — `P30 gate PASS`, mutation battery 11/11 killed
  (new mutations: power filter ignored, toughness filter ignored, power facet buckets dropped);
  page log kept in the agent report.
- `scripts/visual-audit/a11y.js` — `PASS port-p30-mtg-hunter issues=0` (`P30-a11y/latest.json`;
  23 visible headings, 150 focusables, 3px focus outlines on first 8 tab stops).
- `scripts/visual-audit/audit.js` — `PASS port-p30-mtg-hunter` (`P30-audit/metrics.json` +
  `P30-audit/port-p30-mtg-hunter-{desktop,mobile}.png`; no overflow/bad elements).
- Extra DOM probes in headless Chromium: every input/select/button labelled in default,
  About-open and detail-open states; no overflow at 390px on search, deals, alerts, import,
  search table mode, deals table, card-detail modal and About modal; desktop `sw==cw==1265`.
- `bash scripts/check-parity.sh` — passes after P30-02/P30-09/P30-10 evidence updates.

### Residual gaps (not claimed fixed)

- Card artwork and image URIs remain `blocked` (P30-04): copyrighted upstream art is not bundled
  and the archived page never rendered a live result card to observe.
- `Cycles` filter panel and the original's slider-style CMC/price controls are not implemented;
  CMC/price ranges use paired min/max number inputs, and sort is two selects (field + order)
  covering the original's fields plus Rating instead of one 14-option select.
- Original live search execution, result card layout, pagination and the Donate flow were not
  observable (archived backend dead; no payment feature in a local port), so parity there is
  behavioural (existing local API/UI) rather than pixel-matched.
- Local-only Deal finder / Hunter alerts / Import views and the card-detail dialog are kept as
  documented local extensions; the archived original exposed only the search page.
