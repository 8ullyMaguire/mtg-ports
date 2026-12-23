# Agent 13 — P26 Landlord / mtgoncurve parity close

- **Port:** P26 (Landlord / mtgoncurve) — crate `port-p26-landlord`
- **Worktree:** `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p26-landlord`
- **Branch:** `parity/p26-landlord` (not merged, not pushed)
- **Commit:** `b61c27c` — `feat(parity): close P26 look/feel and functional gaps (Bulma-style header/copy-link, visible chart bars, hidden-panel fix, AA a11y, flat About)`
- **Original:** strictly black-box, rendered UI only — Wayback capture `20241106054515` of `https://mtgoncurve.com/` (Vue + Bulma SPA) and `20240927155413` of `/about`, observed in headless Chromium (`browser_exec`, session `swarm-p26`) at 1280x900 and 390x844. X11 desktop `computer_use` was unavailable. Upstream source was never read/grepped/copied.
- **Live site:** `https://mtgoncurve.com/` is now a parked domain-for-sale page (HTTP 200, 1005 bytes) — unusable.
- **Build/launch:** `CARGO_TARGET_DIR=$PWD/target cargo build --release -p port-p26-landlord`; `./target/release/port-p26-landlord --data-dir <tmp>/data --headless serve --addr 127.0.0.1:42751`; `/healthz` → 200.

## Blocked original behaviour

The archived app renders the calculator shell, controls and `/about`, but its simulation worker cannot start under Wayback (`landlord.worker.js` worker error `" @:"`), so the original results table stayed header-only at `(0 / 1,000,000 runs)`. Post-run original results were therefore **not observed**; the local port's result surfaces were validated against the original's About documentation and its own `/api/run`. Wayback was also intermittently 503/timeout, including during the final re-capture, so `P26-after-orig-*` are byte-identical copies of the `before-orig` captures (original unchanged).

## Gaps closed (all with before/after evidence)

| id | sev | type | evidence → fix |
|----|-----|------|----------------|
| P26-G1 | P2 | visual | Before: serif native dev-card, blue nav, `MTG on Curve`, no tagline, Copy link inside card. Original: white Bulma-style page — Georgia 32px/600 brand, 20px tagline, dark `#4a4a4a` nav, green header Copy link, shadow-only card, 1152px container / 368px one-third column / 24px padding. Fixed in clean-room HTML/CSS; green is `#2e8449` (original `#48c774` fails AA white-text contrast). |
| P26-G2 | P2 | functional | Chart `.chart-fill` computed `display:inline`, width 0px for all 10 rows (track 466px). Now block box; measured fill widths `[429,429,311,429,261,429,435,435,332,194]` proportional to 95.5/69.8/57.5/43.3%; list semantics + aria-labels added. |
| P26-G3 | P2 | functional | `#stats-panel[hidden]` computed `display:flex` (empty Mana Sources + Deck Statistics visible before run, on errors and when deck cleared). Fixed with `[hidden]{display:none!important}`, `clearResults()`, and `requestId` increment before the empty-deck return (stale in-flight error could previously re-appear). Verified: empty-after-invalid → error hidden, stats `none`. |
| P26-G4 | P2 | functional | Empty/invalid deck now gets the red `is-danger` textarea border; land label renders `[ 0, 1, 6, 7 ]`; run counter starts `(0 / 5,000 runs)` and updates to `(5,000 / 5,000 runs)` with `toLocaleString`; original-style column tooltips added. |
| P26-G5 | P3 | visual | Deck Statistics pip flood replaced by compact chips (`60 cards U 8 R 20 G 12 C 8`, `24 lands U 6 R 16 G 8`, six lines); AA pip colours. |
| P26-G6 | P3 | visual/content | `/about` restyled from boxed card to seen flat h2+hr document: Usage (5 steps), Interpreting the results (P(mana|turn)/P(mana)/P(play)), Assumptions, "So what is the simulation capable of modeling?", Advanced, Acknowledgments, WotC notice. No external URLs (clean-room, single embedded file). |
| P26-G7 | P3 | a11y | Explicit 2px focus-visible ring (`solid 2px rgb(44,100,201)` verified after Tab), `scope="col"` headers, chart `role=list`/`listitem` + aria-labels, `role=alert` deck error, `aria-live` run counter, decorative SVG brand mark (text "M" on gradient had contrast 2.34 and was caught by the repo audit). |
| P26-G8 | P3 | functional | Header Copy link did nothing on `/about` (listener registered after the about early-return). Now registered before the branch and copies the current URL without rewriting `/about` (verified via clipboard stub). |

