# Agent 19 — P38 WordPress MTG Tooltips parity close

- **Port / crate**: P38 / `port-p38-wordpress-mtg-tooltips`
- **Worktree / branch**: `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p38-wordpress-mtg-tooltips` / `parity/p38-wordpress-mtg-tooltips`
- **Commit**: `588bcb570b6e6534770773f5d5b05a50e4932da9` (committed on branch only; not merged, not pushed)
- **Original**: live `https://deckbox.org/` observed strictly black-box (home, decks, `/sets/3929055`, card search, hover preview) with `browser_exec` headless Chromium session `swarm-p38` at 1280x900 and 390x844. Desktop `computer_use` unavailable (X11 unreachable). No upstream source, plugin PHP, CSS, JS, fixtures or card data inspected/copied.

## What changed

- **Light deckbox-style shell** (`src/main.rs`, `assets/app.css`, `assets/index.html`): light grey page, navy header with orange accent, brand block + primary nav with `aria-current` active state, skip link, navy rounded hero with live fixture stats (40 cards / 8 sets / 11 images / 9 examples), white panels/tables/forms, footer statement, styled 404 using the shared shell.
- **Tooltip presentation & lifecycle** (`assets/tooltip.js`, `assets/wp_deckbox_mtg.css`, `src/lib.rs`): image-first card preview on light `#f7f7f7` panel, `1px #ccc` border, 10px padding, 280px (260px mobile), image max-height 250px/170px; HTML partial now also image-first and includes Deckbox link for missing cards. Fixed async-image overflow by re-running viewport placement on image load; fixed stale open tooltip after playground re-render via `deckbox:rendered` + `isConnected` guard; kept embedded/on_page fixture image swap.
- **Mobile layout**: `@media (max-width:720px)` deck table now readable (`overflow-wrap: break-word`, 104px card image, td widths ~100/98/112px at 390px); `/cards` results are in a focusable `.table-wrap` region. Home/cards/docs/settings at 390x844 all `sw==cw==390`.
- **Settings/cards/docs/404 UX**: styled `settings saved` banner, scoped row/column headers, fixture image link in `/cards`, panel/doc-list docs, shared-shell 404 with back link.
- **Gate/parity**: added UI/asset/tooltip-lifecycle assertions to `scripts/gate-port-p38-wordpress-mtg-tooltips.sh`; refreshed P38-01 asset hashes; added parity rows P38-13..16; gate row expectation 12 → 16 (pass=14, out-of-scope=2).

## Gaps

| ID | Severity | Type | Status | Summary |
| --- | --- | --- | --- | --- |
| P38-G1 | P1 | visual | fixed | Dark developer playground → light deckbox-style shell with navy hero/orange accent/active nav |
| P38-G2 | P1 | visual/functional | fixed | Parchment text-first tooltip → image-first light card preview (280/260px) |
| P38-G3 | P1 | functional/UX | fixed | Async image overflowed viewport and stale tooltip lingered after re-render; fixed with settle reposition + `deckbox:rendered` cleanup |
| P38-G4 | P1 | visual/functional | fixed | Mobile deck table crushed text mid-word; responsive 104px image + break-word; cards table contained in `.table-wrap` |
| P38-G5 | P2 | functional/UX | fixed | Settings banner/table semantics, cards headers, docs panels, 404 shell |
| P38-G6 | P2 | a11y | fixed | Skip link, single visible h1, `aria-current`, focus-visible outline, labels/scope; 0 issues on multi-page probe |
| P38-G7 | P2 | visual | left-accepted | Local tooltip keeps name/type/oracle/link below image (local metadata surface); original preview is image-only |
| P38-G8 | P2 | availability/parity | blocked | No installed WordPress plugin/admin runtime available as original (zip 404, no WordPress Docker image); live deckbox.org rendered tooltip path used |

## Verification

- `bash scripts/gate-port-p38-wordpress-mtg-tooltips.sh`: **PASS** — parity rows 16; 7 tests passed; CLI walk PASS; HTTP walk PASS; restart persistence PASS; smoke walk PASS; internal mutation battery 6/6 killed.
- `bash scripts/mutate-p38-wordpress-mtg-tooltips.sh`: **6/6 kills** (suffix parsing, `[c]` alias, Lands column break, font-size fallback, missing tooltip `found`, deck title escaping); source restored sha256 `3dd7d85b...d201c75`.
- `a11y.js`: **PASS issues=0** (`p38-a11y-after/latest.json`); custom multi-page probe 5 routes × desktop/mobile: 0 heading/label/alt/dup-id/aria-ref/contrast issues.
- `audit.js`: **PASS** (`p38-audit-after/metrics.json`) desktop 1280/1280, mobile 390/390, `bad=[]`.
- `bash scripts/check-parity.sh`: `parity ok: 46 files, 820 rows, pass=682 blocked=2 out-of-scope=136`.
- Browser evidence: tooltip desktop 280×396.7 at top 468.7 (below anchor bottom 460.7, within 900px); mobile 260×316.7 within 390×844; after switching example open tooltip `display:none`; embedded `img.on_page` src swaps to fixture image; settings save/restore verified style=2/600/90/120 → embedded and back to 1/510/100/140 → tooltip.

## Screenshots

Worktree: `docs/visual-pass/parity-close-2026-12-23/` — `P38-before-local-*`, `P38-before-orig-*`, `P38-after-local-{home,cards,docs,settings,rendered,tooltip,deck,card-embedded,404}-*`, `P38-after-orig-{home,deck}-*`, plus `p38-a11y-after/` and `p38-audit-after/`.
Workspace copies: `shots/P38-*.png` (37 files).

## Notes

- Server stopped after verification; no background process left.
- Original deck page itself overflows at 390px (`sw=575 cw=390`) — documented, not normalized away at cost of readability.
