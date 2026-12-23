# Agent 25 — P35 MTG Printable Labels parity close

- **Port / crate:** P35 `port-p35-mtg-printable-labels`
- **Worktree / branch:** `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p35-mtg-printable-labels` · `parity/p35-mtg-printable-labels`
- **Commit:** `2aaa09d4b5a21023e30a53040b7be9f362eaee75` (not merged/pushed)
- **Gate:** `bash scripts/gate-port-p35-mtg-printable-labels.sh` → **P35 gate: PASS** (11 tests, release build, CLI/HTTP/restart smoke, mutation 9/9)
- **check-parity:** `parity ok: 46 files, 834 rows, pass=696 blocked=2 out-of-scope=136`
- **a11y / visual:** `PASS port-p35-mtg-printable-labels issues=0` (`AUDITED 1 passed=1 failed=0`); audit PASS; overflow 0 at 1280×900 and 390×844.

## Original observed (black box only)

`https://github.com/mariofmachado/MTG-Printable-Labels` is a static GitHub repository (README + rendered image-only PDFs + PSD/design sources), **not a runnable app/site**. No upstream source, PSD, Keyrune glyph or font bytes were read or copied.

- Rendered repo page/README observed in headless Chromium (`swarm-p35-orig`) at 1280×900 and 390×844.
- Rendered public PDF artifacts downloaded as black-box outputs (sha256): `MTG-Set-Labels-2020.pdf` `b60eabe4…36ca6ab`, `--uncommon.pdf` `4aefc1b3…22921b`, `--rare.pdf` `ec39ef43…04ecb16`. Commands used: `curl -sL -o MTG-Set-Labels-2020.pdf https://github.com/mariofmachado/MTG-Printable-Labels/raw/master/MTG-Set-Labels-2020.pdf`; `pdfinfo` (Pages 4, 3301×2550 pt); `pdftoppm -r 120 -png -f 1 -l 1 …`; PIL sampling for ink colours.
- Observed rendered layout: 4 columns × 15 rows borderless labels, set name bold over `CODE • Month YYYY`, text block left with set symbol right of text, no cell boxes, short cut tick marks on row/column boundaries in margins; ink variants near-black `#111111`, slate `#707883`, brass `#a48f4c`.

## Gaps fixed (severity-ranked)

| ID | Sev | Type | Gap → fix | Status |
|---|---|---|---|---|
| P35-G1 | P1 | visual/print | Only boxed divider 2×5 and card 2×3 existed; original renders compact 4×15 borderless grid with cut ticks. Added `sheet` layout (4×15 = 60/page, Letter landscape, labels 178.92×29.376 pt at 25.2,25.2, text left, reserved slot right, 42 margin ticks; rows cap 16). | fixed |
| P35-G2 | P2 | visual/color | Variant accent palette `#2b2f36/#6b7280/#a8791a` differed from observed original ink `#111111/#707883/#a48f4c`. Palette aligned; sheet uses variant ink for text/ticks; clean-room goldens regenerated and tests/gate/mutation anchors updated. | fixed |
| P35-G3 | P2 | functional/ux | No UI save-to-history action, no artifact link/preview on saved sheet, stale download hrefs on form change. Added Generate sheet (POST `/api/generate`), `/sheets/{id}/download` (Content-Type/Disposition), dynamic download links, saved SVG preview, empty state, printing tips. Live browser flow created sheet #1 and downloaded/previewed it. | fixed |
| P35-G4 | P2 | visual/a11y | Unstyled dev shell, misaligned checkbox, no active nav/skip link/focus ring, free-text group, no table wrapper. Rebuilt clean-room UI: brand header/tagline, `aria-current`, skip link, grid form with cols/rows/label dims, live summary, preview card, table-wrap, group select + Preview links, footer offline note. a11y focus ring 1px auto → 2px solid, issues=0, overflow 0 mobile. | fixed |
| P35-G5 | P3 | print/detail | Sheet detail needed `CODE • Month YYYY` like original; PDF escaped non-ASCII to `?`, PNG lacked bullet. Added month-year parser, WinAnsi `\225` bullet in PDF, 5×7 PNG bullet glyph; tests assert `UMA • December 2018` / `(UMA \225 December 2018)`. | fixed |
| P35-G6 | P3 | scope/blocked | Keyrune glyph artwork and exact upstream template/art/fonts cannot be copied; P35-02 / P35-10 remain out-of-scope/blocked; P35-10 evidence updated with black-box observation. | blocked (existing) |

## Parity bookkeeping

- Added **P35-11** (compact 4×15 sheet layout, cut ticks, `CODE • Month YYYY`, variant ink palette, pass).
- Updated P35-01, P35-03, P35-04, P35-05, P35-06, P35-08, P35-09, P35-10 evidence/tests for new goldens, sheet layout, download endpoint, UI and a11y.
- P35 CSV now 11 rows (pass=9, out=2). Golden hashes now: `uma_divider.svg 438d294b…3f888`, `.pdf de43fb4c…0f3`, `.png fbf0bf71…91b9`, `multi_card.svg 702efae7…77c7`.

## Gate / mutation / audit output (exact)

```
parity rows: 11; pass=9 blocked=0 out=2
running 11 tests ... test result: ok. 11 passed; 0 failed
CLI walk PASS (status, sets, layout, page/margin controls, single/multi/all pagination, SVG/PDF/PNG golden bytes, PNG zlib decode, sheets, import/export, errors, provenance)
HTTP walk PASS (API reads/writes/errors, golden byte parity SVG/PDF/PNG, generate, sheets, import/export, UI pages, inline SVG preview, embedded assets)
restart persistence PASS
mutation battery: 9/9 killed
P35 gate: PASS
```

Mutations killed: pagination page number; landscape orientation swap; release-date ordering; rare variant colour; compact sheet columns 4→2; sheet cut ticks disabled; divider SVG name text; SVG multi-page canvas height; PNG deflate end-of-block.

`check-parity.sh`: `parity ok: 46 files, 834 rows, pass=696 blocked=2 out-of-scope=136`

## Screenshots (before/after, paired)

Stored in `docs/visual-pass/parity-close-2026-12-23/` and copied to workspace `shots/`:

- Local before: `P35-before-local-{home,sets,sheets,sheet-detail}-{desktop,mobile}.png`
- Local after: `P35-after-local-{home,home-sheet,sets,sheets,sheet-detail}-{desktop,mobile}.png`
- Original: `P35-{before,after}-orig-repo-{desktop,mobile}.png`, `P35-{before,after}-orig-labels-{desktop,mobile}.png` (static artifacts; before == after by design).

## Blocked / constraints (truthful)

- Original has no runnable application or interactive UI; observation was limited to rendered repo page and rendered public PDF artifacts. No source inspection occurred.
- X11 `computer_use` unavailable on this host (tooling constraint); headless Chromium CDP used for both sides.
- P35-02 Keyrune glyphs not bundled (reserved dashed slot); P35-10 exact upstream template/art/fonts not claimed; fixture catalog remains 51 clean-room sets (no invented data).

**Escalation:** none required. No merge or push performed.
