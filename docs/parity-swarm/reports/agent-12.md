# Agent 12 — P04 Draftmancer parity-close report

- **Port:** P04 Draftmancer / crate `port-p04-draftmancer`
- **Worktree / branch:** `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p04-draftmancer` @ `parity/p04-draftmancer`
- **Commit:** `700283e0c419c48c1b1aa29433bce4381a032956` (committed on branch, not merged/pushed)
- **Original observed:** live `https://draftmancer.com/` as a strict black box in `browser_exec` headless Chromium session `swarm-p04` at 1280x900 and 390x844. Walked home lobby, started an ephemeral room with 3 bots, booster draft pack/pick transition, and Additional Session Settings modal. No sign-in/payment; no upstream source read/grepped/copied.
- **Tooling constraint:** desktop `computer_use` unavailable (X11 not reachable); headless Chromium used. Live original was reachable, so Wayback/Docker fallback was not needed.
- **Local launched:** `./target/release/port-p04-draftmancer --data-dir .../p04-final serve --addr 127.0.0.1:19104`; `/healthz` 200 (`port=p04-draftmancer`, `version=0.1.0`, `storage=sqlite`, `fixtures=embedded`, `ui=true`, `websocket=true`, `draft_log_version=2.1`).

## Surfaces walked

- **Original (1280x900 + 390x844):** two-bar dark header (User Name, Card Language, MTGA Collection, GAME LOGS / Session, set, bots, timer, START, Other Game Modes, SETTINGS), Players (1/8) bar, Welcome hero, Featured Communities/News/Help, Deck (0+0)/Sideboard (0); booster draft with Player + Bot #1–3, Your Pack (14), Pack #1 Pick #1, countdown timer, Pick a card, 5-column card grid; select-then-click pick transition (Deck 0→1, Waiting for other players); export buttons MTGA/CARD NAMES/MTGO .DEK/COLLECTOR #/Play online; Additional Session Settings modal.
- **Local before:** static status page with zero controls (`CTRLS []`), only API/Quick-start text; desktop/mobile screenshots.
- **Local after:** full clean-room client at `/`: two-bar header, player bar, welcome hero, quick actions, 14 game-mode buttons, deck/sideboard panels; browser-driven create/start (`final-ui`, 3 bots), Your Pack (15)→(14), Pack #1 Pick #1, Pick timer 75s→70s, click-select + click pick (`Picked Opt`, Deck (1 + 0)), 14 bot suggestion scores (`local_simple_bot`), Pause/Resume, Settings dialog (hidePicks saved), Game Logs list + preview (`local-ui`, `fixture-session`), MTGA export (`1 Opt (M21) 4`), Draft Log export (19,412 chars), mobile 390x844 with no overflow.

## Gaps

| ID | Sev | Type | Evidence | Fix | Status |
|---|---|---|---|---|---|
| P04-G1 | P0 | functional | Before `/` status page only; DOM controls `[]` vs original full lobby/draft client | Clean-room embedded SPA in `src/ui.rs`, wired via `mod ui::UI_HTML` | fixed |
| P04-G2 | P1 | visual | Before purple status card vs original #202020/#333, #555 inputs, blue #003e91, red pause, 10px card tiles | Rebuilt palette/layout clean-room; no copied markup/CSS/fonts/art | fixed |
| P04-G3 | P1 | functional | No UI draft workflow before; after pack select/pick, suggestions, timer, pause/resume, WS refresh all verified | Pack grid, click/double-click pick, suggest overlay, WS+poll refresh | fixed |
| P04-G4 | P1 | functional/UX | Original Additional Session Settings; before only API text | Labelled dialog backed by `/options` (pending options for next room) | fixed |
| P04-G5 | P2 | functional | Original export buttons + GAME LOGS; before absent | MTGA/MTGO/Draft Log/CSV exports + `/api/logs` dialog with preview | fixed |
| P04-G6 | P2 | a11y/responsive | Found duplicate `id="timer"` keeping timer at "—"; fixed to `pick-timer`; DOM audit dupIds `[]`, h1=1, unlabelled `[]`, landmarks 3; a11y issues=0; 390px sw=cw=390 | Unique ids, labels/ARIA, skip link, focus-visible, aria-live, grouped labels, mobile touch sizing/2-col cards | fixed |
| P04-G7 | P3 | scope | Original community/news art, card renders, chat, bespoke boards for all alt modes | Documented clean-room limitation; text/CSS card tiles; non-booster modes launch/show state only | remaining (P3) |

