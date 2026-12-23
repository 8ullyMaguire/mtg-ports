# parity-close visual pass (2026-12-23)

## P44 — XMage

Port: `port-p44-mage-xmage` (branch `parity/p44-mage-xmage`). The port is a clean-room
reference-oracle harness for magefree/mage (XMage); the user-facing XMage client/server is
out of scope (P44-01), so XMage screenshots below are reference-only and prove the original
was observed as a black box.

### Original observation (black box, packaged release)

- Release: `mage-full_1.4.63-dev_2026-11-17_18-06.zip` from the `xmage_1.4.63V2` GitHub
  release (packaged client, no upstream source read).
- Launched under `Xvfb :99 -screen 0 1280x900x24` with
  `java -Xmx2000m -Dfile.encoding=UTF-8 -jar lib/mage-client-1.4.63.jar`.
- Surfaces captured: Connect to server dialog, Deck Editor panel, Card Viewer panel.
- Mobile viewport is not applicable to the desktop Swing client; no `P44-*-orig-*-mobile.png`
  exists on purpose. `computer_use` X11 desktop was unavailable; Xvfb + `import`/`xdotool`
  were used instead.
- The original was never signed into and no data was submitted.

### Local surfaces (before / after)

Captured in headless Chromium (session `swarm-p44`) at 1280x900 and 390x844.

| Surface | Before | After |
|---|---|---|
| Dashboard | `P44-before-local-dashboard-{desktop,mobile}.png` | `P44-after-local-dashboard-{desktop,mobile}.png` |
| Comparison result | — | `P44-after-local-results-{desktop,mobile}.png` |
| History / stored snapshots | — | `P44-after-local-history-{desktop,mobile}.png` |
| XMage connect dialog | `P44-before-orig-connect-desktop.png` | `P44-after-orig-connect-desktop.png` |
| XMage Deck Editor | `P44-before-orig-deck-editor-desktop.png` | `P44-after-orig-deck-editor-desktop.png` |
| XMage Card Viewer | `P44-before-orig-card-viewer-desktop.png` | `P44-after-orig-card-viewer-desktop.png` |

### Checks run against the fixed local UI

- `scripts/visual-audit/a11y.js` — `PASS port-p44-mage-xmage issues=0` (`a11y-latest.json`).
- `scripts/visual-audit/audit.js` — desktop 1280x900 and mobile 390x844 with no horizontal
  overflow (`visual-metrics.json`).
- Populated-state DOM check: no duplicate ids, no skipped heading levels, no dangling ARIA
  references, no unlabelled controls, tables have captions and scoped headers, skip link
  visible on focus.

## P08 — phase

Original observed strictly as a black box at https://phase-rs.dev/ in headless Chromium
(X11 desktop `computer_use` was unavailable; browser_exec + CDP device emulation used).
No upstream source was read or copied; local UI is clean-room HTML/CSS/JS.

Viewports: desktop 1280x900 and mobile 390x844.

### Pairs

- `P08-before-local-home-{desktop,mobile}.png` — embedded form-only page before the shell pass.
- `P08-before-orig-{home,play,online,draft,decks,whats-new}-{desktop,mobile}.png` — original phase.rs views (What's New modal included).
- `P08-after-local-{home,play,online,draft,decks,play-table,settings,whats-new}-{desktop,mobile}.png` — rebuilt local shell/views and dialogs.
- `P08-after-orig-home-{desktop,mobile}.png` — original unchanged.
- `a11y/latest.json` — `scripts/visual-audit/a11y.js` result for port-p08-phase (0 issues).
- `audit/metrics.json` + `audit/port-p08-phase-{desktop,mobile}.png` — `scripts/visual-audit/audit.js` (no overflow, no bad elements).

Functional walk: create game, join, state viewer, pass-priority action, codec delta, lobby,
replay share/open, draft contract fixture, card search/import, deck check, 24-card probe,
load-state/settings/What's New dialogs.
