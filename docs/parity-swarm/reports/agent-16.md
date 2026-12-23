# Agent 16 — P09 Penny Dreadful Tools (parity-close 2026-12-23)

**Outcome:** PASS — P09 shell and home functional/visual gaps closed clean-room on branch
`parity/p09-penny-dreadful`, commit `f454da7abd0bd0c53723f56eea4846cdde069ec9` (not merged/pushed).
All documented local-first limitations remain explicitly out of scope.

## Original observation (black box only)

Opened `https://pennydreadfulmagic.com/` in headless Chromium (`browser_exec`, session `swarm-p09`)
at 1280x900 and 390x844. Desktop `computer_use` was unavailable (X11 not reachable). No upstream
source/checkout was read; no login/payment; no art/CSS/markup copied.

Observed rendered original:
- First visit: dismissible intro panel ("Penny Dreadful…", FAQ links, `Learn more`,
  `Don't show me this again`) over the page.
- Shell: 120px icon-over-label rail (HOME active pill, METAGAME, LEAGUE, COMPETITIONS, RESOURCES,
  ABOUT, DARK MODE moon toggle at bottom), dark maroon fantasy banner with `Penny Dreadful Magic`
  title and typeahead `Search`, mobile hamburger drawer with scrim, multi-column footer.
- Home order: Recent Top League Decks, Latest Tournament Top 8, Latest Decks, Metagame, Top Cards,
  Tournaments/calendar, News, Season 44 (legal cards), Community Stats.
- `/metagame/`: bordered archetype card grid (uppercase name, meta share, colour bar, deck count,
  key cards/description). `/decks/`: paginated table (COLUMNS/COLORS/NAME/PERSON). Also walked
  `/seasons/`, `/league/`, mobile nav drawer.

## Gaps found and fixed

| ID | Sev | Type | Gap (before evidence) | Fix |
|----|-----|------|-----------------------|-----|
| P09-G1 | P1 | visual/structural | Local shell was a generic cream portal: boxed hero card, grouped text-link sidebar, duplicate inline search | Clean-room icon rail with submenus, dark gradient banner + clean-room card motif + Search, utility bar and footer; removed duplicate home search form |
| P09-G2 | P1 | visual/functional | Home was one stats card + quick links; no original-style sections | `render_home()` now renders Recent Top League Decks, Latest Tournament Top 8, Latest Decks, Metagame, Top Cards, League & Tournaments, Recent Activity, Season 44 and Community Stats using only existing local fixture methods |
| P09-G3 | P2 | visual | `/metagame` was a flat table | Archetype card grid with mana-colour bars, share %, deck count, description and key cards from local metagame JSON |
| P09-G4 | P2 | ux/functional | No intro card, dark-mode toggle or mobile drawer | Added clean-room intro card with persisted dismissal, persisted dark-mode toggle (`aria-pressed`), off-canvas mobile drawer with scrim/close/Escape and `aria-expanded/controls` |
| P09-G5 | P2 | a11y/visual | Mobile nav was 15 wrapped pill links; raw tables lacked scroll containers | Scroll-contained tables, responsive cards, `focus-visible`; a11y 0 issues and visual audit 0 bad/overflow |
| P09-G6 | P3 | ux | Detail routes (`/deck/1`, `/person/…`, `/archetype/…`, `/logs/1`) rendered fallback h1 "Penny Dreadful" | `path_title()` now returns Deck/Season/Competition/Archetype/Person/MTGO log match/Format titles |
| P09-G7 | P3 | scope | Original has live card art, live feeds and large community corpus; port is local-first fixtures only | Left out of scope honestly; kept footer/README limitation note; no art/markup/data copied and no runtime scraping added |

## Files changed

- `crates/port-p09-penny-dreadful/assets/app.css` — shell, rail, banner, intro card, section tables, archetype cards/mana bars, footer, light/dark tokens.
- `crates/port-p09-penny-dreadful/assets/app.js` (new) — theme toggle, mobile drawer (scrim/Escape/close), intro dismissal.
- `crates/port-p09-penny-dreadful/src/lib.rs` — nav/footer shell, `render_home()`, archetype grid, `mana_bar()`, detail titles, `ui_shell_home_sections_and_controls` test (16 tests total).
- `scripts/gate-port-p09-penny-dreadful-tools.sh` — shell/home/JS/CSS assertions, parity row count 20.
- `parity/P09-penny-dreadful-tools.csv` — added `P09-20` (pass); 0 rows changed.
- `docs/visual-pass/parity-close-2026-12-23/` — 60 paired before/after PNGs, `a11y-p09/`, `audit-p09/`, `P09-README.md`.
- Workspace evidence: `~/.hermes/profiles/coding/cache/scratch/parity-close-2026-12-23/shots/P09-*.png` (60) + `shots/P09-a11y/`.

## Gate (exact observed output, `CARGO_TARGET_DIR=$PWD/target bash scripts/gate-port-p09-penny-dreadful-tools.sh`)

```
parity rows: 20; pass=20 blocked=0 out=0
fixture hashes: (printed 9 files; app.css 79a181b6…, app.js 625bd66f…)
running 16 tests
................
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.08s
    Finished `release` profile [optimized] target(s) in 0.06s
CLI smoke: status/seasons/legal/history/rotation/leaderboard/trophies/metagame/matchups/person/achievements/logs/bot/search/formats/export/import/admin/deck/vote/comment PASS
HTTP smoke: health/seasons/legal/rotation/leagues/leaderboard/metagame/matchups/people/person/achievements/decks/vote/comments/admin/logs/bot/search/formats/import-export/UI/assets/404 PASS
mutation kills: 6/6
P09 gate: PASS
```

Mutation battery (run inside gate, `scripts/mutate-p09-penny-dreadful-tools.sh`): 6/6 kills —
negate season ban precedence, negate addition legality, wrong trophy threshold, flip matchup winner
comparison, break MTGO cast parser, raise archetype key-card threshold.

## A11y / visual / parity

- A11y (`scripts/visual-audit/a11y.js`, `OUT_DIR=…/a11y-p09`, `NODE_PATH=…/node_modules_tmp/node_modules`):
  `PASS port-p09-penny-dreadful issues=0` · `AUDITED 1 passed=1 failed=0` (headings 15, focusables 128).
- Visual (`scripts/visual-audit/audit.js`, `OUT_DIR=…/audit-p09`):
  `PASS port-p09-penny-dreadful` · desktop sw/cw `1280/1280` bad `[]` · mobile `390/390` bad `[]` · h1 `Penny Dreadful Magic`.
- Browser re-drive (local, headless Chromium): all 27 primary routes had 1 visible h1, `main`
  landmark, labeled inputs, no horizontal page overflow (sw==cw 390); intro dismissal and dark mode
  persisted across navigation; mobile drawer opens/closes with scrim/Escape; submitted deck →
  `/deck/10` classified `red-burn`; vote 0→1; comment listed; `/search?q=bolt` finds Lightning Bolt;
  bot run returns JSON; admin inputs labeled.
- `bash scripts/check-parity.sh`: `parity ok: 46 files, 817 rows, pass=679 blocked=2 out-of-scope=136`.

## Remaining / blocked

- X11 desktop `computer_use` unavailable → original and local observed via headless Chromium only.
- Original's full live card art/card pool/community feeds are not cloned (clean-room/local-first
  scope, P09-G7); all other observed shell/home/metagame parity gaps are fixed with paired evidence.
- No merge/push performed, as instructed.
