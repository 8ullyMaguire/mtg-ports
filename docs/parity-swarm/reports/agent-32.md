# Agent 32 — P39 Decker (port-p39-decker)

- **Port:** P39 Decker — crate `port-p39-decker`
- **Branch/worktree:** `parity/p39-decker` @ `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p39-decker` (committed only; not merged/pushed)
- **Commit:** `ccded200c67856b264d5d629805dc1731519e80a` — `feat(parity): close P39 look/feel and functional gaps (classic 0.9.6 DeckCustom schema, tolerant loader, CLI -d, a11y UI)`
- **Original:** Splizard/decker GPL-2.0; live page http://splizard.com/magic/decker/ (200, 7142 B); packaged `decker-0.9.6.deb` from `files.splizard.com/magic/decker/` (2851078 B, extracted with `ar x` + `tar -xf data.tar.gz`, since `dpkg-deb`/`7z` absent), run black-box with isolated `HOME`/`XDG_CACHE_HOME`; master module compiled (`go build github.com/Splizard/decker/src`) for secondary comparison only. **No upstream source file was read, grepped, cat'd, diffed or copied.**
- **Build:** `CARGO_TARGET_DIR=$PWD/target cargo build --release -p port-p39-decker`
- **Launch:** `./target/release/port-p39-decker --headless --data-dir <tmp> serve --addr 127.0.0.1:18139`
  - `/healthz`: `{"api":"/api","cards":23,"decks":1,"fixtures":2,"port":"p39-decker","runtime":"rust-single-binary","status":"ok","ui_assets":4,"upstream":"Splizard/decker","version":"0.1.0"}`

## What the original actually does (observed)

