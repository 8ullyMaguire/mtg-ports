# Agent 15 — P33 What's in Standard parity-close report

**Port:** P33 (`whatsinstandard`) · **Crate:** `port-p33-whatsinstandard` · **Branch:** `parity/p33-whatsinstandard` · **Commit:** `e9d92b287449208184b520d7a7b8054b716cdfbf` (`feat(parity): close P33 look/feel and functional gaps (rotation timeline UI, exact next rotation, banned cards, info column)`) · **Status:** done

## Original observation method

- Live original `https://whatsinstandard.com/` opened as a strict black box in headless Chromium via `browser_exec`, session `swarm-p33`, at **1280x900** and **390x844**.
- Desktop `computer_use` was unavailable because X11 is not reachable; recorded tooling constraint. No sign-in/paywall/403; live was reachable so no Wayback/Docker fallback was needed.
- Upstream source was never inspected/read/grepped/copied. No original art/fonts/CSS/markup/fixtures copied; clean-room implementation from rendered observations only. No runtime scraping added; shipped runtime remains single Rust binary.

## Build / launch

```sh
CARGO_TARGET_DIR=$PWD/target cargo build --release -p port-p33-whatsinstandard
./target/release/port-p33-whatsinstandard --data-dir <scratch>/p33-local-8decdf/data serve --addr 127.0.0.1:18933
```

`/healthz` returned `status: ok`, `port: p33-whatsinstandard`, sets 58, bans 28, routes 19, version 0.1.0. Gate separately runs its own release/CLI/HTTP/--headless smoke.

## Surfaces walked

- Original desktop home: logo/title/subtitle, Follow the bot, Toggle recently dropped, 4 bracketed rounds, exact/rough `Legal until` labels, 33 set rows with code symbols and muted `enters in N mo.` upcoming rows.
- Original interactions: Wilds of Eldraine row expand (Scryfall + MTG Wiki links), Toggle recently dropped expand (5 sets, `Illegal since Friday, July 25, 2025`), See rules change log expand (`2023-05-07` entry).
- Original banned cards grid (2-col image cards, reason, SCRYFALL/ANNOUNCEMENT buttons) and What is Standard sidebar (Related sets and formats, Brawl paragraph, social buttons).
- Original mobile 390x844 header/list/bans (no overflow; title 27.85px one line; 350x31 stacked controls).
- Local port: desktop/mobile home, set expansion, recently dropped, bans/info, changelog, Follow the bot markup, error/empty states, `/about`, static assets, API routes.
- Local API checks: `/api/rotation` (now exact `2027-01-29T00:00:00.000` + `Friday, January 29, 2027`), `/api/v6/standard.json`, `/api/v6/schema.json`, `/healthz`.

## Gaps found and closed

