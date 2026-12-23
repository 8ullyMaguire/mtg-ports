# Agent 18 — P16 Validator Badaro parity-close report

- **Port**: P16 · crate `port-p16-validator-badaro` · branch `parity/p16-validator-badaro`
- **Worktree**: `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p16-validator-badaro`
- **Commit**: `f174cb223261300a660c54efbe6cee536459e48a` — `feat(parity): close P16 look/feel and functional gaps (original light validator UI, title/theme, original card-list messages via /api/validate/cardlist)`
- **Original**: live `https://badaro.github.io/validator/`, observed strictly black-box with `browser_exec` headless Chromium session `swarm-p16` at 1280x900 and 390x844. Desktop `computer_use` was unavailable (X11 unreachable), so browser_exec was used for both sides. No upstream source, CSS, JS, JSON, card data or fixtures were read or copied. No merge/push; servers stopped.

## Result

Gate **PASS**. 10/10 parity rows (9 pass, 1 out-of-scope), 7/7 unit tests, CLI + HTTP + restart smoke PASS, mutation kills 7/7, Playwright `a11y.js` issues=0, `audit.js` PASS desktop + mobile, `check-parity.sh` PASS.

## Gaps

| ID | Severity | Gap | Status |
|---|---|---|---|
| P16-G1 | P1 | Local port was a dark dashboard; original is a light white page with blue gradient navbar, blue 20px section labels, white bordered controls and `#e9ecef` readonly Result box | fixed — clean-room light restyle |
| P16-G2 | P1 | Validate rendered a structured HTML table + Raw JSON panel; original Result is a readonly textarea with plain line messages | fixed — `#resultOutput` readonly textarea + `/api/validate/cardlist`; rich report moved to collapsed local-rules panel |
| P16-G3 | P1 | Local UI used strict `/api/validate` (rejects malformed lines, enforces copies/deck size/sideboards); original ignores quantities and reports only banned/not-part messages per line | fixed — `core::validate_cardlist` + `POST /api/validate/cardlist`, exact-message tests + smoke + 2 mutations + parity row P16-10 |
| P16-G4 | P1 | Title was `🐴 Badaro Validator — P16`, badge/subtitle, button before result; original title/navbar heading is `🐴 MTG Deck Validator`, format y114, Card List textarea y208 h374, Result textarea y638 h374, Validate y1036 | fixed — order/title/geometry match desktop exactly, mobile within 1px; local tools kept below in separate section |
| P16-G5 | P2 | Original `#2fa4e7` on white (~2.77:1) and navbar blue with white text (~2.34–2.77:1) fail WCAG AA; original textareas/button lack labels | fixed — accessible dark blue (`#0d6ea8`, ~5.5:1) and darker gradient, labels/aria-live/focus-visible; a11y issues=0 |
| P16-G6 | P2 | Original renders 4 formats (2015 Modern, Pre FIRE Modern, Premodern, Classic Legacy) with a complete card DB; local fixture has Old School + Premodern and 50 sample cards | left-accepted — would require prohibited upstream data copy; format/data limitation documented (P16-09 remains out-of-scope) |
| P16-G7 | P3 | Original has no card-check/import/loaded-format/endpoint panels; port needs them for its gate/API features | left-accepted — kept below the fold in a separated "Local port tools" section |

## Evidence highlights

- Original computed layout at 1280x900: navbar 58px, `linear-gradient(rgb(80,179,235), rgb(47,164,231) 60%, rgb(44,154,217))`, body `#fff` / `rgb(73,80,87)`, Format select y114 h38, Card List textarea y208 h374, Result textarea y638 h374 (`#e9ecef`), Validate y1036 h38.
- Local after computed layout: same coordinates/heights/widths (navbar 58, select y114 h38, textarea y208 h374, result y638 h374, button y1036 h38); mobile select y109, textarea y203, result y633, button y1031 (original y108/202/632/1030); no horizontal overflow at 1280 or 390.
- Black-box original probes: `4 Brainstorm` → `Brainstorm is banned in this format`; `4 Mystery Card` → `Mystery Card is not part of this format`; `5 Lightning Bolt` → `No errors found in this card list`; `4 Lightning Bolt (XYZ)` legal; `4 Lightning Bolt (4ED) extra` → `Lightning Bolt  extra is not part of this format`; `4 brainstorm` preserves lowercase; `# comment` ignored; `garbage line` → not part; `Lightning Bolt 4` / `Lightning Bolt x4` → not part; empty/comment-only → `Card list is empty`.
- Local after card-list result for the same mixed list matches original character-for-character: `Brainstorm is banned in this format` / `Mystery Card is not part of this format` / `Lightning Bolt  extra is not part of this format` / `brainstorm is banned in this format` (verified in browser and unit test `p16_cardlist_validator_original_semantics`).
- Card-check form and format-import form still work (`Brainstorm illegal — reasons: banned`, imported format row appears); detailed `/api/validate` report remains available in the collapsed local-rules panel.

## Files changed

