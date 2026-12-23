# Agent 11 — P19 MTG Desktop Companion parity close

- Port: P19 / crate `port-p19-mtgdesktopcompanion`
- Branch: `parity/p19-mtgdesktopcompanion` (worktree `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p19-mtgdesktopcompanion`)
- Commit: `1a5737915ad63de64308b46506b54fce4525a631` (not merged, not pushed)

## Original observed (black box)

Packaged release `nicho92/MtgDesktopCompanion` **2.62** run headless as a black box; upstream source never read.
X11 `computer_use` unavailable, so the Swing desktop app was seen only via the vendor's public screenshots
(`www.mtgcompanion.org`), and the real UI was the original's own bundled **Web UI Server** (Jetty, port 18080)
plus its JSON API (port 8080) driven in headless Chromium session `swarm-p19` at 1280x900 and 390x844.
Needed `JAVA_HOME=/usr/lib/jvm/java-27-openjdk` (Java 21 failed on class version 69) and ports moved off 80/443
in its generated conf (non-root could not bind :80).

Observed original look: Material-dashboard shell — grey `#f0f2f5` page, fixed 250px dark sidebar with grouped
nav (STOCKS: Cards/Sealed/Mass modification; DECKS: Decks/Decks Import; WEBSHOP: Transactions/Product Import/
Transactions Import/Stocks Sync; ADMINISTRATION: Administration), sticky topbar with `Pages / <title>` breadcrumb
and `Search card...` box, white 12px-radius cards with coloured header bars, KPI stat-card rows, DataTables
(`Show N entries`, `Filter`, `Showing X to Y of Z entries`, Previous/Next), trademark footer.
Pages walked: collections, sets, dashboard, decks, stocks, alerts, admin, sealeds, deckImport, transactions.

## What changed (clean-room, worktree only)

- `assets/index.html`, `assets/style.css` — rebuilt embedded UI as a sidebar-shell app: dark fixed sidebar with
  grouped nav + active link (`data-active` + `aria-current`), sticky topbar breadcrumb and global search, mobile
  hamburger drawer (scrim + Escape), pink-gradient card headers, white 12px-radius cards, KPI stat rows,
  AA-safe palette (`#c2185b/#8e0f47`, ink `#344767`, muted `#5a6376`), trademark footer, page-visibility CSS,
  tables in their own cards above the manage forms, `.dt` scroll containers, no external URLs.
- `assets/app.js` — self-hosted data tables (row filter, Show 10/25/50/100 entries, Showing X to Y of Z,
  Previous/Next) with focus-preserving re-render; KPI updates; `/search?q=` deep link from the topbar search;
  auto-load of prices/accounts/trades/store/orders/stats on page entry; drawer toggle; preserved `/`, `g+key`,
  `n`, Escape shortcuts.
- `src/main.rs` — `OriginalUri`-aware `/` and `/*page` handlers; `UI_PAGES` / `render_ui_page()` server-render
  `<body data-page>`, `%PAGE_TITLE%` and the single active nav link for 10 routes.
- `src/tests.rs` — new `p19_ui_page_shell_navigation_and_stat_cards` (route/title/active nav/h1/skip link/no
  external URLs/KPI ids/table tokens); 11 tests total.
- `docs/visual-pass/parity-close-2026-12-23/` — before/after screenshots (local + original), a11y/visual JSONs,
  original page audit batches. 26 P19 shots copied to workspace `shots/`.

## Gaps

| id | sev | type | status | summary |
|----|-----|------|--------|---------|
| P19-G1 | P1 | visual/UX | fixed | Dashboard shell (sidebar, topbar, cards, footer, per-route page) replaces single long cream/purple document |
| P19-G2 | P2 | functional/visual | fixed | DataTables-style filter/paging/entry-count controls |
| P19-G3 | P2 | UX | fixed | topbar global search + `/search?q` deep link; shortcuts kept |
| P19-G4 | P2 | visual/functional | fixed | KPI stat cards on collection/stock; tables above forms |
| P19-G5 | P2 | a11y/mobile | fixed | mobile hamburger drawer with scrim/Escape; removed headless-stalling transition |
| P19-G6 | P3 | policy limitation | open | original CDN fonts/icons/Chart.js cannot be copied or loaded (gate forbids external URLs) |
| P19-G7 | P2 | scope | open | original extra surfaces (Sets, Announces, Webcam, Wallpaper, Customs, Wizard, Mass modification, Product/Transactions Import, Stocks Sync) not implemented; gate pins 17 CSV rows |

No parity rows added or changed (`parity/P19-mtgdesktopcompanion.csv` stays 17 rows: 16 pass, 1 out-of-scope
P19-17) because the gate hard-asserts exactly `P19-01..P19-17`.

## Gates (all run in the worktree)

- `scripts/gate-port-p19-mtgdesktopcompanion.sh` → **PASS** (release build; 11 tests; CLI smoke PASS; HTTP smoke:
  `routes=47`, `GET / + /app.js + /style.css + 9 section pages: ok (no external URLs)`; mutation 10/10; parity 17 rows).
- `scripts/mutate-p19-mtgdesktopcompanion.sh` → 10/10 killed, source sha256 restored `5727219d…a90`.
- `scripts/visual-audit/a11y.js` → `PASS port-p19-mtgdesktopcompanion issues=0`; adapted to all 9 routes →
  9/9 pass at 1280x900 and 9/9 pass at 390x844.
- `scripts/visual-audit/audit.js` → `PASS`; adapted to all 9 routes → 9/9 pass (no overflow at 390 or 1280).
- `scripts/check-parity.sh` → `parity ok: 46 files, 814 rows, pass=676 blocked=2 out-of-scope=136`.

## Browser re-drive evidence

- Collection filter `Lightning` → `Showing 1 to 1 of 1 entries`, clear → 6 entries; length 25 accepted.
- Topbar search `type:creature cmc<=3` → `/search?q=type%3Acreature%20cmc%3C%3D3`, 8 matches with table controls.
- Add `Opt ELD 59 qty 2` → rows 6, copies 21, foil+etched 1, TCGPlayer valuation `$32.00`.
- Mobile 390x844: sw=cw on all 9 pages; drawer opens (`aria-expanded=true`, scrim visible) and closes via scrim
  and Escape; `g` then `p` navigates to `/prices`.
- Screenshots: `P19-after-local-collection-{desktop,mobile,mobile-nav}.png`, `-stock/-decks/-prices/-search-*`,
  paired with `P19-before-orig-*` / `P19-after-orig-collection-*`.

All servers (local 18119, original 18080/8080) stopped. No merge, no push. Desktop `computer_use` was
unavailable (no X11); that constraint is recorded above.