| ID | Sev | Type | Evidence → fix | Status |
|---|---|---|---|---|
| P33-G1 | P0 | Visual/layout | Before local was cream card/pill UI with extra buttons, no bracketed timeline/header structure. Rewrote embedded HTML/CSS/JS clean-room: white page, header grid/logo, bordered list groups, two-column bracketed rounds, centered dates, muted upcoming rows. | closed |
| P33-G2 | P0 | Functional/date | Local round 1 said `early 2027`; live says `Legal until Friday, January 29, 2027`. Added `infer_next_rotation_exact` so earliest undropped round inherits next known exact set enter date while retaining rough quarter; regression test added. `/api/rotation` now emits exact `2027-01-29T00:00:00.000`. | closed |
| P33-G3 | P1 | Functional relative labels | Upcoming rows showed raw dates + `Standard set`/`Uncodename set`; live shows muted names with `enters in 1 mo.`/`3 mo.`/…/`11 mo.`. Rounded month/year relative labels (`relative_to`) + `relativeEnter`; test covers 1/3/5/7/9/11 months. | closed |
| P33-G4 | P1 | Functional/set rows | No per-set expandable links or symbol visual. Added clean-room code badges as symbol substitutes and native details expansion with Scryfall/MTG Wiki links matching observed URL patterns. | closed |
| P33-G5 | P1 | Visual/functional bans | Before text/badge rows; live two-column image cards with reason + uppercase SCRYFALL/ANNOUNCEMENT buttons. Added image cards from existing fixture `cardImageUrl` (alt text, fallback) + outbound buttons; after geometry 259x519 cards at x79/gutter 24px. | closed |
| P33-G6 | P1 | Functional/info column | Info sidebar sections/Related sets/changelog content missing. Added clean-room paraphrased What is Standard sidebar, tooltip markers, Related sets and formats, full-width See rules change log + revealed 2023-05-07 entry, social links; aria wired. | closed |
| P33-G7 | P2 | Visual/header controls | Missing logo/emoji title/Follow the bot/social links; extra parity subtitle. Added clean-room SVG logo, observed title/subtitle, Follow the bot details dropdown (Mastodon/Twitter), text social links (brand art not copied). | closed |
| P33-G8 | P2 | Responsive/mobile | Before mobile title wrapped and controls mismatched. Added responsive h1 `calc(1.375rem + 1.5vw)`, 16px page padding, 350x31 stacked controls, breakpoints. After metrics match: h1 x16 y32 w358 h33 fs27.85 lh33.42; subtitle y81; buttons x20 w350 h31 y125/164; doc width 390 no overflow. | closed |
| P33-G9 | P2 | A11y/states | Added single h1 + sequential headings, labels/aria, alt text, focus-visible outlines, hidden live error region, clean empty/error states. `a11y.js` PASS issues=0. | closed |
| P33-G10 | P3 | Parity CSV evidence | Updated P33-02/04/05/07 to match corrected UI/behavior. `check-parity.sh` passes. | closed |
| P33-REMAIN-1 | P3 | Clean-room limitation | Upstream uses its symbol icon font and brand social/logo art; clean-room rules forbid copying. Substituted monospace code badges and text links. No functional gap. | accepted-limitation |

## Paired screenshots (worktree `docs/visual-pass/parity-close-2026-12-23/`, copied to workspace `shots/`)

- Local before: `P33-before-local-home-desktop.png`, `P33-before-local-home-mobile.png`, `P33-before-local-bans-desktop.png`
- Original before: `P33-before-orig-home-desktop.png`, `P33-before-orig-home-mobile.png`, `P33-before-orig-bans-desktop.png`
- Local after: `P33-after-local-home-desktop.png`, `P33-after-local-home-mobile.png`, `P33-after-local-sets-desktop.png`, `P33-after-local-dropped-desktop.png`, `P33-after-local-dropped-mobile.png`, `P33-after-local-about-desktop.png`, `P33-after-local-bans-desktop.png`, `P33-after-local-bans-mobile.png`, `P33-after-local-changelog-desktop.png`
- Original after: `P33-after-orig-home-desktop.png`, `P33-after-orig-home-mobile.png`, `P33-after-orig-sets-desktop.png`, `P33-after-orig-dropped-desktop.png`, `P33-after-orig-dropped-mobile.png`, `P33-after-orig-about-desktop.png`, `P33-after-orig-bans-desktop.png`, `P33-after-orig-bans-mobile.png`, `P33-after-orig-changelog-desktop.png`

## Scores

- Visual: **0.93/1.0** — desktop geometry within a few px of observed original (h1 x175 y32 w1024 h48; rounds y143/603/1063/1523 h436/436/436/412 vs orig h436/436/436/409; bans/info headings y1959 vs 1956; ban card 259x519 at x79). Mobile matches header/button metrics; page height 11974 vs orig 12081.
- Functional: **0.96/1.0** — exact next rotation inference, relative month rounding, expandable set links, toggles, bans, info, changelog, error/empty states all verified.
- A11y: **1.0/1.0** — `a11y.js` PASS issues=0 (headings=4, focusables=96; visible focus outline).
- Notes: Clean-room code badges replace upstream symbol font; text social links replace brand icon art; info prose paraphrased. Original before/after home screenshots are identical because live original was unchanged.

