# Agent 30 — P23 Macaco parity-close report

- **Port:** P23 (`port-p23-macaco`), branch `parity/p23-macaco`
- **Commit:** `edcb07b20ba15c4d862576fb01e5d0dc3c169516` (`feat(parity): close P23 look/feel and functional gaps (Macaco desktop shell, update card)`) — not merged, not pushed
- **Worktree:** `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p23-macaco`

## Original method (black-box only)

`shagu/macaco` has no live web app (static GitHub Pages docs only). Original observed as packaged release **Macaco v1.0.7 Linux AppImage**:
`https://github.com/shagu/macaco/releases/download/v1.0.7/macaco-1.0.7-linux.AppImage` (sha256 `1fd39fbc354f4ecfd9b840a81a8f21dbe6f770493d9bf827cf73fcb2eb85bd30`, 124017798 bytes), extracted with `--appimage-extract`, launched headlessly under `Xvfb :91 -screen 0 1280x900x24` with `env -u DBUS_SESSION_BUS_ADDRESS -u WAYLAND_DISPLAY DISPLAY=:91 HOME=<p23-orig>/run/home GTK_USE_PORTAL=0 ./squashfs-root/AppRun --no-sandbox --disable-gpu --remote-debugging-port=9333`. Its GTK chooser was driven with xdotool to open `/tmp/p23coll` (copy of the local 7-card/5-folder sample fixture minus `.hidden`); shadow-DOM UI observed via CDP with playwright-core (`connectOverCDP http://127.0.0.1:9333`). **No upstream source, CSS, markup, assets, card data or fixtures were read or copied.**
Original surfaces observed: empty state, loaded collection shell, selected-card detail, Filter/Sort/Group popover, Statistics popover, main menu, dark default theme. Local port driven with `browser_exec` headless Chromium session `swarm-p23` at 1280x900 and 390x844.

## Build / launch

- `CARGO_TARGET_DIR=$PWD/target cargo build --release -p port-p23-macaco` → Finished release (4 pre-existing warnings)
- Final unit run: `25 passed; 0 failed; 0 ignored`
- `port-p23-macaco --headless --data-dir <p23-work>/data2 fixture <p23-work>/coll2` then `port-p23-macaco --data-dir <p23-work>/data2 serve --addr 127.0.0.1:36923`
- `/healthz`: `{"cache_entries":0,"collection_folder":".../p23-work/coll2","imports":2,"metadata_cards":7,"metadata_fixture_sha256":"7b7f5ff2214d0a707528bbee754ff25da901620aeb124f5479ae1e1b4ed8283e","network":"disabled","port":"p23-macaco","routes":34,"runtime":"rust-single-binary","sets":5,"status":"ok","ui_assets":4,"version":"0.1.0"}`
- All servers stopped after capture.

## Surfaces walked

- Original: empty state; loaded 7-card/5-folder fixture (Sol Ring stack 2x, 0.91€; Collection 2, Binder 2, Binder/Foil 1, Binder/Trade 1, Sideboard 1; footer 7 / 5 / 3.39€); card selected detail (Edition C21, Number 263, Language English, Foil, Update Card, Card Market 0.91 €, Card Kingdom 0.40 $, rules/flavor); Filter (Manacost 0–9+, Rarity, Type), Statistics (Collection, mana bars 1–8, Avg Mana 1.0, Price Total 1.82 € / Average 0.91 €, Cards Total 2 / Artifact 2, Draw Seven), main menu (Update Macaco Metadata, Import DelverLens Backup, Import Text File, Export Text File); 390x844 emulation clips fixed desktop layout (not a mobile surface).
- Local empty (1280x900, 390x844): clean-room shell empty state + folder form; overflow 0 (`sw=390 cw=390`).
- Local loaded (1280x900, 390x844): toolbar (open/reload, W/U/B/R/G/C/M filters, Search, filter/statistics/menu/settings), folder sidebar with counts + Create New Folder, stacked Sol Ring tile (1.10€ badge, 2x badge), Add Card sidebar, footer `Collection with 7 cards in 5 folders worth 3.29€.`; overflow 0 desktop and mobile.
- Local selected card: Update Card form, folder select, Card Market 1.10 € / Card Kingdom 1.25 $, card text box; Delete Card; Ctrl-click multi-select hint.
- Local filter/sort/group popover + live search: verified rarity=common → 0 results + empty message, rarity=uncommon → Sol Ring, mana W → 0 results, Clear restores.
- Local statistics popover: Collection 2 cards, Average Mana 1.0, Price Total 2.20 € / Average 1.10 €, Cards Total 2 / Artifact 2, Draw Seven dialog; mana curve bars.
- Local main menu, settings dialog (language/currency/5 themes/dark mode/empty folders/cache upload+check), catalog dialog (`/api/search`, `/api/sets`, set cards), export preview dialog, dark mode capture.
- Local functional walk on disposable `data3/coll3`: no-op Update Card kept filename; Update Card move Binder/Trade→Sideboard preserved image sha256 `0a4bdbb152755ca6cfa3c8e1c9e7309da03ab6dde6d339fec4bfd5409331a751`; Add Card c21.263.en produced 3-copy Sol Ring stack; Create New Folder `Agent30Test`; catalog search Sol Ring; export preview `.: 2x Sol Ring [c21.263.en]`; import text; Draw Seven; Delete selected removed 3 added files; all status messages verified.

## Gaps found and closed