- Positional `decker -o text.jpg text.deck` writes a 4096×4096 JPEG deck sheet plus `<input>.json` next to the input (JSON path independent of `-o`; missing Tabletop chest is reported but exit code stays 0).
- Classic TTS save emitted by 0.9.6: `ObjectStates[0]` `DeckCustom` with empty `Nickname`, `ColorDiffuse` 0.713239133, `Transform` rotY/rotZ 180, `DeckIDs` `[100..100+N-1]`, **single** `CustomDeck` entry key `"1"` `{FaceURL: http://localhost:20002/<input filename>.jpg (path-escaped), BackURL: ""}`, one `ContainedObjects` Card per physical copy with matching `CardID`, **no contained CustomDeck**, no `BackIsHidden`/`UniqueBack`/`NumWidth`/`NumHeight`/`Type`.
- 0.9.6 emits **invalid JSON** (trailing comma after each `CardID`) and multiplies duplicate lines (`1+2 -> 6`, `2+3 -> 10`, `1+1+1 -> 9`; the fixture's `2 Goblin Guide` + `1x Goblin Guide` became 6, total 26 vs local 23). Local deliberately sums duplicates and emits strict JSON; documented divergence.
- `-I` map matches local (Magic/Magic: The Gathering/MTG; Text/Superfight; Custom/CUSTOM; Pokemon variants; Yu-Gi-Oh/Yugioh/yu-gi-oh but `Yu-Gi-Oh!` -> none; Cardfight; World of Warcraft/WoW/WoWTCT; unknown/empty -> none).
- `-d Hello` downloads a card image over the network (`<HOME>/.cache/decker/cards/none/Hello.jpg`, exit 0). No-arg mode binds `*:20002` and serves a plain `<pre><a href="...">` directory listing; no viewport meta (mobile layout width 980).

## Gaps

| ID | Sev | Type | Evidence | Fix / status |
|---|---|---|---|---|
| P39-G1 | P0 | functional/export | Original classic schema (above); local emitted per-face CustomDeck keyed 1..5, CardID `key*100+1`, deck-name Nickname, white ColorDiffuse, zero transform, BackIsHidden/UniqueBack/NumWidth/NumHeight/Type, per-card contained CustomDeck, BackURL=face. | Rewrote `export_tts`/`export_tts_with_sheet` to observed classic shape (strict JSON); fixture sha256 `421250b7d4f20f959006ee3932fbd8ad746d99470f9b6f76e487f6ca4cf31bf3`; positional uses `sample_magic.deck.jpg`, API uses `Sample%20Magic.jpg`; **fixed**. |
| P39-G2 | P1 | functional/loader | Old loader rejected original's own saves: empty Nickname, no contained CustomDeck, duplicate nicknames across CardIDs, trailing commas. | Tolerant trailing-comma parse + optional Nickname (name derived from sheet FaceURL, e.g. `Sample%20Magic.jpg` -> `Sample Magic`) + optional contained CustomDeck + duplicate nicknames accepted; all `tts_mismatch` checks retained; **fixed**. |
| P39-G3 | P1 | functional/CLI | Original `-d Hello` downloads card; local had no `-d` (clap error). | `-d/--download` recognised, exits 1 with `error: blocked: ... offline and bundles no card art`; test `p39_cli_download_blocked_offline`; **fixed (capability blocked offline, row P39-11)**. |
| P39-G4 | P1 | visual/a11y | Rendered UI had 32 stray literal `\|` template pipes; no focus ring/skip link/table captions/scope; detail mislabeled per-card image as face reference. | Removed pipes (gate asserts none), added skip link/main, captions+`scope="col"`+table-wrap, 3px focus ring, contrast/mobile CSS, accurate classic deck-sheet FaceURL + Image name; a11y issues=0, mobile sw=cw=390; **fixed**. |
| P39-G5 | P2 | docs/parity | CSV claimed BackIsHidden etc., 5 CustomDeck entries, default BackURL=face, duplicate-sum parity. | Rows 01/02/05/06/07/08 rewritten to observed behavior; added P39-10 (pass: classic load compatibility) and P39-11 (blocked: `-d`); rows 9→11 (pass 8, blocked 2, out 1); NOTICE updated; **fixed**. |
| P39-G6 | P2 | functional | Original duplicate-line multiplicative bug and invalid JSON. | Not emulated; documented as clean-room improvement; **accepted divergence**. |
| P39-G7 | P2 | visual/render | 4096×4096 sheet via external ImageMagick + downloaded card art; original has no PDF export. | Remains **blocked** (P39-03): no licensed art, no ImageMagick in single binary; no art invented/fetched. |
| P39-G8 | P3 | workspace extension | Original has no interactive UI (plain `:20002` listing, no viewport meta, 3900px image scroll); local serves accessible UI/API on 18139; `-o` names JPEG upstream vs JSON locally; `-I` missing file silent upstream. | Documented in P39-08/NOTICE; default `<input>.json` path already matched; **accepted divergence**. |

## Verification at commit `ccded200c67856b264d5d629805dc1731519e80a`

- `bash scripts/gate-port-p39-decker.sh` → exit 0, `P39 gate: PASS` (log `scratch/p39-work/gate-final-ccded20.log`): 8 lib + 1 bin tests pass; CLI walk PASS; HTTP walk PASS; restart persistence PASS; smoke walk PASS.
- Mutation battery: **11/11 killed**; restored source sha256 `f062fe7a2759aa9fa08b4aa8b16fadd9856dfa7b5d70997e906c1d1c731e56ec`.
- `bash scripts/check-parity.sh` → `parity ok: 46 files, 838 rows, pass=698 blocked=5 out-of-scope=135`.
- a11y (`scripts/visual-audit/a11y.js`, SERVERS=p39:18139): `PASS port-p39-decker issues=0` (4 headings, 16 focusables, focus outline solid 3px); saved `P39-a11y.json`.
- visual (`scripts/visual-audit/audit.js`): `PASS port-p39-decker`; desktop sw=cw=1280, mobile sw=cw=390, 1 table, 8 inputs, bad=[]; saved `P39-after-visual-metrics.json`. Vision check confirmed stray pipes gone at 1280×900.
- Screenshots (10 before + 10 after PNGs + metrics JSON) in worktree `docs/visual-pass/parity-close-2026-12-23/P39-*`, copied to workspace `shots/P39-*` and `shots/{a11y,audit}-p39/`. Headless Chromium session `swarm-p39` at 1280×900 and 390×844; original surfaces are its `:20002` directory listing and generated 4096×4096 deck sheet (clean-room `parity.deck`).

## Blocked / constraints

- X11/`computer_use` unreachable; used `browser_exec` headless Chromium per brief (tooling constraint).
- `dpkg-deb`, `7z` absent → `ar` + `tar`; `playwright-core` resolved via sibling worktree `p05` `NODE_PATH` (read-only, not edited).
- Deck-sheet JPEG/PDF render (P39-03) and `-d` card download (P39-11) blocked on licensed card art + no-network single-binary policy.
- Duplicate-line count bug and trailing-comma JSON in 0.9.6 not reproduced (documented improvements).

**Escalation:** none required.
