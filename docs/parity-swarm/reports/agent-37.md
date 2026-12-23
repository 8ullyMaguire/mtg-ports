# Agent 37 — P32 MTG Mazz3rr parity close

- **Port:** P32 (`port-p32-mtg-mazz3rr`)
- **Branch:** `parity/p32-mtg-mazz3rr` (not merged, not pushed)
- **Commit:** `bc80f199ed285570d071700077183d95cf3af1f2`
- **Worktree:** `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p32-mtg-mazz3rr`

## Method (black box only)

- Original observed as the live GitHub repo `https://github.com/mazz3rr/mtg/` in headless Chromium (`swarm-p32`, 1280x900 + 390x844) and official release `.dck` data dumps read via HTTP Range requests (zip directory + single member formats only).
- The original has **no hosted web UI** and no PyPI package. Its observable surfaces are the GitHub documentation page and release data dumps; local UI parity was therefore judged on clean-room design/a11y/responsive quality plus functional parity against documented behaviors and published file shapes.
- X11 desktop `computer_use` unavailable (no reachable X11 display); recorded tooling constraint.
- No upstream source, checkout, code, assets, or deck data read/grepped/copied. No network client added.

## Gaps closed

1. **P32-G1 (P1, responsive)** — mobile overflow on 5 surfaces (decks 485, deck 624 via `PRE` sw 3589, cards 535, sources 450, provenance 1032 vs 390; provenance path/hash clipped). Fixed with `min-width:0`, table scroll regions (`.table-wrap`, captions, `scope=col`), wrapping `pre`/`code`, hash/path break rules and mobile CSS. After: all 9 pages `sw=cw=390`, `bad=0`.
2. **P32-G2 (P1, functional UI)** — dead app.js branches: no rendered `#card-form`/`#cards-json`/`#load-sample` (only `deck-form` existed). Added the card bulk import section, sample fixture loader and author override; rewrote app.js with status/busy/empty guards. Browser run: sample loaded 414 chars → preview 200 (main 60 / side 15) → import 200 (`deck_id=3`) → card import 200 (`cards=1`, `version=ui-smoke-v1`).
3. **P32-G3 (P2, parity)** — parser could not ingest its own Forge/XMage exports or published release `.dck` shapes. Added bracketed sections (`[metadata]`, `[Main]`, `[Sideboard]`, `[Commander]`, `[Companion]`), `Name=`/`Format=`/… and `NAME:`/`FORMAT:`/… metadata headers, XMage `[SET:COLLECTOR]` prefixes, Forge `Name|SET[|COLL]` lines. Tests + CLI gate round-trip verify main=60/side=15 and commander main=60/commander=1; XMage commander returns Atraxa in `SB:` lines.
4. **P32-G4 (P2, UX/parity)** — added descriptive export filenames (`format[_date]__author_title.ext`), `export-deck --out-dir`, HTTP `download=1` raw text with `Content-Disposition: attachment; filename="forge__cleanroom-fixture_P32_Cleanroom_Mono-Red.dck"`, and detail-page export links with `raw=1&download=1` + `download=` names.
5. **P32-G5 (P2, visual/a11y)** — rebuilt shell: masthead + inline SVG mark + chips, active nav `aria-current="page"`, skip link, 3px `:focus-visible` outline, light/dark tokens, stat cards/meta grids, export links, JSON details, captions/scope. Before tab outline measured `none 3px`; after Tab on skip link and Import shows `solid 3px rgb(29,78,216)`; all home controls labelled.
6. **P32-G6 (P3, evidence)** — documented original method/status in report and `NOTICE.md` (including black-box release format verification).

## Paired evidence

- Screenshots in `docs/visual-pass/parity-close-2026-12-23/`: `P32-before-orig-repo-*`, `P32-before-local-*` (9 desktop + 6 mobile), `P32-after-local-*` (9 desktop + 9 mobile + 3 workflow/focus).
- JSON evidence: `P32-after-local.json` (full mobile metrics all 9 pages), `P32-before-local-mobile.json`, `P32-a11y-before.json`, `P32-a11y-after.json`, `P32-visual-after.json`.
- 17 key paired files copied to `/home/alvaro/.hermes/profiles/coding/cache/scratch/parity-close-2026-12-23/shots/`.
- Vision spot-checks: provenance mobile wraps full SHA-256 in a contained region, no clipping; deck mobile no overflow; home desktop hierarchy/forms intact.