| ID | Sev | Type | Summary | Status |
|---|---|---|---|---|
| P23-G1 | P0 | visual/layout | Before was a stacked developer form page; original is a 3-column desktop shell (toolbar, folder sidebar, card grid, detail sidebar, footer). Rebuilt clean-room shell with theme tokens. | fixed |
| P23-G2 | P1 | functional/visual | No folder counts/selection, Create New Folder, grouped duplicate stacks, 2x/price badges, selection, drag-to-folder move or keyboard delete. Added sidebar/folder creation, identifier stacks, badges, Ctrl-click/Ctrl+A/Esc/Delete, drag move. | fixed |
| P23-G3 | P1 | functional | No Add/Update Card sidebar, prices/rules, selection linkage; `/api/cards` could not update an existing file. Added `update_card_file` + optional `fsurl` (rename/move, preserve bytes, no-op stable) and test; wired Update Card/Delete/Catalog UI. | fixed |
| P23-G4 | P2 | functional/visual | Stats was raw JSON; no per-folder stats/Draw Seven. Added popover with mana chart, avg mana, price sum/avg, card/type totals and Draw Seven. | fixed |
| P23-G5 | P2 | functional/visual | Missing main menu, filter popover, settings/themes/cache, catalog, import/delver/metadata/export dialogs; raw folder text fields. Added popovers/dialogs and folder selects wired to existing local API. | fixed |
| P23-G6 | P2 | a11y/visual | Placeholder text contrast failed (`SPAN.art-symbol` ratio 1.02) and preview placeholder z-order could cover loaded image. Fixed dark placeholder background/white text + z-order; a11y empty & loaded pass; mobile no overflow. | fixed |

## Evidence / screenshots

Stored in `docs/visual-pass/parity-close-2026-12-23/` (also copied to scratch `shots/`):
- Before local: `P23-before-local-main-empty-desktop.png`, `P23-before-local-collection-desktop.png`, `P23-before-local-collection-mobile.png`, `P23-before-local-search-desktop.png`
- Before original: `P23-before-orig-empty-desktop.png`, `P23-before-orig-main-1600.png`, `P23-before-orig-main-desktop.png`, `P23-before-orig-main-mobile.png`, `P23-before-orig-card-selected-desktop.png`, `P23-before-orig-filter-desktop.png`, `P23-before-orig-statistics-desktop.png`, `P23-before-orig-menu-desktop.png`
- After local: `P23-after-local-main-desktop.png`, `P23-after-local-main-mobile.png`, `P23-after-local-main-empty-desktop.png`, `P23-after-local-main-empty-mobile.png`, `P23-after-local-card-selected-desktop.png`, `P23-after-local-filter-desktop.png`, `P23-after-local-statistics-desktop.png`, `P23-after-local-menu-desktop.png`, `P23-after-local-settings-desktop.png`, `P23-after-local-catalog-desktop.png`, `P23-after-local-export-desktop.png`, `P23-after-local-main-dark-desktop.png`

## Gates (exact results)

- **Gate** (`bash scripts/gate-port-p23-macaco.sh`): `parity rows: 12; pass=11 blocked=0 out=1`; unit tests `25 passed; 0 failed`; release build Finished; CLI smoke PASS; HTTP smoke PASS; HTTP restart persistence PASS; mutation battery 5/5 killed; **`P23 gate: PASS`** (exit 0).
- **Mutation**: `5/5 killed` — foil Card Kingdom price index wrong; non-foil parsed as foil; cmc upper bound made exclusive; duplicate filename allocation overwrites existing; USD price fallback inverted; restored source sha256 `13ad8e44b6c41fed34939ae7edc9a5861e39a127b56670f5dc87212d28b6b643`. (`core.rs` untouched.)
- **A11y**: `PASS p23-macaco issues=0; AUDITED 1 passed=1 failed=0` (loaded) and `PASS p23-macaco-empty issues=0; AUDITED 1 passed=1 failed=0` (fresh empty data dir). First rebuilt run failed `SPAN.art-symbol "MaCaCo" ratio 1.02 < 4.5`; fixed and re-ran PASS.
- **Visual**: `PASS p23-macaco; AUDITED 1 passed=1 failed=0`; CDP metrics desktop `sw=1280 cw=1280`, loaded mobile `sw=390 cw=390 sh=1285`, empty mobile `sw=390 cw=390`.
- **check-parity** (`bash scripts/check-parity.sh`): `parity ok: 46 files, 834 rows, pass=696 blocked=2 out-of-scope=136`.

## Parity CSV changes

No rows added. Changed P23-01 (25 tests), P23-03 (update via fsurl + new test), P23-09 (desktop shell/a11y/screenshot evidence). Counts remain 12 rows (pass=11, blocked=0, out-of-scope=1).

## Blocked / limits

- X11 `computer_use` unavailable: original run under Xvfb and driven black-box over CDP; local driven via headless Chromium `browser_exec` (`swarm-p23`).
- Original's MTGJSON metadata overlay stayed on "MTGJSON Database — Loading Metadata" and card images rendered as flat placeholders offline; original showed Sol Ring 0.91€ / footer 3.39€ while local fixture metadata gives 1.10€ / 3.29€. No upstream metadata/art/CSS/markup copied; live Scryfall downloads remain out-of-scope (P23-04).
- 390x844 is not a native original surface (desktop Electron page clips); local browser UI intentionally reflows with zero horizontal overflow.
- Original theme/settings screen was not reached in observed workflows; local settings dialog/five theme contract is clean-room.

## Escalation

None. All claimed fixes have observed before/after evidence, passing gate/tests/mutations/a11y/visual/check-parity. No merge or push performed.