- `crates/port-p16-validator-badaro/assets/index.html` — original-style navbar/title, Format:/Card List:/Result: labels, readonly result textarea, full-width Validate button; local tools in secondary section; aria-labels on hidden-panel buttons.
- `crates/port-p16-validator-badaro/assets/app.css` — light Bootstrap-like clean-room styling, exact control geometry, 1140px container, responsive 720px rules, accessible palette, focus-visible, overflow-wrap.
- `crates/port-p16-validator-badaro/assets/app.js` — primary card-list flow via `/api/validate/cardlist`; detailed local validation via `/api/validate`; existing card/import handlers preserved.
- `crates/port-p16-validator-badaro/src/core.rs` — `parse_cardlist_name` + `validate_cardlist` clean-room original-style parser/messages.
- `crates/port-p16-validator-badaro/src/http.rs` — `POST /api/validate/cardlist`.
- `crates/port-p16-validator-badaro/src/main.rs` — tests `p16_cardlist_validator_original_semantics` and `p16_ui_original_theme_and_cardlist_tokens`.
- `parity/P16-validator-badaro.csv` — P16-06 updated, P16-10 added.
- `scripts/gate-port-p16-validator-badaro.sh` — row expectation 9→10, cardlist + theme/token smoke assertions.
- `scripts/mutate-p16-validator-badaro.sh` — 2 added mutation cases (banned precedence, unknown-as-legal).
- Evidence: `docs/visual-pass/parity-close-2026-12-23/P16-*.png`, `a11y-p16/latest.json`, `audit-p16/`.

## Gate output (exact tail)

```
parity rows: 10; pass=9 blocked=0 out-of-scope=1
fixture hashes:
6e5b90ad72a5fcffd1faa90c81a8e09f37ee3f1d268965bc87efce0587a4dade  crates/port-p16-validator-badaro/fixtures/formats.json
98519fc18182f5e1db32e5410b273b14ddc79791df1b8ffffe4021deaa617db4  crates/port-p16-validator-badaro/fixtures/cards.jsonl
579adeaf9d96fc03cd598584b06b92aacb704d55e6394b894e756a934a7fd8c2  crates/port-p16-validator-badaro/migrations/0001_init.sql
cc3f2b5fbadbac907d1b979a81e6f0bf26baf7e28e840ea2f182a07f28eff334  crates/port-p16-validator-badaro/assets/index.html
d9f97213e751a3d92b0d3505b9ff802d46925a94f22ae4f1a22cb85e4f624d69  crates/port-p16-validator-badaro/assets/app.css
56558546874dfc6f7bd5fa1fc587fa9020e1a9d1344af8660abea6a80be00a3c  crates/port-p16-validator-badaro/assets/app.js
872d1b732c2fc707f4b5b2d286df6b0b3c2edf7bfc35e33a9ad9a9b7788852b9  crates/port-p16-validator-badaro/NOTICE.md

running 7 tests
.......
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.03s

   Compiling port-p16-validator-badaro v0.1.0 (/home/alvaro/code-local/rust/mtg-ports-parity-wt/p16-validator-badaro/crates/port-p16-validator-badaro)
    Finished `release` profile [optimized] target(s) in 3.24s
CLI version ok: port-p16-validator-badaro 0.1.0
CLI walk PASS (formats, fixture byte/sha check, parser shapes, valid/invalid verdicts, card checks, imports, export, provenance, error exits)
HTTP /healthz PASS: {"api": "/api", "cards": 51, "formats": 3, "port": "p16-validator-badaro", "provenance_records": 4, "runtime": "rust-single-binary", "shared_ui_assets": 1, "status": "ok", "ui_assets": 3, "version": "0.1.0", "version_banner": "0.1.0"}
HTTP walk PASS (healthz, formats, fixture equality, validate parity, card legality, cards filter, imports, export, provenance, UI/assets, 400/404 envelopes)
restart persistence PASS (imported formats/cards and provenance survive under --data-dir)
smoke walk: p16-validator-badaro CLI + HTTP + /healthz + UI + provenance + restart PASS
mutation kills: 7/7
P16 gate: PASS
```

- `check-parity.sh`: `parity ok: 46 files, 817 rows, pass=679 blocked=2 out-of-scope=136`
- `a11y.js`: `PASS port-p16-validator-badaro issues=0` / `AUDITED 1 passed=1 failed=0` (focus ring 2px solid on select, decklist textarea, result textarea, Validate, summary).
- `audit.js`: `PASS port-p16-validator-badaro` / `AUDITED 1 passed=1 failed=0`; metrics desktop `sw=1280 cw=1280`, mobile `sw=390 cw=390`, `bad=[]` on both.

## Screenshots

Before/after pairs under `docs/visual-pass/parity-close-2026-12-23/`:
`P16-before-{local,orig}-main-{desktop,mobile}.png`, `P16-before-local-result-desktop.png`,
`P16-after-{local,orig}-main-{desktop,mobile}.png`, `P16-after-local-{mixed-view,result-view}-*.png`,
`P16-after-orig-result-view-desktop.png`; key pairs copied to workspace `shots/`.

## Notes / limitations

- Original 4-format selector + full card database are not replicated (clean-room brief forbids copying upstream JSON/card data; embedded fixture remains 2 formats / 50 sample cards). The primary card-list behavior, layout and wording are matched for the available formats/cards.
- Legal/API surface `/api/validate`, CLI `validate`, imports, export and provenance were intentionally preserved unchanged; the original-style card-list path is additive (`/api/validate/cardlist`).
- No blockers beyond X11/`computer_use` unavailability (headless browser_exec used).
