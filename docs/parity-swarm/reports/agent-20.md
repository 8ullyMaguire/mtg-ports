# Agent 20 — P20 MTG Arena Tool (mtgap)

- **Crate:** `port-p20-mtgap`
- **Worktree:** `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p20-mtgap`
- **Branch:** `parity/p20-mtgap`
- **Commit:** `c136ac3` (not merged/pushed)
- **Gate:** `scripts/gate-port-p20-mtgap.sh` -> **PASS** (10/10 mutations, CLI/HTTP/restart smoke)

## Original observation (black box)

- Razviar/mtgap releases are Windows `.exe`/`.nupkg` and macOS `.zip` only. The product's official Linux packaged release is **mtgatool-desktop v7.2.4** (`mtgatool-desktop-linux-installer.tar.gz` -> `mtgatool-desktop-7.2.4.AppImage`, 174 MB). Ran it headless under **Xvfb :98** (1280x900) with `APPIMAGE_EXTRACT_AND_RUN=1 --no-sandbox --disable-gpu`, window `MTG Arena Tool` 1000x700, driven via `xdotool` + `import` (X11 `computer_use` unavailable).
- Also observed the public web app `https://app.mtgatool.com/auth -> /home` at 1280x900 and 390x844 (headless Chromium session `swarm-p20`).
- Walked: release-notes modal, login + Continue offline, Home, MY DECKS, HISTORY, TIMELINE, DRAFTS, EXPLORE, COLLECTION, Settings (My Account, Logs + file picker with synthetic Player.log -> File found/Reading), web auth/home.
- No upstream source/CSS/fonts/art/fixtures were read or copied. No sign-in/payment.
- **Limitation:** original log reader showed 0 reads and did not ingest the appended synthetic log (collection stayed 1/1/1970), so populated original collection/deck/history states were not observed. Desktop app is not responsive; mobile parity compared with the official web app.

## Observed original look/feel

- Near-black background, `#202021` panels (radius 2px, 20–24px padding), `#cccccc` text, `#aabedf` accent buttons, `#b7c89e` italic-serif headings, uppercase serif nav tabs, bottom-left toasts, gear-opened Settings modal with left sidebar.
- Tabs: HOME, MY DECKS, HISTORY, TIMELINE, DRAFTS, EXPLORE, COLLECTION; tables with uppercase column headers; stat tiles in HOME Performance panel.

## Local gaps + fixes

| ID | Severity | Gap | Fix |
|----|----------|-----|-----|
| G1 | P1 visual | Default white browser page vs original dark themed shell | Clean-room dark tokens (`#202021`, `#aabedf`, `#b7c89e`, `#cccccc`), gradient background, serif italic headings, uppercase nav, toasts |
| G2 | P1 functional/UX | Flat debug page with raw JSON links; deckbuild raw JSON only; no deck detail/collection view | Tabbed HOME / MY DECKS / HISTORY / COLLECTION + gear Settings (Logs/Data/About); deck detail main/side tables; rendered deckbuild plan; collection summary + search; history Performance tiles; provenance mini-rows |
| G3 | P2 visual/a11y | 48px mobile overflow on decks after first pass; no empty states/toasts; no skip link | `.table-wrap` for all dynamic tables, `.plan-grid > * { min-width: 0 }`, 760px media query, skip link, toast success/error, empty-state rows |
| G4 | P2 a11y | No regression coverage / a11y verification for new shell | Unit-test embed assertions; a11y.js run; per-view DOM audit; contrast verified ≥5.46:1 |
| G5 | P2 visual | Original fonts (Lato/Beleren), card art, illustrated background, leaderboard | Approximated with system sans + Georgia italic + CSS gradients; no copied assets or invented data (intentional remaining) |
| G6 | P3 | Original populated states unobserved (reader 0 reads) | Recorded limitation; local populated behaviour covered by gate tests (blocked observation only) |
| G7 | P3 | Timeline/Drafts/Explore/login/overlay not in port | Out-of-scope per parity rows P20-05/08/10–16; noted in Settings > About |

## Gates (exact results)

- `bash scripts/gate-port-p20-mtgap.sh` -> `parity rows: 17; pass=8 blocked=0 out=9`; `test result: ok. 10 passed; 0 failed`; CLI smoke PASS; HTTP smoke PASS; HTTP restart persistence PASS; mutation battery 10/10 killed; **P20 gate: PASS**.
- `bash scripts/mutate-p20-mtgap.sh` -> `mutation battery: 10/10 killed` (restored sha256 `1b05b4e9ec60e8b92ff7dae63c07630a2e5aff8eb1aa2fcd961cef8431603e3c`).
- `visual-audit/a11y.js` -> `PASS port-p20-mtgap issues=0`; `AUDITED 1 passed=1 failed=0`.
- `visual-audit/audit.js` -> `PASS port-p20-mtgap`; `AUDITED 1 passed=1 failed=0`.
- `bash scripts/check-parity.sh` -> `parity ok: 46 files, 820 rows, pass=682 blocked=2 out-of-scope=136`.

## Mobile / interaction checks

- 390x844 overflow: home 0, decks 0, history 0, collection 0, settings 0.
- Collection search `bolt` -> `1 of 1 matching cards shown`, row Lightning Bolt / common / M10 / owned 2.
- Deckbuild Bolt Burn -> Coverage 86.8%, Owned 33/38, basics 2, missing 3 rows, wildcard mythic shortfall 1, suggestion Seasoned Pyromancer.
- Bad-log import -> visible error status + bottom-left error toast; data unchanged.
- Per-view DOM audit: single visible `h1`, 0 unlabeled controls, 0 duplicate ids, `main` landmark, no overflow.

## Files changed

- `crates/port-p20-mtgap/assets/index.html`
- `crates/port-p20-mtgap/assets/style.css`
- `crates/port-p20-mtgap/assets/app.js`
- `crates/port-p20-mtgap/src/tests.rs`
- `docs/visual-pass/parity-close-2026-12-23/P20-*.png`, `P20-a11y-final.json`, `P20-audit-metrics.json`
- Key paired screenshots copied to workspace `shots/` (20 files).
- Parity CSV: unchanged (17 rows).
