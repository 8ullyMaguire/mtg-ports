# Agent 21 — P25 RyanSaxe mtg parity-close

- **Port:** P25 `port-p25-mtg-ryansaxe` · **Branch:** `parity/p25-mtg-ryansaxe` · **Commit:** `31e5f629d3c73a849b58978e985444577bfd96fb`
- **Worktree:** `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p25-mtg-ryansaxe`

## Original observation (black box)

- Opened `https://github.com/RyanSaxe/mtg` in headless Chromium (`swarm-p25`) at 1280x900 and 390x844, plus rendered READMEs in `mtg/ml`, `mtg/obj`, `mtg/scripts`, and the linked UI repo `RyanSaxe/MTGA_Draft_17Lands`.
- Rendered docs state: **no releases published**, **no pretrained Draft/DeckBuilder weights**, Python 100%, and the live Arena UI is a separate TODO repo (Windows/Mac Arena overlay). No clone/install/source read or grep performed. X11 `computer_use` unavailable; headless Chromium used.
- Therefore the original offers **no runnable web UI** to pixel-compare; local port UI is a clean-room console for the documented CLI/library behaviors. Before/after original README screenshots captured as evidence. Live Arena UI remains deliberately out of scope (P25-05).

## Gaps found and fixed

| ID | Sev | Gap | Fix |
|---|---|---|---|
| P25-G1 | P1 | Single-page raw JSON console, unequal cards, ambiguous anchors, unlabeled output boxes | Rebuilt as tabbed console with brand header, distinct result cards, readable renderers, empty/loading/error states |
| P25-G2 | P1 | UI wired only 5 of 23 routes; import/export/features/eval/train/preprocess/models/sources/provenance unreachable | Added Data and Models & status tabs wiring all endpoints; unit test + gate assert endpoints/renderers |
| P25-G3 | P2 | No live status/error states, no copy, no prefills, 0-based pick unexplained | `role=status` results, aria-describedby help, prefills, busy/disabled states, error alerts, deck copy, skip link, single h1, focus outlines |
| P25-G4 | P2 | Deckbuilder lacked embedded-draft build; simulation lacked packs/picks-per-pack inputs | Pool source selector (pool/d1/d2) with disabled toggle; verified d1 build 40 cards (23 spells/17 basics); added packs/picks inputs |
| P25-G5 | P2 | Mobile nav wrapping/raw links, minmax(320px) grid, no touch sizing | Responsive tabs with 44px touch targets, split collapses at 820px, scrollable tables, no overflow on all tabs at 390x844 |
| P25-G6 | P3 | Chart white box in dark mode, light palette tuning | Light/dark tokens incl. recommended-row highlight; explicit white chart frame; dark-mode contrast audit 0 issues |
| P25-G7 | P3 | Interactive original unavailable | Documented docs-only observation honestly; no invented original parity |

Parity CSV unchanged (12 rows: 10 pass, 2 out-of-scope); no new original-rendered web surfaces exist to add.

## Verification

- **Gate:** `bash scripts/gate-port-p25-mtg-ryansaxe.sh` → **PASS** (parity rows 12; 21 unit tests; release build; CLI smoke; HTTP UI/assets/data/POST/import/restart smoke; mutation 8/8 killed). Log: `docs/visual-pass/parity-close-2026-12-23/p25-gates/gate.log`.
- **Mutation:** `bash scripts/mutate-p25-mtg-ryansaxe.sh` → `mutation battery: 8/8 killed`.
- **A11y:** `a11y.js` → `PASS port-p25-mtg-ryansaxe issues=0`; all-tab light/dark/populated-state audit → `ok=true, totalIssueGroups=0, pageErrors=[]`; keyboard ArrowRight/End selects tab-deck/tab-tools and shows matching panel (`a11y-p25/all-surfaces.json`).
- **Visual audit:** `audit.js` → PASS; desktop `sw=1280 cw=1280 bad=[]`, mobile `sw=390 cw=390 bad=[]` (`audit-p25/metrics.json`).
- **Parity guard:** `check-parity.sh` → `parity ok: 46 files, 820 rows, pass=682 blocked=2 out-of-scope=136`.

## Files changed (committed)

- `crates/port-p25-mtg-ryansaxe/assets/index.html`, `assets/app.js`, `assets/style.css`
- `crates/port-p25-mtg-ryansaxe/src/tests.rs` (embedded UI workflow/offline/a11y marker test)
- `scripts/gate-port-p25-mtg-ryansaxe.sh` (expanded UI marker/endpoint/renderer/CSS assertions)
- `docs/visual-pass/parity-close-2026-12-23/P25-README.md`, `P25-*.png`, `a11y-p25/`, `audit-p25/`, `p25-gates/`

## Screenshots

Paired before/after local and original README shots are in the worktree `docs/visual-pass/parity-close-2026-12-23/` and copied to workspace `shots/` (P25-before/after-local-*, P25-before/after-orig-readme-*). Key pairs: home→draft/tabbed console, raw JSON→readable deck/explore/tables, charts before/after, new Data and Models & status surfaces.

## Blocked / notes

- No interactive original to launch (no releases/hosted UI/weights; separate Arena overlay repo). Recorded as blocked original observation, not fabricated parity.
- Pre-existing docs summarize P25-11 as blocked while the actual parity CSV marks it out-of-scope; gate and `check-parity.sh` pass on actual CSV (10 pass, 2 out-of-scope).
- All local servers stopped; no merge/push performed.
