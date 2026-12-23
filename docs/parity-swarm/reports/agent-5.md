# Agent 5 — P07 Forge parity-close report

- **Port:** P07 Forge / crate `port-p07-forge`
- **Worktree / branch:** `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p07-forge` @ `parity/p07-forge`
- **Commit:** `5bc5ddc1404d25508529d63228351d7a85eaf03b` (not merged/pushed)
- **Original observed:** black-box packaged release `forge-2.0.16` (`forge-installer-2.0.16.jar`, 313659309 bytes) from `https://github.com/Card-Forge/forge/releases/tag/forge-2.0.16`. Installed under Xvfb (`xvfb-run -a -s "-screen 0 1280x900x24"`), then ran `DISPLAY=:101 java -Xmx2048m -Dio.netty.tryReflectionSetAccessible=true -Dfile.encoding=UTF-8 -jar forge-gui-desktop-2.0.16-jar-with-dependencies.jar` in `/home/alvaro/forge-installer-2.0.16`, drove the Swing window `Forge: 2.0.16-SNAPSHOT-11.11` at 1280x900 via `xdotool` + `import -window root`. Signs/payments avoided; no upstream source inspected or copied.
- **Fallback constraints:** desktop `computer_use` unavailable (X11 not exposed to it; Xvfb workaround used); live `https://cardforge.org/` unreachable — `curl https://cardforge.org/` exited 28 after 8003 ms (HTTP 000); Wayback CDX query timed out after 30 s with 0 bytes. Official GitHub packaged release ran, so the original was **not blocked**.
- **Local launched:** before `./target/release/port-p07-forge --data-dir /tmp/p07-before-data --headless serve --addr 127.0.0.1:8077`; final `--data-dir /tmp/p07-final-data --headless serve --addr 127.0.0.1:8079`; `/healthz` ok (`cards=34`, `fixtures=11`, `version=0.1.0`, `java_runtime=false`, `rules_core=rust-rules-core`).

## Surfaces walked

- **Original (1280x900):** Constructed, Booster Draft, Sealed Deck (normal + expanded sidebar), Online Multiplayer dialog (`HERE BE EL DRAZI` host/join), Start Quest, Puzzle Mode: Create, Quick Gauntlet Builder, Deck Editor. Original is a desktop Swing app with no mobile UI (P07-19 out-of-scope).
- **Local before (1280x900 + 390x844):** default profile panel, Shop, Quest, Puzzle, Tutorial, Gauntlet, Planar Conquest, Variants, AI & Decks, Limited, Replay, Net; DOM headings/controls/labels/overflow.
- **Local after (1280x900 + 390x844):** all 13 tabs Constructed/Limited/Variants/Planar Conquest/Quests/Shop/Tutorials/Profile/Puzzles/Gauntlets/AI & Decks/Replay/Net Rooms, plus UI workflow re-drive: duel run/result (`bolt_kill`), shop buy/open, quest win (repeat 409), puzzle check, tutorial start/steps, gauntlet start/win with auto-filled run id, planar start/win/move with auto-filled run id + adjacent plane, variant start, card search/AI difficulty tiers, deck generate/stats auto-fill, sealed pool, draft create/pick auto-fill, replay create/show auto-fill, net create/join/chat auto-fill.

## Gaps closed

1. **P07-G1 (P1 functional/visual) — active-tab state mismatch.** Before DOM: `activePanel='panel-profile'` while active nav was `Shop`; Shop had primary highlight on load. After: default `Constructed` panel/tab with `aria-selected=true`; explicit `selectTab()` keeps nav/panel/ARIA in sync. Unit test asserts exactly one selected tab and one active panel.
2. **P07-G2 (P1 a11y) — unlabelled controls.** Before: 35 inputs/selects/textareas, only `puzzleActions` labelled. After: all 38 controls have visible `<label for=…>`; browser audit `unlabelled=[]`; test scans every control id for a matching label; Playwright a11y `issues=0`.
3. **P07-G3 (P2 a11y) — focus/semantics/keyboard.** Added `:focus-visible` outlines, skip link, `nav role=tablist`, `role=tab` + `aria-controls`/`aria-selected` + roving tabindex, `role=tabpanel`, `aria-live=polite` result regions, reduced-motion rule and ArrowUp/Down/Left/Right/Home/End handling. Verified ArrowDown moves Constructed → Limited.
4. **P07-G4 (P2 visual) — lobby shell.** Clean-room rebuild of `ui.rs` in the original's structural language: dark shard gradient canvas, cyan accent, CSS geometric brand mark, top Home/Deck Editor tabs, grouped Play Mode/Quests & Profile/Puzzles & Gauntlets/Deck Editor & Replay/Online Multiplayer sidebar with left-accent active state, title banners, card sections and cyan primary CTA. No upstream art/fonts/CSS/markup copied.
5. **P07-G5 (P1 functional) — missing Constructed play-mode UI.** Original defaults to Play Mode: Constructed and local API already had `/api/duels` + `/api/duels/run`, but there was no UI. Added Constructed panel (scenario select `starter_duel`/`bolt_kill`/`deck_duel`, seed, Run duel, Refresh scenarios, `#duelOut`), drove Bolt Kill in browser, added unit test `p07_constructed_lobby_ui` and parity row **P07-21**; gate now expects 21 P07 rows.
6. **P07-G6 (P2 functional/UX) — manual id copy/paste.** Auto-fills `#gauntletRun`, `#planarRun`, `#planarTo` (first adjacent plane), `#deckId`, `#draftId`, `#replayId`, `#netRoom` from API responses; planar move refreshes adjacent plane. All follow-up actions verified through UI.
7. **P07-G7 (P2 visual/responsive/contrast).** `pre` now scrolls (`overflow:auto`, `overflow-wrap:anywhere`), 820px breakpoint gives single-column layout + 2-column nav + full-width fields, `min-width:0` prevents overflow, layout min-height removes spurious page scroll, and palette contrast is tuned. Browser at 390x844 across all 13 tabs: `scrollWidth==clientWidth==390`, no overflowing descendants. Measured contrast: muted `#b6c2d6` on panel `#151c28` = 9.50:1; accent `#9fe8ff` on `#151c28` = 12.58:1; primary ink `#03161d` on gradient bottom `#1b96b5` = 5.35:1 (bottom stop was raised from `#16829e`, which measured 4.15:1); placeholder `#a9b6ca` on `#0e141d` = 9.00:1.

