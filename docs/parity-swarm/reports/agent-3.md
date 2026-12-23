# Agent 3 — P15 (MTGGoldfish / GoldfishScrape) parity close

- **Port:** P15 · crate `port-p15-goldfishscrape` · local product "GoldfishScrape"
- **Worktree:** `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p15-goldfishscrape`
- **Branch:** `parity/p15-goldfishscrape` (not merged or pushed)
- **Commit:** `6c03541c05e07cbc935cc6b3d8ee09f22bd229c4`
- **Original (black box):** `https://www.mtggoldfish.com/`, `/metagame/standard#paper`, `/prices/paper/standard` via `browser_exec` session `swarm-p15` (headless Chromium; UA override Chrome-131 to clear Cloudflare; cookies cleared; consent modal dismissed with "Do not consent"; no sign-in/pay). Wayback was offline and `archive.ph` returned HTTP 000. Desktop `computer_use` unavailable (X11 unreachable).
- **Local build/launch:** `CARGO_TARGET_DIR=$PWD/target cargo build --release -p port-p15-goldfishscrape`; `./target/release/port-p15-goldfishscrape --data-dir <scratch>/p15data3.LvGVi3 serve --addr 127.0.0.1:18115`; all routes checked at 1280x900 and 390x844; server stopped after capture.

## What changed

Clean-room fixes in `crates/port-p15-goldfishscrape/assets/app.css` and `src/lib.rs`, plus gate assertions in `scripts/gate-port-p15-goldfishscrape.sh` (hash updated for changed own `assets/app.css`; fixtures/migrations untouched).

1. **Light MTGGoldfish-style UI** replacing dark theme: orange `#ee9746` brand header/search, white cards, blue `#0068db` links, system font stack, consistent controls/footer (no upstream CSS/fonts/art copied).
2. **Landmarks and navigation:** skip link, `<nav aria-label="Main">` with `aria-current="page"`, `<main id="content">`, search landmark, footer.
3. **Single h1 per page** on all 10 routes (previously duplicate h1 pairs on 6 pages); section headings demoted to h2.
4. **Form labels/status:** visible labels for `#parseText`, `#importText`, `#datasetText` and selects; `role=status aria-live=polite` outputs; empty result bars hidden until used.
5. **Mobile/responsive:** table wrappers + mobile scroll, stacked mobile field rows, responsive stat/deck/feature grids, hash/path wrapping. All 10 routes now measure `scrollWidth == clientWidth` at 390x844 and 1280x900.
6. **Deck card grid** for home/decks with format, archetype, author, date, count, tabletop price and labelled format filter.
7. **Copy/stat polish:** `count_label` pluralization, six balanced stat tiles (Decks, Deck cards, Price printings, Formats, Sources, Provenance entries), format meta share bars.
8. **Provenance readability:** fixed-layout hash table (42% source, 64px bytes), full path wraps, hashes render in ~16-char lines on mobile.

## Gaps

| ID | Sev | Type | Evidence | Fix | Status |
| --- | --- | --- | --- | --- | --- |
| P15-G1 | P1 | visual/UX | dark `#14161a` prototype vs light orange-header original | light theme, cards, blue links, header search | closed |
| P15-G2 | P2 | a11y | `no-nav-landmark` on every route before | nav/main/footer/skip link/search landmarks | closed |
| P15-G3 | P2 | a11y | duplicate h1 on `/decks`, `/prices`, `/formats`, `/sources`, `/import`, `/provenance` | one page-head h1 + unit/gate assertions | closed |
| P15-G4 | P2 | a11y | unlabeled `#parseText`, `#importText`, `#datasetText` | visible labels + live-status outputs | closed |
| P15-G5 | P2 | responsive | mobile table right edges up to 982; provenance `scrollWidth=690>390` | table wraps/mobile scroll, field stack, wrapping | closed |
| P15-G6 | P3 | visual/UX | bare table rows vs original deck cards | deck-grid cards + metadata + price | closed |
| P15-G7 | P3 | copy/layout | `deck(s)` / `printing(s)` and orphan stat tile | `count_label`, six stat tiles, meta bars | closed |
| P15-G8 | P3 | visual/a11y | provenance path/hash squeezed/clipped on mobile | fixed-layout hash table, wrapping code path | closed |
| P15-G9 | P3 | visual (accepted) | original Lato font/art/logo/login/store/tray not copied | clean-room system fonts + port-specific utility surfaces | open-accepted |

## Verification (exact command results)

