# Agent 45 — P14 Deck Migration Tool parity close

- **Port:** P14 (Deck Migration Tool)
- **Crate:** `port-p14-deck-migration-tool`
- **Worktree:** `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p14-deck-migration-tool`
- **Branch:** `parity/p14-deck-migration-tool`
- **Commit:** `b94e9adb7933aabf120d0f260a4f448e1baa8e2b` (not merged/pushed)
- **Status:** done; full upstream dataset comparison remains blocked (unlicensed data)

## Original observation (strict black box)

- Upstream GitHub URLs (`8ullyMaguire/mtg`, related repos/pages) returned HTTP 404; no live deployment.
- Original is a CLI-only Python script (`deck_migration_tool/migrate_decks.py`) with **no rendered UI**. Executed it as a packaged black box from scratch cwds with clean-room synthetic `decks_v2.json` payloads built only from committed port fixtures; never read/grepped/cat/diffed/copied upstream source.
- `--help` failed with `FileNotFoundError: decks_v2.json` (script takes no args, reads cwd `decks_v2.json`).
- 6-deck clean-room fixture run (RC=0) wrote 6 `.dck` files; local export tree was **byte-identical 6/6**.
- 4-deck error payload run (RC=0) wrote 2 `.dck` + `error_decks.json`; local migrate output tree was identical and `error_decks.json` semantically equal (only key order differs).
- 19-name `format_deck_name` probe matrix found one divergence: `A_B` → original `ab`, local before `a_b`.
- ~40 edge probes (missing/null sideboard, missing fields, count 0/negative/float/string, numeric number, object wrapper, malformed JSON, special chars, missing card fields) recorded original crash/permissive behavior; local keeps validation hardening rather than reproducing tracebacks.
- Original generated `.dck` artifacts opened via `file://` at 1280x900 and 390x844 and captured as before/after original screenshots.
- Desktop `computer_use` unavailable (X11 unreachable); headless Chromium via `browser_exec` session `swarm-p14` at 1280x900 and 390x844.

## Gaps closed

| ID | Severity | Type | Evidence | Fix | Status |
|---|---|---|---|---|---|
| P14-G1 | P0 | functional/parity `format_deck_name` | Original `A_B` → `ab`; local before `a_b`; original 6/6 `.dck` byte-identical on clean-room fixtures | Lowercase, keep only `[a-z0-9 -]`, map space/hyphen to `_` (drop pre-existing `_`); unit tests + gate CLI/HTTP `Hare_Raising` → `hareraising.dck`; new mutation | closed |
| P14-G2 | P1 | functional/UI import refresh | Served UI lacked `id=deckSummary`/`id=deckRows`; `app.js` returned early; before UI import API total 7 but table stale/no probe; app.js row omitted Category | Added ids to served UI; synced app.js 8-column row with `data-label` + Category; synced static index 8 columns; error/empty handling. After import: 7 of 7 rows, probe visible | closed |
| P14-G3 | P1 | functional/UX pagination | UI ignored limit/offset and had no pager; pool default 200 hid entries; pool API/CLI had no offset | Added `App::pool_page(..., offset)`, CLI `pool --offset`, HTTP `/api/pool?offset=`, UI limit/offset + prev/next pager preserving filters; gate asserts API/CLI/UI pagination | closed |
| P14-G4 | P1 | visual/responsive mobile | Before mobile tables clipped/scroll-only; pool mobile showed only Deck/Board; after stacked cards with all labels, `scrollWidth==innerWidth` 390, audit mobile bad=0 | Responsive table markup (`class=responsive`, `data-label`, `scope=col`) + mobile CSS full-width controls/stacked rows; hidden thead on mobile after audit caught clipped TH rect | closed |
| P14-G5 | P2 | visual/consistency 404 | Before bare unstyled 404 without viewport/nav/main; after shared `page_shell` styled 404 with nav/main/back link, status 404 | Replaced fallback HTML with `page_shell`; gate asserts nav/main | closed |
| P14-G6 | P2 | UX/static consistency/favicon | Empty filter rendered empty tbody; static index 7 th vs served 8; `/favicon.ico` 404 | Empty-state rows for decks/pool; synced index; data-URI icon link; final home resources all 200, no favicon request | closed |
| P14-G7 | P2 | a11y/keyboard focus | No `:focus-visible` rule; computed focus outline `none 3px` | Added 2px `:focus-visible` outline rule; served CSS verified; a11y/audit PASS | closed |
| P14-G8 | P3 | parity CSV evidence | P14-03/08/09/10/13 lacked black-box/underscore/pagination/mobile evidence | Updated 5 rows; row count kept 13; check-parity passes | closed |
| P14-G9 | P2 | observation limitation | Original CLI-only/no UI, repo 404, unlicensed dataset absent; original crashes on malformed inputs | Did not fabricate UI/data; local UI is clean-room additional surface; validation hardening retained; full dataset comparison blocked | accepted-limitation |