## Left / out of scope

- **P07-G8 (P3):** original desktop Swing art/anvil logo, full card corpus/scripts, online account/download flows and desktop-only layout are not copied; local port uses 34 clean-room fixture cards, 11 embedded fixtures, a CSS geometric mark and no JVM/runtime scraping. Original has no 390x844 mobile UI; local responsive layout is an addition. Existing out-of-scope rows P07-01/P07-18/P07-19 remain.

## Evidence & screenshots

- Worktree dir: `docs/visual-pass/parity-close-2026-12-23/` — before/after local (desktop + mobile) and before/after original (desktop) screenshots, `P07-a11y.json`, `P07-audit-metrics.json`, `P07-gate.out.txt`.
- Workspace key copies: `/home/alvaro/.hermes/profiles/coding/cache/scratch/parity-close-2026-12-23/shots/P07-*.png` (22+ paired shots).
- Original installer/run artifacts kept outside repo in `.../parity-close-2026-12-23/p07-orig/` (`forge-installer-2.0.16.jar`, `install.log`, install/step screenshots).

## Gate outputs (exact)

`bash scripts/gate-port-p07-forge.sh`:

```
parity rows: 21; pass=16 blocked=0 out=5

running 19 tests
...................
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.79s

   Compiling port-p07-forge v0.1.0 (/home/alvaro/code-local/rust/mtg-ports-parity-wt/p07-forge/crates/port-p07-forge)
    Finished `release` profile [optimized] target(s) in 6.77s
smoke walk: p07-forge CLI + HTTP + WebSocket + /healthz + UI + profile import + restart restore PASS
mutation killed: damage life sign flip
mutation killed: pump power sign flip
mutation killed: sealed nonland cap off-by-eight
mutation killed: quest prerequisite bypass
mutation killed: shop unlock check bypass
mutation killed: planar adjacency bypass
mutation kills: 6/6
P07 gate: PASS
```

Targeted Playwright gates (single-port `SERVERS=/tmp/p07-servers.json`, `playwright-core` installed in scratch `/tmp/p07-pw`):

```
node scripts/visual-audit/a11y.js -> PASS port-p07-forge issues=0; AUDITED 1 passed=1 failed=0
node scripts/visual-audit/audit.js -> PASS port-p07-forge; AUDITED 1 passed=1 failed=0
```

`bash scripts/check-parity.sh`:

```
parity ok: 46 files, 813 rows, pass=675 blocked=2 out-of-scope=136
```

Parity rows changed: **P07-21 added** (Constructed lobby + Forge-style grouped navigation UI; pass; test `p07_constructed_lobby_ui`); P07 total 20 → 21, workspace total 812 → 813.

## Files changed in worktree

- `crates/port-p07-forge/src/ui.rs` — clean-room lobby shell, grouped nav, Constructed panel, labels, ARIA tabs, focus styles, mobile rules, auto-filled ids.
- `crates/port-p07-forge/src/tests.rs` — added `p07_constructed_lobby_ui` (lobby/ARIA/label/tab CSS assertions).
- `parity/P07-forge.csv` — added P07-21.
- `scripts/gate-port-p07-forge.sh` — 21-row expectation + UI/a11y/tab/duel assertions.
- `docs/visual-pass/parity-close-2026-12-23/` — paired screenshots + audit/gate evidence.

All servers and the original Forge/Xvfb processes stopped; no merge/push performed.
