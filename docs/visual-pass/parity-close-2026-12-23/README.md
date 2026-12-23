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

## P40 — mtg_card_detector (agent 22)

Port: `port-p40-mtg-card-detector` (branch `parity/p40-mtg-card-detector`). Original
`github.com/hj3yoo/mtg_card_detector` is a Python CLI (no web UI); observed strictly as a
black box via the rendered GitHub README/figure/YouTube demo and by running the downloaded
CLI unmodified through a thin runtime-shim launcher (`python3 opencv_dnn.py -i <scene> -o
<dir> -hs 16`; outputs `.avi` mapped to `.png` in the shim because headless OpenCV cannot
display `-dsp`). No upstream source was inspected/grepped and no upstream card data, art,
weights or fonts were copied. X11 `computer_use` was unavailable; browser_exec headless
Chromium session `swarm-p40` was used at desktop 1280x900 and mobile 390x844.

### Original evidence

- `P40-before-orig-readme-{desktop,mobile}.png` — rendered README (classical-CV perceptual
  hashing, CLI usage, limitations: obscured cards, glare/lighting, skewed cards).
- `P40-before-orig-demo-detection.png` — reference detection figure: axis-aligned boxes with
  "card" labels, no confidence scores.
- `P40-before-orig-demo-video.png` — YouTube demo page (skeleton only in headless capture).
- `P40-before-orig-cli-scene-one.png`, `P40-before-orig-cli-scene-two.png` — actual original
  CLI output on the local clean-room fixture scenes: gray background, bright-green boxes
  (rgb 0,255,0) with green name bands and white labels. The original labels real card names
  ("Skred"; "Skred" + "Restore the Peace") because its private corpus is not copied; the
  local port labels its own synthetic index ("Fixture Card A/B"), which is honest but a
  corpus identity difference (see P40-10 out-of-scope).

### Local before/after pairs

Captured in headless Chromium at 1280x900 and 390x844.

| Surface | Before | After |
|---|---|---|
| Home + index + limitations | `P40-before-local-home-{desktop,mobile}.png` | `P40-after-local-home-{desktop,mobile}.png` |
| Identify result (scene_two) | — (no preview/overlay/samples) | `P40-after-local-identify-{desktop,mobile}.png` |
| Detect boxes (scene_two) | — | `P40-after-local-detect-desktop.png` |

### Gaps closed

- **P40-G1 (high, functional/visual identity)**: UI had no way to see the upstream-style
  annotated output (green box + white name label) and no sample imagery; it was a bare
  file input + table. Added pure-Rust annotated PNG renderer (`src/annotate.rs`, 5x7 bitmap
  font, 3px green boxes, green label bands), CLI `identify/detect --out`, HTTP
  `POST /api/annotate?mode=identify|detect`, and `GET /api/fixtures` + safe
  `/api/fixtures/{*path}` embedded scene/card serving.
- **P40-G2 (medium, functional UI)**: Added embedded sample-scene buttons, instant SVG
  green-box/name overlay on the uploaded preview, per-detection result cards with card
  thumbnails, combined dHash/aHash/colour distances, confidence meter, status chips,
  filterable index with thumbnails, Download annotated PNG (client canvas), Clear result,
  and raw JSON disclosure.
- **P40-G3 (medium, visual polish)**: Replaced bare vertical page with a clean-room
  black/green card-detector visual system (dark green header + hero, cream panels, card
  artwork CSS, responsive single-column mobile layout, skip link, visible focus outlines,
  `aria-live` results, scoped table headers/caption, labelled controls). Fixed a mobile
  test-mode whitespace bug and a 4.44:1 label contrast issue (now 5.88:1).
- **P40-G4 (test/gate)**: Added `p40_annotate_draws_green_boxes_and_labels` unit test
  (green pixel counts, box corners, label text pixels, untouched outside pixels, zero-box
  non-card, error semantics, fixture catalog/lookup) and gate smoke assertions for CLI
  `--out`, `/api/annotate` (PNG dims/bytes), `/api/fixtures` (6 scenes/5 cards, exact bytes,
  404 refusals), UI/JS/CSS feature needles. Parity CSV rows P40-01/P40-08 updated; still
  exactly 10 rows.

### Checks against fixed local UI

- Functional browser walk (`swarm-p40`): sample `scene_one` -> matched 1 / label Fixture
  Card A; sample `scene_two` identify -> status "Matched 2 card(s) from the local index.",
  2 SVG boxes/labels, 2 result cards, distance 0; mode detect -> 2 generic boxes; mobile
  no horizontal overflow (scrollWidth 390 = clientWidth 390), desktop 1265 = 1265.
- `scripts/visual-audit/a11y.js`: before `PASS issues=0`; after `PASS issues=0`
  (`a11y-p40-before/latest.json`, `a11y-p40/latest.json`).
- `scripts/visual-audit/audit.js`: before PASS (`audit-p40-before`), after PASS
  (`audit-p40`), no overflow/bad elements at both viewports.
- Gate: `bash scripts/gate-port-p40-mtg-card-detector.sh` -> `P40 gate: PASS`, mutation
  battery `6/6 killed`.
- `bash scripts/check-parity.sh` -> `parity ok: 46 files, 820 rows, pass=682 blocked=2
  out-of-scope=136`.

### Blocked / out-of-scope

- Exact upstream model/corpus parity remains out-of-scope (P40-10): no upstream weights,
  `card_pool.pck`, or test corpus is present/licensed; real card names ("Skred", "Restore
  the Peace") observed from the original CLI cannot be reproduced without copying data.
- Original Python/OpenCV CLI video/webcam (`-dsp`) and `.avi` output were not runnable in
  headless mode; observed via output image path only with the shim above.