## Screenshots / artifacts

- Worktree: `docs/visual-pass/parity-close-2026-12-23/` — `P04-before-local-home-{desktop,mobile}.png`, `P04-before-orig-{home,draft}-{desktop,mobile}.png`, `P04-before-orig-{draft-picked,settings}-desktop.png`, `P04-after-local-{home,draft,settings,logs}-desktop.png`, `P04-after-local-{home,draft}-mobile.png`, `P04-after-local-draft-selected-desktop.png`, `P04-after-orig-{home,draft}-{desktop,mobile}.png`, `P04-a11y/latest.json`, `P04-audit/metrics.json`, `P04-gate.out.txt`.
- Workspace shots: `/home/alvaro/.hermes/profiles/coding/cache/scratch/parity-close-2026-12-23/shots/P04-*.png`.

## Gates (exact)

`CARGO_TARGET_DIR=$PWD/target bash scripts/gate-port-p04-draftmancer.sh`:

```
== parity contract: crates/port-p04-draftmancer ==
parity: 33 rows, columns OK, statuses OK, all referenced tests present
== cargo test -p port-p04-draftmancer ==
running 33 tests
test result: ok. 33 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
== cargo build --release -p port-p04-draftmancer ==
Finished `release` profile [optimized]
== CLI smoke (actual release binary) ==
cli smoke: ok (provenance, cards, room flow, options, ready, start, suggest, pick, log/import byte-exact, stats, deck exports, pause/resume)
== HTTP + WebSocket smoke (actual release binary) ==
http+ws smoke: ok (healthz, healthCheck, UI/assets, named 404, room/pick/redaction, log/csv/stats/suggest, WS handshake/hello/ping-pong/event/named-unsupported)
== mutation battery ==
MUTATION KILLED: local bot colour weight dropped to zero
MUTATION KILLED: hidePicks no longer hides other players pools and picks
MUTATION KILLED: maxPlayers admission guard disabled
MUTATION KILLED: tournament timer ladder collapsed to zero
MUTATION KILLED: embedded draft client pick prompt removed
MUTATION KILLED: draft client double-click pick wired out
mutation kills: 6/6
P04 gate: PASS
```

Targeted Playwright gates (single-port `SERVERS=.../p04-servers.json`, `playwright-core` from scratch `node_modules_tmp`):

```
node scripts/visual-audit/a11y.js -> PASS port-p04-draftmancer issues=0; AUDITED 1 passed=1 failed=0
node scripts/visual-audit/audit.js -> PASS port-p04-draftmancer; AUDITED 1 passed=1 failed=0
```

`bash scripts/check-parity.sh`:

```
parity ok: 46 files, 816 rows, pass=678 blocked=2 out-of-scope=136
```

Parity rows changed: **P04-33 added** (`M13/M38/M30 interactive draft client UI`; pass; test `p04_ui_draft_client_workflow,smoke:http_ui_assets`); P04 total 32 → 33.

## Files changed

- `crates/port-p04-draftmancer/src/ui.rs` — new clean-room embedded HTML/CSS/JS draft client (lobby, pick grid, suggestions, deck/sideboard, settings/logs dialogs, exports, WS refresh).
- `crates/port-p04-draftmancer/src/main.rs` — replaced inline static `UI_HTML` with `mod ui; use ui::UI_HTML;`.
- `crates/port-p04-draftmancer/src/tests.rs` — added `p04_ui_draft_client_workflow` (needles, labelled controls, all modes, offline/clean-room bans, pick wiring).
- `scripts/gate-port-p04-draftmancer.sh` — 33-row expectation + interactive UI client needles.
- `scripts/mutate-p04-draftmancer.sh` — backs up `ui.rs`, adds 2 UI wiring mutations (total 6).
- `parity/P04-draftmancer.csv` — added P04-33.
- `docs/visual-pass/parity-close-2026-12-23/` — paired before/after screenshots, a11y/audit outputs and gate log.

## Remaining / notes

- P04-G7 P3: original art/card renders/community carousel and bespoke action boards for alternate formats are not copied; non-booster modes start and expose state in UI, with mode actions still driven through the existing API. All P0–P2 gaps fixed and gate-verified.
