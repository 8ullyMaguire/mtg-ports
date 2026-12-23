# Agent 41 — P42 MTG Card Analyzer parity-close report

- **Port:** P42 MTG Card Analyzer (`port-p42-mtg-card-analyzer`)
- **Branch / commit:** `parity/p42-mtg-card-analyzer` @ `1f7d6b824a90563c153b5c247244b764d38cfcfb`
- **Worktree:** `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p42-mtg-card-analyzer`
- **Original observed (black box):** official packaged release `0.2.1` npm tarball (`mtg-card-analyzer-0.2.1.tgz`) run in a sandbox HOME (CLI probes + `names seed` 35,661 rows), plus rendered public docs site `https://dills122.github.io/MTG-Card-Analyzer`. No upstream source checkout was read/grepped/copied.
- **Tooling constraint:** X11 `computer_use` unavailable; used headless Chromium `browser_exec` (`swarm-p42`, `swarm-p42-orig`) at 1280x900 and 390x844. Original has no web UI, so original screenshots are its public docs site and functional parity came from CLI observation.

## What changed

- **Structured result UI (P42-G1):** replaced raw-JSON-only Scan/Analyze/Diagnostics views with terminal-style Scan results / Card analysis summaries (decision chip, sets/printings/mana lines, extraction/card/persistence grids, keywords/themes, oracle text, printings), Diagnostics summary cards, environment-check chips, provenance hash table, and collapsed raw JSON `<details>`.
- **Usable scan/collection workflow (P42-G2):** `/api/scan` now accepts optional `query`, `enable_collection`, `debug`, `no_local_cache` booleans overriding config; UI exposes scan option checkboxes, per-entry **Remove** buttons (`DELETE /api/collection`), log stats, and refresh actions.
- **Accessibility (P42-G3):** fixed dark-mode primary button contrast `2.45:1 -> 5.91:1` via `--accent-strong`; added skip link + `<main>` landmark; 44px mobile targets; fixed a re-drive regression where the new "Environment checks" heading measured 2.03:1 (now `--accent`).
- **Safe rendering (P42-G4):** rewrote `app.js` rendering with DOM `textContent`/`createElement`; no `innerHTML` usage anywhere. A filename `<img src=x onerror=window.__xss=1>.bmp` rendered literally with 0 injected `img` nodes and `window.__xss` undefined.
- **Validation/errors (P42-G5):** restricted file accept to `.bmp,.png,.jpg,.jpeg,.gif`, guarded empty/invalid inputs, cleared stale results on error, readable error labels.
- **CLI log parity (P42-G6):** `log dump --format table` gains `ERROR` column (SEQ-first preserved); empty log wording now matches original `No operations logged yet.`

## Gap status

| ID | Severity | Type | Status | Summary |
|---|---|---|---|---|
| P42-G1 | P2 | visual/UX | fixed | Raw JSON wall -> structured result panels + collapsed raw JSON |
| P42-G2 | P2 | functional | fixed | Per-scan opt-ins, collection Remove, log stats reachable in UI/HTTP |
| P42-G3 | P2 | accessibility | fixed | Dark contrast 2.45 -> 5.91:1, skip link/main, 44px targets |
| P42-G4 | P2 | security | fixed | innerHTML XSS removed; verified with crafted upload filename |
| P42-G5 | P3 | UX | fixed | Client validation, clear error state, restricted accept |
| P42-G6 | P3 | CLI parity | fixed | ERROR column + upstream empty-log wording |

## Evidence highlights

- Before populated local page: raw `<pre>` blocks ~416px each, full desktop shot 221KB of JSON; after: structured Scan summary 358px / Analyze summary 460px, all raw `<details>` collapsed.
- Browser walk after: both scan opt-ins checked -> `Decision: matched`, collection `Pacifism (M20) · qty 1 · $0.25`, Remove button -> `Removed Pacifism (M20).`; log stats `Total 1 · errors 0 · avg top confidence 100% · by decision: matched 1`.
- Default-config HTTP server (gate): no-flag scan dry-run; `query=true, enable_collection=true` writes qty 1; single opt-ins do not; invalid boolean 400; `no_local_cache` reports false.
- Mobile: `390 = 390` no horizontal overflow, 0 overflowing elements, all buttons/option labels 44px.
- A11y (`scripts/visual-audit/a11y.js`): `PASS port-p42-mtg-card-analyzer issues=0` (before script also passed, but manual dark button contrast was 2.45:1). Visual audit (`audit.js`): `PASS`, desktop/mobile ok true, `bad []`.

## Gate outputs (exact)

```
parity rows: 25; pass=20 blocked=0 out=5
cargo test -p port-p42-mtg-card-analyzer: 18 passed; 0 failed
smoke walk: CLI + HTTP + UI + provenance PASSED
mutation battery: 6/6 killed
restored source sha256: 1bd150e640af230ba6d5ac6165cac5ec7c716558c80496a1f60ae9970418f858
PASS
```

- `bash scripts/check-parity.sh` -> `parity ok: 46 files, 840 rows, pass=702 blocked=5 out-of-scope=133`
- Parity CSV: 8 rows updated (`P42-03,09,14,15,16,18,20,21`), 0 added, still 25 rows.

## Screenshots

Stored in `docs/visual-pass/parity-close-2026-12-23/` and copied to workspace `scratch/parity-close-2026-12-23/shots/`:

- **Before:** `P42-before-local-{home-desktop,home-mobile,scan-full-desktop,scan-full-mobile,dark-desktop}.png`, `P42-before-orig-docs-{desktop,mobile}.png`
- **After:** `P42-after-local-{fresh-desktop,fresh-mobile,home-desktop,home-mobile,scan-desktop,scan-mobile,analyze-desktop,collection-log-desktop,collection-log-mobile,log-mobile,diagnostics-desktop,diagnostics-mobile,dark-desktop}.png`, `P42-after-orig-docs-{desktop,mobile}.png`

## Blocked / residual

- Original is CLI-only with no rendered web app; visual comparison uses its public docs site + CLI. Desktop X11 tooling unavailable.
- Existing ledger blockers unchanged: P42-08 exact upstream internal report JSON schema, P42-12 live Scryfall runtime download (port is offline/fixture-only), P42-22 MySQL/RDS adapter (out-of-scope).
- Observed upstream quirk left unfixed: original `scan` on a missing file printed `ENOENT...` with exit code 0; local port returns a clear error with exit code 1 (safer behavior retained).
- Dark-mode mobile screenshot was not captured after headless Chromium screenshot/evaluate timeouts; dark desktop + light mobile shots were captured, and dark contrast/overflow were checked via computed styles/DOM.
- No merge or push performed; all local servers stopped.
