# Agent 31 — P27 Manabase parity close

- **Port / crate:** P27 / `port-p27-manabase`
- **Worktree:** `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p27-manabase`
- **Branch / commit:** `parity/p27-manabase` @ `1d7f91163a209cbf7095298b479f47fceb01aedb`
- **Original:** https://github.com/Chris-Cunningham/Manabase — GPL-2.0 interactive Python CLI, no web UI. Observed strictly black-box via the GitHub repository page and `python3 manabase.py` with piped stdin (no upstream source read/copied). X11 `computer_use` unavailable; browser evidence via `browser_exec` headless Chromium session `swarm-p27` at 1280x900 and 390x844 (`swarm-p27-orig` for GitHub page).
- **Build/launch:** `CARGO_TARGET_DIR=$PWD/target cargo build --release -p port-p27-manabase`; `./target/release/port-p27-manabase --data-dir $SCRATCH/p27-work/data-after --headless serve --addr 127.0.0.1:$PORT` → `/healthz` ok, runtime `rust-single-binary`, routes 26, ui_assets 3, cards 29. Server stopped after capture.

## Outcome

Closed the functional CLI/report parity gaps and rebuilt the embedded web UI clean-room. Gate, mutation battery, a11y, visual audit and parity CSV check all pass.

| Surface | Before | After |
|---|---|---|
| Report text CI | fabricated `+-???%` placeholders | numeric `+-x%` only when computable, omitted otherwise |
| HTML/Reddit reports | no CI marker; HTML had no lang/meta | `&plusmn;` / `±` markers; HTML lang/meta; table shape preserved |
| Deck comparison (upstream menu 3) | absent | `compare --names a,b`, `GET /api/compare`, UI Compare selected decks |
| Benchmarks (upstream menu 4) | CLI/API only | embedded Benchmarks panel (keep + on-time cast tables) |
| Reports/history in UI | footer JSON link only | report tabs Text/HTML/Reddit/JSON + HTML preview; Saved decks & recent simulations |
| Visual/UX | plain 1990s-ish cream page, empty Results, no primary CTA, dev nav links, low-contrast metadata, small mobile targets | warm editorial redesign, empty/error states, primary CTA, aria-current nav, skip link, focus rings, 38px targets, 0 page overflow on 390px |

## Scores

| Dimension | Before | After |
|---|---|---|
| Visual | 6.5 | 9.0 |
| Functional | 7.5 | 9.0 |
| A11y | 9.0 | 9.5 |

Remaining notes: mobile results/report tables scroll horizontally inside wrappers (page overflow 0); report HTML iframe scrolls internally; Reddit output is raw Markdown in a monospace block for copy/paste. Upstream is a terminal CLI, so byte-exact interactive prompt/RNG/stdout parity remains out-of-scope (P27-14); standalone HTML report wrapper is an accepted superset of upstream's pasteable fragment.

## Gaps

| ID | Sev | Type | Evidence | Fix | Status |
|---|---|---|---|---|---|
| P27-G1 | P1 | functional/parity | Local text report printed `96.4%+-???%`; upstream 1a prints numeric CI only when data suffices, bare otherwise; 1b uses `&plusmn;`, 1d uses `±` | `report_ci()` gating + renderers; unit test + gate no-`???`/CI assertions | fixed |
| P27-G2 | P1 | functional/parity | `grep -ri compar` empty; upstream menu 3 outputs on-curve shared-spell Markdown with `±` and blanks | `compare_decks()`, `/api/compare`, CLI compare, UI compare, P27-15, tests + mutations | fixed |
| P27-G3 | P2 | functional/UX | benchmarks only CLI/API; upstream menu 4 interactive | embedded Benchmarks panel via `/api/benchmarks`, P27-16 | fixed |
| P27-G4 | P2 | functional/UX | reports only footer JSON link; no UI history/preview | report tabs + iframe preview + Saved decks/recent simulations + load report | fixed |
| P27-G5 | P1 | visual/UX/a11y | empty Results, no CTA emphasis, dev nav links, no aria-current, small mobile targets, plain About | clean-room HTML/CSS/JS redesign; targeted DOM checks; a11y/audit PASS | fixed |
| P27-G6 | P3 | deviation/note | upstream HTML is a fragment; port emits standalone document for preview | kept superset, documented in P27-14; not claiming byte-identical | accepted-deviation |
| P27-G7 | P3 | out-of-scope | interactive terminal menus/slow-mode outputs/Python RNG | web workflow + seeded JSON; P27-14 retained; no invented output | out-of-scope |

