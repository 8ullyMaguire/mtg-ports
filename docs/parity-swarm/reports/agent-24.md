# Agent 24 — P21 mtgtools parity-close report

- **Port / crate / branch:** P21 · `port-p21-mtgtools` · `parity/p21-mtgtools`
- **Worktree:** `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p21-mtgtools`
- **Commit:** `e881ac647523b958e61233842012235add073c69` — `feat(parity): close P21 look/feel and functional gaps (rich offline UI, image/proxy/list/import forms, a11y tables)` (not merged/pushed)
- **Original:** packaged PyPI `mtgtools 0.9.72` (https://pypi.org/project/mtgtools/, https://github.com/EskoSalaka/mtgtools), observed strictly black-box. Good packaging/install worked in an isolated scratch venv; no upstream source/checkout was read/grepped/cat'd. **Original has no web UI and no CLI entry point**: `python -m mtgtools` → `No module named mtgtools.__main__`; no console script. Desktop `computer_use` unavailable (X11 unreachable); headless Chromium used at 1280x900 and 390x844 (session `swarm-p21`). PyPI in Chromium hit a Client Challenge page, so rendered GitHub README was the visual reference.
- **Local launch:** `CARGO_TARGET_DIR=$PWD/target cargo build --release -p port-p21-mtgtools`; `./target/release/port-p21-mtgtools --headless --data-dir …/p21-work/final4-data.S1PE serve --addr 127.0.0.1:18426`; `/healthz` 200 `status=ok`, `cards=35`, `sets=9`, `network=disabled`, `scraping=disabled`, `routes=28`, `ui_assets=4`.
- **Black-box original evidence:** `docs/visual-pass/parity-close-2026-12-23/P21-blackbox-probes.txt` (pip version, no CLI, public signatures, where/where_exactly loose/exact/invert, deck_str, grouping keys, random sample/pack, image/proxy signatures). Reference renders: `P21-before-orig-readme-{desktop,mobile}.png` / `P21-after-orig-readme-{desktop,mobile}.png`.

## Gaps found and fixed

| ID | Sev | Type | Gap / evidence | Fix | Status |
|---|---|---|---|---|---|
| P21-G1 | P1 | functional/UI | Before DOM: 5 sections, 12 buttons, **0 delete buttons**; no forms for image materialization, proxy sheets, id-list creation, saved-item view/delete, or backup import/export despite API routes. | Added Images/proxies section, Save list by ids form, saved View/Delete actions + card/sideboard detail tables, Export backup + Import JSON form, live catalog chips; wired to existing endpoints. | fixed |
| P21-G2 | P2 | functional/query | Before query form missed existing filters: type_line, collector_number, cmc, power/toughness/loyalty numeric bounds; extra sort keys. | Added fields/sorts with concise labels and helper text; verified loose `were` → 2 cards, `power<=2` → 9 cards, group-by-type sections, sets → 9. | fixed |
| P21-G3 | P2 | visual/UX | Before vision: narrow left column, default underlined links/native selects, no branding/imagery, developer-tool feel. | Branded teal header + distinct nav/chips, full-width panels, consistent form grid/buttons, captioned tables, styled raw output; vision recheck passed. | fixed |
| P21-G4 | P1 | a11y/responsive | Before generated tables lacked caption/scope/scroll wrapper; no skip link; after-drive mobile long status paths produced scrollWidth 430 vs 390. | Skip link to `#main`, `:focus-visible` outlines, `<caption>` + `scope="col"`, keyboard-focusable `.table-wrap`, `overflow-wrap:anywhere`, responsive sizing. First Tab reaches visible skip link (top 11px, solid 3px outline); mobile 390/390 every surface; a11y 0 issues fresh/populated. | fixed |
| P21-G5 | P3 | docs/parity | NOTICE said 0.9.90 vs observed packaged 0.9.72; P21-13 wording; rulings absent from inventory. | NOTICE → 0.9.72 + black-box provenance; P21-13 clarified no-CLI; added P21-14 blocked rulings; updated P21-03/07/12 evidence; gate rows 13→14 + UI assertions. | fixed |
| P21-G6 | P3 | scope/clean-room | Original is Python library only (no UI/CLI); remote Scryfall downloads, ZODB, Python API, provider adapters, rulings unavailable/out-of-scope. | Kept embedded Rust UI as documented extension; original visual comparison recorded not applicable; P21-14 blocked; no upstream source/assets copied. | left-accepted (documented) |

## Re-drive evidence

- Desktop 1280x900: chips `Cards: 35 Sets: 9 Decks: 0 Lists: 0 Network: disabled`; query loose `were` → 2; group-by-type; sets → 9; deck parse `14 main, 3 sideboard; warnings: 0`; save deck `audit-deck (14 cards)`; booster pack 15 cards; images `Wrote 2 normal file(s)`; proxies `Created 1 page(s) for 2 card(s)`; list `Saved list ui-list (3 main, 1 sideboard)`; detail `Main: 3 card(s) · Sideboard: 1 card(s)` with 2 tables; export `Backup exported (35 cards, 9 sets, 2 saved record(s))`; import `Imported 35 cards, 9 sets, restored 2 saved record(s)`; scrollWidth == clientWidth.
- Mobile 390x844: every surface `scrollWidth 390 / clientWidth 390`; query 2, sets 9, deck 14+3, pack 15, images 1, proxies 1 page, saved list detail 2 tables, stats loaded; 0 unlabeled controls; headings `H1,H2,H2,H2,H2,H3,H3,H2,H3,H3,H2` (no skips).
- Populated DOM checks: 7 tables, 7 captions, all `th scope="col"`, 0 duplicate ids, 0 unlabeled controls.
- Screenshots: 35 `P21-*.png` (16 before, 19 after; 17 local before/after surfaces + 2 orig README each phase) under `docs/visual-pass/parity-close-2026-12-23/`, copied to workspace `shots/` with `a11y-p21`, `a11y-p21-populated`, `audit-p21`.

## Gate output (exact excerpts; full logs committed in docs/visual-pass/parity-close-2026-12-23/)

`bash scripts/gate-port-p21-mtgtools.sh` exit 0:

```
parity rows: 14; pass=6 blocked=1 out=7
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 9.58s
    Finished `release` profile [optimized] target(s) in 0.07s
CLI smoke assertions: PASS
HTTP smoke assertions: PASS
restart persistence assertions: PASS
mutation killed: unknown set reference accepted on snapshot import
mutation killed: exact list equality collapsed to always-match
mutation killed: loose numeric comparison made strict greater-than
mutation killed: mythic rare-slot upgrade disabled
mutation killed: sideboard prefix spacing changed
mutation battery: 5/5 killed
P21 gate: PASS
```

`bash scripts/mutate-p21-mtgtools.sh` exit 0:

```
mutation killed: unknown set reference accepted on snapshot import
mutation killed: exact list equality collapsed to always-match
mutation killed: loose numeric comparison made strict greater-than
mutation killed: mythic rare-slot upgrade disabled
mutation killed: sideboard prefix spacing changed
restored source sha256: 333b1ece7f42cd179e8a88157e9e6e8312456631d110304b9dd4be9b929be257
mutation battery: 5/5 killed
```

`bash scripts/check-parity.sh` exit 0:

```
parity ok: 46 files, 834 rows, pass=695 blocked=3 out-of-scope=136
```

`a11y.js` fresh and populated (`POPULATE=1`): `PASS p21-mtgtools issues=0 / AUDITED 1 passed=1 failed=0`; `audit.js`: `PASS p21-mtgtools / AUDITED 1 passed=1 failed=0`.

## Blocked / escalation

- Original visual/browser comparison blocked: no UI/CLI in packaged 0.9.72; only library black-box probes + rendered README reference possible (PyPI Chromium challenge).
- **P21-14 blocked:** upstream 0.9.72 exposes `PRuling`/rulings; local network is disabled, no ruling fixtures supplied, SQLite snapshot has no rulings table — not implemented, not fabricated.
- No escalation needed; remote download/ZODB/Python-API/provider rows stay documented out-of-scope (P21-01,06,08,09,10,11,13).
