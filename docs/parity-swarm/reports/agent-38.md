# Agent 38 — P18 Deckscraper parity close

- **Port / crate / branch**: P18 Deckscraper / `port-p18-deckscraper` / `parity/p18-deckscraper`
- **Worktree**: `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p18-deckscraper`
- **Commit**: `7989a2fbf3f1030cdc9580ea511ee050cf98b625` (not merged, not pushed)
- **Original method**: strictly black-box — downloaded `ynvasers_deckscraper.zip` from GitHub release `28a88b1`, ran the packaged Java CLI on this host, and rendered the upstream GitHub README. No upstream source or checkout inspected.

## Outcome

Closed the observed P18 parity gaps with clean-room changes:

1. **Batch folder workflow (`P18-G2`, P1)**: added `batch` CLI verb and `src/batch.rs` matching the observed packaged workflow — `--input-dir`/`--output-dir`/`--config` (defaults `input`, `output`, `application.properties`), all 14 observed `application.properties` keys/defaults/validation, inclusive normal/average/cube thresholds, `maxLands`, `minCubeCardCount`, disable toggles, commander/`_average`/`_cube` folder and filename layout, clean-room output bodies, batch provenance, and the observed empty-input refusal. Added parity row `P18-19`.
2. **UI redesign (`P18-G1`, P2)**: replaced jargon-heavy sparse form with structured header/nav, CSV file picker (client-side File.text, no network), clear/reset, real search statuses and error alert, stat cards, captions/scope headers, complete/partial badges, missing-card lists, mobile-stacked form, focusable scrollable table regions, skip link, focus-visible styles, light/dark tokens and reduced-motion support.
3. **Error wording (`P18-G3`, P2)**: invalid inventory headers now report the exact observed original guidance naming accepted quantity/card-name columns; both `/api/reverse` and `/api/collection` return HTTP 400 `bad_query` with the message.
4. **A11y/mobile (`P18-G4`, P2)**: caught and fixed post-redesign mobile page overflow (deck tables were unwrapped → page `scrollWidth` 888 vs 390). Final mobile is 390/390 with deck tables scrolling inside an 860/334 wrapper; a11y audit is clean.

## Evidence

- Paired screenshots and audit artifacts are in `docs/visual-pass/parity-close-2026-12-23/P18-*` and copied to workspace `shots/`.
- Before: local home/results desktop+mobile, original README desktop+mobile.
- After: local home/results/decks/tables/error states desktop+mobile, original README desktop+mobile, `P18-a11y-after.json`, `P18-audit-after-metrics.json`.
- Live UI checks: uploaded CSV via synthetic File, search returned 2 commander groups / 1 average / 2 cubes; clear reset form and results; invalid CSV displayed observed guidance error; no desktop or mobile page overflow.
- Batch binary smoke: config run produced 5 files (`Atraxa, Praetors' Voice/100.0_<hash>.txt`, `Krenko, Mob Boss/80.0_<hash>.txt`, `_average/80.0_...txt`, two `_cube/75.0_...txt`); defaults run produced average only; empty input exited 1 with `No files present in input directory:`.

## Gate output (exact tail)

```
== mutation battery ==
mutation killed: basic lands counted in ownership denominator
mutation killed: minimum ownership threshold made exclusive
mutation killed: max missing boundary made exclusive
mutation killed: budget boundary made exclusive
mutation killed: one-decimal ownership rounding collapsed to integer
mutation killed: average inclusion ratio denominator off by one
mutation killed: owned cubes excluded from default visibility
mutation killed: edhrec source permission re-enabled
mutation killed: batch normal deck threshold made exclusive
mutation killed: batch average threshold made exclusive
mutation killed: batch cube min card count boundary off by one
restored source sha256: 7a438bc79c114b7535f0620eaf1b3d7a141d5ff98c20f819ed005565418a3b72
restored batch source sha256: b035d54c4c9675c9ef44337510b37593e4e0ac4d6d907aa05b72aa33ec5a1b1c
mutation battery: 11/11 killed
P18 gate: PASS
```

Other verified results:

- `bash scripts/gate-port-p18-deckscraper.sh` → exit 0: 19 parity rows (17 pass, 0 blocked, 2 out-of-scope), 16 unit tests pass, CLI smoke PASS, batch folder workflow PASS, HTTP smoke PASS, restart persistence PASS.
- `node scripts/visual-audit/a11y.js` → `PASS port-p18-deckscraper issues=0`, `AUDITED 1 passed=1 failed=0`.
- `node scripts/visual-audit/audit.js` → `ok: true`, desktop 1280/1280, mobile 390/390, 2 tables, `bad=[]`.
- `bash scripts/check-parity.sh` → `parity ok: 46 files, 839 rows, pass=702 blocked=3 out-of-scope=134`.

## Blocked / limits

- Original full scrape/output bodies were not observable: packaged run hit Scryfall HTTP 429, paused 60 seconds, and the timed run exited 124 with no output files. Original layout/naming came from the rendered README and config logs; exported text bodies are clean-room.
- Original is a CLI-only Java app (no web UI); visual comparison uses its rendered GitHub README.
- Local corpus has no follower metadata, so `_cube/_popular` is not emitted; `monthsToLookBack` and `searchUnownedCommanders` are accepted for config compatibility but have no effect (no scraping in the shipped Rust port).
- Server stopped; no escalation. All changes committed on branch only.
