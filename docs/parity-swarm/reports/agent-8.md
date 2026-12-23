# Agent 8 — P37 Mana (`port-p37-mana-suite`)

- **Branch / commit:** `parity/p37-mana-suite` @ `b24fb1fc3128d13fdcce75d1cbd03ee1ff825e40`
- **Worktree:** `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p37-mana-suite`
- **Status:** done (not merged/pushed)

## Original observation (black box)

- Live site: `https://andrewgioia.github.io/mana/` → redirects to `https://mana.andrewgioia.com/`.
- Walked `index.html`, `icons.html`, `attributes.html`, `cheatsheet.html` at 1280x900 and 390x844 in headless Chromium (`browser_exec`, session `swarm-p37`). X11 desktop `computer_use` is unavailable in this environment (noted as tooling constraint).
- Observed rendered UI only: sage top bar `rgb(182,193,176)`, sage hero `rgb(211,216,193)`, white body `#333` 15px sans, serif hero heading `#444`, 1012px content column, teal nav links `rgb(0,113,133)`, teal action `rgb(0,142,174)`, flat 4-column icon listing with 14 category headings (465 rendered entries), attribute examples, and a class/Unicode cheatsheet.
- DOM inventory: 470 classes rendered on the icons page; probing all 560 local fixture classes on the live page showed 0 missing glyph classes. The live page also renders 33 colour-indicator/duo background helpers (`ci`, `ci-w`…`ci-wubr`, `duo`, `duo-color`) not present in the local catalog.
- No upstream source, CSS, fonts or SVG artwork was read, inspected or copied; no upstream fixtures added.

## Gaps found and fixes

