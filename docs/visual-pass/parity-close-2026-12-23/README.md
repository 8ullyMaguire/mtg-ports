# P08 phase — parity-close visual evidence (2026-12-23)

Original observed strictly as a black box at https://phase-rs.dev/ in headless Chromium
(X11 desktop `computer_use` was unavailable; browser_exec + CDP device emulation used).
No upstream source was read or copied; local UI is clean-room HTML/CSS/JS.

Viewports: desktop 1280x900 and mobile 390x844.

## Pairs

- `P08-before-local-home-{desktop,mobile}.png` — embedded form-only page before the shell pass.
- `P08-before-orig-{home,play,online,draft,decks,whats-new}-{desktop,mobile}.png` — original phase.rs views (What's New modal included).
- `P08-after-local-{home,play,online,draft,decks,play-table,settings,whats-new}-{desktop,mobile}.png` — rebuilt local shell/views and dialogs.
- `P08-after-orig-home-{desktop,mobile}.png` — original unchanged.
- `a11y/latest.json` — `scripts/visual-audit/a11y.js` result for port-p08-phase (0 issues).
- `audit/metrics.json` + `audit/port-p08-phase-{desktop,mobile}.png` — `scripts/visual-audit/audit.js` (no overflow, no bad elements).

Functional walk: create game, join, state viewer, pass-priority action, codec delta, lobby,
replay share/open, draft contract fixture, card search/import, deck check, 24-card probe,
load-state/settings/What's New dialogs.