## Gate output (exact)

```
parity rows: 10; pass=8 blocked=0 out=2
fixture hashes:
c77f45e45cbf2460911eb64698ecc86e552331fec2cead40683b86810903372a  crates/port-p32-mtg-mazz3rr/fixtures/cards.json
401c5ec2aa39df31d0e1a3ac6bfc54b994e7bbd5ca40c95ebebfb3e24bc49be7  crates/port-p32-mtg-mazz3rr/fixtures/deck-arena.txt
0f1a898ef37c20657edb01af8ed41210ede1f02c0f6bb6de80d57ca828a18aee  crates/port-p32-mtg-mazz3rr/fixtures/deck-commander.txt
b74df934409c30cda6b97a4f618e01516c9aee1210abf9d137be7f87b4dcc797  crates/port-p32-mtg-mazz3rr/fixtures/expected-extended.txt
0f90d4ced0c9f48b098b699e1028b0d2d292a7d7a1ccc133f728e86504b4329b  crates/port-p32-mtg-mazz3rr/fixtures/expected-regular.txt
e3f91bfc66a61391c8203122544af7d37c4ca5f446fad97819b25d234307ef4f  crates/port-p32-mtg-mazz3rr/fixtures/sources.json
fae94f66f24ed7fa7758e11a06eac426ac3ab6d8e9933fa58abb30ed26b1e674  crates/port-p32-mtg-mazz3rr/migrations/0001_init.sql
2c5c5bb19786b50bf595cec16be906308ea44ed33c8af5c083f3f7b172a65b7f  crates/port-p32-mtg-mazz3rr/assets/app.js
e799e3ffa8702d97d7d47e2bfca6ab26c524f3269fb1151a8f7c086032db28ed  crates/port-p32-mtg-mazz3rr/assets/index.html
636f64eda713e783217d80295631c87eff70e0085dba09f5c23c5ced7259ae44  crates/port-p32-mtg-mazz3rr/assets/style.css

running 9 tests
.........
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.39s

    Finished `release` profile [optimized] target(s) in 9.43s
CLI smoke: status/decks/deck/cards/card/snapshots/sources/parse-decklist/normalize/exports/import/dedupe/disabled-source/state-roundtrip/cards/provenance/permissions PASS
HTTP smoke: health/status/cards/snapshots/decks/deck/exports/parse/normalize/import/dedupe/disabled-source/state/provenance/UI/assets/404 PASS
mutation killed: drop duplicate-card quantity merge
mutation killed: accept zero quantity in parser
mutation killed: relax four-of playset cap
mutation killed: hide disabled source rows from refusal path
mutation killed: disable deck content-hash dedupe
mutation killed: disable card snapshot content-hash dedupe
mutation killed: invert aggro average-CMC threshold
mutation killed: export extended decklist for arena format
mutation killed: drop exported deck Name metadata on import
mutation killed: stop parsing XMage [SET:COLLECTOR] prefix
mutation killed: use wrong extension for forge/xmage export filenames
mutation kills: 11/11
P32 gate: PASS
```

Additional checks:

```
bash scripts/check-parity.sh
parity ok: 46 files, 838 rows, pass=701 blocked=3 out-of-scope=134

a11y.js: PASS p32-after issues=0 / AUDITED 1 passed=1 failed=0
audit.js: PASS p32-after / AUDITED 1 passed=1 failed=0 (desktop sw=1280 cw=1280 bad=0; mobile sw=390 cw=390 bad=0)
```

## Parity CSV changes

- `P32-03` — added UI card bulk import form evidence.
- `P32-04` — added Forge/XMage import-back behavior/test/evidence.
- `P32-08` — added round-trip, descriptive filename, `--out-dir`, `Content-Disposition` evidence.
- `P32-10` — added responsive accessible UI shell, a11y pass and zero mobile overflow evidence.

No rows added/removed; still 10 rows (`pass=8`, `out-of-scope=2`).

## Blocked / escalation

- None. Both temporary servers were stopped; no merge or push performed.