| ID | Sev | Type | Evidence | Fix | Status |
|----|-----|------|----------|-----|--------|
| P37-G1 | P0 | functional/visual | Only style.css loaded; preview/cost `<i class="ms …">` had `::before content: none`, box 0×0; injecting mana.css gave tofu boxes (no upstream font shipped) | Link parity CSS and install generated SVG-glyph override (`installGlyphCss`) painting all 560+50 classes with local `/svg/…` glyphs | fixed |
| P37-G2 | P1 | look-and-feel | Dark brown header/red accent vs original sage + serif + teal docs design | Clean-room themed: sage top bar/hero, serif headings, teal links/actions, 1012px column, flat 4-col grid | fixed |
| P37-G3 | P1 | functional/UX | Catalog capped at 96/560, flat list, no category filter, div cards not focusable | limit 1000, 15 category groups with headings/counts, source/category/search filters, accessible button cards, mtg-font inline preview | fixed |
| P37-G4 | P1 | functional/L&F | Missing original Mana Icons / Attributes / Cheatsheet surfaces | Added hash-routed views (#icons, #attributes 9 examples, #cheatsheet 560 rows), Home Using Mana + License sections, nav matching original; route count stays 22 | fixed |
| P37-G5 | P2 | a11y | No skip link/authored focus, div cards, no table semantics | Skip link, 3px solid focus-visible, explicit labels, button cards, `aria-current`, `aria-live`, table caption + `scope=col` | fixed |
| P37-G6 | P2 | responsive | Mobile icons overflow `sw=519/cw=390`; long cards 468px tall | `min-width:0`, `overflow-wrap:anywhere`, allow class code to wrap → `390/390` on all views | fixed |
| P37-G7 | P2 | functional | Live icons page renders 36 Color Indicators incl. `ci-w`…`ci-wubr`, `duo`, `duo-color`; local has only `ci-1`…`ci-5` | Not fixed: non-glyph background helpers need fixture/gate contract extension beyond this pass | **open** |
| P37-G8 | P3 | functional/UX | Invalid `{FOO}` cost showed bare JSON / silent failure | Inline HTTP/network error handling + aria-live status (`Cost not rendered (HTTP 400)`, `Invalid mana cost`) | fixed |
| P37-G9 | P3 | code quality | Dead `sectlon` selector typo in style.css | Removed in theme rewrite | fixed |
| P37-G10 | P3 | scope | Original Download/GitHub links + Beleren/tree art | Intentional offline clean-room substitution: `/api/export`, local links, original SVG tree mark | accepted |

## What changed (files)

- `crates/port-p37-mana-suite/assets/index.html` — sage docs chrome, four views, skip link, attributes examples, cheatsheet table, footer endpoints.
- `crates/port-p37-mana-suite/assets/style.css` — clean-room theme matching rendered original palette/typography/grid; responsive + focus styles.
- `crates/port-p37-mana-suite/assets/app.js` — SVG glyph override, category-grouped full catalog, filters, mtg-font preview, cheatsheet renderer, hash router, error/status handling.
- `crates/port-p37-mana-suite/src/tests.rs` — new `ui_assets_expose_documented_surfaces_and_clean_room_glyph_rendering` (10 tests total).
- `scripts/gate-port-p37-mana-suite.sh` — UI surface smoke assertions.
- `parity/P37-mana-suite.csv` — P37C-07 / P37C-08 evidence updated; still 25 rows.
- `docs/visual-pass/parity-close-2026-12-23/P37-*.png` — 25 before/after paired screenshots (also copied to workspace `shots/`).

## Re-drive evidence

- Home desktop/mobile: preview glyph paints (`content:""` + `background-image: url(.../svg/mana/w.svg)`, 16×18 at 1x; 36×36 with cost+shadow+2x); cost preview shows W/U cost circles with glyphs; invalid `{FOO}` reports HTTP 400 inline and valid restore clears it.
- Icons desktop/mobile: 560 cards in 15 groups; source switch `mtg-font` → 50 symbols, clicking renders inline `mi-w` preview; category filter `Card Symbols` → 18/1 group; search `amass` → 3 across 2 groups; clicking White (w) switches to `#home` and loads `ms-w`.
- Attributes: 9 examples, 24 glyph instances, loyalty `+3/-2/5`, saga `II/IV`, defence `1/3/5` all paint via SVG override + `::after`.
- Cheatsheet: 560 rows (glyph, name, `ms-*` class, `&#x…;`), caption + scoped headers.
- Overflow: 390/390 on home, icons, attributes, cheatsheet; desktop 1265/1265.

## Gates (exact results)

- `CARGO_TARGET_DIR=$PWD/target bash scripts/gate-port-p37-mana-suite.sh` → **P37 gate: PASS** (exit 0)
  - parity rows: 25; pass=18 blocked=0 out=7; fixture `symbols.json` sha256 `befd3f89…` matches pinned hash
  - unit tests: 10 passed; release build ok
  - CLI smoke PASS / CLI negative checks PASS
  - UI surface smoke PASS (mana/mtg-font CSS links, SVG glyph override, 4 views, full catalog, attributes, cheatsheet)
  - HTTP smoke PASS (health, catalog, metadata, CSS, SVG, render, cost, UI/assets, errors, import/export, provenance); perms PASS; restart persistence PASS
  - mutation battery: **7/7 killed**; restored lib.rs sha256 `7a664842d7b7b624b64a4a628e23533e563654ce8e0159bcaa21e781be33cba0`
- `bash scripts/check-parity.sh` → `parity ok: 46 files, 814 rows, pass=676 blocked=2 out-of-scope=136`
- `node scripts/visual-audit/a11y.js` → `PASS port-p37-mana-suite issues=0` / `AUDITED 1 passed=1 failed=0` (6 headings, 592 focusables, 3px solid outlines)
- `node scripts/visual-audit/audit.js` → `PASS port-p37-mana-suite` / `AUDITED 1 passed=1 failed=0`; desktop `sw=1280/cw=1280`, mobile `sw=390/cw=390`, 4 stylesheets, no bad resources

## Remaining / open

- **P37-G7 (open, P2):** 33 colour-indicator/duo background-bar helper classes rendered by the live original are absent from the port’s 560-class glyph fixture. Fixing requires adding non-glyph helper semantics to the pinned fixture/gate/parity contract; left documented rather than weakening the pinned inventory.
- Accepted differences: no upstream font binaries/Beleren artwork (clean-room constraint), no external GitHub/Download links in the offline single binary.

## Scores

- Visual: 8/10 — close match to original sage/serif/teal docs design; geometric SVG glyphs differ from WotC font art by design; mobile grid 2 cols vs original 3.
- Functional: 8/10 — core preview/cost, full catalog, filters, attributes & cheatsheet work; colour-indicator helpers open.
- A11y: 10/10 — automated gate clean + per-view DOM checks clean, no mobile overflow.
