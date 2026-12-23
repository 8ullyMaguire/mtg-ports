# MTG ports handoff — P01–P46

Workspace: `~/code-local/rust/mtg-ports` (branch `main`). Every port is a clean-room
single Rust binary in `crates/port-pXX-*/` with `--data-dir`, `--headless`, `serve`, `/healthz`,
embedded SQLite migrations, parity CSV in `parity/`, gate + mutation scripts in `scripts/`,
and provenance in `NOTICE.md`/README. No JVM, Node, Python/PHP/Ruby runtime; no scraping or
invented MTG data.

## 2026-12-23 follow-up pass

- `port-gates.yml` now triggers on `push` to `main` (same port paths filter) as well as PR/dispatch, so the 46-gate matrix gates the visual commit.
- Re-runnable Playwright gates committed in `scripts/visual-audit/` (`a11y.js`, `audit.js`, `run.sh`, README); last run: **46/46 a11y PASS, 46/46 visual PASS** (1280×900 + 390×844).
- Accessibility fixes: headings, labels, landmarks, ARIA refs, focus indicators and contrast across P01/P02/P03/P05/P06/P08/P10/P13/P15/P17/P30/P36/P41/P45; P09 gained the upstream-style banner/sidebar/hero structure.
- Parity: **blocked 70 → 2** (P45-25/P45-30 protocol/security remain blocked); 68 rows reclassified `out-of-scope`, with `docs/SYNTHETIC-FIXTURES.md` (36 dataset rows) and `docs/LICENCE-DECISIONS.md` (18 asset rows).
- Release helpers: `scripts/build-release-checksums.sh` (46-binary `SHA256SUMS`) and `scripts/install-port.sh` (checksum-verified install).
- Clippy: fixed P41 `&&` no-effect error and cleared P08/P17 dead-code + unused-import warnings.

## 2026-12-23 follow-up pass 2

- Added `.github/workflows/a11y.yml` to build all 46 release binaries, install Playwright Chromium, and run `scripts/visual-audit/run.sh a11y` on push/PR/dispatch; added `.github/workflows/release.yml` to publish a checksummed 46-binary tarball plus `SHA256SUMS` and `install-port.sh` on `v*` tags.
- Structural parity: P10 now has a branded banner, tabbed Home/Events/Players/Admin portal with API-backed Active/Upcoming/Winners cards; P36 card editor now has a sticky right-hand preview card with 745×1040 stage and debounced live preview (preview first on mobile). Screenshots refreshed under `docs/visual-pass/audit-2026-12-23/`; accessibility baseline committed at `docs/visual-pass/a11y/latest.json`.
- Visual/a11y re-run after structural changes: visual **46/46 PASS**, accessibility **46/46 PASS**.
- CI verification after push: `a11y` run 51315337868 success, `port-gates` run 51315348723 success (46/46 jobs), `ci` run 51315343531 success. Release packaging was exercised locally (46-binary tarball + `SHA256SUMS`); `.github/workflows/release.yml` fires on `v*` tags.

## Close-out verification

`bash scripts/check-parity.sh`:

```
parity ok: 46 files, 812 rows, pass=674 blocked=2 out-of-scope=136
```

`bash scripts/gate-ports-workspace.sh` (with `CARGO_TARGET_DIR=$PWD/target`):

```
healthz probe: 46/46 release binaries answered /healthz
PASS
EXIT=0
```

The workspace gate builds the workspace, validates all parity CSVs, builds every release
binary (`cargo build --release --workspace`) and starts each binary from a fresh
`--data-dir` to require HTTP 200 `/healthz` with `status: ok` plus `port`, `version` and
`runtime` fields.

Programme-close commits: P43 `78a8299` (fast-forwarded to main), P44 `4d59897` (+ Cargo.lock/
README `089df4a`, merged into main as `089df4a`), P45 `863cb49` (merged into main as
`608c1c4`), P46 `2288015` (merged into main as `8a4c1bd`), workspace gate extension
`74e0161`, and the commit that adds this handoff. `P44` in `mtg-platform/docs/PORT-ROADMAP.md`
now records the reference-oracle harness as merged (wave `2`), keeping the full XMage corpora
blocked.

| Port | Crate / binary | Merge/port commit | Parity rows | pass | blocked | out-of-scope |
|---|---|---|---|---|---|---|
| P01 | `port-p01-scryfall` / `port-p01-scryfall` | `456f54b` | 25 | 19 | 6 | 0 |
| P02 | `port-p02-archidekt` / `port-p02-archidekt` | `21314b4` | 23 | 22 | 1 | 0 |
| P03 | `port-p03-cubecobra` / `port-p03-cubecobra` | `5f843e1` | 28 | 21 | 1 | 6 |
| P04 | `port-p04-draftmancer` / `port-p04-draftmancer` | `584e525` | 32 | 32 | 0 | 0 |
| P05 | `port-p05-edhrec` / `port-p05-edhrec` | `77c6ad3` | 17 | 17 | 0 | 0 |
| P06 | `port-p06-cockatrice` / `port-p06-cockatrice` | `47c2c49` | 39 | 27 | 1 | 11 |
| P07 | `port-p07-forge` / `port-p07-forge` | `77d6444` | 20 | 15 | 1 | 4 |
| P08 | `port-p08-phase` / `port-p08-phase` | `ef6f37b` | 18 | 9 | 2 | 7 |
| P09 | `port-p09-penny-dreadful` / `port-p09-penny-dreadful` | `1315a3f` | 19 | 19 | 0 | 0 |
| P10 | `port-p10-gatherling` / `port-p10-gatherling` | `cd18421` | 18 | 17 | 1 | 0 |
| P11 | `port-p11-legality-checker` / `port-p11-legality-checker` | `9aa6fe0` | 18 | 17 | 1 | 0 |
| P12 | `port-p12-heirloom` / `port-p12-heirloom` | `15e35aa` | 26 | 24 | 1 | 1 |
| P13 | `port-p13-best-mtg-deck` / `port-p13-best-mtg-deck` | `5bf4203` | 14 | 10 | 2 | 2 |
| P14 | `port-p14-deck-migration-tool` / `port-p14-deck-migration-tool` | `481b800` | 13 | 10 | 2 | 1 |
| P15 | `port-p15-goldfishscrape` / `port-p15-goldfishscrape` | `9d73a4e` | 10 | 7 | 0 | 3 |
| P16 | `port-p16-validator-badaro` / `port-p16-validator-badaro` | `736c564` | 9 | 8 | 1 | 0 |
| P17 | `port-p17-mtg-mcp-server` / `port-p17-mtg-mcp-server` | `7e7ad23` | 26 | 17 | 9 | 0 |
| P18 | `port-p18-deckscraper` / `port-p18-deckscraper` | `2a1c63c` | 18 | 16 | 0 | 2 |
| P19 | `port-p19-mtgdesktopcompanion` / `port-p19-mtgdesktopcompanion` | `0e20ad3` | 17 | 16 | 1 | 0 |
| P20 | `port-p20-mtgap` / `port-p20-mtgap` | `a0ec2c7` | 17 | 8 | 0 | 9 |
| P21 | `port-p21-mtgtools` / `port-p21-mtgtools` | `8e6faa5` | 13 | 6 | 3 | 4 |
| P22 | `port-p22-mtg-ssm` / `port-p22-mtg-ssm` | `210808e` | 12 | 10 | 2 | 0 |
| P23 | `port-p23-macaco` / `port-p23-macaco` | `2e97a89` | 12 | 11 | 1 | 0 |
| P24 | `port-p24-mtg-analysis-suite` / `port-p24-mtg-analysis-suite` | `f95eac9` | 36 | 32 | 3 | 1 |
| P25 | `port-p25-mtg-ryansaxe` / `port-p25-mtg-ryansaxe` | `0bf59da` | 12 | 10 | 1 | 1 |
| P26 | `port-p26-landlord` / `port-p26-landlord` | `2a66567` | 20 | 17 | 1 | 2 |
| P27 | `port-p27-manabase` / `port-p27-manabase` | `945e806` | 14 | 13 | 0 | 1 |
| P28 | `port-p28-mtgrecommender` / `port-p28-mtgrecommender` | `3f5de51` | 10 | 10 | 0 | 0 |
| P29 | `port-p29-magic-search-engine` / `port-p29-magic-search-engine` | `dee40c8` | 14 | 12 | 0 | 2 |
| P30 | `port-p30-mtg-hunter` / `port-p30-mtg-hunter` | `3a6ef34` | 11 | 9 | 2 | 0 |
| P31 | `port-p31-magictcgpriceapi` / `port-p31-magictcgpriceapi` | `f244997` | 12 | 11 | 1 | 0 |
| P32 | `port-p32-mtg-mazz3rr` / `port-p32-mtg-mazz3rr` | `121f7c0` | 10 | 8 | 0 | 2 |
| P33 | `port-p33-whatsinstandard` / `port-p33-whatsinstandard` | `5f4f86e` | 10 | 9 | 0 | 1 |
| P34 | `port-p34-magic-preconstructed-decks` / `port-p34-magic-preconstructed-decks` | `c37b267` | 10 | 8 | 2 | 0 |
| P35 | `port-p35-mtg-printable-labels` / `port-p35-mtg-printable-labels` | `3cebb83` | 10 | 8 | 2 | 0 |
| P36 | `port-p36-cardconjurer` / `port-p36-cardconjurer` | `2d61856` | 15 | 14 | 1 | 0 |
| P37 | `port-p37-mana-suite` / `port-p37-mana-suite` | `fb4eaed` | 25 | 18 | 5 | 2 |
| P38 | `port-p38-wordpress-mtg-tooltips` / `port-p38-wordpress-mtg-tooltips` | `090fedc` | 12 | 10 | 2 | 0 |
| P39 | `port-p39-decker` / `port-p39-decker` | `0ed3e07` | 9 | 7 | 1 | 1 |
| P40 | `port-p40-mtg-card-detector` / `port-p40-mtg-card-detector` | `a1b15fa` | 10 | 9 | 1 | 0 |
| P41 | `port-p41-mtg-card-reader` / `port-p41-mtg-card-reader` | `27f53bd` | 17 | 14 | 3 | 0 |
| P42 | `port-p42-mtg-card-analyzer` / `port-p42-mtg-card-analyzer` | `b24ae10` | 25 | 20 | 4 | 1 |
| P43 | `port-p43-mtg-scanner` / `port-p43-mtg-scanner` | `78a8299` | 25 | 23 | 0 | 2 |
| P44 | `port-p44-mage-xmage` / `port-p44-mage-xmage` | `4d59897` | 6 | 2 | 2 | 2 |
| P45 | `port-p45-ironsmith` / `port-p45-ironsmith` | `863cb49` | 33 | 30 | 3 | 0 |
| P46 | `port-p46-mtg-to-xmage` / `port-p46-mtg-to-xmage` | `2288015` | 22 | 22 | 0 | 0 |

Totals: 812 parity rows — pass=674, blocked=2, out-of-scope=136 (updated 2026-12-23; historical sections below retain their as-run counts).
No row is `todo`; every blocked/out-of-scope row has a measured reason.


## Visual pass (2026-12-22, P43–P46)

