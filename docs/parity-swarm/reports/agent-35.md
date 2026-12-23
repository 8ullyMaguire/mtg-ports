# Agent 35 — P13 Best MTG Deck parity close

- **Port / crate / branch:** P13 · `port-p13-best-mtg-deck` · `parity/p13-best-mtg-deck`
- **Worktree:** `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p13-best-mtg-deck`
- **Commit:** `da58f18f967c014a6a05b4ca052243abdfaa7f6a` (not merged, not pushed)
- **Original:** live `https://bestdeckforyou.pythonanywhere.com/`, observed strictly as a black box (rendered UI/forms/HTTP responses only) in headless Chromium session `swarm-p13` at 1280x900 and 390x844. X11 `computer_use` unavailable; pythonanywhere occasionally exceeded the 5s CDP timeout so POST result pages were also fetched with `curl` and read as rendered HTML/text. No upstream source/checkouts/assets read or copied; never signed in or paid.

## What changed

- **Shared shell (`src/http.rs`, `assets/index.html`)** — clean-room reconstruction of the observed original look: sticky slate navbar (Home / Find Decks / Price Cards / Format Decklist, active state), hero jumbotron with the three CTA links, gray info/support panels, teal striped/sortable tables, Bootstrap-like buttons, wells, responsive rules, skip link, hidden page `h1`, focus-visible outlines.
- **`/sign`** — added the original `Prices in USD` and `MTGA` checkboxes with `formaction`-style switching to `/Standard/$` and `/Standard/mtga`, plus original placeholder/required/sr-only label.
- **`/Standard/{currency}`** — 13 format tier links, title table `Standard Tiers by % Price you already have`, original columns `Deck: · Value you own % · Tot price (€) · Your Price (€) · Cards you need · Tot Cards`, click sorting, query-shaped `/calc?format=..&deck=..&currency=..` links; USD headers; **MTGA mode** with Arena-only tabs and `Mythics · Rare · Uncommon · Common · Cards you need · Tot Cards`. Invalid currency returns 404.
- **`/calc`** — original summary table, `Card · # you have / # you need · Price For You · Tot Price · Wildcards`, deckbox.org card links, sideboard table, MTGA well (Mythic/Rare/Uncommon/Common wildcard order + plain-text import list), Paper well with cost sentence and missing-card list; `currency=mtga` hides Paper and the money header row.
- **`/value` + `/value_result`** — Price Cards form matching original, `Cards Not Recognised` table, `Your Collection is worth N €` summary and original card-value columns.
- **`/decklist_formatter`** — Deck Info fieldset (Deck Name, Player Name, Event Name, Player Role with Top 4/Top 16, Note Redazione), Deck List, Clear Deck, Parsed Input (lowercased, sideboard red), Translate &amp; Format, BBcode Deck textarea and Copy BBCode; local clean-room HTML preview/Mistakes retained in a collapsed details block.
- **Gate + parity** — gate assertions updated to the new original-parity behaviors; P13-11 CSV evidence updated (14 rows unchanged).

## Gaps closed

| ID | Sev | Gap | Status |
|----|-----|-----|--------|
| P13-G1 | P1 | Raw dev-console home/legacy pages vs original Bootstrap-style shell/nav/hero/panels/teal tables | fixed |
| P13-G2 | P1 | `/sign` lacked USD+MTGA options; format page had no MTGA wildcard mode/USD labels | fixed |
| P13-G3 | P1 | Format result lacked tier links, original columns, sorting and query calc links; stray `€` in cards cell | fixed |
| P13-G4 | P1 | `/calc` lacked original columns/deckbox links/MTGA well copy/Paper section | fixed |
| P13-G5 | P1 | Formatter differed from original layout/labels; missing Clear Deck, Parsed Input, Copy BBCode | fixed |
| P13-G6 | P2 | Value result wording/tables differed (`Unrecognized`, totals layout) | fixed |
| P13-G7 | P2 | Mobile overflow 495px format / 463px calc; missing h1, labels, low-contrast tokens | fixed |
| P13-G8 | P3 | Live original lists Timeless and 404s Penny; synthetic fixtures list Penny and omit Timeless (also live 36 decks/prices vs 15 fixture decks) | open, documented scope drift |

## Verification

- **Build:** `CARGO_TARGET_DIR=$PWD/target cargo build --release -p port-p13-best-mtg-deck` — Finished release.
- **Gate (`scripts/gate-port-p13-best-mtg-deck.sh`, exit 0):** parity rows 14 (pass 10, blocked 0, out-of-scope 4); fixture hashes verified; 10 tests pass; CLI version/single-binary/PATH check; CLI walk PASS; healthz PASS; HTTP walk PASS; restart persistence PASS; smoke walk PASS; **P13 gate: PASS**.
- **Mutation (`scripts/mutate-p13-best-mtg-deck.sh`):** 5/5 killed — basic land injection count, cards-needed accounting, collection tab cleaning, arena wildcard accounting, deck formatter title exceptions.
- **Parity check:** `bash scripts/check-parity.sh` — `parity ok: 46 files, 836 rows, pass=697 blocked=3 out-of-scope=136`.
- **Re-drive (browser):** local home collection form produced ranked overview rows; formatter form produced HTML/BBCode/mistakes; value form returned totals; sign checkbox action sequence verified `€ → /Standard/$ → /Standard/mtga → /Standard/$ → €`; format table sort toggled `[Dimir Rogues, Mono-White Aggro]` → desc `[Mono-White Aggro, Dimir Rogues]`; formatter POST rendered Parsed Input + BBCode Deck + Copy BBCode.
- **Mobile/a11y DOM audit (16 local states, 1280x900 + 390x844):** overflow false everywhere (format/calc now 390/390), `h1` present each page, 0 unlabeled controls, skip link/landmarks/aria-current/aria-live present, focus-visible CSS, min sampled text contrast **4.63:1**. Saved `docs/visual-pass/parity-close-2026-12-23/P13-a11y-final.json`.

## Evidence

- Worktree `docs/visual-pass/parity-close-2026-12-23/`: before/after local + orig screenshots for home, sign, value, formatter, format, calc, plus format-mtga/format-usd and formatter-result local, and `P13-a11y-final.json`.
- Workspace `shots/`: 54 `P13-*` files copied.
- `after-orig-calc-*` are identical copies of `before-orig-calc-*` because the original calc state was unchanged; other original surfaces were recaptured after fixes.

## Remaining / notes

- P13-G8 documented drift (Timeless vs Penny, live deck count/prices vs synthetic fixtures) intentionally not changed because fixtures are synthetic, sha256-pinned and part of the documented parity scope.
- No Playwright a11y/visual script run this pass; browser DOM checks were used (permitted by the brief as an alternative) and raw data saved.
