# Agent 42 — P46 MTG-To-XMage parity close

- **Port / crate / branch**: P46 `port-p46-mtg-to-xmage`, branch `parity/p46-mtg-to-xmage`
- **Commit**: `cecbe2fef58bac98b9f86a9e2007a8203134b210` (not merged/pushed)
- **Worktree**: `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p46-mtg-to-xmage`

## Original observation (strict black-box)

- Original is `thebear132/MTG-To-XMage`, a Python CLI repo. No live web UI, no hosted app, no Docker image.
- GitHub releases API returned `[]`; rendered `https://github.com/thebear132/MTG-To-XMage/releases` shows **"There aren’t any releases here"**.
- Observed public rendered fallback in headless Chromium (`browser_exec`, session `swarm-p46`, 1280x900 + 390x844):
  - `https://github.com/thebear132/MTG-To-XMage` README/help: legacy argparse help (`usage: program.py [-h] [-moxfield username] ...`), saved usernames in `config.json` so future runs only need `python program.py` or the `.bat`/`.desktop` shortcuts.
  - Wayback snapshot checked; GitHub API repo metadata/issues read as public pages.
- Running the original would require an upstream source checkout + pip installs + live scraping of four deck sites; forbidden under the no-upstream-source-inspection rule, so **not run** and no upstream source/checkout read or grepped. X11 `computer_use` unavailable; recorded as tooling constraint.
- Embedded UI is a port-only surface; audited against documented CLI/README behavior and accessibility/layout standards.

## Gaps found and fixed

| ID | Sev | Gap | Fix / evidence |
|---|---|---|---|
| P46-G1 | P1 | No-flag invocation defaulted to HTTP serve (bind error) and `run` with no flags errored; README says `program.py`/shortcuts reuse saved `config.json` usernames | Added `legacy_saved_pairs`; default command is legacy Run; no flags reuses saved usernames in source order; prints legacy help when empty. Gate smoke asserts saved Moxfield run writes 2 decks; unit test `legacy_saved_config_pairs_skip_blanks_in_source_order`. |
| P46-G2 | P1 | `--help`/`-h` printed clap help instead of legacy argparse help | `preprocess_args` maps bare `-h/--help` to `help-legacy`; `fetch --help` stays clap. Gate asserts both legacy help forms. |
| P46-G3 | P2 | `fetch ... -o <dir>` failed `unexpected argument '--output'` | `-o` rewrites to `--out` for fetch, `--output` for legacy run; Fetch gains `output` alias. Gate smoke tests short `-o`. |
| P46-G4 | P1 | Deck rows had no detail action (row click did nothing despite `/api/decks/{id}`), deck filter and `/api/imports` unusable from UI | Added filter form (source/username), View buttons + deck detail panel (metadata, warning, public URL link, `.dck` content, Copy `.dck`, Download `.dck`, Close), import history table; browser verified filter archidekt → 1 deck, clear → 5, detail shows Arcades `.dck`, UI import creates history row. |
| P46-G5 | P2 | Upstream problematic warning string existed in `problematic_message()` but was never printed/surfaced (P46-22 claimed preserved) | Legacy run and text fetch print exact warning per affected deck; deck detail shows warning banner. Gate asserts exact string; mutation kills wording drift. |
| P46-G6 | P2 | Empty UI import showed duplicated `400 bad_request: bad_request: payload must not be empty` | `error_response` strips `code:` prefix from detail; client formats once. Re-driven UI shows `400 bad_request: payload must not be empty`; gate asserts exact detail. |
| P46-G7 | P2 | No skip link; table headers lacked `scope`; import fields lacked `required`; detail heading had stray focus box | Added skip link/main target, sr-only captions + scoped headers, required fields, `a:focus-visible`, skip-link styles, `#deckDetailHeading:focus { outline: none }` (found via vision, re-captured outline none). a11y gate + dynamic audit pass. |
| P46-G8 | P3 | Original has no executable/UI fallback beyond public README/help | Documented limitation; no fixture/scope changes. |

## Verification (exact final output)

```
$ CARGO_TARGET_DIR=$PWD/target bash scripts/gate-port-p46-mtg-to-xmage.sh
parity rows: 22; pass=22 blocked=0 out=0
no-network dependency check:
ok: no network client dependency or use
... fixture hashes (9 fixtures unchanged) ...
running 15 tests
...............
test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.06s
Finished `release` profile [optimized] target(s)
smoke walk: CLI + legacy flags + HTTP + UI + provenance PASSED
mutation battery:
mutation killed: Moxfield PLST collector split disabled
mutation killed: Moxfield promo set first-character drop removed
mutation killed: commander sideboard mapping disabled
mutation killed: split-layout double-face exemption removed
mutation killed: unknown config key accepted
mutation killed: MTGGoldfish sideboard divider not matched
mutation killed: MTGGoldfish format tag suffix not stripped
mutation killed: MTGGoldfish deck id length check off by one
mutation killed: saved-config blank usernames kept
mutation killed: problematic warning wording drift
mutation battery: 10/10 killed; restored sha256 ae2206525a9007f98b5e389168d4dd4c4d7318c15b061215eab3ae47ade1cc11
PASS
```

```
$ bash scripts/check-parity.sh
parity ok: 46 files, 840 rows, pass=702 blocked=5 out-of-scope=133
```

```
$ NODE_PATH=.../node_modules_tmp/node_modules SERVERS=.../p46-servers.json node scripts/visual-audit/a11y.js
PASS p46-mtg-to-xmage issues=0
AUDITED 1 passed=1 failed=0
```

Dynamic browser audit (`P46-a11y-dynamic-after.json`): desktop dark detail / desktop light detail / mobile light detail all `issues: []`; widths `1265/1265` and `390/390`; 8 headings; 0 unlabeled controls.

## Screenshots

Paired desktop 1280x900 + mobile 390x844 captured in worktree `docs/visual-pass/parity-close-2026-12-23/`; all 18 PNGs copied to workspace `shots/`.

- Before local: `P46-before-local-home-{desktop,mobile}.png`, `P46-before-local-home-after-fetch-desktop.png`, `P46-before-local-deck-click-desktop.png`, `P46-before-local-import-error-desktop.png`, `P46-before-local-home-state-mobile.png`
- Before orig: `P46-before-orig-repo-{desktop,mobile}.png`, `P46-before-orig-releases-desktop.png`
- After local: `P46-after-local-home-{desktop,mobile}.png`, `P46-after-local-deck-detail-{desktop,mobile}.png`, `P46-after-local-deck-filter-desktop.png`, `P46-after-local-import-error-desktop.png`, `P46-after-local-import-history-desktop.png`
- After orig: `P46-after-orig-repo-{desktop,mobile}.png`

## Parity rows

No rows added; `parity/P46-mtg-to-xmage.csv` remains 22 rows, pass=22. Updated behavior/evidence for P46-09, P46-10, P46-11, P46-16, P46-19, P46-22.

## Status / escalation

- Fixed 7 gaps with observed before/after evidence and passing gate/mutation/a11y.
- P46-G8 remains open only because the original has no live UI or packaged release; public README/help observed as the allowed fallback.
- No P46 servers left listening; nothing merged or pushed.
