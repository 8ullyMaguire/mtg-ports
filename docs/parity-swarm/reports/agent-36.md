# Agent 36 — P45 Ironsmith parity close

- **Port:** P45 (Ironsmith) · crate `port-p45-ironsmith`
- **Worktree / branch:** `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p45-ironsmith` · `parity/p45-ironsmith`
- **Commit:** `5eb73d3195c10bf572dc5741aadcb7279fca3f65` (not merged, not pushed)
- **Original:** live black-box observation of `https://chiplis.com/ironsmith/` (headless Chromium `swarm-p45`, 1280x900 + 390x844); no upstream source read.

## What changed

| Gap | Sev | Before → After | Status |
|---|---|---|---|
| P45-PC-G1 | P0 | Light flat form prototype with text chips → dark gold-trimmed table shell, seat HUDs/life badges, face-up card fan (mana pips, type, P/T, oracle text), hidden opponent hand backs, battlefield wells, zone piles, stack rail, floating hover/focus preview | fixed |
| P45-PC-G2 | P1 | 12 raw snake_case phase chips → 8 grouped phase chips with stop-mode cycling (No stop / If I can act / Every time), 5 combat substeps, phase explanation from `/api/help`, END TURN (browser: TURN 1 precombat_main → TURN 2 untap, priority Bob) | fixed |
| P45-PC-G3 | P1 | All setup/settings/deck/lobby controls inline → Menu dialog with Play/Table/Settings/Developer tabs, keyboard tab nav, Escape/backdrop close, focus restore, Lobby/Build entry buttons | fixed |
| P45-PC-G4 | P1 | Opponent hand rendered as named actionable cards → face-down card backs with hidden-hand label; playing-as Bob verified (Alice 7 backs, Bob 7 face-up) | fixed |
| P45-PC-G5 | P2 | Redesign a11y audit found 7 contrast issues (1.45–2.51 ratios; background shorthands reset solid colour) → `background-image` + solid `background-color`; a11y now `issues=0` | fixed |
| P45-PC-G6 | P2 | Nowrap toolbar overflowed mobile (sw=547 vs cw=390) → wrap at ≤720px; mobile sw=cw=390 table and menu, zero overflowing elements | fixed |
| P45-PC-G7 | P2 | Turn/priority only in raw status line → turn strip `TURN n`, `<player> — PRIORITY`, `<player> active` + phase explanation | fixed |
| P45-PC-G8 | P3 | 33 parity rows, no rows for menu/card faces/stops/zones; README/NOTICE stale → 4 new rows `P45-34..37`, 6 rows updated, docs corrected; 37 rows pass=34 blocked=2 out=1 | fixed |

## Evidence

- Parity file `parity/P45-ironsmith.csv`: 4 rows added (`P45-34` menu tabs, `P45-35` card faces/preview/hidden hand, `P45-36` phase stops/END TURN, `P45-37` zone piles); `P45-05/07/08/09/31/32` updated.
- Screenshots in `docs/visual-pass/parity-close-2026-12-23/` (23 files: 11 before, 12 after) and copied to `.../parity-close-2026-12-23/shots/P45-*.png`; a11y + audit outputs in `a11y-p45/` and `audit-p45/`; gate log in `gate-p45.log`.
- Browser DOM facts: desktop sw=1280/cw=1280/sh=900, mobile sw=390/cw=390/sh=1821; 7 hand cards, 7 opponent backs, 8 phase chips; hover preview rendered `Goblin Raider / 1 / R / Creature — Goblin Warrior / ... / 2/2`; tree zone click → `Bob's Graveyard (0) Empty.`; library click → `Bob's Deck — 33 cards (order hidden).`; stop cycle Main I: `No stop` → `Stop if I can act` → `Stop every time`; Play land moved battlefield 0→1 and hand 7→6; menu tabs switched Play/Table/Settings/Developer and Escape closed; `playingAs=1` gave local BOB 7 face-up, opponent 6 backs.

## Gates

- **Gate:** PASS — `bash scripts/gate-port-p45-ironsmith.sh` rc=0; 37 parity rows pass=34 blocked=2 out=1; **29 unit tests pass**; release build; wasm32 exports verified (1,392,820 bytes, `memory,p45_alloc,p45_call,p45_free,p45_last_len`); CLI+HTTP+UI+wasm+provenance smoke walk PASSED; final line PASS.
- **Mutation:** PASS — 14/14 killed by gate's mutation battery; `lib.rs` sha256 restored `8bf479e1…`; `engine.rs` restored `f2674ff8…`.
- **A11y:** PASS — `scripts/visual-audit/a11y.js`: `PASS port-p45-ironsmith issues=0`, `AUDITED 1 passed=1 failed=0`.
- **Visual:** PASS — `scripts/visual-audit/audit.js`: `PASS port-p45-ironsmith`, `AUDITED 1 passed=1 failed=0`.
- **check-parity:** PASS — `parity ok: 46 files, 842 rows, pass=705 blocked=3 out-of-scope=134`.

## Scores

- Visual **7/10** — strong structural match (dark table, seats, hand backs, card anatomy, pips, zone piles, phase track, menu tabs); no upstream card art/illustrations copied; inspector/log sidebar and authored 36-card set are local-specific.
- Functional **9/10** — auto-start, preview, zones, phase stops, Play land, END TURN, seat switch, menu tabs all exercised live; 29 tests green.
- A11y **9/10** — audits green, labels/focus visible; dense controls below 44px ideal.

## Blocked / not claimed

- **P45-25** (WebRTC P2P + LAN discovery) and **P45-30** (verified mental-poker/ZKP mode) remain **blocked**. Original Lobby sheet shows Peer-to-peer and TRUSTED/VERIFIED options, but black-box UI observation cannot resolve the protocol/security implementation; port keeps local HTTP long-poll relay + plain SHA-256 timeout certificates. Not fabricated.
- Original **Menu Table/Settings/Developer** panes did not switch under programmatic clicks; duplicate Play-tab shots were deleted and those panes are not claimed.
- Original **mobile preview** click could not be captured reliably (local page leaked); that screenshot was deleted. Initial mobile load shows the “We're still working on the mobile version” gate; resizing an already-loaded desktop table to 390 rendered the table.
- **P45-11** drag-and-drop/alternative costs remains out-of-scope (no such authored cards).
- Desktop `computer_use`/X11 unavailable; all captures used `browser_exec` headless Chromium.
