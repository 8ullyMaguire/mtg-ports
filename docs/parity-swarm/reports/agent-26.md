# Agent 26 — P41 MTG Card Reader parity close

- **Port:** P41 / `port-p41-mtg-card-reader`
- **Worktree:** `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p41-mtg-card-reader`
- **Branch / commit:** `parity/p41-mtg-card-reader` @ `141a1d618e674ef0c487b79a9e9c5e5e5ef18ab7` (not merged/pushed)
- **Original observed:** black-box Wayback rendered snapshot `https://web.archive.org/web/20220225070056/https://www.mtg-cr.tk/` (live `mtg-cr.tk` dead: `Could not resolve host`; Wayback did not archive upstream static CSS/JS; CDN Skeleton/Choices/FileSaver loaded). Snapshot served locally at `http://127.0.0.1:18142/`; no upstream source/checkout read or copied.

## What changed
- **Look/feel:** clean-room restyle to observed original white/card-light Skeleton look: white background, 15px Helvetica/sans, 2.2rem/300 headings, 960-1000px container, light header with uppercase accent nav, open three-column layout, uppercase 11px/600 letter-spaced buttons, AA teal `#0d7496` primary (5.31:1 white contrast vs original 2.06:1 cyan), accent links, hidden empty `pre`.
- **Info dialog:** accessible native `<dialog>` with Instructions + Tools sections, footer Info/Upstream links, close-x/Close, Escape/backdrop dismissal (original archived page renders this modal surface).
- **Test Notification:** button + dismissible `role=status` banner.
- **Copy parity:** `Please Select a Set`, `Save to File 💾`, `Clear All 💣`; camera status moved under video; `No camera detected` fallback.
- **Responsive:** `.table-wrap` around result/history/collection tables; history mobile page overflow fixed from `sw=731/cw=390` to `sw=390/cw=390`; crop fields on 2-col grid.
- **Functional bug:** refused identify now resets preview to `cardback.svg` and disables add buttons.
- **A11y:** focus-visible outlines, `h3` modal subheads (no heading skip), verified a11y pass; added unit test + gate assertions.
- **Parity CSV:** evidence updated for P41b-08 only; 17 rows preserved.

## Gate evidence (exact)
```
bash scripts/gate-port-p41-mtg-card-reader.sh
parity rows: 17; pass=14 blocked=0 out=3
running 8 tests ... test result: ok. 8 passed
running 2 tests ... test result: ok. 2 passed
smoke: 212 checks passed; CLI + HTTP + UI + restart OK
KILLED: descriptor ratio-test match acceptance forced false
KILLED: decklist line swaps quantity and card name
KILLED: set:collector_number card selector parsing disabled
KILLED: recognition confidence forced to zero
mutation kills: 4/4
PASS
EXIT:0
```
```
bash scripts/check-parity.sh
parity ok: 46 files, 833 rows, pass=695 blocked=2 out-of-scope=136
EXIT:0
```
```
node scripts/visual-audit/a11y.js
PASS port-p41-mtg-card-reader issues=0
AUDITED 1 passed=1 failed=0
EXIT:0
node scripts/visual-audit/audit.js
PASS port-p41-mtg-card-reader
AUDITED 1 passed=1 failed=0
AUDIT_EXIT:0
```
Custom DOM checks across `/`, `/history`, `/collection`, `/scan/1`, `/scan/2` at 1280x900 and 390x844: one h1, no duplicate ids, no unlabeled inputs, no missing image alts, no empty links, page scrollWidth == clientWidth on all pages.

## Screenshots
Paired before/after (local + archived original) saved under worktree `docs/visual-pass/parity-close-2026-12-23/` as `P41-*.png` and copied to workspace `shots/P41-*.png`. Key files:
- `P41-before-local-index-{desktop,mobile}.png` / `P41-after-local-index-{desktop,mobile}.png`
- `P41-before-orig-index-{desktop,mobile}.png` / `P41-after-orig-index-{desktop,mobile}.png`
- `P41-before-orig-app-desktop.png` / `P41-after-orig-app-desktop.png`
- `P41-after-local-info-modal-{desktop,mobile}.png`, `P41-after-local-notification-desktop.png`
- history/collection/scan/refused before/after desktop+mobile

## Blocked / caveats
- Live original `mtg-cr.tk` dead; Wayback only HTML capture, no upstream `static/main.css`, `modal.css`, `notif.css`, `static/*.js` (Wayback 404), so exact original static-file pixels/animations were unobservable. Skeleton CDN styling and rendered content/controls were observed.
- P41a desktop PyQt original not runnable (no packaged release; source inspection forbidden); no webcam/V4L2 device. Existing blocked rows P41a-01/03/09 unchanged.
- No files invented/copied from upstream; clean-room fixtures and assets only.