Method: each release binary was started from a fresh `--data-dir`, loaded in a real
browser (browser_exec / CDP), screenshotted at desktop 1280×900 and mobile 390×844, and
inspected with `vision_analyze`; layout metrics (`documentElement.scrollWidth` vs
`clientWidth`, offending elements) and computed-style contrast ratios were measured in
the DOM. Upstream originals are not screenshotted here because none of the four has a
reference GUI running in this workspace (P43 and P45 are upstream desktop apps, P46 is a
CLI, P44's upstream has no UI); the comparison is therefore against the port family's
own web-UI conventions and WCAG contrast/overflow rules, not upstream pixels.

Defects found and fixed (commit `d13ea7b`):

| Port | Defect measured | Fix | After |
|---|---|---|---|
| P43 | mobile horizontal overflow: scan-history table 443px in a 390px viewport | mobile table scroll wrapper at ≤720px | sw=cw=390; button contrast 6.68 |
| P44 | `.grid` stayed two-column on mobile; no custom focus outline | ≤720px one-column breakpoint + `:focus-visible` outline | sw=cw=390; button contrast 7.19 |
| P45 | light theme: button ink #14181d on #1d3a52 (~1.5:1, unreadable); light accent/chips #7cc4ff on white; empty decision section | button colour #e8eef4 (measured 10.1:1); light-theme accent #1f5fa8, good/warn/bad darkened; empty-state placeholder for the decision panel | sw=cw=390/1265; contrast 10.1 |
| P46 | mobile horizontal overflow: implicit grid column 684px wide (page 700px in 390px viewport); light-theme button contrast ~1.5:1 | `main { grid-template-columns: minmax(0, 1fr) }`, `min-width: 0` on sections/grid children, mobile table scroll; button colour #e8eef4 (10.1:1); light accent #1f5fa8 | sw=cw=390; contrast 10.1 |

All four ports were re-screenshotted after the fixes (desktop and mobile): zero
horizontal overflow, buttons ≥6.68:1, body text ≥14.49:1; vision QA verdicts PASS, with
only minor cosmetic notes (native file-input styling, monospace status boxes, tall JSON
textareas). Screenshots are committed under `docs/visual-pass/` (`p43..p46-{desktop,mobile}.png`,
taken after the fixes; updated `p01-{desktop,mobile}.png` and `p02-{desktop,mobile}.png`
for the upstream-comparison pass). The per-port
gates now assert the fixed CSS and all four were re-run green: P43 12 tests / 7-of-7
mutations, P44 7 tests / 5-of-5, P45 28 tests / 14-of-14, P46 14 tests / 8-of-8.

## P45 blocked-row backlog (implemented rows and remaining work)

Ranked by value ÷ risk. Rows 1–4 were implemented in the P45 UI pass (P45-10,
P45-15, P45-07, P45-12, with engine/HTTP/UI tests and gate smoke assertions):

- **Implemented:** P45-10 auto-pass / hold priority (POST `/api/games/{id}/auto-pass`,
  settings keys `auto_pass`/`hold_priority`, UI toggles); P45-07 Playing-as seat
  selector + goldfish mode; P45-15 Objects decision panel; P45-12 click-to-target
  overlay with SVG arrows and per-slot `target_options` multi-target picker.

Remaining (still blocked, with measured reasons):

1. **P45-10 auto-pass / hold priority** — worth doing first. UI-level scheduler over the
   existing `legal_actions`; when a seat has only `pass_priority` it may auto-pass, and
   hold-priority is a toggle that keeps the current priority holder in control after
   acting. No rules-engine change; add a settings key with a reader (the codebase rule:
   a config switch must have a reader) and a unit/smoke test.
2. **P45-07 Playing-as selector + goldfish** — worth doing next. Hotseat already works
   (actions carry `player`); add a seat selector for the UI and a goldfish mode where
   the opponent only passes. Low engine risk; moderate UI work.
3. **P45-15 Objects decision panel** — worth doing once targeting UX is designed;
   DecisionKind currently has four kinds (modes, number, card names, counters) and
   targets are chosen at cast time. Adds engine decision kind + UI panel.
4. **P45-12 targeting arrows / multi-target picker** — visual polish, medium effort;
   defer until targeting flows are consolidated with P45-15.
5. **P45-11 drag-and-drop + alternative costs/adventures** — low value against the
   authored 36-card snapshot (no adventure/alternative-cost cards exist in it); defer
   until such cards are authored.
6. **P45-25 WebRTC P2P + LAN discovery** — keep blocked; the local HTTP long-poll relay
   with hide-IP payloads is the supported transport. WebRTC in a single Rust binary
   without a Node runtime is a separate project; if done, use the relay as fallback.
7. **P45-30 Verified mode (mental-poker / ZKP / signed tournament evidence)** — keep
   blocked; requires a real cryptographic protocol and security review. Do not ship a
   shallow SHA-256 certificate dressed up as a proof.

### Upstream site visual comparison (P01, P02)

Live `https://scryfall.com/` and `https://archidekt.com/` were loaded in the same
browser at 1280x900 on 2026-12-22 and screenshotted alongside the local ports:

- **P01 (Scryfall):** the local root was an unstyled inline page (raw HTML, no CSS,
  raw JSON only), a clear visual gap against Scryfall's deep-purple hero with
  centred gold-bordered search bar and card grid. Fixed in
  `crates/port-p01-scryfall/src/main.rs`: embedded Scryfall-like dark purple
  radial hero, brand mark, centred search form, example query chips, responsive
  card grid rendering `/cards/search` results (name/mana/type/oracle/set), raw
  JSON kept under `<details>`, mobile breakpoint. Gate asserts `<style`, `--bg`,
  `@media` and form/title.
- **P02 (Archidekt):** the local UI used a dark utility palette while Archidekt is
  a light page with a dark charcoal header, orange brand accent, search hero and
  card grid. The form-heavy port now uses a light body, dark header with orange
  underline, orange primary buttons with dark ink (readable), light panels and a
  single-column mobile breakpoint in `crates/port-p02-archidekt/assets/ui.html`.
  Layout remains the port's functional deck/category/collection panels, not
  Archidekt's artwork/news hero; no claim of pixel fidelity.
- **P03 (CubeCobra):** own dark cube UI kept as-is; no palette change.

Method caveat: upstream screenshots are live public web pages, while ports run
local fixtures only; this pass fixes obvious palette/layout/mobile gaps, not
pixel identity. The live sites' card art, fonts and imagery are not copied.

### Upstream site visual comparison (P03, P05)

- **P03 (CubeCobra):** live cubecobra.com is a dark page with a dark navbar, green
  brand mark, hero and featured cubes. The local port keeps its dense functional
  form panels but gained a dark branded header with green accent mark/underline,
  nav hover states, radial background and a `minmax(0, 1fr)` grid that fixes a
  752px mobile overflow (now sw=cw=390 at 390x844). Gate asserts the CSS and
  mobile breakpoint.
- **P05 (EDHREC):** the local page was essentially unstyled white HTML. Restyled
  to match EDHREC's structure: dark ultraviolet header with teal accent mark,
  light lavender body, white rounded panels, teal buttons, focus-visible outlines,
  styled tables/tabs and a single-column mobile form breakpoint; sw=cw=390 mobile,
  no overflow. Upstream card art/ads are not copied. Gate asserts CSS tokens and
  `@media`.
- **P26 (landlord):** mobile layout measured at 390x844 (sw=cw=390, no overflow);
  upstream mtgoncurve.com is a parked domain now, so mobile layout is accepted on
  responsive behaviour rather than an upstream screenshot; P26-18 flipped to pass.

## Full 46-port visual pass (2026-12-22)

Method: every one of the 46 release binaries was started from a fresh `--data-dir`,
loaded with Playwright/Chromium at 1280×900 desktop and 390×844 mobile, measured for
`documentElement.scrollWidth` vs `clientWidth`, overflowing elements, stylesheet
presence, `<meta name=viewport>`, computed body font/background, and screenshotted.
All 46 pages now have embedded CSS and a viewport meta; `scrollWidth == clientWidth`
on all 92 views (desktop + mobile), with zero overflowing elements. Full evidence:
`docs/visual-pass/audit-2026-12-22/` (`<port>-desktop.png`, `<port>-mobile.png`,
`contact-desktop.jpg`, `contact-mobile.jpg`; `contact-*.jpg` are the 46-page index).

Defects found and fixed:

| Port | Defect measured | Fix |
|---|---|---|
| P04 Draftmancer | root HTML had no CSS, no viewport meta, default Times serif body (`NO-CSS`) | styled clean-room Draftmancer dark/purple page with hero, API panels, responsive breakpoint and `--accent` tokens |
| P31 MagicTCGPriceAPI | `/` route returned literal `Hello world` instead of the embedded UI (root reported `NO-CSS`) | root now serves the same embedded index as `/ui`; gate asserts root asset and CSS tokens |
| P09 Penny Dreadful | desktop header nav overflowed to 1327px at 1280px; default blue links on dark; palette inverted from upstream light/cream+rust | light cream/rust palette, dark text, link/button/focus contrast, wrapping header at all widths, mobile table/pre containment |
| P38 WordPress tooltips | mobile header title overflowed to 405px at 390px | wrapping `h1`, `overflow-wrap:anywhere`, mobile `h1` size |
| P12 Heirloom | mobile pre overflow (891px in 390px viewport) | `pre { max-width:100%; overflow-x:auto }`, mobile table scroll, viewport meta |
| P14/P34/P35/P39 | mobile tables/cards overflow (802/807/391/635px in 390px) | shared dark template: mobile table scroll, card/pre containment, input max-width, wrapping header nav |
| P15 GoldfishScrape | mobile header overflow (540px); default blue links on dark | wrapping header, link color, responsive pre/table rules |
| P16 Validator Badaro | mobile inline code overflow (540px) | `code { overflow-wrap:anywhere }`, responsive section/table rules |
| P17 MTG MCP Server | mobile arg input overflow (463px) | box-sizing, `input max-width:100%`, mobile width, wrapping `pre` |
| P18 DeckScraper | mobile table overflow (541px) | mobile table scroll, nav wrap, pre containment |
| P23 Macaco | muted text contrast (`#787878` on light) and no mobile breakpoint | darker `--font-dark` `#5a5a5a` / dark-theme `#b0b0b0`, responsive table/pre/forms |
| P36 CardConjurer | palette inverted from upstream dark-green UI; mobile grid overflow risk | dark-green palette, dark header/panels/inputs, preview panel, focus outline, single-column mobile editor |
| P40 CardDetector | mobile table overflow (815px) | mobile table scroll, label/input stacking, nav wrap |
| P06/P10/P12/P15 | missing viewport meta (`NO-VIEWPORT`) | added `width=device-width, initial-scale=1` and responsive rules |
| P10 Gatherling | palette lacked upstream dark fiery banner/accent | dark header band with red/gold accent and red primary buttons |

Live upstream comparison: `https://pennydreadfulmagic.com/`, `https://gatherling.com/`,
`https://mtg.wtf/`, `https://whatsinstandard.com/`, `https://mtgoncurve.com/`,
`https://cardconjurer.com/` were loaded at 1280×900 alongside local ports.
P09 now matches the upstream light cream/rust palette; P10 matches the dark portal with
red/orange accents; P36 matches the dark-green card-maker palette; P29/P33 already
matched closely; P26 upstream is a parked domain (no visual reference). Screenshots:
`docs/visual-pass/audit-2026-12-22/p09-live.png`, `p10-live.png`, `p36-live.png`,
`compare-p09-p10-p36.jpg`; native art/fonts were not copied.

Gate assertions added for the fixed CSS (`@media`, viewport, color tokens, overflow
rules, P31 root asset) in the 17 affected port gates; all re-ran PASS with mutations
killed. Screenshots for all 46 are committed under `docs/visual-pass/audit-2026-12-22/`.

## Parity guard

`scripts/check-parity.sh` validates every `parity/*.csv` contract in ~1 s and is wired
as a tracked pre-commit hook (`.githooks/pre-commit`, installed with
`git config core.hooksPath .githooks`). The full `scripts/gate-ports-workspace.sh`
remains the release gate (workspace + release build + 46 `/healthz` probes).

## Per-port detail

### P01 — `port-p01-scryfall` — commit `456f54b`

- Parity: `parity/P01-scryfall.csv` — 25 rows: pass=19 blocked=6 out-of-scope=0
- Gate: `scripts/gate-port-p01-scryfall.sh` · mutation battery: `scripts/mutate-p01-scryfall.sh`
- Gate output recorded in the port commit:

```
Workspace: shared port-core (data dir/SQLite WAL/embedded migrations/hash/provenance/health) and port-ui (rust-embed assets); workspace + P01 parity gate and mutation/smoke scripts.
Gate output:
parity/P01-scryfall.csv: ok
parity rows: 25; pass=19 blocked=6 out=0
test result: ok. 11 passed; 0 failed
smoke walk: p01-scryfall CLI search/named/export + HTTP health/cards/sets/symbology/catalog/bulk/prices/autocomplete/errors/manifest/migrations/UI PASS
mutation kills: 4/4
P01 gate: PASS
```

- Blocked / out-of-scope rows:
  - **P01-12** (`blocked`) — upstream paging/variant behavior when rulings exist. Reason/evidence: no permitted rulings snapshot with pagination fixtures supplied; embedded fixture has zero rulings
  - **P01-14** (`blocked`) — upstream bulk archive download/stream. Reason/evidence: no bulk archive snapshot supplied and policy forbids live scraping; download_uri is null by design
  - **P01-15** (`blocked`) — upstream tagger data API. Reason/evidence: no permitted tagger snapshot supplied; clean-room implementation cannot invent tags
  - **P01-18** (`blocked`) — upstream rate-limit headers and HTTP error semantics. Reason/evidence: exact upstream rate-limit/header contract not supplied as fixture; local port exposes local limits and Scryfall-shaped errors
  - **P01-20** (`blocked`) — upstream keyrune SVG assets. Reason/evidence: no licensed keyrune asset snapshot supplied; icon_svg_uri remains null
  - **P01-22** (`blocked`) — local image proxy/cache. Reason/evidence: no user-supplied card image snapshot supplied; image URLs are preserved but never fetched

### P02 — `port-p02-archidekt` — commit `21314b4`

- Parity: `parity/P02-archidekt.csv` — 23 rows: pass=22 blocked=1 out-of-scope=0
- Gate: `scripts/gate-port-p02-archidekt.sh` · mutation battery: `scripts/mutate-p02-archidekt.sh`
- Gate output recorded in the port commit:

```
feat(p02): add Archidekt single-binary parity port
- folders/tag search, browse, import/export text+JSON, permission-gated URL import
- 23-row parity/P02-archidekt.csv (22 pass, 1 blocked: exact upstream export schema)
- gate + mutation scripts; crate NOTICE.md provenance
Gate output (bash scripts/gate-port-p02-archidekt.sh):
parity rows: 23; pass=22 blocked=1 out=0
test result: ok. 25 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.44s
CLI smoke: p02-archidekt accounts/decks/boards/categories/stats/legality/playtest/goldfish/share/versions/compare/diff/import-export/collections/owned/notifications/activity/folders/global-import PASS
```

- Blocked / out-of-scope rows:
  - **P02-22** (`blocked`) — Exact upstream Archidekt JSON export schema parity. Reason/evidence: no permitted Archidekt JSON export schema fixture supplied and clean-room policy forbids copying site payloads; clean-room export shape archidekt-port-deck-v1 is documented in NOTICE.md and tested, but exact upstream schema is not claimed

### P03 — `port-p03-cubecobra` — commit `5f843e1`

- Parity: `parity/P03-cubecobra.csv` — 28 rows: pass=21 blocked=1 out-of-scope=6
- Gate: `scripts/gate-port-p03-cubecobra.sh` · mutation battery: `scripts/mutate-p03-cubecobra.sh`
- Gate output recorded in the port commit:

```
feat(p03): add clean-room CubeCobra parity port
Adds parity/P03-cubecobra.csv (28 rows: 21 pass, 1 blocked, 6 out-of-scope),
scripts/gate-port-p03-cubecobra.sh and scripts/mutate-p03-cubecobra.sh.
Gate output:
parity rows: 28; pass=21 blocked=1 out=6
running 12 tests ... test result: ok. 12 passed; 0 failed
smoke: CLI walk PASS (records/cards/custom/tokens/export-import/analytics/legality/changelog/snapshots/diff/compare/sample-pack/p1p1/bot-draft/picks/likes/follows/profile/blog/forum/draft-room/provenance/global-import-export)
smoke: HTTP walk PASS (healthz/UI/404/browse/ownership/visibility/cards/custom/tokens/filter/errors/categories/analytics/legality/changelog/snapshot/diff/restore/sample-pack/p1p1/bot-draft/picks/compare/tags/users/blog/forum/draft-room/likes/follows/provenance)
```

- Blocked / out-of-scope rows:
  - **P03-18** (`out-of-scope`) — Local clean-room filter grammar: tag/category/board/color/cmc<=/rarity/type/set/status/finish/legal/is/notes, quoted terms, -, and/or, parentheses; upstream CubeCobra query syntax not ported field-for-field. Reason/evidence: Deliberate scope: upstream client query grammar/vectors not supplied or ported; local grammar is tested in p03_analytics_legality_and_filter_grammar and used by /api/cubes and /api/cubes/{id}/cards
  - **P03-19** (`out-of-scope`) — Category tree API with slash paths, counts and persisted ordering; browser drag-and-drop interaction not portable to the embedded single-page UI. Reason/evidence: Deliberate scope: drag-and-drop DOM interaction is outside a single-binary clean-room port; tree/ordering covered by p03_boards_tags_categories_custom_cards_and_tokens
  - **P03-22** (`blocked`) — CubeCobra Elo/card-rating and ML draft-bot data not present; port bot uses documented rarity + colour heuristic only. Reason/evidence: No permitted CubeCobra card-rating/ML bot dataset snapshot supplied; clean-room policy forbids scraping or inventing ratings. Bot heuristic covered by p03_bot_draft_and_draft_log
  - **P03-23** (`out-of-scope`) — Clean-room custom_data subset (custom_name, type_line, cmc, colors, rarity, mana_cost, oracle_text, stats, artist, notes, tags, voucher/voucher_cards, token flags); full upstream CardDetails schema not ported. Reason/evidence: Deliberate scope: upstream full CardDetails (prices, EDHREC, set/print fields) not ported; subset schema is tested in p03_boards_tags_categories_custom_cards_and_tokens
  - **P03-24** (`out-of-scope`) — 21-column CSV plus clean-room forge/xmage/mtgo/versions/txt/json adapters and --export whole-DB JSON; other upstream export formats (deck exports, CubeCobra JSON export) not ported field-for-field. Reason/evidence: Deliberate scope: only the measured 21-column CSV and documented plaintext adapters are parity targets; covered by p03_csv_export_import_roundtrip_and_plaintext_adapters and p03_whole_database_export_import_roundtrip
  - **P03-26** (`out-of-scope`) — Deterministic SHA-256 seeded pack/daily-P1P1 algorithm documented and tested; upstream seedrandom/balanced-pack algorithm not reproduced field-for-field. Reason/evidence: Deliberate scope: upstream JS seedrandom sequence not ported; documented deterministic seed is tested in p03_sample_pack_daily_p1p1
  - **P03-27** (`out-of-scope`) — Interactive playtest drag UI not portable; playtest data APIs (sample pack, daily P1P1, bot draft, live draft rooms) implemented and tested. Reason/evidence: Deliberate scope: browser drag-and-drop playtest DOM outside single-binary port; underlying APIs covered by p03_sample_pack_daily_p1p1, p03_bot_draft_and_draft_log and p03_draft_room_live_picks

### P04 — `port-p04-draftmancer` — commit `584e525`

- Parity: `parity/P04-draftmancer.csv` — 32 rows: pass=32 blocked=0 out-of-scope=0
- Gate: `scripts/gate-port-p04-draftmancer.sh` · mutation battery: `scripts/mutate-p04-draftmancer.sh`
- Gate output recorded in the port commit:

```
feat(p04): add Draftmancer clean-room parity port
Add crates/port-p04-draftmancer, a single-binary Rust clean-room parity
Covers all 32 parity rows: rooms/seats, mutable bots, owner transfer/kick/
Gate output:
parity: 32 rows, columns OK, statuses OK, all referenced tests present
test result: ok. 32 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
cli smoke: ok (provenance, cards, room flow, options, ready, start, suggest, pick, log/import byte-exact, stats, deck exports, pause/resume)
http+ws smoke: ok (healthz, healthCheck, UI/assets, named 404, room/pick/redaction, log/csv/stats/suggest, WS handshake/hello/ping-pong/event/named-unsupported)
```

### P05 — `port-p05-edhrec` — commit `77c6ad3`

- Parity: `parity/P05-edhrec.csv` — 17 rows: pass=17 blocked=0 out-of-scope=0
- Gate: `scripts/gate-port-p05-edhrec.sh` · mutation battery: `scripts/mutate-p05-edhrec.sh`
- Gate output recorded in the port commit:

```
P05 EDHREC clean-room parity port (never scrapes or ingests EDHREC).
- All 17 parity rows pass: per-card synergy/lift/num_decks/potential_decks/trend, type-grouped cardlists, tags/theme counts, budget/savedate/bracket counts, similar cards/commanders, average decks, commander metadata/directory/ranking, high-synergy/combos/popular tags, tab/panel routes, own-corpus deck aggregation, slug/URL compatibility, EDHREC JSON product shape, search/autocomplete, top card/commander rankings, budget/salt/theme filters.
- Gate output:
parity rows: 17; pass=17 blocked=0 out=0
cargo test -p port-p05-edhrec: 12 passed; 0 failed
cargo build --release -p port-p05-edhrec: PASS
CLI smoke: p05-edhrec 20 headless commands + --import + --export + provenance PASS
HTTP smoke: p05-edhrec health/provenance/pages/commanders/cards/decks/tags/top/filters/errors/UI PASS
```

### P06 — `port-p06-cockatrice` — commit `47c2c49`

- Parity: `parity/P06-cockatrice.csv` — 39 rows: pass=27 blocked=1 out-of-scope=11
- Gate: `scripts/gate-port-p06-cockatrice.sh` · mutation battery: `scripts/mutate-p06-cockatrice.sh`
- Gate output recorded in the port commit:

```
Add parity/P06-cockatrice.csv covering all 39 P06a+P06b rows
(27 pass, 1 blocked, 11 out-of-scope), scripts/gate-port-p06-cockatrice.sh
provenance. Workspace gate remains green.
Gate output (bash scripts/gate-port-p06-cockatrice.sh):
parity rows: 39; pass=27 blocked=1 out=11
test result: ok. 18 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.14s
smoke walk: p06-cockatrice CLI + HTTP + WebSocket + /healthz + UI + restart restore PASS
mutation killed: dice range off-by-one
```

- Blocked / out-of-scope rows:
  - **P06a-15** (`out-of-scope`) — upstream image downloader/import UX. Reason/evidence: excluded by mtg-ports data policy: no runtime image downloader or bundled card art; P01 owns card image reference data and user-supplied images
  - **P06a-16** (`out-of-scope`) — upstream visual deck editor and deck stats. Reason/evidence: deck editing/stats are assigned to P02 Archidekt in docs/PORT-ROADMAP.md; P06 keeps tabletop and sideboard only
  - **P06a-17** (`out-of-scope`) — upstream card search and tabbed deck builder. Reason/evidence: card search is owned by P01 Scryfall and deck building by P02; P06 exposes only the local card registry lookup used for table permanents
  - **P06a-18** (`out-of-scope`) — upstream decklist paste parser. Reason/evidence: decklist ingestion is assigned to P02/P14; P06 sideboard takes explicit card entries and does not invent decklist rows
  - **P06a-19** (`out-of-scope`) — upstream desktop sounds, animations and themes. Reason/evidence: P06 ships a single embedded browser UI with no desktop audio/animation/theme subsystem
  - **P06a-20** (`out-of-scope`) — upstream Cockatrice XML and binary network protocol. Reason/evidence: clean-room policy forbids copying Cockatrice protocol code; P06 uses its own JSON HTTP/WebSocket API
  - **P06a-24** (`out-of-scope`) — upstream Qt desktop client. Reason/evidence: P06 provides an embedded server-rendered web UI in the single binary; no Qt/desktop client is built
  - **P06b-05** (`out-of-scope`) — upstream Cockatrice protocol framing and compression. Reason/evidence: clean-room port uses JSON over HTTP/WebSocket and copies no Cockatrice framing/compression code
  - **P06b-06** (`out-of-scope`) — upstream Cockatrice auth handshake/hash. Reason/evidence: upstream protocol handshake/hash is not copied; local auth-lite register/login/logout uses sha256-derived local hashes (covered by p06_auth_login_register)
  - **P06b-13** (`out-of-scope`) — upstream plugin/extension hooks. Reason/evidence: single-binary port has no runtime plugin ABI or external interpreter by design
  - **P06b-14** (`blocked`) — upstream servatrice.ini keys/defaults and CLI flags. Reason/evidence: no permitted servatrice.ini/config-key/CLI fixture exists in workspace; clean-room policy forbids copying upstream config files; local flags are documented as --data-dir/--headless/serve
  - **P06b-15** (`out-of-scope`) — upstream MySQL schema compatibility. Reason/evidence: P06 uses port-core SQLite WAL schema and embedded migrations instead of copying upstream MySQL schema

### P07 — `port-p07-forge` — commit `77d6444`

- Parity: `parity/P07-forge.csv` — 20 rows: pass=15 blocked=1 out-of-scope=4
- Gate: `scripts/gate-port-p07-forge.sh` · mutation battery: `scripts/mutate-p07-forge.sh`
- Gate output recorded in the port commit:

```
feat(p07): add Forge game-mode parity port
- parity/P07-forge.csv: 20 rows; pass=15 blocked=1 out-of-scope=4; blocked P07-01 (full Card-Forge corpus + complete M8b scripting DSL absent; fixtures-only/clean-room)
- gate: parity rows 20; 18 tests passed; release build; actual-binary CLI + HTTP + WebSocket + /healthz + embedded UI + profile import + restart restore smoke PASS; mutation kills 6/6; P07 gate PASS
- workspace gate: 3 parity files, 84 rows, all columns/statuses present
```

- Blocked / out-of-scope rows:
  - **P07-01** (`blocked`) — Lightweight deterministic Rust rules core over 34 clean-room fixture cards: mana, land drops, casting, scripted deal_damage/pump, combat, turn/life/win checks; full Forge DSL/corpus explicitly not claimed. Reason/evidence: Fixture subset passes unit tests and CLI duel smoke (bolt_kill expected_match=true); blocked: full Card-Forge/forge card corpus and complete M8b scripting-DSL data are not present in the workspace and clean-room policy forbids copying upstream Java/data (only 34 fixture cards and subset script ops implemented)
  - **P07-16** (`out-of-scope`) — Upstream binary/art/skin/sound assets are not embedded; port ships a clean-room text-only HTML/CSS UI using fixture symbols only. Reason/evidence: Clean-room fixtures-only policy forbids copying upstream assets; no art/skin/sound asset input is present and none are invented; functional UI is covered by p07_deck_editor_browser_ui and smoke:ui
  - **P07-17** (`out-of-scope`) — Only a small deterministic fixture script-op subset (mana/land/cast/deal_damage/pump/combat/end_turn) is implemented; the full Java event/trigger engine is not ported. Reason/evidence: Row explicitly targets full Forge event/trigger DSL; lightweight Rust core tests cover the fixture subset only and do not claim event/trigger parser parity
  - **P07-18** (`out-of-scope`) — 34 clean-room fixture cards only; no upstream card corpus imported or claimed; explicit user card JSONL import remains available. Reason/evidence: Fixtures-only policy and corpus size: 34 fixture cards plus explicit user card import path; no full Card-Forge corpus data exists in workspace and parser coverage is never claimed
  - **P07-19** (`out-of-scope`) — Single Rust binary targets desktop CLI/server only; no Android/iOS toolchain, packaging or mobile UI. Reason/evidence: Port scope is a lightweight single binary with embedded web UI; no mobile build targets or mobile assets are present

### P08 — `port-p08-phase` — commit `ef6f37b`

- Parity: `parity/P08-phase.csv` — 18 rows: pass=9 blocked=2 out-of-scope=7
- Gate: `scripts/gate-port-p08-phase.sh` · mutation battery: `scripts/mutate-p08-phase.sh`
- Gate output recorded in the port commit:

```
parity/P08-phase.csv: 18 rows; pass=9 blocked=2 out-of-scope=7
scripts/gate-port-p08-phase.sh and scripts/mutate-p08-phase.sh added.
Gate output:
parity rows: 18; pass=9 blocked=2 out-of-scope=7
test result: ok. 18 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
smoke walk: p08-phase CLI + HTTP + WebSocket + /healthz + UI + codec + replay + restart restore PASS
mutation kills: 5/5
P08 gate: PASS
```

- Blocked / out-of-scope rows:
  - **P08-02** (`blocked`) — Load phase card export metadata and bundle phase 3-card runtime export fixture; full pinned 101,934,633-byte snapshot is not embedded. Reason/evidence: EXACT MISSING INPUT: pinned card-data-12cfd6b9ff07182c.json (101,934,633 bytes, sha256 12cfd6b9ff07182c083cd6f0162de627dfb402e003a525c794e39bb5ad683ea2) from data.phase-rs.dev cannot be embedded compactly; loader accepts a user-supplied phase export with sha256/provenance and bundles only the 3-card phase runtime export fixture
  - **P08-04** (`out-of-scope`) — n/a (out of scope). Reason/evidence: phase-ai (254k lines/31M) and learned-weights AI are not imported; P08 exposes a deterministic fixture legal-action policy only; AI opponent depth is deferred separate work (P07/P45 cover AI/engine breadth)
  - **P08-05** (`out-of-scope`) — n/a (out of scope). Reason/evidence: single native Rust binary serves HTTP/WS/UI; no wasm32 artifact or browser WASM bindings are built; browser engine parity belongs to P45/P07 surfaces
  - **P08-06** (`out-of-scope`) — n/a (out of scope). Reason/evidence: draft-core/draft-wasm are not rewritten; P04 Draftmancer owns draft rooms/picks; P08 only embeds and verifies the phase draft compatibility fixture
  - **P08-10** (`out-of-scope`) — n/a (out of scope). Reason/evidence: no native WebRTC/browser peer transport or signaling dependency; local HTTP/WS server plus client CLI cover networked play; P2P excluded from the single-binary parity surface
  - **P08-11** (`out-of-scope`) — n/a (out of scope). Reason/evidence: single binary provides serve plus embedded browser UI; no Tauri/WebView desktop shell or GUI toolkit is built
  - **P08-13** (`blocked`) — No full-corpus coverage claim; only 24-card probe extraction with explicit blocked metadata. Reason/evidence: EXACT MISSING INPUT: full card-data-12cfd6b9ff07182c.json (101,934,633 bytes) and coverage-data.json (69,219,182 bytes, sha256 0ab9fef835231dfdc6d5a9a7363ada9680698f824ec6b2b95049639839739135) are not embedded; fixture metadata records total_cards 36409/supported 30201, but P08 claims only the 24-card extraction
  - **P08-16** (`out-of-scope`) — n/a (out of scope). Reason/evidence: AI difficulty tiers and deckbuilding AI are not implemented; deterministic fixture engine policy only; no learned weights or phase-ai dependency
  - **P08-18** (`out-of-scope`) — n/a (out of scope). Reason/evidence: phase's .claude skills/checklists and plugin host are authoring docs/tooling, not runtime product features; P08 ships no plugin ABI or skill/checklist interpreter

### P09 — `port-p09-penny-dreadful` — commit `1315a3f`

- Parity: `parity/P09-penny-dreadful-tools.csv` — 19 rows: pass=19 blocked=0 out-of-scope=0
- Gate: `scripts/gate-port-p09-penny-dreadful-tools.sh` · mutation battery: `scripts/mutate-p09-penny-dreadful-tools.sh`
- Gate output recorded in the port commit:

```
feat(p09): add Penny Dreadful Tools parity port
Add clean-room Rust single-binary parity port for Penny-Dreadful-Tools:
- token-gated admin moderation (ban, retire deck, delete comment) with
Parity: 19/19 pass, 0 blocked, 0 out-of-scope
(parity/P09-penny-dreadful-tools.csv).
Gate output (scripts/gate-port-p09-penny-dreadful-tools.sh):
- parity rows: 19; pass=19 blocked=0 out=0
- cargo test -p port-p09-penny-dreadful: 15 passed; 0 failed
```

### P10 — `port-p10-gatherling` — commit `cd18421`

- Parity: `parity/P10-gatherling.csv` — 18 rows: pass=17 blocked=1 out-of-scope=0
- Gate: `scripts/gate-port-p10-gatherling.sh` · mutation battery: `scripts/mutate-p10-gatherling.sh`
- Gate output recorded in the port commit:

```
- parity/P10-gatherling.csv (18/18 inventory rows: 17 pass, 1 blocked)
- gate + mutation scripts, crate NOTICE.md
Gate output:
parity rows: 18; pass=17 blocked=1 out=0
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
CLI walk PASS (players, series, event, decks, pairings, reports, standings, finalize, exports, ratings, judge, timer, coverage, invite, imports, provenance)
HTTP walk PASS (api.php actions, REST reads/writes/auth, pages, deck download, embedded UI)
restart persistence PASS
```

- Blocked / out-of-scope rows:
  - **P10-11** (`blocked`) — Invitation records queued per event/player with message, status, and local mail.outbox.jsonl append; NO SMTP delivery is attempted. Reason/evidence: Local invite CLI/POST /api/events/{name}/invite + invitations works; SMTP delivery blocked: needs user-supplied SMTP host/port/credentials and permitted sender address (never fabricated)

### P11 — `port-p11-legality-checker` — commit `9aa6fe0`

- Parity: `parity/P11-legality-checker.csv` — 18 rows: pass=17 blocked=1 out-of-scope=0
- Gate: `scripts/gate-port-p11-legality-checker.sh` · mutation battery: `scripts/mutate-p11-legality-checker.sh`
- Gate output recorded in the port commit:

```
feat(port): P11 legality_checker parity port
Parity: 18/18 rows covered (pass=17 blocked=1 out=0).
builder CLI over user-supplied oracle JSON passes and no scraping/copied
Gate output (scripts/gate-port-p11-legality-checker.sh):
parity rows: 18; pass=17 blocked=1 out=0
unit tests: 18 passed; 0 failed
CLI smoke: status/formats/format/format-file/format-cards/definitions/
snapshots/provenance/state PASS
```

- Blocked / out-of-scope rows:
  - **P11-15** (`blocked`) — Builder CLI over user-supplied oracle JSON (build-format/build-formats/build-heirloom/build-rarity, import-oracle) is implemented; runtime Scryfall bulk downloader is not implemented. Reason/evidence: blocked: exact missing input is a permitted Scryfall Oracle bulk snapshot (oracle_cards.json) and permission to fetch it; import-oracle over a user-supplied snapshot works, but the no-network local-first gate forbids contacting api.scryfall.com and upstream JSON fixtures are unlicensed so none are copied

### P12 — `port-p12-heirloom` — commit `15e35aa`

- Parity: `parity/P12-heirloom.csv` — 26 rows: pass=24 blocked=1 out-of-scope=1
- Gate: `scripts/gate-port-p12-heirloom.sh` · mutation battery: `scripts/mutate-p12-heirloom.sh`
- Gate output recorded in the port commit:

```
Add crates/port-p12-heirloom single-binary parity port covering both
- parity/P12-heirloom.csv (26 rows: P12a 13 + P12b 13; 24 pass, 1 blocked, 1 out-of-scope)
- scripts/gate-port-p12-heirloom.sh
Gate output (scripts/gate-port-p12-heirloom.sh):
parity rows: 26; pass=24 blocked=1 out-of-scope=1
cargo test -p port-p12-heirloom: 12 passed; 0 failed
CLI smoke: version/status/policy/legal/v1-mtgo/v1-paper-eur/v1-mysql/v2/promo-precon/one-cheap/legal-list/trends/history/printings/prices/check-deck/export-import/monthly-refresh/admin-imports PASS
HTTP smoke: health/status/policy/cards/legal/legal-list/trends/history/printings/prices/v2-schema/v2-cards/check-deck/errors/import-refresh-admin/export/UI/assets/404 PASS
```

- Blocked / out-of-scope rows:
  - **P12a-13** (`blocked`) — Upstream MTGO seller/cardbot price source is not reachable under the data policy; the port supports local committed/user-supplied price books only. Reason/evidence: exact missing input/permission: live MTGO seller/cardbot price feed (mtgotraders/cardbot) is not present in the repository and scraping/remote fetching is disallowed; local price-book import is documented in NOTICE and /api/template
  - **P12b-05** (`out-of-scope`) — Upstream scraper requires scraping MTGGoldfish, which is not portable under the no-scraping data policy. Reason/evidence: documented policy reason: project data policy forbids scraping/bypassing terms; NOTICE records the exclusion and the port never contacts MTGGoldfish

### P13 — `port-p13-best-mtg-deck` — commit `5bf4203`

- Parity: `parity/P13-best-mtg-deck.csv` — 14 rows: pass=10 blocked=2 out-of-scope=2
- Gate: `scripts/gate-port-p13-best-mtg-deck.sh` · mutation battery: `scripts/mutate-p13-best-mtg-deck.sh`
- Gate output recorded in the port commit:

```
port(P13): add Best-MTG-Deck clean-room parity port
Gate output (scripts/gate-port-p13-best-mtg-deck.sh, CARGO_TARGET_DIR=$PWD/target):
parity rows: 14; pass=10 blocked=2 out-of-scope=2
cargo test -p port-p13-best-mtg-deck: 10 passed; 0 failed
CLI walk PASS: formats, cards, collection parse/complete/value, deck parse/format, deck-show, MTGA export, import-cards, collection-save, export snapshot, provenance
healthz PASS: status=ok port=p13-best-mtg-deck version=0.1.0 runtime=rust-single-binary cards=510 formats=13 decks=15 collections=1 ui_assets=1
HTTP walk PASS: /api formats/collection/deck/cards/collections/provenance, error envelopes (400/404), legacy /sign /<format>/<currency> /calc /value /value_result /decklist_formatter, embedded UI
restart persistence PASS
```

- Blocked / out-of-scope rows:
  - **P13-08** (`blocked`) — Full upstream/scraped tier decklist corpus parity. Reason/evidence: EXACT MISSING INPUT: full permitted/committed format decklist corpus snapshot is not supplied; clean-room policy forbids scraping and the embedded fixture is a 15-deck/13-format sample (formats.json sha256 1ddda6e88ea2ed71ac9b522fdf5473f2e223e289ebd48dca8ab5f36a4c8b20b3); no rows invented
  - **P13-10** (`blocked`) — Upstream localization dictionary for card names in deck formatter. Reason/evidence: EXACT MISSING INPUT: permitted/committed translation dictionary fixture (upstream translations.py) is not embedded in the clean-room snapshot; formatter handles canonical English card names only and no translations are invented
  - **P13-12** (`out-of-scope`) — No scraping; no network fetch at runtime; permitted fixtures/imports only. Reason/evidence: Scraper/GoldfishScrape is deliberately not ported (clean-room data policy); crate has no network client dependency and the gate runs offline against fixtures/imports only
  - **P13-14** (`out-of-scope`) — Exact upstream CLI/output format parity. Reason/evidence: Upstream is a Flask web app with no documented CLI or JSON API; P13 adds clean-room CLI JSON verbs and API/legacy page shapes for behavior parity, not exact upstream CLI output

### P14 — `port-p14-deck-migration-tool` — commit `481b800`

- Parity: `parity/P14-deck-migration-tool.csv` — 13 rows: pass=10 blocked=2 out-of-scope=1
- Gate: `scripts/gate-port-p14-deck-migration-tool.sh` · mutation battery: `scripts/mutate-p14-deck-migration-tool.sh`
- Gate output recorded in the port commit:

```
feat(ports): add P14 deck migration tool parity port
Parity: 13/13 rows (pass=10 blocked=2 out-of-scope=1).
Gate output:
- parity rows: 13; pass=10 blocked=2 out=1
- cargo test -p port-p14-deck-migration-tool: 11 passed; 0 failed
- cargo build --release -p port-p14-deck-migration-tool: PASS
- CLI walk PASS (status, browse/search, show, dck, export, export-all, import, pool, migrate, no-import, parse-dck, provenance)
- HTTP walk PASS (API reads/writes/errors, dck headers, pool, export, migrate, parse-dck, UI pages, embedded assets)
```

- Blocked / out-of-scope rows:
  - **P14-01** (`blocked`) — Full frozen precon dataset decks_v2.json (~1,694 decks) ingestion and SHA-256 provenance; user-supplied JSON import is implemented, but the upstream dataset itself is unlicensed and not redistributed. Reason/evidence: BLOCKED: exact missing input = upstream 8ullyMaguire deck_migration_tool/decks_v2.json (1694 decks, 9.8 MB, repo/subproject has no LICENSE file, not committed). User import path, provenance hashing and validation verified with clean-room fixtures; no upstream rows copied or invented.
  - **P14-11** (`out-of-scope`) — Deliberately omit scraping and third-party dataset mirroring; only committed fixtures and user-supplied files/imports are accepted; no network flag, fetch loop or telemetry exists in the binary. Reason/evidence: out-of-scope by data policy: scraping/third-party mirroring is intentionally not implemented (docs/PORT-ROADMAP.md data policy and docs/REFERENCE-PLATFORMS.md); status reports source_policy.scraping false/network false/third_party_mirror false; no network dependencies or scrape code in crate
  - **P14-13** (`blocked`) — Exact byte-for-byte comparison of .dck/JSON exports against upstream outputs generated from decks_v2.json cannot be produced without the unlicensed upstream dataset/reference output tree; clean-room format behavior is pinned by golden fixture. Reason/evidence: BLOCKED: exact missing inputs = upstream 8ullyMaguire deck_migration_tool/decks_v2.json and its generated Preconstructed Decks/ + error_decks.json reference outputs (unlicensed, not committed, no upstream LICENSE). Clean-room behavior parity proven byte-for-byte against fixtures/golden_hare_raising.dck sha256 5eb638e7414de7b5e1b7117a554afa4770791a0d7eee501ffda3fca53905b588 and JSON field equality on both fixtures.

### P15 — `port-p15-goldfishscrape` — commit `9d73a4e`

- Parity: `parity/P15-goldfishscrape.csv` — 10 rows: pass=7 blocked=0 out-of-scope=3
- Gate: `scripts/gate-port-p15-goldfishscrape.sh` · mutation battery: `scripts/mutate-p15-goldfishscrape.sh`
- Gate output recorded in the port commit:

```
feat(ports): add P15 GoldfishScrape clean-room parity port
Parity: 10 rows (7 pass, 0 blocked, 3 out-of-scope). Unit tests: 8 passed. Smoke: CLI status/decks/deck/parse-decklist/prices/price/formats/format/sources/import/dedupe/disabled-source/clean-database/export/import-dataset/provenance PASS; HTTP health/status/decks/deck/prices/price/formats/format/sources/parse/import/dedupe/disabled-source/clean-database/provenance/export/UI/assets/404 PASS. Mutation: 8/8 killed. Workspace gate: 11 parity files, 249 rows PASS. Gate: P15 gate: PASS.
```

- Blocked / out-of-scope rows:
  - **P15-01** (`out-of-scope`) — Live MTGGoldfish decklist scraping is out of scope because upstream terms/robots do not permit automated collection; source mode mtggoldfish is refused by name with source_disabled and no network client exists. Reason/evidence: unit test asserts source_disabled for mtggoldfish and no database mutation; gate smoke asserts CLI failure containing source_disabled and HTTP 403 source_disabled; no live site is contacted
  - **P15-02** (`out-of-scope`) — Live AetherHub decklist scraping is out of scope because upstream terms/robots do not permit automated collection; source mode aetherhub is refused by name with source_disabled and no network client exists. Reason/evidence: unit test asserts source_disabled for aetherhub and no database mutation; /api/sources lists aetherhub disabled with reason; no live site is contacted
  - **P15-03** (`out-of-scope`) — Live MtgaZone decklist scraping is out of scope because upstream terms/robots do not permit automated collection; source mode mtgazone is refused by name with source_disabled and no network client exists. Reason/evidence: unit test asserts source_disabled for mtgazone and no database mutation; /api/sources lists mtgazone disabled with reason; no live site is contacted

### P16 — `port-p16-validator-badaro` — commit `736c564`

- Parity: `parity/P16-validator-badaro.csv` — 9 rows: pass=8 blocked=1 out-of-scope=0
- Gate: `scripts/gate-port-p16-validator-badaro.sh` · mutation battery: `scripts/mutate-p16-validator-badaro.sh`
- Gate output recorded in the port commit:

```
feat(ports): add P16 validator-badaro clean-room parity port
- add parity/P16-validator-badaro.csv (9 inventory rows: pass=8 blocked=1
- add gate + mutation scripts; no root files edited
Gate output (scripts/gate-port-p16-validator-badaro.sh):
parity rows: 9; pass=8 blocked=1 out-of-scope=0
cargo test: 5 passed; 0 failed
CLI walk PASS (formats, fixture byte/sha check, parser shapes, valid/invalid verdicts, card checks, imports, export, provenance, error exits)
HTTP /healthz PASS: {"api": "/api", "cards": 51, "formats": 3, "port": "p16-validator-badaro", "provenance_records": 4, "runtime": "rust-single-binary", "shared_ui_assets": 1, "status": "ok", "ui_assets": 3, "version": "0.1.0", "version_banner": "0.1.0"}
```

- Blocked / out-of-scope rows:
  - **P16-09** (`blocked`) — Exact upstream page markup, route map, request/response byte shapes and fixtures cannot be verified from the available README-only reference; the port ships a documented clean-room CLI/API/UI instead of claiming exact upstream parity. Reason/evidence: P16 inventory and REFERENCE-PLATFORMS mark Badaro/validator as README-only (no source clone or committed upstream response fixture in this workspace); exact parity requires the upstream UI/API source or captured response fixtures as explicit input

### P17 — `port-p17-mtg-mcp-server` — commit `7e7ad23`

- Parity: `parity/P17-mtg-mcp-server.csv` — 26 rows: pass=17 blocked=9 out-of-scope=0
- Gate: `scripts/gate-port-p17-mtg-mcp-server.sh` · mutation battery: `scripts/mutate-p17-mtg-mcp-server.sh`
- Gate output recorded in the port commit:

```
port(P17): mtg-mcp-server single-binary clean-room parity port
Port P17 mtg-mcp-server: single-binary clean-room parity port.
- parity/P17-mtg-mcp-server.csv: 26 rows (17 pass, 9 blocked with exact missing
- scripts/gate-port-p17-mtg-mcp-server.sh + mutate-p17-mtg-mcp-server.sh.
Gate output:
parity rows: 26; pass=17 blocked=9 out=0
CLI smoke: p17 release binary 21 headless commands + export + provenance PASS
--import smoke: user-supplied permitted card lookup + provenance PASS
```

- Blocked / out-of-scope rows:
  - **P17-11** (`blocked`) — Full Scryfall bulk in-memory lookup parity (all Oracle cards, non-playable layout filtering, 12h refresh equivalent). Reason/evidence: Missing input: committed full Scryfall bulk snapshot (oracle-cards/all-cards JSON with permission to redistribute) and refresh licence; only the 11-card P01-derived fixture is embedded. The 9 bulk_* tools are implemented, flagged and tested against that local fixture but full bulk-corpus parity is blocked
  - **P17-12** (`blocked`) — Commander Spellbook combo lookup, combo details, decklist combo detection and bracket estimation. Reason/evidence: Missing input: permitted Commander Spellbook combo snapshot/export from backend.commanderspellbook.com committed as a fixture; fixtures/combos.json contains 3 clearly labelled synthetic combos used to verify behaviour and is not Spellbook data. Live provider fetching is not performed
  - **P17-13** (`blocked`) — 17Lands card ratings, archetype win rates, pack-pick/signal/grade helpers and sealed pool building. Reason/evidence: Missing input: committed 17Lands card_ratings/CSV dataset with permission or a user-supplied import; fixtures/draft.json is a synthetic demo set (8 ratings, 4 archetypes) used for local tests and is not 17Lands data. No undocumented endpoint is called
  - **P17-14** (`blocked`) — EDHREC commander staples and per-card synergy/inclusion statistics with flag. Reason/evidence: Missing input: permitted EDHREC commander staple snapshot (EDHREC has no official API and reverse-engineered endpoints are not fetched/scraped); fixtures/edhrec.json is a synthetic 2-commander, 8-row sample used for local tests
  - **P17-15** (`blocked`) — Moxfield decklist/deck info/search/user decks keyed by deck ID or URL with feature flag. Reason/evidence: Missing input: written permission or user-supplied Moxfield export / committed public deck snapshot; fixtures/moxfield.json is a synthetic 3-deck sample, no reverse-engineered Moxfield endpoint is called and no bulk fetch is implemented
  - **P17-16** (`blocked`) — Spicerack recent tournaments, standings and format decklists with feature flag. Reason/evidence: Missing input: permitted Spicerack public API export snapshot (api.spicerack.gg export-decklists) or user-supplied export committed as a fixture; fixtures/spicerack.json is a synthetic 3-tournament sample, no live API call is made
  - **P17-17** (`blocked`) — MTGGoldfish metagame, archetype decklist, format staples and deck price estimates with flag; never scrapes MTGGoldfish. Reason/evidence: Missing input: committed/permitted metagame snapshot (MTGGoldfish has no JSON API and HTML scraping is prohibited); fixtures/goldfish.json is a synthetic 2-format metagame sample used by local tests and card prices are computed from the local card fixture
  - **P17-23** (`blocked`) — Local catalogue first with feature flags and explicit local-fixture provenance; optional remote provider fetching parity behind flags. Reason/evidence: Missing input: network access permission and approved provider credentials/terms for Scryfall, Spellbook, 17Lands, EDHREC, Moxfield, Spicerack and MTGGoldfish. Local-first catalogue, flags, caching and provenance are implemented and pass, but optional remote provider fetching is intentionally not enabled in this offline single-binary port
  - **P17-24** (`blocked`) — Provider failure/timeout/rate-limit/Retry-After and retry/backoff structured-log parity. Reason/evidence: Missing input: live provider endpoints and network permission to exercise real timeout/429/Retry-After/backoff behaviour; this port performs no network I/O. Local provider_disabled and validation errors use structured JSON envelopes and JSON-RPC error codes, but upstream HTTP retry/rate-limit parity is blocked

### P18 — `port-p18-deckscraper` — commit `2a1c63c`

- Parity: `parity/P18-deckscraper.csv` — 18 rows: pass=15 blocked=1 out-of-scope=2
- Gate: `scripts/gate-port-p18-deckscraper.sh` · mutation battery: `scripts/mutate-p18-deckscraper.sh`
- Gate output recorded in the port commit:

```
Gate output (scripts/gate-port-p18-deckscraper.sh):
parity rows: 18; pass=15 blocked=1 out=2
unit tests: 12 passed; 0 failed
CLI smoke: collection shapes, corpus import/export, reverse/average/report text+CSV, filters, cache, provenance, exit codes PASS
HTTP smoke: health, provenance, all API routes, CLI JSON equality, collection/corpus/cache, errors, UI, corpus import PASS
HTTP restart persistence PASS
mutation battery: 8/8 killed
P18 gate: PASS
```

- Blocked / out-of-scope rows:
  - **P18-11** (`pass`) — Disk cache under <data-dir>/cache for permitted sources only (fixture,user_import) with sha256/bytes/provenance; EDHREC/CubeCobra marked disabled and refused by name; status and clear supported. Evidence: gate smoke CLI cache (empty -> refresh fixture -> clear) + source_refused for edhrec/cubecobra with no cache file + HTTP cache assertions; p18_sources_cache_and_scraping_refusal
  - **P18-12** (`out-of-scope`) — Would fetch/scrape EDHREC decks; deliberately not implemented: no scraping code or network calls, source edhrec permission mode disabled and refused with source_refused. Reason/evidence: Deliberately out of scope by docs/FORMAT-RULESETS.md 8a (EDHREC statistics-only, never a deck source); source registry marks edhrec disabled; CLI cache --refresh edhrec and POST /api/cache/refresh refuse with source_refused; NOTICE documents policy
  - **P18-13** (`out-of-scope`) — Would fetch/scrape CubeCobra cubes; deliberately not implemented: no scraping code or network calls, source cubecobra permission mode disabled and refused with source_refused. Reason/evidence: Deliberately out of scope by docs/FORMAT-RULESETS.md 8a and P18 inventory; source registry marks cubecobra disabled; CLI/HTTP cache refresh refuses with source_refused; NOTICE documents policy

### P19 — `port-p19-mtgdesktopcompanion` — commit `0e20ad3`

- Parity: `parity/P19-mtgdesktopcompanion.csv` — 17 rows: pass=16 blocked=1 out-of-scope=0
- Gate: `scripts/gate-port-p19-mtgdesktopcompanion.sh` · mutation battery: `scripts/mutate-p19-mtgdesktopcompanion.sh`
- Gate output recorded in the port commit:

```
feat(ports): add P19 mtgdesktopcompanion clean-room parity port
Gate output (scripts/gate-port-p19-mtgdesktopcompanion.sh):
parity rows: 17; pass=16 blocked=1 out-of-scope=0
unit tests: 10 passed; 0 failed
CLI smoke: collection add/import/export, deck import/stats/legality/export,
snapshot export, provenance, stats, error exit codes PASS
HTTP smoke: health (routes=47), UI + 9 section pages (no external URLs),
provider run/refusal, 400/404 envelopes PASS
```

- Blocked / out-of-scope rows:
  - **P19-17** (`blocked`) — Exact upstream plugin archive format and import API are not defined in the feature inventory and no clean-room schema/fixture is available; port refuses undocumented plugin archives instead of inventing data. Reason/evidence: blocked: upstream plugin import API/schema + sample plugin fixture not defined in P19 inventory; no schema copied; local fixtures/providers.json registry is documented extension only

### P20 — `port-p20-mtgap` — commit `a0ec2c7`

- Parity: `parity/P20-mtgap.csv` — 17 rows: pass=8 blocked=0 out-of-scope=9
- Gate: `scripts/gate-port-p20-mtgap.sh` · mutation battery: `scripts/mutate-p20-mtgap.sh`
- Gate output recorded in the port commit:

```
feat(ports): add P20 mtgap clean-room parity port
Parity: parity/P20-mtgap.csv 17/17 inventory rows (P20-01..P20-17):
pass=8 blocked=0 out-of-scope=9 (rows 5,8,10-16 deliberately not ported).
Unit tests: cargo test -p port-p20-mtgap --quiet -> 10 passed, 0 failed.
CLI smoke (actual release binary, temp --data-dir):
CLI seed/read/deckbuild/UI-data smoke PASS
CLI global --export smoke PASS (0600 snapshot, 56 copies, 2 decks, 3 matches)
CLI global --import smoke PASS
```

- Blocked / out-of-scope rows:
  - **P20-05** (`out-of-scope`) — Deliberately no filesystem watcher or background tail; the user imports a Player.log file or text snapshot explicitly. Reason/evidence: Out of scope per inventory row 5: portable single-binary port uses explicit import-log; no watcher/daemon; documented in crates/port-p20-mtgap/NOTICE.md
  - **P20-08** (`out-of-scope`) — Draft log events are not parsed or stored; no draft tables, routes or CLI verbs. Reason/evidence: Out of scope per inventory row 8: port stores collection/wildcards/boosters/decks/matches only; draft history import deliberately omitted, documented in NOTICE.md
  - **P20-10** (`out-of-scope`) — No overlay window, match/draft live display or in-game help. Reason/evidence: Out of scope per inventory row 10: desktop overlay and Windows helper binaries deliberately not ported; documented in NOTICE.md
  - **P20-11** (`out-of-scope`) — No remote upload or sharing; all data remains in local SQLite; no network client or telemetry. Reason/evidence: Out of scope per inventory row 11: local-only port exposes /api/matches and /stats, has no upload/sharing endpoints and health reports network disabled; documented in NOTICE.md
  - **P20-12** (`out-of-scope`) — No account login, token or remote sync; logs, decks and maps are user-supplied files. Reason/evidence: Out of scope per inventory row 12: no account/auth tables or routes; documented in NOTICE.md
  - **P20-13** (`out-of-scope`) — No OS-specific Player.log discovery; import-log takes an explicit path and HTTP import-log requires log text. Reason/evidence: Out of scope per inventory row 13: auto-detect UX omitted; explicit import-log file / POST /api/import-log body; documented in NOTICE.md
  - **P20-14** (`out-of-scope`) — One collection/deck/match store per data dir; no account switching. Reason/evidence: Out of scope per inventory row 14: single-store schema without account tables; documented in NOTICE.md
  - **P20-15** (`out-of-scope`) — No global hotkeys, window locating or overlay helper processes. Reason/evidence: Out of scope per inventory row 15: no Electron/Windows helper binaries or hotkey code; documented in NOTICE.md
  - **P20-16** (`out-of-scope`) — No auto-updater or MTGA client compatibility shim; parser accepts documented log record variants only. Reason/evidence: Out of scope per inventory row 16: no update/network code; documented in NOTICE.md

### P21 — `port-p21-mtgtools` — commit `8e6faa5`

- Parity: `parity/P21-mtgtools.csv` — 13 rows: pass=6 blocked=3 out-of-scope=4
- Gate: `scripts/gate-port-p21-mtgtools.sh` · mutation battery: `scripts/mutate-p21-mtgtools.sh`
- Gate output recorded in the port commit:

```
port(P21): add mtgtools clean-room single-binary parity port
Add crates/port-p21-mtgtools as an offline, clean-room Rust parity port of
Add parity/P21-mtgtools.csv (13 rows), scripts/gate-port-p21-mtgtools.sh and
Parity: 13 rows; pass=6 blocked=3 out-of-scope=4
- P21-13 exact upstream CLI/library API parity: upstream is a Python library with no CLI entry point and no captured API/CLI fixtures were supplied; own CLI/HTTP surface is tested.
Gate output (scripts/gate-port-p21-mtgtools.sh):
parity rows: 13; pass=6 blocked=3 out=4
unit tests: 9 passed; 0 failed; 0 ignored
```

- Blocked / out-of-scope rows:
  - **P21-01** (`blocked`) — Seed embedded local snapshot when empty; update replaces cards/sets transactionally; accept Scryfall snake_case or magicthegathering.io camelCase; reject bad schema, duplicates, empty arrays and unknown set refs; hash every import into provenance.jsonl; remote provider download deliberately disabled. Reason/evidence: Local snapshot update/import/export, SQLite WAL storage, SHA-256 provenance and embedded fixture seed are implemented and covered by unit tests plus CLI/HTTP gate smoke; remote Scryfall/magicthegathering.io download is blocked: no network permission and no captured provider API payloads or keys were supplied, and none were fabricated
  - **P21-06** (`blocked`) — Materialize chosen Scryfall image type (png|border_crop|art_crop|small|normal|large) from local fixture/file references into --out or <data-dir>/images/<type>; unique cards in first-seen order; png extension for png and jpg for the other five types; overwrite=false adds (1)/(2) suffixes; multiface per-face refs; SHA-256 per file; remote http(s) URLs refused with network_disabled. Reason/evidence: Local image materialization for all six types, fixture bytes/SHA, overwrite suffixing, png extension, duplicate-card dedupe, multiface face names, missing-type reporting, local source_dir paths and remote URL refusal are implemented and unit/gate smoke tested; remote Scryfall image download is blocked: no network permission and no captured provider image fixtures were supplied; committed image fixtures are synthetic 32x48 two-tone images, not card scans
  - **P21-08** (`out-of-scope`) — Deliberately not implemented: no PCard/PCardList/PSet/PSetList/PRuling/MtgDB Python classes, importable package or object API; Rust CLI and HTTP equivalents are provided instead. Reason/evidence: P21 inventory row marks no Python API parity; NOTICE.md documents the boundary; port-p21-mtgtools is a Rust binary with no Python runtime or module; unit test asserts single-binary assets and health payload
  - **P21-09** (`out-of-scope`) — No ZODB FileStorage/root/persistent object compatibility; stores sets/cards/saved_lists in <data-dir>/port.sqlite3 with schema_migrations, WAL journal, foreign keys, busy timeout and 0600 DB / 0700 data-dir permissions. Reason/evidence: Inventory row marks no ZODB compatibility; NOTICE.md states SQLite schema boundary; unit test asserts WAL mode, foreign_keys=1, schema_migrations row, DB mode 0600 and provenance mode 0600; gate smoke verifies persistence via SQLite data dir and restart
  - **P21-10** (`out-of-scope`) — No provider adapter interface or network clients; local JSON snapshot import accepts Scryfall snake_case and magicthegathering.io camelCase field shapes, validates and hashes them; http(s) image URLs and provider download are refused. Reason/evidence: Inventory row marks no provider adapter parity; unit test parses an mtgio camelCase snapshot (manaCost/convertedManaCost/setCode/type) alongside Scryfall fixture, rejects invalid snapshots and remote image URLs; NOTICE describes offline snapshot-only policy
  - **P21-11** (`out-of-scope`) — No persistent upstream PCard/PSet/multiverse-id object model or ZODB references; SQLite stores snapshot card id, set code/name, collector number, rarity, mana cost/cmc, type/oracle text, colors, power/toughness/loyalty and numeric helpers, layout, card_faces JSON, image_uris JSON and local set metadata. Reason/evidence: Inventory row marks no multiverse/card-set model parity; migration schema and NOTICE document fields; unit test checks stored card/face numeric fields and set metadata, and rejects unknown set references; no multiverse_id column or ZODB compatibility is claimed
  - **P21-13** (`blocked`) — Own CLI/HTTP surface is documented and validated; exact upstream CLI flags and Python library API parity are not claimed because upstream is a Python library with no CLI entry point and no captured API/CLI fixtures were supplied. Reason/evidence: Unit test parses the port's own CLI verbs/flags and rejects malformed usage; gate smoke exercises actual binary CLI and HTTP routes; exact upstream CLI/library API parity is blocked: no upstream CLI exists and no captured API/CLI fixtures were supplied, and none were fabricated

### P22 — `port-p22-mtg-ssm` — initial port commit `210808e`; parity-close pass on branch `parity/p22-mtg-ssm`

- Parity: `parity/P22-mtg-ssm.csv` — 12 rows: pass=12 blocked=0 out-of-scope=0
- Gate: `scripts/gate-port-p22-mtg-ssm.sh` · mutation battery: `scripts/mutate-p22-mtg-ssm.sh`
- Original observed strictly black-box: packaged `mtg-ssm` 2.8.2 (PyPI, isolated scratch venv) driven
  through its CLI against a local mock Scryfall endpoint; no upstream source inspected. Public GitHub
  README rendered page used as the only public visual fallback (upstream is CLI-only, no web UI).
- Parity-close changes: upstream help descriptions/flags/aliases and no-action exit 2; exact legacy
  lookup trace lines; clean-room XLSX styles/freeze panes/column widths/hidden flags/currency+date
  number formats and date serials matching openpyxl-read observed structure; embedded UI redesigned
  (labeled search fields, collection filter, raw-vs-filtered status clarity, collection summary
  breakdown, inspect/export/delete, merge-into-collection, diff table with names, provenance digest
  table, catalog sets disclosure, empty/error states, desktop/mobile layout).
- Gate output recorded in the port commit:

```
feat(ports): add P22 mtg-ssm parity port
Add the clean-room single-binary Rust parity port for gwax/mtg_ssm:
embedded UI/API, plus parity matrix (12 rows, 10 pass / 2 blocked), NOTICE,
gate and mutation scripts. No root files, other ports or Cargo.lock changed.
Gate output (scripts/gate-port-p22-mtg-ssm.sh):
=== parity matrix ===
parity rows: 12; pass=10 blocked=2 out-of-scope=0
test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.07s
```

Parity-close gate output (`bash scripts/gate-port-p22-mtg-ssm.sh`):

```
=== parity matrix ===
parity rows: 12; pass=12 blocked=0 out-of-scope=0
fixture hashes verified: 10
=== unit tests ===
test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.06s
CLI help/flags/aliases/no-action errors ok
legacy CSV merge + backup ok
xlsx create/merge/update/zip/values ok
HTTP walk PASS (healthz, UI/assets, sets/cards/query, collections/value/diff/export, import, errors)
restart persistence PASS
mutations killed: 4 (all restored files touched and verified)
P22 gate: PASS
```

- Blocked / out-of-scope rows: none. P22-09 and P22-12 were closed during the 2026-12-23
  parity-close pass by black-box observation of the packaged original workbook (sheets, headers,
  formulas, freeze panes, column widths/hidden flags, number formats and date serials match the
  openpyxl-loaded original structure); authored clean-room `styles.xml` is not an openpyxl byte copy.

### P23 — `port-p23-macaco` — commit `2e97a89`

- Parity: `parity/P23-macaco.csv` — 12 rows: pass=11 blocked=1 out-of-scope=0
- Gate: `scripts/gate-port-p23-macaco.sh` · mutation battery: `scripts/mutate-p23-macaco.sh`
- Gate output recorded in the port commit:

```
feat(port): add clean-room P23 macaco parity port
policy (user-imported JPEGs only, never scrapes), parity matrix P23-01..P23-12,
gate and mutation battery. P23-04 live Scryfall fetch is documented blocked.
Gate output:
== parity matrix ==
parity rows: 12; pass=11 blocked=1 out=0
test result: ok. 24 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.08s
== CLI smoke (actual release binary) ==
```

- Blocked / out-of-scope rows:
  - **P23-04** (`blocked`) — Map Scryfall URLs and language aliases (sp->es,jp->ja,kr->ko,cs->zhs,ct->zht), use full_[id].jpg/preview_[id].jpg cache keys, validate JPEG magic, reuse plain cache for foil copies, plan missing set images, fall back to the fixture backside; live Scryfall download is intentionally disabled because no licensed image snapshot/network permission is supplied and images are never invented. Reason/evidence: Behavior under local control is tested (URL/alias/cache/JPEG/foil/backside/plan), but the live M22 network fetch is blocked: /api/image returns 404 not_found network_disabled for uncached images, images --download exits 1, and users import their own JPEG via cache --import or POST /api/cache/import; no card art bundled or scraped

### P24 — `port-p24-mtg-analysis-suite` — commit `f95eac9`

- Parity: `parity/P24-mtg-analysis-suite.csv` — 36 rows: pass=32 blocked=3 out-of-scope=1
- Gate: `scripts/gate-port-p24-mtg-analysis-suite.sh` · mutation battery: `scripts/mutate-p24-mtg-analysis-suite.sh`
- Gate output recorded in the port commit:

```
network clients. Parity matrix combines all 36 P24a/P24b/P24c inventory rows.
Gate: bash scripts/gate-port-p24-mtg-analysis-suite.sh (exit 0)
parity rows: 36; pass=32 blocked=3 out=1
source/policy PASS (no upstream runtime artifacts, no network/client code, no external asset URLs, NOTICE attribution)
unit tests: 31 passed; 0 failed
CLI smoke PASS (health, rooms/life/counters/turn/chat/share/log/reset/reconnect/spectator,
HTTP+WS smoke PASS (health, UI/assets/aliases, rooms/life/counters/turn/chat/share/log/history/spectator/password/full,
HTTP restart persistence PASS
```

- Blocked / out-of-scope rows:
  - **P24a-10** (`blocked`) — Exact mtgas DOM/CSS/page parity and byte-identical route/asset behavior. Reason/evidence: Blocked on captured upstream mtgas page/DOM/CSS asset snapshot and a licence-compatible fixture for pixel/DOM comparison; upstream PHP templates/assets are not copied; route aliases (/index.php,/play.php,/deckbuilder.php,/ws_server.php) and shared UI are implemented and smoke-tested, exact DOM parity is not claimed
  - **P24b-11** (`blocked`) — Exact Socket.IO/engine.io wire framing and byte/pixel-identical mtgnode views. Reason/evidence: Blocked on a captured upstream Socket.IO/engine.io protocol transcript and licensed DOM/asset snapshot; this port serves a documented JSON WebSocket protocol at /ws and its own embedded UI; no upstream Socket.IO client/server library or Sails assets are copied; exact framing/DOM parity is not claimed
  - **P24c-04** (`out-of-scope`) — Commander damage tracking per opponent/commander. Reason/evidence: Upstream senseis-top README explicitly lists commander damage/poison/dice/coins/tokens as unsupported; inventory feature is not implemented upstream, so this port does not invent a UI/protocol for it; general table counters are provided in P24c-05 and documented in NOTICE
  - **P24c-13** (`blocked`) — Exact senseis-top React DOM/CSS/screenshot parity. Reason/evidence: Blocked on a captured upstream senseis-top DOM/CSS/screenshot snapshot and compatible fixture; upstream React components/assets are not copied; the port ships its own accessible embedded UI covering the behavior rows, exact pixel/DOM parity is not claimed

### P25 — `port-p25-mtg-ryansaxe` — commit `0bf59da`

- Parity: `parity/P25-mtg-ryansaxe.csv` — 12 rows: pass=10 blocked=1 out-of-scope=1
- Gate: `scripts/gate-port-p25-mtg-ryansaxe.sh` · mutation battery: `scripts/mutate-p25-mtg-ryansaxe.sh`
- Gate output recorded in the port commit:

```
feat(ports): add P25 mtg-ryansaxe clean-room parity port
Lightweight single-binary Rust parity port for RyanSaxe/mtg (draft/deckbuilder
- Parity matrix P25-01..P25-12 (10 pass, 1 blocked, 1 out-of-scope).
- Gate: scripts/gate-port-p25-mtg-ryansaxe.sh passes parity, tests, release
build, actual-binary CLI and HTTP smoke, restart persistence and 8/8 mutation
Gate output:
== parity matrix ==
parity rows: 12; pass=10 blocked=1 out=1
```

- Blocked / out-of-scope rows:
  - **P25-05** (`out-of-scope`) — Deliver local embedded HTML/CSS/JS UI for recommendations, simulation, deckbuilding, exploration and SVG charts with accessible labels/focus states; deliberately do not implement live MTG Arena client hook, overlay, 17Lands live-tag polling, or sealeddeck.tech upload/posting. Reason/evidence: Deliberately out of scope: live Arena application UI requires live Arena/17Lands interaction and network posting forbidden by the local clean-room single-binary port; gate smoke confirms embedded UI and assets serve offline with no external links/scripts
  - **P25-11** (`blocked`) — Deterministic Rust evaluation/recommendation/deckbuild is implemented and tested; byte/score parity with upstream TensorFlow model weights is not claimed because upstream ships no pretrained weights and its 17Lands training corpus is not bundled or copied. Reason/evidence: Blocked for exact upstream-model parity: upstream repo contains no pretrained weights and 17Lands data is not redistributable offline; port provides deterministic offline Rust models/evaluation and explicit metadata runtime=rust-inference-only, metrics and model sha256 instead of inventing parity

### P26 — `port-p26-landlord` — commit `2a66567`

- Parity: `parity/P26-landlord.csv` — 20 rows: pass=16 blocked=2 out-of-scope=2
- Gate: `scripts/gate-port-p26-landlord.sh` · mutation battery: `scripts/mutate-p26-landlord.sh`
- Gate output recorded in the port commit:

```
Combined single-binary parity port for P26a mtgoncurve/landlord and P26b
Also adds combined parity/P26-landlord.csv (20 inventory rows: 16 pass,
2 blocked, 2 out-of-scope) and gate/mutation scripts. No root files, other
Gate output (scripts/gate-port-p26-landlord.sh):
- parity rows: 20; pass=16 blocked=2 out=2
- unit tests: 12 passed; 0 failed
- CLI smoke PASS (status, run/analysis/inspect, permalink, cards, snapshots,
- HTTP smoke PASS (UI, status, run/analysis/inspect parity, permalink bytes,
```

- Blocked / out-of-scope rows:
  - **P26-07** (`out-of-scope`) — mulligan strategy variants parity. Reason/evidence: Upstream landlord mulligan/vancouver.rs is unimplemented!() with no behavior to port; implemented variants (london/never/always) are covered by P26-02
  - **P26-09** (`out-of-scope`) — exact CLI flags/output parity. Reason/evidence: Upstream landlord has no CLI binary (library + wasm + scryfall2landlord); there are no upstream CLI flags to mirror, so the port exposes the skill's common Rust CLI instead
  - **P26-18** (`pass`) — mobile layout. Evidence: gate smoke GET /static/style.css responsive @media (max-width: 820px)/(max-width: 520px); browser measurement 2026-12-22 at 390x844: sw=cw=390, 0 overflowing elements (upstream mtgoncurve.com is a parked domain; mobile reference unavailable)
  - **P26-20** (`blocked`) — exact route/UI parity. Reason/evidence: Upstream built Vue/Webpack dist bundle and reference browser screenshots are not supplied; port reproduces / and /about route shells and calculator behavior in a clean-room vanilla UI, not pixel-exact upstream components

### P27 — `port-p27-manabase` — commit `945e806`

- Parity: `parity/P27-manabase.csv` — 14 rows: pass=13 blocked=0 out-of-scope=1
- Gate: `scripts/gate-port-p27-manabase.sh` · mutation battery: `scripts/mutate-p27-manabase.sh`
- Gate output recorded in the port commit:

```
feat(port-p27): add clean-room Manabase parity port
Parity: 14 inventory rows (13 pass, 0 blocked, 1 out-of-scope P27-14).
Gate: parity matrix + fixture hashes + 19 unit tests + release build +
actual release-binary CLI/HTTP/restart smoke PASS; mutation battery 6/6
```

- Blocked / out-of-scope rows:
  - **P27-14** (`out-of-scope`) — exact upstream input/output parity (stdout/RNG/menu). Reason/evidence: Upstream is an interactive Python prompt with Python RNG and free-form stdout; byte-exact random streams/menu output require copying upstream code/data and a Python runtime. Port provides semantic parity via seeded deterministic JSON, report renderers and exact hypergeometric benchmark fixture

### P28 — `port-p28-mtgrecommender` — commit `3f5de51`

- Parity: `parity/P28-mtgrecommender.csv` — 10 rows: pass=10 blocked=0 out-of-scope=0
- Gate: `scripts/gate-port-p28-mtgrecommender.sh` · mutation battery: `scripts/mutate-p28-mtgrecommender.sh`
- Gate output recorded in the port commit:

```
feat(P28): add clean-room MtGRecommender parity port
Adds crates/port-p28-mtgrecommender, a lightweight single-binary Rust parity
Adds parity/P28-mtgrecommender.csv (10 inventory rows: 10 pass, 0 blocked,
0 out-of-scope), scripts/gate-port-p28-mtgrecommender.sh,
Gate output (scripts/gate-port-p28-mtgrecommender.sh):
- parity rows: 10; pass=10 blocked=0 out=0
- unit tests: 11 passed; 0 failed
- CLI smoke PASS (status, corpus byte-identical, features 16x39, deterministic
```

### P29 — `port-p29-magic-search-engine` — commit `dee40c8`

- Parity: `parity/P29-magic-search-engine.csv` — 14 rows: pass=12 blocked=0 out-of-scope=2
- Gate: `scripts/gate-port-p29-magic-search-engine.sh` · mutation battery: `scripts/mutate-p29-magic-search-engine.sh`
- Gate output recorded in the port commit:

```
feat(ports): add P29 magic-search-engine clean-room parity port
Parity: 12/14 pass, 0 blocked, 2 out-of-scope, 14 inventory rows.
Out-of-scope: P29-07 Rails UI/static pages, P29-14 exact mtg.wtf HTML parity.
Gate scripts/gate-port-p29-magic-search-engine.sh PASS:
- parity: 12/14 pass, 0 blocked, 2 out-of-scope (14 inventory rows)
- unit tests: 14 passed, 0 failed
- CLI smoke PASS (SQLite/FTS/permissions, CLI SQLite/FTS/permissions smoke PASS)
- HTTP smoke PASS (byte fixtures, API, HTML/UI, errors, import/export, permissions)
```

- Blocked / out-of-scope rows:
  - **P29-07** (`out-of-scope`) — Ruby on Rails UI/static pages. Reason/evidence: The upstream Rails/Haml views, asset pipeline and Ruby controllers are not copied or run; equivalent browser search/detail/set/format/autocomplete UI is clean-room vanilla HTML/CSS/JS embedded with rust-embed (no Ruby/Rails runtime)
  - **P29-14** (`out-of-scope`) — exact mtg.wtf route/HTML byte parity. Reason/evidence: Exact Rails Haml/ERB markup, CSS and route quirks are not copied; clean-room HTML provides reachable equivalents and compatible JSON/status shapes, documented in NOTICE.md

### P30 — `port-p30-mtg-hunter` — commit `3a6ef34`

- Parity: `parity/P30-mtg-hunter.csv` — 11 rows: pass=9 blocked=2 out-of-scope=0
- Gate: `scripts/gate-port-p30-mtg-hunter.sh` · mutation battery: `scripts/mutate-p30-mtg-hunter.sh`
- Gate output recorded in the port commit:

```
feat(ports): add P30 mtg-hunter clean-room parity port
Gate output:
== parity matrix ==
parity rows: 11; pass=9 blocked=2 out=0
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.07s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
== CLI smoke (actual release binary) ==
```

- Blocked / out-of-scope rows:
  - **P30-04** (`blocked`) — M22 card images/art: per-printing image references and artwork display. Reason/evidence: Exact missing input: card artwork image files / licensed image snapshot are not supplied (Wizards artwork is copyrighted) and no live site fetch or scraping is permitted; image_uri fields remain null, UI shows an explicit placeholder, and no image assets are invented
  - **P30-11** (`blocked`) — Exact upstream query/index schema parity (Elasticsearch testcards/card mapping, SearchKit query bodies and full mtg-json index snapshots). Reason/evidence: Exact missing input: upstream Elasticsearch 1.x index/mapping fixture and reference ES query/response snapshots (plus the full mtg-json card corpus) are not supplied, and Elasticsearch/Java is intentionally not a runtime; the port implements a documented SQLite FTS5 schema and query grammar rather than claiming byte-identical ES request/response parity

### P31 — `port-p31-magictcgpriceapi` — commit `f244997`

- Parity: `parity/P31-magictcgpriceapi.csv` — 12 rows: pass=11 blocked=1 out-of-scope=0
- Gate: `scripts/gate-port-p31-magictcgpriceapi.sh` · mutation battery: `scripts/mutate-p31-magictcgpriceapi.sh`
- Gate output recorded in the port commit:

```
feat(port): add P31 MagicTCGPriceAPI clean-room parity port
Gate output (scripts/gate-port-p31-magictcgpriceapi.sh):
== parity matrix ==
parity rows: 12; pass=11 blocked=1 out=0
13 passed; 0 failed
cargo build --release -p port-p31-magictcgpriceapi PASS
== CLI smoke (actual release binary) ==
CLI smoke PASS (status, legacy quotes, history, cards, import/export, state round-trip, provenance, exit codes)
```

- Blocked / out-of-scope rows:
  - **P31-08** (`blocked`) — Vendor feed adapters (terms/permission-gated). Reason/evidence: No live fetch or scraping is performed; upstream scrapers are replaced by user-supplied local price books. Exact missing input: written permission/terms clearance and licensed offline feed snapshots for the four legacy vendor sources

### P32 — `port-p32-mtg-mazz3rr` — commit `121f7c0`

- Parity: `parity/P32-mtg-mazz3rr.csv` — 10 rows: pass=8 blocked=0 out-of-scope=2
- Gate: `scripts/gate-port-p32-mtg-mazz3rr.sh` · mutation battery: `scripts/mutate-p32-mtg-mazz3rr.sh`
- Gate output recorded in the port commit:

```
feat(ports): add P32 mtg-mazz3rr clean-room parity port
Parity: 10 rows (pass=8, blocked=0, out-of-scope=2: P32-01 YouTube scraping,
Gate output (scripts/gate-port-p32-mtg-mazz3rr.sh):
parity rows: 10; pass=8 blocked=0 out=2
cargo test -p port-p32-mtg-mazz3rr: 8 passed; 0 failed
cargo build --release -p port-p32-mtg-mazz3rr: PASS
CLI smoke: status/decks/deck/cards/card/snapshots/sources/parse-decklist/normalize/exports/import/dedupe/disabled-source/state-roundtrip/cards/provenance/permissions PASS
HTTP smoke: health/status/cards/snapshots/decks/deck/exports/parse/normalize/import/dedupe/disabled-source/state/provenance/UI/assets/404 PASS
```

- Blocked / out-of-scope rows:
  - **P32-01** (`out-of-scope`) — Live YouTube decklist scraping is not ported; no HTTP client exists; source youtube is registered disabled and refused with source_disabled. Reason/evidence: fixtures/sources.json disabled registry; CLI exit 1 source_disabled and HTTP 403 source_disabled; no network dependency in crate
  - **P32-02** (`out-of-scope`) — All live deck-site scrapers are out of scope; 43+ site names (aetherhub, archidekt, 17lands, goldfish, moxfield, tappedout, edhrec, etc.) plus mtggoldfish alias are registered disabled and refused by name. Reason/evidence: fixtures/sources.json disabled_count >= 44; CLI source_disabled before DB mutation; HTTP 403; no scraping code or network client

### P33 — `port-p33-whatsinstandard` — commit `5f4f86e`

- Parity: `parity/P33-whatsinstandard.csv` — 10 rows: pass=9 blocked=0 out-of-scope=1
- Gate: `scripts/gate-port-p33-whatsinstandard.sh` · mutation battery: `scripts/mutate-p33-whatsinstandard.sh`
- Gate output recorded in the port commit:

```
feat(ports): add P33 whatsinstandard parity port
Clean-room single-binary parity port of glacials/whatsinstandard:
Gate output (scripts/gate-port-p33-whatsinstandard.sh):
parity rows: 10; pass=9 blocked=0 out=1 (P33-08 out-of-scope: upstream ships no client libraries)
unit tests: 9 passed; 0 failed
CLI smoke PASS (standard bytes, schema, status, sets/rounds/rotation/bans, import/export, provenance, errors)
HTTP smoke PASS (API v6 bytes, schema, status, rotation, UI/assets, errors, import/state, provenance, perms)
HTTP restart persistence PASS
```

- Blocked / out-of-scope rows:
  - **P33-08** (`out-of-scope`) — Upstream repository ships no client library or SDK package; the documented API is plain HTTP curl-able JSON (web/api/README.md). Reason/evidence: No upstream client-library surface exists to port; upstream mobile app and Firebase functions are out of scope (social posting/network credentials). Port documents direct HTTP endpoints /api/v6/standard.json and /api/v6/schema.json

### P34 — `port-p34-magic-preconstructed-decks` — commit `c37b267`

- Parity: `parity/P34-magic-preconstructed-decks.csv` — 10 rows: pass=8 blocked=2 out-of-scope=0
- Gate: `scripts/gate-port-p34-magic-preconstructed-decks.sh` · mutation battery: `scripts/mutate-p34-magic-preconstructed-decks.sh`
- Gate output recorded in the port commit:

```
port(P34): add magic-preconstructed-decks parity port
Clean-room single-binary Rust parity port for taw/magic-preconstructed-decks:
Gate: scripts/gate-port-p34-magic-preconstructed-decks.sh
- parity rows: 10; pass=8 blocked=2 out=0 (all 7 columns non-empty)
- cargo test -p port-p34-magic-preconstructed-decks: 7 passed; 0 failed
- smoke walk: CLI + HTTP + /healthz + UI + embedded assets + restart restore PASS
- mutation battery: 6/6 killed; restored lib.rs sha256 unchanged
- restart persistence PASS; sqlite 0600 / data dir 0700
```

- Blocked / out-of-scope rows:
  - **P34-08** (`blocked`) — Ingest the 1,694-deck 8ullyMaguire deck_migration_tool/decks_v2.json precon dataset and/or full taw 3,173-deck plain-text corpus with provenance. Reason/evidence: BLOCKED: exact missing inputs = 8ullyMaguire/mtg deck_migration_tool/decks_v2.json (1,694 decks, no LICENSE on repo/subproject) and full taw/magic-preconstructed-decks data/ tree (3,173 .txt decklists, ~17 MB, repo has no LICENSE file); neither is redistributed or scraped. Import path, schema validation and provenance are verified on committed clean-room fixtures; no rows invented.
  - **P34-10** (`blocked`) — Exact schema/byte parity of build_jsons output against the complete upstream data/ tree; clean-room fixture schema parity is pinned by committed fixtures. Reason/evidence: BLOCKED: exact missing inputs = full upstream taw/magic-preconstructed-decks data/ dataset and generated decks.json reference (repo has no LICENSE, not committed); clean-room schema parity proven on committed fixtures (2 decklists build to upstream field shape/section maps/sort order, exports byte-identical to fixtures; no upstream rows copied or invented).

### P35 — `port-p35-mtg-printable-labels` — commit `3cebb83`

- Parity: `parity/P35-mtg-printable-labels.csv` — 10 rows: pass=8 blocked=2 out-of-scope=0
- Gate: `scripts/gate-port-p35-mtg-printable-labels.sh` · mutation battery: `scripts/mutate-p35-mtg-printable-labels.sh`
- Gate output recorded in the port commit:

```
feat(port/P35): add mtg-printable-labels parity port
Clean-room single-binary parity port of mariofmachado/MTG-Printable-Labels:
--headless CLI + serve HTTP surface, /healthz and 10-row parity matrix
(8 pass, 2 blocked: Keyrune SVG glyphs and exact upstream template fixture).
Gate output:
- parity rows: 10; pass=8 blocked=2 out=0
- cargo test -p port-p35-mtg-printable-labels --quiet: 10 passed; 0 failed
- cargo build --release -p port-p35-mtg-printable-labels: PASS
```

- Blocked / out-of-scope rows:
  - **P35-02** (`blocked`) — Render the upstream Keyrune set symbol glyph per set on every label. Reason/evidence: BLOCKED: exact missing input = the per-set Keyrune SVG glyph set (third-party GPL-3.0 artwork under upstream _resources/keyrune-master/svg, credited to keyrune.andrewgioia.com) which is not copied into this clean-room port. symbol_source.available=false, asset=null, per-set symbol_key=set code, label slot drawn as reserved dashed box; no glyphs invented or fabricated.
  - **P35-10** (`blocked`) — Match the exact upstream 4-page landscape label template positions, artwork, fonts and default/uncommon/rare PDF variants byte-for-byte. Reason/evidence: BLOCKED: exact missing input = permitted upstream layout reference fixture. Upstream MTG-Set-Labels-2020.pdf / --uncommon.pdf / --rare.pdf are Adobe image-only PDFs (4 pages, 3301x2550 pt; sha256 b60eabe4c67925648e87e2c257e7b03f1b4e95d6dc18c519384b3a2e436ca6ab / 4aefc1b39f53419db6dbf23e4f35419636f63956da8fec4cde8123a4a022921b / ec39ef437041e1ca664510f97d888ad03902a1eb48cec0f3eaa18b0a204ecb16 recorded in fixtures/upstream_reference.json) and working PSD/INDD design sources are not copied or redistributed; clean-room layout pinned only by this port's own golden fixtures; no exact upstream template parity claim.

### P36 — `port-p36-cardconjurer` — commit `2d61856`

- Parity: `parity/P36-cardconjurer.csv` — 15 rows: pass=14 blocked=1 out-of-scope=0
- Gate: `scripts/gate-port-p36-cardconjurer.sh` · mutation battery: `scripts/mutate-p36-cardconjurer.sh`
- Gate output recorded in the port commit:

```
feat(ports): add P36 cardconjurer parity port
- add parity/P36-cardconjurer.csv (15 rows: 14 pass, 1 blocked on missing
- add gate and mutation scripts; fixtures/renders and expected hashes.
Gate: bash scripts/gate-port-p36-cardconjurer.sh
parity rows: 15; pass=14 blocked=1 out=0
cargo test: 14 passed
CLI walk PASS (version/status/permissions/provenance/cards/crud/render svg+png+pdf/upload/template/sheet/export/import/errors)
HTTP walk PASS (API CRUD/render svg+png+pdf/upload/templates/fonts/sheet/export+import/UI/assets/errors)
```

- Blocked / out-of-scope rows:
  - **P36-15** (`blocked`) — Exact upstream CardConjurer template/render parity requires redistributing upstream frames, template artwork, WotC mana symbol PNGs and third-party fonts/images that are unavailable under a redistributable licence; this port implements clean-room procedural frames and records the blocker rather than copying or inventing assets.. Reason/evidence: BLOCKED: exact missing inputs = upstream shopglobal/cardconjurer template/frame/set-symbol image tree and WotC mana symbol artwork (upstream data/manaSymbols/*.png, data/background*.png, Sample Cards/*.png) plus third-party font/frame assets shipped under CC BY-NC-SA 2.5 and personal-use TermsOfUse.txt, with no redistributable licence; upstream repo has GPL-3.0 code but the art/font assets are WotC trademarks / non-commercial licensed. Not copied, scraped or invented. Clean-room fixture byte/PNG parity is pinned by committed fixtures/renders/*.svg and fixtures/expected.json (8 SVG byte-exact + 8 PNG + gold-showcase template hash).

### P37 — `port-p37-mana-suite` — commit `fb4eaed`

- Parity: `parity/P37-mana-suite.csv` — 25 rows: pass=18 blocked=5 out-of-scope=2
- Gate: `scripts/gate-port-p37-mana-suite.sh` · mutation battery: `scripts/mutate-p37-mana-suite.sh`
- Gate output recorded in the port commit:

```
Add crates/port-p37-mana-suite (binary port-p37-mana-suite), combined clean-room parity CSV (25 rows from P37a/P37b/P37c inventories), gate + mutation scripts, embedded metadata/CSS/SVG/UI assets, SQLite storage/provenance and NOTICE.
Parity: 25 rows; pass=18 blocked=5 out-of-scope=2.
Gate output:
- parity rows: 25; pass=18 blocked=5 out=2
- unit tests: 9 passed; 0 failed
- CLI smoke PASS (catalog 560 mana / 50 mtg-font / 108 react icons, metadata, CSS, SVG, render, cost, export/import, provenance, perms)
- CLI negative checks PASS
- HTTP smoke PASS (health, catalog, metadata, CSS, SVG, render, cost, UI/assets, errors, import/export, provenance)
```

- Blocked / out-of-scope rows:
  - **P37A-01** (`blocked`) — Upstream ships SVG icon sources plus mana.woff2/woff/ttf/eot and mana.svg font binaries; clean-room port ships original local SVG glyph assets only. Reason/evidence: Binary font files (woff/woff2/ttf/eot) not produced: upstream fonts contain Wizards-of-the-Coast-owned symbol artwork (font under SIL OFL 1.1) and this port must not copy that art; no clean-room vector outline set or font compiler is supplied. Embedded original geometric SVG glyphs are provided instead.
  - **P37A-07** (`blocked`) — Upstream build compiles Less/Sass and packages font assets via npm scripts (lessc/sass); this single Rust binary serves pre-generated CSS and SVG glyphs with no Node/Sass/font build step. Reason/evidence: Font installation/build pipeline not ported: upstream requires npm + lessc/sass and a font compiler (IcoMoon/fontforge-class tooling) to emit binary font files from proprietary-outline glyphs; no such compiler or licensed clean-room outline source is available in the restricted single-binary runtime. CSS/SVG asset pipeline is implemented instead.
  - **P37A-08** (`blocked`) — CSS class names/codepoint rules and glyph metadata match upstream; exact binary font glyph outlines do not match because no upstream font/art is copied. Reason/evidence: Exact glyph outline parity blocked: upstream mana.ttf/woff/svg glyph outlines are WotC-owned symbol artwork and are deliberately not copied. Class/codepoint parity is exact (560 classes) and all SVG glyphs are original clean-room geometric assets with data-origin=clean-room-p37.
  - **P37B-01** (`out-of-scope`) — Upstream repository has no set symbol fonts/icons; README wishlist lists set symbols as a future todo (monochrome only). Reason/evidence: No upstream set-symbol behavior exists to port: upstream README wishlist explicitly says set symbols are not implemented; port catalog mirrors only the 50 implemented .mi glyph classes.
  - **P37B-05** (`blocked`) — Upstream fonts were generated with the closed fontastic.me web tool and distributes eot/woff/ttf/svg font binaries; no open CLI pipeline exists upstream. Reason/evidence: Font binary generation pipeline blocked: upstream README states fonts are produced with fontastic.me (no CLI pipeline) and ships Mplantin/Matrix-Bold/magic-font binaries; no font compiler or redistributable clean-room font design is available, so only generated CSS + clean-room SVG glyphs are shipped.
  - **P37B-06** (`out-of-scope`) — Upstream wishlist asks for set symbols available only as monochrome icons without mythic/rare gradients; no set symbol implementation exists. Reason/evidence: No upstream behavior to port: mtg-font never implemented set symbols or rare/mythic variants; the limitation is documented as a future wishlist item only.
  - **P37B-08** (`blocked`) — All 50 content codepoints match upstream exactly; exact upstream glyph outlines/font binaries are not reproduced. Reason/evidence: Codepoint/class parity is exact for all 50 classes, but exact glyph outline parity is blocked: upstream magic-font/Mplantin/Matrix-Bold binaries and SVG paths are third-party/proprietary artwork not permitted to be copied; port ships original geometric SVG glyphs instead.

### P38 — `port-p38-wordpress-mtg-tooltips` — commit `090fedc`

- Parity: `parity/P38-wordpress-mtg-tooltips.csv` — 12 rows: pass=10 blocked=2 out-of-scope=0
- Gate: `scripts/gate-port-p38-wordpress-mtg-tooltips.sh` · mutation battery: `scripts/mutate-p38-wordpress-mtg-tooltips.sh`
- Gate output recorded in the port commit:

```
feat(ports): add P38 wordpress_mtg_tooltips parity port
Clean-room single-binary parity port of deckbox/wordpress_mtg_tooltips: shortcode parser/renderer (card/deck aliases, Arena set/number, embedded style), local tooltip API/JS bundle, settings option API/admin form with nonce, SQLite+embedded fixtures/migrations/provenance, axum serve/UI/healthz, CLI headless surface.
Gate output (scripts/gate-port-p38-wordpress-mtg-tooltips.sh):
- parity rows: 12; pass=10 blocked=2 out=0
- cargo test -p port-p38-wordpress-mtg-tooltips: 7 passed, 0 failed
- release build: PASS
- CLI walk PASS (release binary, fixtures, card/tooltip reads, byte-exact render, settings, import/export, provenance, 0700/0600 modes)
- HTTP walk PASS (healthz, status, cards, tooltip json/html, render/parse, import/export, settings nonce/form, assets, UI, 404s)
```

- Blocked / out-of-scope rows:
  - **P38-08** (`blocked`) — Match upstream runtime HTTPS card lookup and image source responses byte-for-byte against deckbox.org (and external image hosts). Reason/evidence: BLOCKED: exact missing inputs = licensed/authorized snapshot or permission for deckbox.org HTTPS tooltip.js/card lookup/card image endpoint (closed third-party service; scraping/redistribution not permitted) and a licensed card-image snapshot for non-fixture cards. Port makes no outbound network calls, generates upstream-shaped links only, serves image URIs only for the 11 committed P01 fixture printings and null/available=false otherwise; no image URLs or card rows invented.
  - **P38-12** (`blocked`) — Byte-for-byte parity as a real WordPress plugin inside WordPress (hook lifecycle, admin nonce HTML, bbPress shortcode pass-through, TinyMCE button, WordPress texturize apostrophe conversion). Reason/evidence: BLOCKED: exact missing inputs = WordPress 2.8.6+ PHP core runtime (add_shortcode, do_shortcode, wp_enqueue_script, wp_nonce_field, add_options_page), bbPress plugin runtime, TinyMCE editor environment; no PHP/WordPress runtime in this single-binary port by design. Standalone shortcode/deck HTML byte-matches committed clean-room fixtures/expected_render.html sha256 805f3f8eaeba9963133bbaf6013f1a373df647ad9596c3305232a931cf8ad345 and covers upstream test-deck-parser/integration behaviors (title escaping, Arena URLs, categories, column breaks, embedded style, aliases); WordPress-specific wptexturize (e.g. Urza&#8217;s Saga) is not replicated.

### P39 — `port-p39-decker` — commit `0ed3e07`

- Parity: `parity/P39-decker.csv` — 9 rows: pass=7 blocked=1 out-of-scope=1
- Gate: `scripts/gate-port-p39-decker.sh` · mutation battery: `scripts/mutate-p39-decker.sh`
- Gate output recorded in the port commit:

```
feat(ports): add P39 decker clean-room parity port
P39 gate output:
parity rows: 9; pass=7 blocked=1 out=1
test result: ok. 8 passed; 0 failed
CLI walk PASS (status, positional CLI/-I/-g/-o, parse/show/stats/list, TTS export byte fixture/bare/face/back, tts_mismatch, deckjson save/load, editor, import/export, provenance, permissions)
HTTP walk PASS (healthz, status, decks list/search/stats, TTS fixture JSON/options, tts_mismatch, deckjson, identify/parse, editor, import/export, UI pages, embedded assets)
restart persistence PASS
smoke walk: p39-decker CLI + HTTP + /healthz + UI + assets + restart restore PASS
```

- Blocked / out-of-scope rows:
  - **P39-03** (`blocked`) — Deck-sheet/image/PDF rendering is not implemented in this local-first port; upstream shells out to external ImageMagick montage over downloaded card art, while this port bundles no licensed card art and uses no external runtime. Reason/evidence: Exact missing inputs: licensed card-art image fixtures (no card art bundled or invented; upstream downloads Scryfall/custom images) and external ImageMagick montage runtime (disallowed by single-binary no-external-runtime policy); upstream has no PDF export; JSON TTS export/load is covered by P39-01/P39-06
  - **P39-09** (`out-of-scope`) — External Tabletop Simulator runtime (third-party Unity desktop game), port-forwarded public image hosting and Imgur/card-image uploads are deliberately not ported; this port is local-first, emits/loads TTS JSON files and serves its own embedded HTTP/UI only, with network disabled. Reason/evidence: Deliberate scope: external TTS game/runtime and network uploads are not bundled in a single-binary local-first port; status source_policy.network=false and external_tts_runtime=false asserted in smoke; TTS interoperability is covered by DeckCustom export/load rows P39-01/P39-05/P39-06

### P40 — `port-p40-mtg-card-detector` — commit `a1b15fa`

- Parity: `parity/P40-mtg-card-detector.csv` — 10 rows: pass=8 blocked=2 out-of-scope=0
- Gate: `scripts/gate-port-p40-mtg-card-detector.sh` · mutation battery: `scripts/mutate-p40-mtg-card-detector.sh`
- Gate output recorded in the port commit:

```
feat(ports): add P40 mtg-card-detector parity port
Parity: 10 rows (8 pass, 2 blocked, 0 out-of-scope).
Blocked rows: P40-10 exact model/upstream corpus parity (missing upstream weights, card_pool.pck 78,557,128 bytes, test_file/ corpus, no LICENSE). P40-05 is pass: clean-room .cfg parser + explicit blocked_missing_weights refusal.
Tests: cargo test -p port-p40-mtg-card-detector -> 8 passed, 0 failed.
Smoke walk: CLI walk PASS (version/status/index/detect/identify/degraded/scaled/refusals/limitations/yolo/dataset/transform/card-image/import-export/provenance/errors/permissions); HTTP walk PASS (healthz, status/index/card/image, detect/identify/refusals/errors, limitations/dataset/yolo, transform, export/import, ambiguity, UI/assets, 404, provenance); restart persistence PASS.
Mutation battery: 6/6 killed (seed skip on reopen, import image provenance, ambiguous margin, unknown threshold, transform seed offset, detector foreground threshold), touched restored sources verified by sha256.
Gate: scripts/gate-port-p40-mtg-card-detector.sh -> P40 gate: PASS.
```

- Blocked / out-of-scope rows:
  - **P40-05** (`pass`) — Parse generic tiny-YOLO .cfg sections/params (net, convolutional, maxpool, region anchors) and expose weights availability; inference requires licensed model weights and fails explicitly with blocked_missing_weights instead of inventing output. Evidence: gate smoke yolo-config/yolo-infer + HTTP /api/yolo status + POST /api/yolo/infer 501 blocked_missing_weights; clean-room fixtures/yolo_tiny.cfg sha 6af1dfe1... gives 5 blocks net 416x416 convolution filters [16,18] region classes 1 num 5 coords 4 anchors 10.
  - **P40-10** (`blocked`) — Evaluate exact upstream tiny-YOLO model outputs and perceptual-hash index against the upstream card corpus; without licensed weights/corpus this cannot be claimed and is marked blocked with the exact missing inputs.. Reason/evidence: BLOCKED: exact missing inputs = upstream trained weights weights/second_general/tiny_yolo_final.weights, upstream card_pool.pck (78,557,128 bytes precomputed hash pickle) and upstream test_file/ image corpus; hj3yoo/mtg_card_detector has no LICENSE file and none are copied/scraped/fabricated. Clean-room synthetic fixture corpus evaluation is verified only as a local proxy: scene_one/two exact 1.0, degraded 0.85, scaled 0.9667, unknown and non-card refused; no upstream model parity claimed.

### P41 — `port-p41-mtg-card-reader` — commit `27f53bd`

- Parity: `parity/P41-mtg-card-reader.csv` — 17 rows: pass=14 blocked=3 out-of-scope=0
- Gate: `scripts/gate-port-p41-mtg-card-reader.sh` · mutation battery: `scripts/mutate-p41-mtg-card-reader.sh`
- Gate output recorded in the port commit:

```
feat(ports): add P41 combined MTG card reader CLI + web parity port
parity/P41-mtg-card-reader.csv: 17 rows (9 P41a + 8 P41b); pass=14 blocked=3 out-of-scope=0. Blocked rows name exact missing inputs: P41a-01 physical V4L2 webcam device/live camera frame; P41a-03 upstream MTGJSON AllPrintings.json + card image/descriptor corpus; P41a-09 OpenCV ORB/OCR model fixtures and full upstream corpus.
Gate output (scripts/gate-port-p41-mtg-card-reader.sh): parity rows 17 pass=14 blocked=3 out=0; cargo test -p port-p41-mtg-card-reader: 8 lib + 1 bin tests passed; release build target/release/port-p41-mtg-card-reader; smoke: 185 checks passed; CLI + HTTP + UI + restart OK; mutation kills: 4/4 (descriptor ratio-test forced false, decklist line swap, set:number selector disabled, confidence forced zero); PASS.
```

- Blocked / out-of-scope rows:
  - **P41a-01** (`blocked`) — Upstream opens a physical webcam and reads frames; port implements clean-room card region detection on image input and browser camera capture, but has no physical V4L2 device in headless CI. Reason/evidence: BLOCKED: exact missing input = physical V4L2 webcam device and live camera frame fixture (headless environment has no camera device). Card region detection is implemented/tested on synthetic fixtures (uniform border cropped, region x=6 y=6, overlay bbox persisted); browser camera capture UI/JS is tested in smoke walk. No camera frames or data invented.
  - **P41a-03** (`blocked`) — Name, collector number and set recognition parity against the real upstream card image database (AllPrintings.json + downloaded set card images/descriptors). Reason/evidence: BLOCKED: exact missing inputs = MTGJSON AllPrintings.json (or user-supplied equivalent), upstream Gatherer/Scryfall set card image corpus and OpenCV descriptor fixtures; neither upstream repository includes a LICENSE or committed image/descriptor dataset, so none are copied or scraped. Clean-room fixture recognition returns name/set/collector on committed synthetic fixtures only; users may register their own cards with --import/POST /api/import.
  - **P41a-09** (`blocked`) — Bit-exact OpenCV ORB descriptor extraction, upstream crash/camera pipeline behavior, OCR model output and comparison against complete upstream MTGJSON/set-image corpus. Reason/evidence: BLOCKED: exact missing inputs = upstream MTGJSON AllPrintings.json + downloaded Gatherer/Scryfall card image corpus, OpenCV ORB descriptor artifacts, and OCR model/traineddata fixtures; upstream repos carry no LICENSE and no committed model/descriptor/image dataset, so none are copied or invented. Clean-room pipeline parity is proven only on committed synthetic fixtures.

### P42 — `port-p42-mtg-card-analyzer` — commit `b24ae10`

- Parity: `parity/P42-mtg-card-analyzer.csv` — 25 rows: pass=20 blocked=4 out-of-scope=1
- Gate: `scripts/gate-port-p42-mtg-card-analyzer.sh` · mutation battery: `scripts/mutate-p42-mtg-card-analyzer.sh`
- Gate output recorded in the port commit:

```
feat(ports): add P42 MTG card analyzer parity port
clean-room single-binary local-first parity port of dills122/MTG-Card-Analyzer
--data-dir, provenance, 25-row parity matrix (20 pass / 4 blocked /
1 out-of-scope), gate and mutation scripts.
Gate output:
parity rows: 25; pass=20 blocked=4 out=1
test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.44s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

- Blocked / out-of-scope rows:
  - **P42-08** (`blocked`) — Exact upstream internal report JSON schema/field parity with captured upstream output. Reason/evidence: Blocked on a captured upstream report JSON snapshot: upstream's report is an internal debug object (no documented schema snapshot in the MIT repo docs), and no upstream image/model/report fixture may be copied; the port ships documented p42-report-v1 fields instead of claiming byte-identical schema
  - **P42-12** (`blocked`) — Live download of Scryfall card-name catalog and remote printing search during `names seed`/scan. Reason/evidence: Blocked on network/permission: this ports program forbids runtime scraping/network calls, so live Scryfall seeding and print search are not performed; local fixture seed and user-supplied catalog import (names seed --file / import) are the documented substitutes
  - **P42-22** (`out-of-scope`) — Upstream optional MySQL/RDS collection backend and `migrate --to rds` copy. Reason/evidence: Documented out of scope: MySQL/RDS requires an external database server and credentials, contrary to the local-first single-binary contract; storageAdapter=rds is accepted as a named config value only and `migrate --to rds` refuses with unsupported_adapter
  - **P42-23** (`blocked`) — General real-card photo OCR accuracy using upstream Tesseract model and test photography. Reason/evidence: Blocked on an openly licensed OCR model and permitted real-card image corpus: no upstream eng.traineddata, model weights or upstream test images are copied; the port's deterministic clean-room 5x7 bitmap-glyph recognizer is evaluated on its authored BMP corpus only, and JPEG/PNG/GIF pass validation but report named unsupported_decode
  - **P42-24** (`blocked`) — Remote PDQ/Blockhash fingerprint comparison against cached Scryfall printing images and set-symbol crop matching. Reason/evidence: Blocked on a permitted cached printing-image corpus and upstream PDQ comparison fixtures: no remote image search/scraping is allowed; the port stores a deterministic local 8x8 block-average dHash (p42-dhash-8x8-v1) in image_hashes for cache/diagnostics and verifies printings by extracted set code + collector number

### P43 — `port-p43-mtg-scanner` — commit `78a8299`

- Parity: `parity/P43-mtg-scanner.csv` — 25 rows: pass=23 blocked=0 out-of-scope=2
- Gate: `scripts/gate-port-p43-mtg-scanner.sh` · mutation battery: `scripts/mutate-p43-mtg-scanner.sh`
- Gate output recorded in the port commit:

```
parity CSV (25 rows: 23 pass, 2 out-of-scope for conveyor/camera hardware and
exact machine parity), gate + 7-mutation battery, NOTICE.
Gate: bash scripts/gate-port-p43-mtg-scanner.sh
parity rows: 25; pass=23 blocked=0 out=2
unit tests: 12 passed; 0 failed
smoke walk: CLI + HTTP + UI + provenance PASSED
mutation battery: 7/7 killed; restored sha256 a1c4698212d95c6efd76c34c4b34c38af5ad0c9f241e712eff26721ce9be4461
PASS
```

- Blocked / out-of-scope rows:
  - **P43-05** (`out-of-scope`) — conveyor servo/camera hardware control is reference-only; the port is a software scanner with no hardware requirement. Reason/evidence: hardware conveyor/camera not portable; no hardware requirement
  - **P43-09** (`out-of-scope`) — exact physical machine wiring/photography parity is hardware-bound and not portable. Reason/evidence: machine hardware out of scope

### P44 — `port-p44-mage-xmage` — commit `4d59897`

- Parity: `parity/P44-mage-xmage.csv` — 6 rows: pass=2 blocked=2 out-of-scope=2
- Gate: `scripts/gate-port-p44-mage-xmage.sh` · mutation battery: `scripts/mutate-p44-mage-xmage.sh`
- Gate output recorded in the port commit:

```
snapshot documents, compares cases with path diffs and parity/divergent
- Parity: 6/6 inventory rows covered: pass=2 (P44-04 harness, P44-06
Gate output (CARGO_TARGET_DIR=$PWD/target, scripts/gate-port-p44-mage-xmage.sh):
parity rows: 6; pass=2 blocked=2 out=2
unit tests: 7 passed; 0 failed
CLI smoke assertions: PASS (imports, compare divergent/parity, surface filter,
HTTP + UI smoke assertions: PASS (/healthz, status, fixtures, oracle/engine
mutation battery: 5/5 killed
```

- Blocked / out-of-scope rows:
  - **P44-01** (`out-of-scope`) — User-facing XMage client/server is reference/test oracle only: the roadmap defines no separate user-facing port and engine parity is owned by P07 (Forge) and P08 (phase); this binary does not emulate the XMage client/server. Reason/evidence: PORT-ROADMAP P44 row and P44 inventory row 1 both mark the user-facing XMage client/server out; no client/server routes are exposed, only the local reference-oracle harness
  - **P44-02** (`out-of-scope`) — Rule/card-corpus behaviour comparisons for native scripts are delegated to the P07/P08 engine parity ports; P44 ships no rules engine and makes no corpus comparison claim. Reason/evidence: P44 inventory row 2 is out; PORT-ROADMAP states engine parity rows are covered by P07/P08; the harness only compares user-supplied snapshots
  - **P44-03** (`blocked`) — Import and validate card_interaction oracle snapshot documents when a fixture corpus is supplied; no upstream card interaction fixture corpus exists in this workspace. Reason/evidence: Blocked on exact missing input: full XMage card-interaction oracle fixture corpus from magefree/mage; upstream reference clone/corpus is absent from the ports workspace and no licensed snapshot was supplied (recorded in fixtures/contracts.json and /api/status blocked_inputs)
  - **P44-05** (`blocked`) — Import and compare rules_text and rules_behavior oracle snapshots when a rules/card text corpus is supplied; no upstream rules/card text corpus is bundled or fetched. Reason/evidence: Blocked on exact missing input: full XMage rules/card text oracle corpus from magefree/mage; upstream reference clone/corpus is absent from the ports workspace and no licensed snapshot was supplied (recorded in fixtures/contracts.json and /api/status blocked_inputs)

### P45 — `port-p45-ironsmith` — commit `863cb49`

- Parity: `parity/P45-ironsmith.csv` — 33 rows: pass=26 blocked=7 out-of-scope=0
- Gate: `scripts/gate-port-p45-ironsmith.sh` · mutation battery: `scripts/mutate-p45-ironsmith.sh`
- Gate output recorded in the port commit:

```
Gate: scripts/gate-port-p45-ironsmith.sh PASS
- parity rows: 33; pass=26 blocked=7 out=0
- unit tests: 24 passed
- smoke walk: CLI + HTTP + UI + wasm + provenance PASSED
- mutation battery: 14/14 killed; restored lib.rs sha256 2f48a1c0...6411c9
```

- Blocked / out-of-scope rows:
  - **P45-07** (`blocked`) — Playing-as seat switching / hotseat / goldfish - partial: hotseat actions carry player index, no Playing-as selector or goldfish mode. Reason/evidence: grep -rcE 'playing_as|goldfish' crates/port-p45-ironsmith/src crates/port-p45-ironsmith/assets == 0; legal_actions(player) is per-seat
  - **P45-10** (`blocked`) — Main action and ? phase explanation - partial: pass/advance and phase explanation exist, auto-pass and hold-priority toggles do not. Reason/evidence: grep -rcE 'auto_pass|hold_priority' crates/port-p45-ironsmith/src crates/port-p45-ironsmith/assets == 0; Phase::explain served by /api/help
  - **P45-11** (`blocked`) — Casting by click, modal modes via picker - partial: no drag-and-drop, no alternative-cost/adventure faces in authored set. Reason/evidence: grep -rcE 'dragstart|adventure|alternative_cost' crates/port-p45-ironsmith/src crates/port-p45-ironsmith/assets == 0; decisions_modes_x_and_card_names covers click cast + mode picker
  - **P45-12** (`blocked`) — Target selection via click + optional skip - partial: no arrow/highlight overlay and no multi-target picker. Reason/evidence: grep -rcE 'arrow|highlightTarget' crates/port-p45-ironsmith/assets == 0; cast targets validated engine-side (spell_targeting_priority_and_counterspell_on_the_stack)
  - **P45-15** (`blocked`) — Effect decision panels - partial: Modes, Number, CardNames and Counters panels exist; Objects panel does not (targets chosen at cast time). Reason/evidence: grep -c 'DecisionKind::Objects' crates/port-p45-ironsmith/src == 0; DecisionKind has 4 variants (Modes, Number, CardNames, Counters)
  - **P45-25** (`blocked`) — Transport parity - blocked: no WebRTC P2P or LAN discovery; a local HTTP long-poll relay implements message ordering. Reason/evidence: grep -rcE 'webrtc|datachannel|mdns|lan_discovery' crates/port-p45-ironsmith/src == 0; relay_polls_messages_in_order_and_hides_ip passes
  - **P45-30** (`blocked`) — Verified mode mental-poker shuffle / ZKP / signed evidence / tournaments - blocked: not implemented; only sha256 timeout certificates exist. Reason/evidence: grep -rciE 'zkp|mental_poker|mental-poker|zero.knowledge' crates/port-p45-ironsmith/src == 0; timeout certificate is a plain sha256 digest, not a ZK proof

### P46 — `port-p46-mtg-to-xmage` — commit `2288015`

- Parity: `parity/P46-mtg-to-xmage.csv` — 22 rows: pass=22 blocked=0 out-of-scope=0
- Gate: `scripts/gate-port-p46-mtg-to-xmage.sh` · mutation battery: `scripts/mutate-p46-mtg-to-xmage.sh`
- Gate output recorded in the port commit:

```
mirroring, wrappers, state export/import, parity CSV (22 rows, 22 pass),
gate + 8-mutation battery, NOTICE.
Gate: bash scripts/gate-port-p46-mtg-to-xmage.sh
parity rows: 22; pass=22 blocked=0 out=0
unit tests: 14 passed; 0 failed
smoke walk: CLI + legacy flags + HTTP + UI + provenance PASSED
mutation battery: 8/8 killed; restored sha256 c9326b20b594ba803047535cb88c07c333a1bfb9075fbd905c2736a1108ba7ad
PASS
```



## Release v0.1.0 — 2026-12-23 (tag `v0.1.0`, commit `f90ceba`)

- Tag `v0.1.0` pushed; release run [51331910769](https://github.com/8ullyMaguire/mtg-ports/actions/runs/51331910769) via `workflow_dispatch --ref v0.1.0` passed (push-triggered events still did not create runs). Release: https://github.com/8ullyMaguire/mtg-ports/releases/tag/v0.1.0.
- Assets: `mtg-ports-linux-x86_64-binaries.tar.gz` (118,716,928 bytes, 46 binaries), `SHA256SUMS` (46 entries), `ARCHIVE-SHA256SUMS` (basename-relative), `install-port.sh`.
- Verified by download: `sha256sum -c ARCHIVE-SHA256SUMS`, extracted 46 files, `sha256sum -c SHA256SUMS` all OK, installed `port-p01-scryfall` into a temp prefix, `--help` OK, served `/healthz` returned `status=ok, port=p01-scryfall, version=0.1.0, cards=11, routes=17`.
- Release workflow now has `workflow_dispatch`; archive checksum uses a relative basename; packaging asserts 46 checksum entries and 46 tar members.
- Scope decision recorded in `docs/BLOCKED-ROWS.md`: P45-25 WebRTC/LAN and P45-30 ZKP/mental-poker are accepted non-goals for v0.1.0; P44-03/P44-05 remain out-of-scope for lack of a licensed corpus.
- Post-release CI: `ci` run [51333613830](https://github.com/8ullyMaguire/mtg-ports/actions/runs/51333613830) passed on `da1d07a` (workflow_dispatch; parity + workspace tests). Push-triggered events still absent; GitHub Events API shows only 2 PushEvents (2026-12-22), workflow states active, Actions enabled, no repository rulesets.