## Files changed

- `crates/port-p14-deck-migration-tool/src/lib.rs` — `format_deck_name` parity fix; `pool_page` offset support; tests.
- `crates/port-p14-deck-migration-tool/src/main.rs` — UI ids, 8-column rows with data-labels, empty states, pagination, pool offset, styled 404, favicon link, `page_shell`/pager helpers.
- `crates/port-p14-deck-migration-tool/assets/app.js` — 8-column refresh, Category, empty/error handling.
- `crates/port-p14-deck-migration-tool/assets/app.css` — responsive stacked tables, full-width mobile controls, pager, focus-visible.
- `crates/port-p14-deck-migration-tool/assets/index.html` — synced 8 columns, data-labels, favicon link.
- `scripts/gate-port-p14-deck-migration-tool.sh` — underscore migration, pool offset, UI pagination/empty/responsive/404 assertions.
- `scripts/mutate-p14-deck-migration-tool.sh` — added underscore-retention mutant (6 total).
- `parity/P14-deck-migration-tool.csv` — updated P14-03/08/09/10/13 evidence.
- `docs/visual-pass/parity-close-2026-12-23/` — 43 P14 before/after screenshots + a11y/audit artifacts.

## Verification (final binary)

- **Gate:** `bash scripts/gate-port-p14-deck-migration-tool.sh` → **PASS**
  - `parity rows: 13; pass=10 blocked=0 out=3`
  - `running 11 tests` → `11 passed; 0 failed`
  - `CLI walk PASS`, `HTTP walk PASS`, `restart persistence PASS`, `smoke walk ... PASS`
  - `mutation battery: 6/6 killed`
  - `P14 gate: PASS`
- **Mutation battery:** `bash scripts/mutate-p14-deck-migration-tool.sh` → **6/6 killed** (incl. `format_deck_name retains pre-existing underscores`).
- **A11y:** `a11y.js` → `PASS p14-local-after issues=0` / `AUDITED 1 passed=1 failed=0`.
- **Visual audit:** `audit.js` → `PASS p14-local-after` / `AUDITED 1 passed=1 failed=0`; `desktop_bad=0 mobile_bad=0`.
- **Parity check:** `bash scripts/check-parity.sh` → `parity ok: 46 files, 845 rows, pass=707 blocked=5 out-of-scope=133`.
- **Browser re-drive:** UI import of `Hare Raising UI Probe` → HTTP 200, summary `Showing 7 of 7 precon decks`, 7 rows, probe visible; migration preview HTTP 200 with `migrated: 1`; final home resources `app.css 200`, `app.js 200`, `decks? 200`; mobile `scrollWidth==innerWidth` 390 on all walked surfaces; styled 404 with nav/main.

## Screenshots

All in `docs/visual-pass/parity-close-2026-12-23/` and copied to workspace `shots/`:

- **Before local:** `P14-before-local-{home,detail,commander,pool,filtered,missing}-{desktop,mobile}.png`, `P14-before-local-import-result-desktop.png`, `P14-before-local-migrate-result-desktop.png`.
- **Before original:** `P14-before-orig-dck-{hare,call}-{desktop,mobile}.png`.
- **After local:** `P14-after-local-{home,detail,commander,pool,poolpage,filtered,pagination,empty,missing}-{desktop,mobile}.png`, `P14-after-local-import-result-{desktop,mobile}.png`, `P14-after-local-migrate-result-desktop.png`.
- **After original:** `P14-after-orig-dck-{hare,call}-{desktop,mobile}.png`.
- **Audit artifacts:** `a11y-p14-before/`, `a11y-p14-after/`, `audit-p14-before/`, `audit-p14-after/`.

## Blocked / limitations

- Original live site unavailable (GitHub 404, no deployment); original is CLI-only with no UI, so original screenshots are generated `.dck` artifacts via `file://`.
- Full upstream `decks_v2.json` (1,694 decks) unlicensed/absent; full-dataset byte comparison remains blocked. Clean-room fixture black-box run produced 6/6 byte-identical `.dck` files and semantically equal `error_decks.json`.
- Desktop `computer_use` unavailable (X11 unreachable); headless Chromium used.
- No merge/push; all local servers stopped (ports 18914–18917 free).
