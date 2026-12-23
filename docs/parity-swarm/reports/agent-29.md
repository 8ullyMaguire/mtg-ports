# Agent 29 — P22 `port-p22-mtg-ssm` parity-close report

**Outcome:** all 12 P22 parity rows now `pass` (12/12), gate + mutation battery + a11y/visual PASS, changes committed on `parity/p22-mtg-ssm` at **`0c401a2620062df94cbce3a346df8ce351f03431`**. Not merged or pushed.

- **Worktree:** `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p22-mtg-ssm`
- **Crate:** `port-p22-mtg-ssm`
- **Branch:** `parity/p22-mtg-ssm`
- **Gate:** `scripts/gate-port-p22-mtg-ssm.sh` → `P22 gate: PASS`
- **Original:** `gwax/mtg_ssm` packaged `mtg-ssm==2.8.2`, observed strictly black-box as a CLI; **no upstream source/checkout inspected**.

## Original observation method

Upstream `mtg_ssm` is a Python CLI with **no browser UI**. I installed the packaged PyPI release in an isolated scratch venv (`p22-work/venv`) and observed only public CLI behavior: `--help`, `--version`, argument/usage errors, stdout/stderr, exit codes and generated files.

Live Scryfall could not be used as-is by the original: HTTP 400 `generic_user_agent`, then bulk schema drift (`download_uri`/`content_type` replaced by `jsonl_download_uri`/`compressed_size`). For observation only, I ran the original against a local mock Scryfall endpoint (`p22-work/mock/server2.py` + UA/URL shim `sitecustomize.py`) fed by this port's authored fixtures. Original `create`/`merge`/`diff` and XLSX generation then exited 0 and produced artifacts to observe. No original code/data was copied; no runtime scraping was added to the port.

Visual fallback: public rendered GitHub page `https://github.com/gwax/mtg_ssm` at 1280x900 and 390x844, because the original renders no app UI. Desktop `computer_use` unavailable (X11 unreachable); headless Chromium `browser_exec` was used.

## What changed (commit `0c401a2`)

- **Embedded UI redesign** (`assets/index.html`, `app.css`, `app.js`): responsive studio-style layout, single h1 / ordered h2/h3, skip link, primary nav pills, stat tiles, labeled search form (Keyword or phrase, Set code datalist, Set type, Layout, Collection filter), numeric-aligned tables, empty/error/live-region states, mobile 44px controls, light/dark tokens.
- **New/fixed local workflows** (`app.js`): collection-filter search via `/api/query`, dynamic set types and Catalog sets disclosure, saved-collection Inspect/Delete/export links, merge-into-collection, value summary for pasted CSV **or saved collection name** with totals/per-set/card-values tables, diff table with resolved card names + raw JSON, provenance digest table + raw records, validation/busy states. Browser-drove save/search/filter/value/inspect/merge/diff/provenance/delete.
- **CLI parity** (`main.rs`, `lib.rs`): upstream help wording/flags/aliases (`create/c`, `update/u`, `merge/m`, `diff/d`), dialect help, no-action usage error + exit 2, and exact legacy lookup trace lines (`Searching => …`, `Found ==> …`) matching the original mock-driven output verbatim.
- **XLSX parity** (`xlsx.rs`, `lib.rs`): clean-room `styles.xml` with currency and `yyyy-mm-dd` formats, frozen panes, exact observed column widths/hidden flags/column styles, styled numeric date cells with Excel serial conversion (`1993-08-05` → `34186`), formula/sheet parity preserved.
- **Tests/gate/parity/docs** (`tests.rs`, `gate-port-p22-mtg-ssm.sh`, `parity/P22-mtg-ssm.csv`, `NOTICE.md`, `docs/INDEX.md`, `docs/PORT-HANDOFF.md`): 17 unit tests; gate smoke pins help/flags/aliases/no-action, exact legacy trace, XLSX styles/panes/cols; P22-09 and P22-12 closed to `pass`; NOTICE rewritten to document strictly black-box observation.

### XLSX structural evidence (black-box original vs local read with openpyxl)

```
=== local sheets ['All Sets', 'All Cards', 'LEA', 'MBS', 'EMA', 'PLST', 'M21', 'MH2']
All Sets freeze= C3 dims= 8 13 widths= [('A',8.0,False,0),('B',30.0,False,0),('C',12.0,True,0),('D',22.0,True,0),('E',15.0,True,0),('F',7.0,False,0),('G',6.0,False,0),('H',7.0,False,0),('I',8.0,False,0),('J',6.0,False,0),('K',7.0,False,0),('L',5.0,False,0),('M',10.0,False,1)]
  C3 value/format= 1993-08-05 00:00:00 yyyy-mm-dd
All Cards freeze= A2 dims= 11 2 widths= [('A',28.0,False,0),('B',48.0,False,0)]
M21 freeze= E2 dims= 3 11 widths= [('A',5.0,False,0),('B',9.0,False,1),('C',24.0,False,0),('D',7.0,False,0),('E',10.0,True,0),('F',20.0,True,0),('G',9.0,True,1),('H',9.0,True,1),('I',7.0,False,0),('J',6.0,False,0),('K',10.0,False,0)]
=== orig sheets ['All Sets', 'All Cards', 'LEA', 'MBS', 'EMA', 'PLST', 'M21', 'MH2']
All Sets freeze= C3 dims= 8 13 widths= [same as above]
  C3 value/format= 1993-08-05 00:00:00 yyyy-mm-dd
All Cards freeze= A2 dims= 11 2 widths= [('A',28.0,False,0),('B',48.0,False,0)]
M21 freeze= E2 dims= 3 11 widths= [same as above]
```

