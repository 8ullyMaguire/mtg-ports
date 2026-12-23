# P25 — mtg-ryansaxe parity-close visual pass

Port: `port-p25-mtg-ryansaxe` (branch `parity/p25-mtg-ryansaxe`, worktree
`mtg-ports-parity-wt/p25-mtg-ryansaxe`).

## Original observation (strict black box)

- Upstream repo page: <https://github.com/RyanSaxe/mtg> — rendered README and
  folder READMEs (`mtg/ml`, `mtg/obj`, `mtg/scripts`) observed in headless
  Chromium (session `swarm-p25`) at 1280x900 and 390x844.
- The rendered README states: **no releases published**, **no pretrained Draft
  AI or DeckBuilder AI weights**, Python 100%, and that the live Arena
  application UI lives in a separate repository
  (`RyanSaxe/MTGA_Draft_17Lands`) and is a **TODO** in this repo. The separate
  UI repo README was also read as rendered documentation; it is a Windows/Mac
  desktop overlay driven by Arena detailed logs and 17Lands data.
- No hosted web surface or packaged release exists for this repo, so no
  interactive original UI could be launched; no upstream source, weights or
  data were cloned, installed, read or copied. X11 `computer_use` was
  unavailable, so all observation used headless Chromium.
- Documentation-only original screenshots:
  `P25-before-orig-readme-{desktop,mobile}.png` and
  `P25-after-orig-readme-{desktop,mobile}.png`.

## Local surfaces (before / after)

Captured in headless Chromium at 1280x900 and 390x844; before = original
single-page JSON-dump console, after = rebuilt tabbed port console exposing
every CLI/HTTP workflow with readable renderers.

| Surface | Before | After |
|---|---|---|
| Draft / home | `P25-before-local-home-{desktop,mobile}.png`, `P25-before-local-recommend-desktop.png` | `P25-after-local-draft-{desktop,mobile}.png` |
| Draft simulation | — | `P25-after-local-sim-desktop.png` |
| Deckbuilder | — | `P25-after-local-deck-{desktop,mobile}.png` |
| Explore | — | `P25-after-local-explore-{desktop,mobile}.png` |
| Charts | `P25-before-local-charts-desktop.png` | `P25-after-local-charts-{desktop,mobile}.png` |
| Data (import / export / features) | — | `P25-after-local-data-{desktop,mobile}.png`, `P25-after-local-import-desktop.png`, `P25-after-local-import-refusal-desktop.png`, `P25-after-local-features-mobile.png` |
| Models & status | — | `P25-after-local-tools-eval-desktop.png`, `P25-after-local-tools-status-desktop.png`, `P25-after-local-tools-mobile.png`, `P25-after-local-status-mobile.png` |

## What changed

- `crates/port-p25-mtg-ryansaxe/assets/index.html`: tabbed console (Draft,
  Deckbuilder, Explore, Data, Models & status) with skip link, single h1,
  descriptive labels/help text, pre-filled examples, distinct result cards,
  empty states, export download, feature summary, and provenance panels.
- `crates/port-p25-mtg-ryansaxe/assets/app.js`: readable result renderers for
  recommendations, simulations, deck lists, exploration, imports/exports,
  feature matrix, eval/training/preprocess/models and provenance; loading and
  error states; deck copy button; deck source selector (pool / d1 / d2);
  keyboard-operable ARIA tabs; all fetches stay relative and offline.
- `crates/port-p25-mtg-ryansaxe/assets/style.css`: cohesive light/dark palette,
  responsive two-column form/result split collapsing at 820px, touch targets
  and focus-visible outlines, horizontally scrollable data tables, chart frame,
  highlighted recommended row.
- `crates/port-p25-mtg-ryansaxe/src/tests.rs`: new unit test asserting every
  workflow control/endpoint is embedded, UI stays offline, single h1 and
  responsive/dark styles exist.
- `scripts/gate-port-p25-mtg-ryansaxe.sh`: HTTP UI smoke now asserts all new
  workflow markers, wired endpoints/renderers and dark/responsive CSS.
- Parity CSV unchanged (12 rows); original repo renders no web UI, so no new
  rows were invented.

## Checks run against the fixed local UI

- `scripts/visual-audit/a11y.js`: `PASS port-p25-mtg-ryansaxe issues=0`
  (`a11y-p25/latest.json`).
- `scripts/visual-audit/audit.js`: desktop 1280x900 and mobile 390x844 with no
  horizontal overflow (`audit-p25/metrics.json`).
- All-tab audit (`a11y-p25/all-surfaces.json`): every tab plus populated result
  states in light and dark mode, keyboard ArrowRight/End tab navigation; 0
  issues, 0 console/page errors.
- Gate: `scripts/gate-port-p25-mtg-ryansaxe.sh` PASS (21 unit tests, CLI smoke,
  HTTP smoke, 8/8 mutations killed). Logs in `p25-gates/`.