## Parity rows

- Updated: `P27-10`, `P27-11`, `P27-14`
- Added: `P27-15` (on-curve comparison, pass), `P27-16` (benchmark table display, pass)
- `parity/P27-manabase.csv`: 16 rows (15 pass, 1 out-of-scope).

## Gate evidence (exact)

```
$ bash scripts/gate-port-p27-manabase.sh
...
== CLI smoke (actual release binary) ==
CLI smoke PASS (parse, sources, benchmarks, run/lines/report, aggregation/archive, snapshots, state import/export, provenance, exit codes)
== HTTP smoke (actual release binary) ==
HTTP smoke PASS (health, UI/about/assets, cards, parse, sources, benchmarks, run/lines/report, errors, import/export/state, 404)
HTTP restart persistence PASS
== mutation battery ==
mutation killed: white mana pip parsed as blue
mutation killed: mulligan 7-card land filter drops 6-land hands
mutation killed: checklands always enter tapped
mutation killed: Urborg stops granting black mana
mutation killed: fetch search ignores basic land subtypes
mutation killed: Chained to the Rocks ignores Mountain requirement
mutation killed: confidence markers suppressed in report renderers
mutation killed: comparison probability reads turn 1 instead of the spell CMC turn
mutation killed: comparison includes non-shared spells
restored source sha256: 0c0d4784179d8f3e78db6f70dd8be96dd063482fa43b330858998668a8fb2a63
mutation battery: 9/9 killed
P27 gate: PASS
```

```
$ bash scripts/mutate-p27-manabase.sh
mutation battery: 9/9 killed
```

```
$ SERVERS=... node scripts/visual-audit/a11y.js
PASS p27-manabase issues=0
AUDITED 1 passed=1 failed=0
A11Y_RC=0
$ SERVERS=... node scripts/visual-audit/audit.js
PASS p27-manabase
AUDITED 1 passed=1 failed=0
AUDIT_RC=0
```

```
$ bash scripts/check-parity.sh
parity ok: 46 files, 836 rows, pass=698 blocked=2 out-of-scope=136
```

Targeted checks after final rebuild: About headings `H1 Manabase -> H2 About Manabase (local port) -> H3 Workflow/Assumptions/Reports & comparison/Data & provenance/Acknowledgments`, `aria-current=page` on About; post-run headings ordered `H1 -> H2 Deck & simulation -> H3 Mana sources -> H2 Results -> H3 Cumulative report -> H2 Benchmarks -> H3 Opening hand kept/Spells cast on time -> H2 Saved decks...`; visible controls labelled `true`; 390px viewport `scrollWidth==clientWidth==390`; nav/buttons height 38px, fieldset labels 34px; report HTML iframe 480px; bad decklist alert `bad_query: card not found: Not A Real Card`; compare <2 selection alert observed.

## Screenshots

Worktree: `docs/visual-pass/parity-close-2026-12-23/`; copied to `$SCRATCH/shots/` (24 P27 PNGs).

- Before local: home desktop/mobile, results desktop/mobile, about desktop/mobile, lines desktop, sources desktop
- After local: home desktop/mobile, results desktop/mobile, about desktop/mobile, lines desktop, sources desktop, benchmarks desktop, history-compare desktop, report-reddit desktop, report-html desktop
- Original GitHub repo page: before/after desktop + mobile (original is CLI-only; CLI stdout evidence in scratch `p27-work/orig-*.out`)

## Blocked / escalation

- None blocking. Original Python CLI exits rc=1 under Python 3.14 from doctest/float-order differences and EOFError on piped stdin; all required prompts/outputs were still observed. Slow-mode final trial output was not captured and is covered by out-of-scope P27-14. No upstream source or assets were read or copied; no merge/push performed.
