# Agent 34 — P43 MTG Scanner parity close

- **Port:** P43 / `port-p43-mtg-scanner`
- **Worktree:** `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p43-mtg-scanner`
- **Branch / commit:** `parity/p43-mtg-scanner` @ `3575783aa1474633e634125a3de0a624d298747c` (not merged/pushed)
- **Original observed:** strictly black-box via live rendered GitHub README/docs `https://github.com/Sigmur/MTG_Scanner` and README machine photos (`imgs/V3/V3 1.jpg`, `V3 2.jpg`; physical LEGO/Raspberry Pi rig only, no software screen). Original is a hardware-bound Raspberry Pi/Arduino sorter with Python 3.4/OpenCV/pytesseract, no UI, no release (`Releases API -> []`, `Tags -> []`), so it could not run here; Wayback API 503. No upstream source/checkout was read, copied or committed.

## What changed
- **UI surface coverage:** embedded UI now exposes scanner angle config (`/api/config`), OCR regression (`/api/regression`), set catalog search (`/api/sets`), recent batches (`/api/batches`) and state export/import (`/api/export`, `/api/import`) — all 24 routes reachable from the UI.
- **Visual/UX:** replaced raw JSON `<pre>` dumps with structured summary cards, definition lists, status badges, workflow stage chips, captioned/scoped tables and collapsed `<details>` raw JSON; fresh desktop page 3319px -> 2970px, populated mobile 5364px -> 4476px.
- **A11y:** fixed dark-mode primary button contrast (white on `#8ab4ff` 2.09:1 -> white on `#2f5fb8` 6.09:1); table captions + `scope="col"`, skip link, placeholder color, 44px mobile touch targets, focus-visible outlines, live status regions.
- **Validation:** empty scan no longer submits empty OCR text and records a spurious unreadable scan; extra client validation for parse/batch/angle; API errors now show `body.detail` (fixes truncated `404 not_found:`).
- **Responsive:** tables inside `.table-wrap` with `overflow-x: auto`; mobile `sw=cw=390` (table scrolls 680px in 335px wrapper), desktop `sw=cw=1265`.
- **Tests/gate/parity:** new unit test `ui_assets_embed_accessible_surfaces` (13 tests total); gate smoke assertions extended; evidence updated for P43-07/15/17/19/20/23/24; still 25 rows.

## Gate evidence (exact)
```
CARGO_TARGET_DIR=$PWD/target bash scripts/gate-port-p43-mtg-scanner.sh
parity rows: 25; pass=23 blocked=0 out=2
fixture hashes: 12 entries printed
running 13 tests
test result: ok. 13 passed; 0 failed; 0 ignored
Finished `release` profile [optimized] target(s)
smoke walk: CLI + HTTP + UI + provenance PASSED
mutation battery:
mutation killed: FR language token no longer parsed
mutation killed: reserved lands bin disabled
mutation killed: glyph match confidence floored at one half
mutation killed: reserved filter index 2 accepted
mutation killed: filter index ceiling widened past 15
mutation killed: workflow stage sum no longer two seconds
mutation killed: image axis limit disabled
mutation battery: 7/7 killed; restored sha256 a1c4698212d95c6efd76c34c4b34c38af5ad0c9f241e712eff26721ce9be4461
PASS
EXIT:0
```
```
bash scripts/mutate-p43-mtg-scanner.sh
mutation battery: 7/7 killed; restored sha256 a1c4698212d95c6efd76c34c4b34c38af5ad0c9f241e712eff26721ce9be4461
EXIT:0
```
```
bash scripts/check-parity.sh
parity ok: 46 files, 836 rows, pass=697 blocked=3 out-of-scope=136
EXIT:0
```
```
node scripts/visual-audit/a11y.js
PASS port-p43-mtg-scanner issues=0
AUDITED 1 passed=1 failed=0
EXIT:0
node scripts/visual-audit/audit.js
PASS port-p43-mtg-scanner
AUDITED 1 passed=1 failed=0
EXIT:0
```
Custom DOM probes: one h1, no heading skips, no duplicate ids, all controls labelled, all tables captioned + scoped; dark mode primary button bg `rgb(47,95,184)` / white = 6.09:1; mobile overflow `docSw=390 docCw=390`, no non-wrapper overflowing elements; resources loaded same-origin only.

## Screenshots
Paired before/after under worktree `docs/visual-pass/parity-close-2026-12-23/` as `P43-*.png` (copied to workspace `shots/P43-*.png`):
- `P43-before-local-home-{desktop,mobile}.png`, `P43-before-local-bottom-mobile.png`, `P43-before-local-filters-desktop.png`, `P43-before-local-dark-mobile.png`
- `P43-after-local-home-desktop.png`, `P43-after-local-home-populated-desktop.png`, `P43-after-local-home-mobile.png`, `P43-after-local-{scan,filters,regression,sets,batches}-desktop.png`, `P43-after-local-scan-mobile.png`, `P43-after-local-history-mobile.png`, `P43-after-local-dark-{desktop,mobile}.png`
- `P43-before-orig-docs-{desktop,mobile}.png` / `P43-after-orig-docs-{desktop,mobile}.png` (rendered GitHub README; only public surface)
- `P43-a11y/{before-latest,latest}.json`, `P43-audit/metrics.json` + desktop/mobile screenshots; `docs/visual-pass/parity-close-2026-12-23/README.md` updated with P43 section.

## Blocked / caveats
- Original runtime blocked: hardware-only Raspberry Pi/Arduino servo/camera machine, no GitHub release, host Python 3.14 lacks cv2/pytesseract, source checkout forbidden; Wayback API 503. No software GUI exists to pixel-match.
- Existing out-of-scope parity rows P43-05/P43-09 unchanged (physical hardware/wiring).
- UI regression shows 5/6 after configuring bin 3 C/M20 because the M20 fixture then routes to bin 3 vs manifest `end_of_line`; matches existing unit test expectation.
- No files invented/copied from upstream; clean-room assets and fixtures only.
