# Agent 1 — P05 EDHREC parity-close report

- **Port**: P05 · crate `port-p05-edhrec` · branch `parity/p05-edhrec`
- **Commit**: `5af5c7f9ca5c4e7624d849e31b23a206fefd8e51` (`feat(parity): close P05 look/feel and functional gaps (structured SPA UI, filter propagation, per-page titles, a11y fixes)`)
- **Worktree**: `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p05-edhrec` (no merge/push; servers stopped)
- **Original**: live `https://edhrec.com/` observed strictly black-box via `browser_exec` headless Chromium session `swarm-p05` at 1280x900 and 390x844; desktop `computer_use` unavailable (X11 unreachable); no upstream source inspected or copied.

## Result

Gate **PASS**. 18 / 18 parity rows pass, 12 / 12 unit tests pass, CLI smoke 20 commands + import/export/provenance PASS, HTTP smoke PASS, mutation kills 5 / 5. Playwright `a11y.js` PASS 0 issues; `audit.js` PASS desktop + mobile; `check-parity.sh` PASS (46 files, 813 rows, pass=675 blocked=2 out-of-scope=136).

## Gaps

| ID | Severity | Gap | Status |
|---|---|---|---|
| P05-G1 | P1 | Commander Tags/Budgets/Brackets/Savedates panels rendered raw JSON (`{"+1/+1 counters":2,...}`) | fixed — tables, chips, bars, ranked lists |
| P05-G2 | P1 | Repeated commander navigation appended duplicate `#commander-summary` (3 after 3 clicks) | fixed — single static summary node |
| P05-G3 | P1 | Search output was raw JSON, three 68px placeholder sections, no overview/routed views | fixed — full SPA router and populated views |
| P05-G4 | P1 | Header was a 141px dark gradient with system font; palette/typography off from original's #292f35 header + Roboto + lavender body + teal accent | fixed — clean-room restyle |
| P05-G5 | P1 | During after-drive, `/commanders/{slug}` populated heading/tabs but kept commander section hidden and home sections visible | fixed — route calls `showSections(["commander-section"])` |
| P05-G6 | P2 | budget/theme/salt filters did not propagate to sub-resource panels and global decks/high-synergy routes | fixed — filter parsing/propagation in Rust handlers + tests + parity P05-17 |
| P05-G7 | P2 | `/search` returned JSON on HTML navigation; no skip link/main landmark; no keyboard tablist; no mobile nav | fixed — HTML fallback, a11y landmarks, roving tabindex with arrows/Home/End, mobile Menu toggle |
| P05-G8 | P2 | All routes shared one title; original has per-page titles | fixed — `setTitle()` per route/entity |
| P05-G9 | P3 | Original shows card art/price tickers; port uses typed cards + mana pips | left-accepted (clean-room, no original art copied) |
| P05-G10 | P3 | Original cookie-consent modal (316 partners), editorial/newsletter/Patreon/games surfaces | left-accepted (third-party consent / out of scope for local stats tool) |

## Files changed

- `crates/port-p05-edhrec/assets/index.html`, `assets/app.js`, `assets/style.css` — routed structured SPA, overview, commander/card/deck/tag/top/high-synergy/combos/provenance views, filters, keyboard tablist, mobile nav, per-page titles.
- `crates/port-p05-edhrec/src/main.rs` — filter propagation on commander counts/decks/high-synergy and `/decks`, `/high-synergy`; HTML fallback for `/search`; expanded asset/UI tests (12 tests).
- `parity/P05-edhrec.csv` — P05-17 evidence/scope updated; P05-18 added for embedded UI routes/panels/navigation.
- `scripts/gate-port-p05-edhrec.sh` — parity row expectation 17 → 18.
- Evidence: `docs/visual-pass/parity-close-2026-12-23/` (before/after local + original), `docs/visual-pass/a11y-p05-2026-12-23/latest.json`, `docs/visual-pass/audit-p05-2026-12-23/`.

## Gate output (exact tail)

```
parity rows: 18; pass=18 blocked=0 out=0
fixture corpus sha256: bca70e1cae122bc46269c43f0007f127ceb0150e7c5e353b0edd0e73254feeec
running 12 tests
............
test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
CLI smoke: p05-edhrec 20 headless commands + --import + --export + provenance PASS
HTTP smoke: p05-edhrec health/provenance/pages/commanders/cards/decks/tags/top/filters/errors/UI PASS
mutation killed: synergy sign flip
mutation killed: lift multiply instead of ratio
mutation killed: budget band threshold broken
mutation killed: tag detection disabled
mutation killed: similarity score zeroed
mutation kills: 5/5
P05 gate: PASS
```

- `mutate-p05-edhrec.sh`: 5/5 kills.
- `a11y.js`: `PASS port-p05-edhrec issues=0` / `AUDITED 1 passed=1 failed=0`.
- `audit.js`: `PASS port-p05-edhrec` / desktop sw=1280 cw=1280, mobile sw=390 cw=390, bad=[].
- `check-parity.sh`: `parity ok: 46 files, 813 rows, pass=675 blocked=2 out-of-scope=136`.

## Screenshots

Before and after pairs live in `docs/visual-pass/parity-close-2026-12-23/` (`P05-before-orig-*`, `P05-before-local-*`, `P05-after-orig-*`, `P05-after-local-*`); key pairs are copied to workspace `shots/`. Original home screenshots still show the site's third-party cookie-consent modal; it is documented as noise and not reproduced.

## Notes / limitations

- `capture_screenshot()`'s shared temp path raced with other concurrent swarm agents; after screenshots were captured with direct `cdp('Page.captureScreenshot')` base64 writes and md5-verified unique.
- No blockers. Servers stopped; worktree clean at the commit above.