## Parity rows

Changed **P33-02, P33-04, P33-05, P33-07** (behavior/evidence/test refs; no new rows; 10 rows remain pass=9 out=1).

## Gate outputs (exact)

### Gate script

```
== parity matrix ==
parity rows: 10; pass=9 blocked=0 out=1
  out-of-scope: P33-08 -> No upstream client-library surface exists to port; upstream mobile app and Firebase functions are out of scope (social p
== fixture hashes ==
b7c105314b19c71fdfdd6d5df12abd80fee4c0eddf46fb8c646fef21ce308177  crates/port-p33-whatsinstandard/fixtures/internal.json
10046f14ba500e2197e001c1d21dac5878831f1827d3eb8d7f5ea49a72825f3f  crates/port-p33-whatsinstandard/fixtures/schema.json
135084dae37a2ebe6fbf2709b8fa638afff448e08c021b73b21a6c325ae5104d  crates/port-p33-whatsinstandard/fixtures/standard.expected.json
d2fc4adf497a9b3803819ca632c3e846dee6bfaffb1c9508c66ac163ea17bc7d  crates/port-p33-whatsinstandard/migrations/0001_init.sql
== unit tests ==
running 10 tests
..........
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
== release build ==
Finished `release` profile [optimized] target(s)
== CLI smoke (actual release binary) ==
CLI smoke PASS (standard bytes, schema, status, sets/rounds/rotation/bans, import/export, provenance, errors)
== HTTP smoke (actual release binary) ==
HTTP smoke PASS (API v6 bytes, schema, status, rotation, UI/assets, errors, import/state, provenance, perms)
HTTP restart persistence PASS
== mutation battery ==
mutation killed: exact date boundary uses strict < instead of <=
mutation killed: rough quarter month shift (Q1 becomes February)
mutation killed: relevant rounds keep only one unreleased round
mutation killed: rounds sorted newest-first
mutation killed: ban set-code filter inverted
mutation killed: mythic symbol rarity URL replaced with common
mutation killed: early quarter humanized as late
restored source sha256: 88fd8674c69d94d0e99d644984f730a11ec590fd7af89ac18a82fadf4c4106d7
mutation battery: 7/7 killed
P33 gate: PASS
```

### Mutation battery script (`scripts/mutate-p33-whatsinstandard.sh`)

```
mutation killed: exact date boundary uses strict < instead of <=
mutation killed: rough quarter month shift (Q1 becomes February)
mutation killed: relevant rounds keep only one unreleased round
mutation killed: rounds sorted newest-first
mutation killed: ban set-code filter inverted
mutation killed: mythic symbol rarity URL replaced with common
mutation killed: early quarter humanized as late
restored source sha256: 88fd8674c69d94d0e99d644984f730a11ec590fd7af89ac18a82fadf4c4106d7
mutation battery: 7/7 killed
```

### Targeted a11y (`scripts/visual-audit/a11y.js` against local server)

```
PASS port-p33-whatsinstandard issues=0
AUDITED 1 passed=1 failed=0
```

### Targeted visual (`scripts/visual-audit/audit.js` against local server)

```
PASS port-p33-whatsinstandard
AUDITED 1 passed=1 failed=0
```

### Parity check

```
parity ok: 46 files, 815 rows, pass=677 blocked=2 out-of-scope=136
```

## Blocked / escalation

- **Blocked:** none. Live original reachable; X11 desktop tooling unavailable but browser_exec headless Chromium covered both original and port.
- **Escalation:** none. Committed only in assigned worktree on `parity/p33-whatsinstandard`; **not merged/pushed**. All local servers stopped.
