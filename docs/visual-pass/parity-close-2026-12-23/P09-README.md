# P09 — Penny Dreadful Tools parity-close (2026-12-23)

Black-box observation: live `https://pennydreadfulmagic.com/` opened in headless Chromium through
`browser_exec` session `swarm-p09` at 1280x900 and 390x844. Desktop `computer_use` was unavailable
(X11); no upstream source/checkout was read, no sign-in/payment performed, no art/CSS/markup copied.

Observed original surfaces: Home (intro overlay, banner artwork + search, icon rail, Recent Top
League Decks, Latest Tournament Top 8, Latest Decks, Metagame, Top Cards, Tournaments, News,
Season 44, Community Stats, footer), Metagame (archetype card grid), Decks (table), Past Seasons,
League, mobile hamburger drawer.

Local changes (clean-room):
- `crates/port-p09-penny-dreadful/assets/app.css` — icon-rail + banner shell, section tables,
  intro card, archetype cards/mana bars, footer and dark-theme variables.
- `crates/port-p09-penny-dreadful/assets/app.js` — persisted dark-mode toggle, mobile drawer with
  scrim/Escape/close, persisted intro-card dismissal.
- `crates/port-p09-penny-dreadful/src/lib.rs` — nav/footer shell, home dashboard from fixture data,
  metagame archetype grid, per-route detail titles, new UI unit test.
- `scripts/gate-port-p09-penny-dreadful-tools.sh`, `parity/P09-penny-dreadful-tools.csv` (new P09-20).

Paired screenshots: `P09-before-{local,orig}-<surface>-{desktop,mobile}.png` and
`P09-after-{local,orig}-<surface>-{desktop,mobile}.png` for home, metagame, decks, seasons, league;
plus `P09-after-local-nav-mobile.png`, `P09-after-orig-nav-mobile.png`,
`P09-after-local-dark-desktop.png`, `P09-after-local-home-dismissed-desktop.png`.

Checks: a11y `PASS port-p09-penny-dreadful issues=0` (`a11y-p09/latest.json`), visual audit
`PASS port-p09-penny-dreadful` desktop 1280/1280 mobile 390/390 bad=[] (`audit-p09/metrics.json`).