```
$ bash scripts/gate-port-p15-goldfishscrape.sh
parity rows: 10; pass=7 blocked=0 out=3
fixture hashes:
64f5213b42b402e20a1fd4b44fb1418d791f395af0cb0498b0cdaa952c0d071b  crates/port-p15-goldfishscrape/fixtures/aliases.json
ad2e5ae94f40ee9e0bcbdb8bbabbabe4339a28919de62e40d8f5035cec70a27a  crates/port-p15-goldfishscrape/fixtures/decks.json
280ee01780d7b1135abe10a0272b84d80aa92f51d36daceb934933c78efb189c  crates/port-p15-goldfishscrape/fixtures/formats.json
194fd85d2f8e22e368c45293a36e882f551b20caa2dd5390d84d046c9f1bf515  crates/port-p15-goldfishscrape/fixtures/prices.json
2595e695c81fe94942ac9403c6355e3e30095bcec7d6d1362c1cc8709f6be63f  crates/port-p15-goldfishscrape/fixtures/sources.json
b83a8865275b27401d1ea7e346989d05c4217b9cc47439368fa8c36092c5de7b  crates/port-p15-goldfishscrape/assets/app.css
03bb1b782dcd86f64b88f1e394cf0c1bfa596b76c87c0a3856bd9c04fe394bc4  crates/port-p15-goldfishscrape/migrations/0001_init.sql
running 8 tests
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.23s
Finished `release` profile [optimized] target(s) in 0.10s
CLI smoke: status/decks/deck/parse-decklist/prices/price/formats/format/sources/import/dedupe/disabled-source/clean-database/export/import-dataset/provenance PASS
HTTP smoke: health/status/decks/deck/prices/price/formats/format/sources/parse/import/dedupe/disabled-source/clean-database/provenance/export/UI/assets/404 PASS
mutation killed: drop duplicate-card quantity merge
mutation killed: accept zero quantity in parser
mutation killed: disable clean_database alias replacement
mutation killed: allow disabled scraping sources
mutation killed: disable decklist content-hash dedupe
mutation killed: invert best USD price comparison
mutation killed: ignore format ban list
mutation killed: wrong meta share denominator
mutation kills: 8/8
P15 gate: PASS
```

- **Mutation battery:** 8/8 killed (above).
- **check-parity:** `bash scripts/check-parity.sh` → `parity ok: 46 files, 812 rows, pass=674 blocked=2 out-of-scope=136` (exit 0). `parity_rows_added_or_changed`: none.
- **a11y script:** `NODE_PATH=/home/alvaro/code-local/gravity/frontend/node_modules SERVERS=<scratch>/p15-servers.json OUT_DIR=<worktree>/docs/visual-pass/parity-close-2026-12-23/a11y node scripts/visual-audit/a11y.js` → `PASS port-p15-goldfishscrape issues=0`; `AUDITED 1 passed=1 failed=0`.
- **visual audit:** same with `audit.js` → `PASS port-p15-goldfishscrape`; `AUDITED 1 passed=1 failed=0`; metrics landed in `docs/visual-pass/parity-close-2026-12-23/audit/metrics.json` (home desktop/mobile sw==cw, bg `rgb(246,247,249)`, h1 `GoldfishScrape Homepage`, `bad: []`).
- **Browser DOM checks:** 0 issues across 10 routes at 1280x900 and 390x844 (single h1/heading order/labels/landmarks/duplicate ids/overflow); computed contrast 0 low-ratio nodes across 10 routes x 2 viewports. Local final scrollWidth: desktop 1280/1280, mobile 390/390.
- **Workflows exercised:** deck format filter; header/price search; parse decklist; import decklist (`permitted-fixture`); clean-database dry run; all returned rendered status output.

## Evidence

- Before: `docs/visual-pass/parity-close-2026-12-23/P15-before-{local,orig}-*.png` (local 7 surfaces x 2 viewports; original home/decks/prices desktop+mobile plus clean home desktop).
- After: `docs/visual-pass/parity-close-2026-12-23/P15-after-{local,orig}-*.png` (local 10 surfaces x 2 viewports; original home/decks/prices desktop+mobile).
- Audit artifacts: `docs/visual-pass/parity-close-2026-12-23/a11y/{latest.json,run.txt}`, `docs/visual-pass/parity-close-2026-12-23/audit/{metrics.json,run.txt}`.
- Workspace shots: `/home/alvaro/.hermes/profiles/coding/cache/scratch/parity-close-2026-12-23/shots/P15-*.png` (41 files).

## Constraints / notes

- No upstream source, art, fonts, CSS, markup or fixtures copied; fixtures and migrations hashes unchanged.
- Original `/deck` is 404; mapped local `/decks` to original `/metagame/standard#paper` and local `/prices` to `/prices/paper/standard` as closest rendered analogues.
- Original desktop home measured `scrollWidth 1322 > clientWidth 1265` (slight horizontal overflow); local avoids it (1280/1280).
- Did not sign in/pay; login/store/premium/tray observed as labels only.
- Server on `127.0.0.1:18115` stopped after captures.
- No blockers; escalation: none.