Original CSV create output also matched the fixture byte-for-byte: `diff -u orig-run/c.csv fixtures/expected_create.csv` → no diff (`ORIG_CSV_EQ_FIXTURE`).

## Gaps found and fixed

| ID | Sev | Type | Gap → fix | Status |
|---|---|---|---|---|
| P22-G1 | P1 | visual/UX | Flat dev page, duplicate Search cards label, misaligned grid, no empty states, count ambiguity, no nav/catalog sets → redesigned layout, labels, empty/error states, raw-vs-filtered count note, mobile sizing | fixed |
| P22-G2 | P1 | functional/UI | Missing collection filter, set catalog, inspect/delete/merge controls, structured diff/provenance, saved-name value path → added and live-driven | fixed |
| P22-G3 | P2 | CLI parity | Help descriptions/flags/aliases and no-action behavior diverged from observed original → matched help/flags/aliases; bare no-action exits 2 | fixed |
| P22-G4 | P2 | CLI stdout | Legacy merge lacked original `Searching =>` / `Found ==>` lines → added exact trace and tests/gate pins | fixed |
| P22-G5 | P1 | XLSX parity | P22-09/P22-12 had no golden XLSX → observed packaged original black-box; matched styles/panes/widths/hidden/formats/date serials; closed rows | fixed |
| P22-G6 | P2 | a11y/visual | Disabled merge button had no accessible name; mobile nav pills <44px; placeholder opacity; UI polish → explicit aria-label, 2.75rem controls, opacity 1, numeric headers | fixed |

Non-blocking notes: clap says `unrecognized subcommand 'bogus'` where upstream argparse says `invalid choice` (both exit 2); clean-room `styles.xml` matches observed structure/formats but is not an openpyxl byte-for-byte template copy.

## Gates — exact output

`bash scripts/check-parity.sh` (exit 0):

```
parity ok: 46 files, 834 rows, pass=698 blocked=2 out-of-scope=134
```

`bash scripts/gate-port-p22-mtg-ssm.sh` (exit 0; full log `shots/P22-gate.log`):

```
=== parity matrix ===
parity rows: 12; pass=12 blocked=0 out-of-scope=0
=== fixture hashes ===
fixture hashes verified: 10
=== unit tests ===
running 17 tests
.................
test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.06s
=== release build ===
Finished `release` profile [optimized] target(s) in 0.06s
=== actual-binary CLI + HTTP smoke ===
CLI version ok: port-p22-mtg-ssm 0.1.0
CLI help/flags/aliases/no-action errors ok
single binary without external runtime PATH ok
provenance seed hashes ok
create CSV byte equality ok
terse create dialect ok
legacy CSV merge + backup ok
update CSV backup + counts ok
diff CSV ok
xlsx create/merge/update/zip/values ok
value summary ok
query/show metadata ok
CLI error/usage codes ok
import-scryfall + state export/import ok
HTTP walk PASS (healthz, UI/assets, sets/cards/query, collections/value/diff/export, import, errors)
restart persistence PASS
saved collections CLI query + state collections import ok
=== mutation battery ===
killed mutation: promo merge collector suffix
killed mutation: diff count subtraction
killed mutation: collection value cents
killed mutation: CSV set code uppercase
mutations killed: 4 (all restored files touched and verified)
P22 gate: PASS
```

`NODE_PATH=$W/node_modules SERVERS=$W/servers-before.json OUT_DIR=$W/a11y-after node scripts/visual-audit/a11y.js` (exit 0):

```
PASS port-p22-mtg-ssm issues=0
AUDITED 1 passed=1 failed=0
```
Artifact: `shots/P22-a11y.json` (9 headings, 29 focusables, solid 3px focus outlines).

`NODE_PATH=$W/node_modules SERVERS=$W/servers-before.json OUT_DIR=$W/audit-after node scripts/visual-audit/audit.js` (exit 0):

```
PASS port-p22-mtg-ssm
AUDITED 1 passed=1 failed=0
```
Artifact: `shots/P22-audit/metrics.json` + desktop/mobile captures. Manual browser metrics: desktop `sw=cw=1265`; mobile `sw=cw=390`.

## Screenshots (`docs/visual-pass/parity-close-2026-12-23/` + `shots/`)

- Before local: `P22-before-local-home-desktop.png`, `P22-before-local-home-mobile.png`
- Before orig fallback: `P22-before-orig-readme-desktop.png`, `P22-before-orig-readme-mobile.png`
- After local: `P22-after-local-home-desktop.png`, `P22-after-local-home-mobile.png`, `P22-after-local-search-desktop.png`, `P22-after-local-collections-desktop.png`, `P22-after-local-diff-desktop.png`, `P22-after-local-provenance-desktop.png`
- After orig fallback: `P22-after-orig-readme-desktop.png`, `P22-after-orig-readme-mobile.png`

All copied to workspace `shots/`; gate/check/a11y logs also copied as `P22-gate.log`, `P22-check-parity.log`, `P22-a11y.json`, `P22-audit/`.

## Blocked / escalation

- No task-blocking gaps. Original live Scryfall run is blocked as-is and was worked around solely with a local mock + shim for black-box observation; original has no web UI; desktop `computer_use` unavailable (X11 unreachable).
- Parent action: review/merge branch `parity/p22-mtg-ssm` (commit `0c401a2`). All local test servers stopped. Full structured report: `reports/agent-29.json`.