## Functional re-drive (browser, gated build)

- Load sample deck → 10 result rows, 4 Mana Sources rows, `(5,000 / 5,000 runs)`, chart visible, stats `flex`; textarea class returns `textarea`.
- Manual deck (`4 Lightning Bolt / 4 Goblin Guide / 20 Mountain`) → 2 rows, permalink `?v0=` written, stats `flex`.
- Invalid card → `bad_query: Cannot find card named "Not A Real Card" in collection`, textarea `textarea is-danger`, results cleared, stats/chart hidden, counter `(0 / 5,000 runs)`.
- Clear deck while invalid request in flight → error hidden, stats hidden, `is-danger` kept.
- Layout: desktop `sw=cw=1265` after run (1280 empty), mobile `sw=cw=390` on `/` empty, `/` populated and `/about`; original mobile measured `sw=409 cw=390` (original overflows, local does not).

## Gates (exact results)

```
$ bash scripts/gate-port-p26-landlord.sh
running 13 tests ... test result: ok. 13 passed; 0 failed
== release build ==   Finished `release` profile [optimized]
CLI smoke PASS (status, run/analysis/inspect, permalink, cards, snapshots, state import/export, provenance, exit codes)
HTTP smoke PASS (UI, status, run/analysis/inspect parity, permalink bytes, import/export, errors, provenance)
HTTP restart persistence PASS
mutation battery: 6/6 killed
P26 gate: PASS

$ bash scripts/mutate-p26-landlord.sh
mutation killed: red mana pip parsed as green
mutation killed: London mulligan land filter disabled
mutation killed: acceptable-hand mulligan requirement ignored
mutation killed: recommended land count first threshold made inclusive
mutation killed: base64 decoder accepts data after padding
mutation killed: base64 decoder keeps padding bytes
mutation battery: 6/6 killed

$ SERVERS=... OUT_DIR=... node scripts/visual-audit/a11y.js
PASS p26-landlord issues=0
AUDITED 1 passed=1 failed=0

$ bash scripts/check-parity.sh
parity ok: 46 files, 815 rows, pass=677 blocked=2 out-of-scope=136
```

(Baseline a11y audit was also PASS issues=0; the intermediate brand-mark contrast find/fix is recorded in the JSON.)

## Files changed (commit b61c27c)

- `crates/port-p26-landlord/assets/index.html` — header/tagline/header Copy link, accessible table/chart markup, flat About sections
- `crates/port-p26-landlord/assets/style.css` — clean-room Bulma-style visual language, `[hidden]` fix, block chart fills, AA tokens, responsive rules
- `crates/port-p26-landlord/assets/app.js` — danger state, bracketed land label, run counter, compact stats chips, panel clearing, stale-request guard, About Copy link fix, chart aria labels
- `crates/port-p26-landlord/src/tests.rs` — new `embedded_ui_shell_contract` test (13 tests total)
- `scripts/gate-port-p26-landlord.sh` — asserts the new UI contract and embedded assets
- `parity/P26-landlord.csv` — evidence updated for P26-12/14/17/18/20 (20-row contract unchanged)
- `docs/visual-pass/parity-close-2026-12-23/P26-*.png` (before/after, local/orig, desktop/mobile) and `P26-a11y.json`
- Reports: `reports/agent-13.json`, `reports/agent-13.md`; key shots copied to `shots/`

## Scores

- **Visual:** 8/10 (was ~4/10). Remaining deviations: dev nav links (`Status JSON`, `Health`) kept instead of original external `Github` / `Updated for …` / `Hypergeometric Calculator`; local footer/attribution; extra chart, Deck Statistics, Advanced details and action buttons that the original pre-run shell does not show; generic leaf mark instead of the original guild icon.
- **Functional:** 9/10. Default 5,000 runs vs original's 1,000,000 text; post-run original behaviour unobservable (see Blocked).
- **A11y:** repo audit PASS issues=0 with manual focus/semantics/contrast verification.

## Escalation

None required. No upstream source was consulted; original-side limitation is only the archived worker failure and the parked live domain.
