# Agent 9 — P08 phase parity-close report

- Port: P08 (phase-rs/phase) — crate `port-p08-phase`
- Branch: `parity/p08-phase`, commit `bbf83a0ba61311f0d626560346b251f50b519c50` (not merged/pushed)
- Worktree: `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p08-phase`
- Outcome: client shell/UX and functional gaps closed; gate, mutation, a11y, visual and check-parity all pass.

## Original observation (black box)

Live original `https://phase-rs.dev/` (phase.rs v0.148.0) was opened in headless Chromium
via `browser_exec` session `swarm-p08` at 1280x900 and 390x844. X11 desktop `computer_use`
was unavailable, so browser/CDP emulation was used. No upstream source was read, no
sign-in/payment, no art/fonts/CSS copied. Walked Home, Play (match setup), Online
(lobby/join/host), Draft (six modes), Decks, and the What's New modal; observed dark
starfield theme, left rail on desktop, fixed 6-item bottom nav on mobile, orange wordmark,
serif section headings, feature cards, Active Deck panel and Card Coverage Dashboard.

## Local gaps found and fixed (clean-room)

1. **P08-G1 (P1, visual/UX)** — embedded UI was a bare stacked form page; replaced with a
   dark app shell (rail + mobile bottom nav, hero, three feature cards, Active Deck,
   coverage dashboard, Early Alpha banner, provenance footer) and routed Home/Play/Online/
   Draft/Decks views while keeping every legacy form id/behaviour.
2. **P08-G2 (P1, functional)** — deck-check existed only as a file CLI; added shared
   `deck_check_requests()` and `POST /api/deck-check` (export JSON + requests array),
   plus a Decks view with card library/search, deck-check form, card import and probe tools.
3. **P08-G3 (P2, functional)** — coverage report was CLI-only; added
   `GET /api/coverage/report` and Home dashboard fed by real 24-card probe metadata
   (24/23/1, pinned 36409/30201, `full_corpus_claim=false`, P08-02/P08-13 blockers).
4. **P08-G4 (P2, UX)** — added What's New dialog (filterable honest port changelog),
   Settings dialog (working reduce-motion preference + live /info /healthz) and
   Load game state dialog (posts /api/games/{code}/import).
5. **P08-G5 (P2, a11y)** — first a11y run failed `duplicate id "replayOut" (2)`; renamed
   Draft output to `#draftOut`. Mobile audit also found two topbar buttons with hidden
   text labels and no accessible name; added `aria-label`s. Re-run 0 issues.
6. **P08-G6 (P3, visual)** — mobile visual audit failed from 130px watermark SVGs
   extending to right=393 and bottom-nav label wrap; hid watermarks below 760px and set
   nowrap `.56rem` labels. Re-run PASS with sw==cw 390.
7. **P08-G7 (P3, scope)** — original live deck/card feeds, draft pods and 23-page changelog
   are not cloned; UI states the scope/blocked rows honestly (P08-02/P08-06/P08-13).

## Files changed

- `crates/port-p08-phase/assets/index.html` (full clean-room shell/CSS/JS)
- `crates/port-p08-phase/src/main.rs` (helper refactor, `/api/deck-check`,
  `/api/coverage/report`, unit test)
- `scripts/gate-port-p08-phase.sh` (shell markers, new endpoint assertions, P08-01..19 ids)
- `parity/P08-phase.csv` (P08-09 evidence/behavior updated; new row P08-19)
- `docs/visual-pass/parity-close-2026-12-23/` (paired before/after screenshots, README,
  a11y/latest.json, audit/metrics.json)
- Workspace shots: `shots/P08-*.png` (29 PNGs)

## Gate output (exact)

```
parity rows: 19; pass=10 blocked=0 out-of-scope=9

running 19 tests
...................
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.32s

    Finished `release` profile [optimized] target(s) in 0.06s
smoke walk: p08-phase CLI + HTTP + WebSocket + /healthz + UI + codec + replay + restart restore PASS
mutation killed: viewer filter inversion leaks opponent hands
mutation killed: lightning bolt damage 3 -> 2
mutation killed: delta base-hash verification inverted
mutation killed: wire compression threshold 256 -> 0
mutation killed: card export schema check disabled
mutation kills: 5/5
P08 gate: PASS
```

A11y: `PASS port-p08-phase issues=0` (headings 6, focusables 91).
Visual audit: `PASS port-p08-phase` (desktop 1280/1280, mobile 390/390, bad=[]).
Check parity: `parity ok: 46 files, 815 rows, pass=677 blocked=2 out-of-scope=136`.

## Remaining / blocked

- P08-02 and P08-13 full card-data/coverage snapshots remain unembedded (documented).
- X11 `computer_use` unavailable; headless Chromium used for both sides.
- No merge/push performed; servers stopped.
