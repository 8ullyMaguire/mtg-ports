# Agent 39 — P28 MTG Recommender (`port-p28-mtgrecommender`)

- **Port:** P28 · **Crate:** `port-p28-mtgrecommender`
- **Worktree:** `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p28-mtgrecommender`
- **Branch:** `parity/p28-mtgrecommender`
- **Commit:** `7bac52a2f8c1c0eb2e8539866c963ac91b35f30b` (not merged/pushed)
- **Original observation:** black-box only — GitHub repo page `https://github.com/StrikingLoo/MtGRecommender` and author writeup `https://strikingloo.github.io/k-means-clustering-magic-the-gathering`; headless Chromium `browser_exec` session `swarm-p28` at 1280x900 + 390x844 (desktop computer_use/X11 unavailable).

## Outcome

Closed six look/feel and functional gaps on the local workbench with clean-room edits only. Gate, 13/13 mutation battery, a11y, visual audit, and parity-format check all pass. Upstream ships no app UI or CLI (notebook + deck files only), so original observation is documentary; this is recorded as `blocked`/`escalation` rather than fabricated app comparison.

## Gaps fixed

| Id | Severity | Type | Before → After (observed) | Files |
|---|---|---|---|---|
| P28-PC-G1 | P1 | visual/UX | Raw JSON dumps first (card output 5521 chars, clusters 15422px scroll, max-height 30rem) → rendered ranked cards/decks/similar/versatile/cluster/eval/model/corpus tables; 5 card entries, 5 deck entries, 5 similar, 10 versatile, 8 cluster blocks, 3 eval tables; raw JSON in 7 collapsed `<details>` disclosures | `assets/{index.html,app.js,style.css}`, `src/tests.rs`, `scripts/gate-port-p28-mtgrecommender.sh` |
| P28-PC-G2 | P1 | functional/UX | Error left prior result visible (`out_len 5521`) → error clears structured result and raw output (`result_html_len 0`, raw 0) and announces via `role="alert"` | `assets/app.js`, `src/tests.rs` |
| P28-PC-G3 | P2 | UX | Commander silently overrode decklist → help text, label "(overrides the decklist above)" and distinct placeholder make precedence explicit; test asserts it | `assets/index.html`, `assets/app.js` |
| P28-PC-G4 | P2 | functional | `/about` rendered identical workbench (`hasAboutText False`) → in-page About section + `/about` deep link with scroll, aria-current move, provenance/defaults/a11y notes | `assets/index.html`, `assets/app.js`, `src/tests.rs` |
| P28-PC-G5 | P2 | a11y/UX | No aria-current; nav links 23px, no busy state, no focus outline → aria-current on Workbench/About; nav + buttons 38px, link 41px; keyboard focus outline `solid 3px rgb(29,79,145)`; `aria-busy` + "Working…" disabled state; 0 unlabeled controls, 0 dup ids, 0 heading skips; no overflow at 1265/390/320 | `assets/{index.html,app.js,style.css}`, `src/tests.rs` |
| P28-PC-G6 | P3 | visual | Green dev theme (`#f6f3ee`/`#173a2a`/`#2f6f4e`) → clean-room paper/red tokens observed from writeup: body `rgb(253,240,213)`, h1 `rgb(175,29,33)`, buttons `rgb(199,32,38)`, serif body, `#444` code blocks; no upstream CSS/markup/assets copied | `assets/style.css`, `assets/index.html` |

Caveats recorded honestly: demo sample deck stays pre-filled in both panels as a convenience; controls are 38px (improved from 23px but under 44px ideal); secondary buttons share the red accent. The original blog itself horizontally overflows at 390px (`sw=402` vs `cw=390`); the local port does not.

## Verification (all run after final edits)

- **Gate:** `PASS` — `scripts/gate-port-p28-mtgrecommender.sh`: 10/10 parity rows pass, fixture hashes unchanged, `12 passed; 0 failed`, release build, CLI smoke, HTTP UI assertions (index ids, no external URLs, renderer functions, palette tokens, download links, `/about`).
- **Mutation battery:** `PASS` — `scripts/mutate-p28-mtgrecommender.sh`: `13/13 killed` (7 engine + 6 asset/UI mutations); source and assets restored and hash-verified.
- **A11y:** `PASS port-p28-mtgrecommender issues=0` (`AUDITED 1 passed=1 failed=0`); post-interaction DOM probe passed (labels, ids, heading levels, overflow, keyboard focus outline).
- **Visual audit:** `PASS port-p28-mtgrecommender`; before/after vision review found clean layout, no clipping/overflow.
- **check-parity:** `parity ok: 46 files, 838 rows, pass=701 blocked=3 out-of-scope=134`.
- **Unit tests:** 12 passed (added `ui_assets_render_structured_results_and_about_section`).

## Evidence files

- Before: `docs/visual-pass/parity-close-2026-12-23/P28-before-{orig-repo,orig-docs,local-workbench,local-results}-*.png`
- After: `docs/visual-pass/parity-close-2026-12-23/P28-after-{orig-repo,orig-docs}-*.png`, `P28-after-local-workbench-{desktop,mobile}.png`, `P28-after-local-results-{desktop,mobile}.png`, `P28-after-local-card-results-desktop.png`, `P28-after-local-about-{desktop,mobile}.png`, `P28-after-local-import-desktop.png`
- Audit snapshots: `P28-a11y-{before,after}/`, `P28-audit-{before,after}/`
- Workspace copies: `.../parity-close-2026-12-23/shots/P28-*.png` (19 files)
- Parity updates: `parity/P28-mtgrecommender.csv` — 10 rows unchanged, evidence extended on P28-03..P28-10.

## Blocked / escalation

- Original P28 has no runnable app or CLI surface; executing its notebook would require reading/running upstream source (forbidden) and missing runtimes (pandas/sklearn/dask/jupyter). No original app screen can be compared.
- Desktop `computer_use`/X11 unavailable; headless Chromium only.
- Escalation: accept documentary/aesthetic parity for P28 or provide an approved packaged original; no blocker to merging the branch. Optional follow-up: 44px controls and secondary-action styling.
