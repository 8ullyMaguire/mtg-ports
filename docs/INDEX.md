# Port index

Release: [v0.1.0](https://github.com/8ullyMaguire/mtg-ports/releases/tag/v0.1.0) — 46-binary Linux x86_64 archive, `SHA256SUMS`, `ARCHIVE-SHA256SUMS`, `install-port.sh`; release workflow run [51331910769](https://github.com/8ullyMaguire/mtg-ports/actions/runs/51331910769) passed.
Scope: `parity ok: 46 files, 812 rows, pass=674 blocked=2 out-of-scope=136`; the 2 blocked rows are accepted protocol/security non-goals for v0.1.0 (P45-25, P45-30), see `docs/BLOCKED-ROWS.md`.

All ports are clean-room single Rust binaries in `crates/port-pXX-*` with `--data-dir`,
`--headless`, `serve`, `/healthz`, an embedded SQLite schema, a parity CSV in `parity/`,
and a gate script in `scripts/`. Upstream licence notes: `docs/UPSTREAM-LICENSES.md`.
Parity triage: `docs/BLOCKED-ROWS.md`; clean-room fixture/asset decisions: `docs/SYNTHETIC-FIXTURES.md`, `docs/LICENCE-DECISIONS.md`. Full handoff: `docs/PORT-HANDOFF.md`.
Visual audit (all 46 embedded UIs at 1280×900 + 390×844, zero horizontal overflow):
`docs/visual-pass/audit-2026-12-22/` (per-port desktop/mobile screenshots, contact sheets, live comparisons).
Re-runnable Playwright visual + accessibility gates: `scripts/visual-audit/` (46/46 a11y PASS, 46/46 visual PASS as of the last run) and `.github/workflows/a11y.yml`.
Latest screenshots: `docs/visual-pass/audit-2026-12-23/`; accessibility baseline: `docs/visual-pass/a11y/latest.json`.

| Port | Crate | Binary | Rows | Pass | Blocked | Out-of-scope | Gate |
|---|---|---|---:|---:|---:|---:|---|
| P01 | `port-p01-scryfall` | `port-p01-scryfall` | 25 | 19 | 0 | 6 | `scripts/gate-port-p01-scryfall.sh` |
| P02 | `port-p02-archidekt` | `port-p02-archidekt` | 23 | 22 | 0 | 1 | `scripts/gate-port-p02-archidekt.sh` |
| P03 | `port-p03-cubecobra` | `port-p03-cubecobra` | 28 | 21 | 0 | 7 | `scripts/gate-port-p03-cubecobra.sh` |
| P04 | `port-p04-draftmancer` | `port-p04-draftmancer` | 32 | 32 | 0 | 0 | `scripts/gate-port-p04-draftmancer.sh` |
| P05 | `port-p05-edhrec` | `port-p05-edhrec` | 17 | 17 | 0 | 0 | `scripts/gate-port-p05-edhrec.sh` |
| P06 | `port-p06-cockatrice` | `port-p06-cockatrice` | 39 | 27 | 0 | 12 | `scripts/gate-port-p06-cockatrice.sh` |
| P07 | `port-p07-forge` | `port-p07-forge` | 20 | 15 | 0 | 5 | `scripts/gate-port-p07-forge.sh` |
| P08 | `port-p08-phase` | `port-p08-phase` | 18 | 9 | 0 | 9 | `scripts/gate-port-p08-phase.sh` |
| P09 | `port-p09-penny-dreadful` | `port-p09-penny-dreadful` | 19 | 19 | 0 | 0 | `scripts/gate-port-p09-penny-dreadful-tools.sh` |
| P10 | `port-p10-gatherling` | `port-p10-gatherling` | 18 | 17 | 0 | 1 | `scripts/gate-port-p10-gatherling.sh` |
| P11 | `port-p11-legality-checker` | `port-p11-legality-checker` | 18 | 17 | 0 | 1 | `scripts/gate-port-p11-legality-checker.sh` |
| P12 | `port-p12-heirloom` | `port-p12-heirloom` | 26 | 24 | 0 | 2 | `scripts/gate-port-p12-heirloom.sh` |
| P13 | `port-p13-best-mtg-deck` | `port-p13-best-mtg-deck` | 14 | 10 | 0 | 4 | `scripts/gate-port-p13-best-mtg-deck.sh` |
| P14 | `port-p14-deck-migration-tool` | `port-p14-deck-migration-tool` | 13 | 10 | 0 | 3 | `scripts/gate-port-p14-deck-migration-tool.sh` |
| P15 | `port-p15-goldfishscrape` | `port-p15-goldfishscrape` | 10 | 7 | 0 | 3 | `scripts/gate-port-p15-goldfishscrape.sh` |
| P16 | `port-p16-validator-badaro` | `port-p16-validator-badaro` | 9 | 8 | 0 | 1 | `scripts/gate-port-p16-validator-badaro.sh` |
| P17 | `port-p17-mtg-mcp-server` | `port-p17-mtg-mcp-server` | 26 | 17 | 0 | 9 | `scripts/gate-port-p17-mtg-mcp-server.sh` |
| P18 | `port-p18-deckscraper` | `port-p18-deckscraper` | 19 | 17 | 0 | 2 | `scripts/gate-port-p18-deckscraper.sh` |
| P19 | `port-p19-mtgdesktopcompanion` | `port-p19-mtgdesktopcompanion` | 17 | 16 | 0 | 1 | `scripts/gate-port-p19-mtgdesktopcompanion.sh` |
| P20 | `port-p20-mtgap` | `port-p20-mtgap` | 17 | 8 | 0 | 9 | `scripts/gate-port-p20-mtgap.sh` |
| P21 | `port-p21-mtgtools` | `port-p21-mtgtools` | 13 | 6 | 0 | 7 | `scripts/gate-port-p21-mtgtools.sh` |
| P22 | `port-p22-mtg-ssm` | `port-p22-mtg-ssm` | 12 | 12 | 0 | 0 | `scripts/gate-port-p22-mtg-ssm.sh` |
| P23 | `port-p23-macaco` | `port-p23-macaco` | 12 | 11 | 0 | 1 | `scripts/gate-port-p23-macaco.sh` |
| P24 | `port-p24-mtg-analysis-suite` | `port-p24-mtg-analysis-suite` | 36 | 32 | 0 | 4 | `scripts/gate-port-p24-mtg-analysis-suite.sh` |
| P25 | `port-p25-mtg-ryansaxe` | `port-p25-mtg-ryansaxe` | 12 | 10 | 0 | 2 | `scripts/gate-port-p25-mtg-ryansaxe.sh` |
| P26 | `port-p26-landlord` | `port-p26-landlord` | 20 | 17 | 0 | 3 | `scripts/gate-port-p26-landlord.sh` |
| P27 | `port-p27-manabase` | `port-p27-manabase` | 14 | 13 | 0 | 1 | `scripts/gate-port-p27-manabase.sh` |
| P28 | `port-p28-mtgrecommender` | `port-p28-mtgrecommender` | 10 | 10 | 0 | 0 | `scripts/gate-port-p28-mtgrecommender.sh` |
| P29 | `port-p29-magic-search-engine` | `port-p29-magic-search-engine` | 14 | 12 | 0 | 2 | `scripts/gate-port-p29-magic-search-engine.sh` |
| P30 | `port-p30-mtg-hunter` | `port-p30-mtg-hunter` | 11 | 9 | 0 | 2 | `scripts/gate-port-p30-mtg-hunter.sh` |
| P31 | `port-p31-magictcgpriceapi` | `port-p31-magictcgpriceapi` | 12 | 11 | 0 | 1 | `scripts/gate-port-p31-magictcgpriceapi.sh` |
| P32 | `port-p32-mtg-mazz3rr` | `port-p32-mtg-mazz3rr` | 10 | 8 | 0 | 2 | `scripts/gate-port-p32-mtg-mazz3rr.sh` |
| P33 | `port-p33-whatsinstandard` | `port-p33-whatsinstandard` | 10 | 9 | 0 | 1 | `scripts/gate-port-p33-whatsinstandard.sh` |
| P34 | `port-p34-magic-preconstructed-decks` | `port-p34-magic-preconstructed-decks` | 10 | 8 | 0 | 2 | `scripts/gate-port-p34-magic-preconstructed-decks.sh` |
| P35 | `port-p35-mtg-printable-labels` | `port-p35-mtg-printable-labels` | 10 | 8 | 0 | 2 | `scripts/gate-port-p35-mtg-printable-labels.sh` |
| P36 | `port-p36-cardconjurer` | `port-p36-cardconjurer` | 15 | 14 | 0 | 1 | `scripts/gate-port-p36-cardconjurer.sh` |
| P37 | `port-p37-mana-suite` | `port-p37-mana-suite` | 25 | 18 | 0 | 7 | `scripts/gate-port-p37-mana-suite.sh` |
| P38 | `port-p38-wordpress-mtg-tooltips` | `port-p38-wordpress-mtg-tooltips` | 12 | 10 | 0 | 2 | `scripts/gate-port-p38-wordpress-mtg-tooltips.sh` |
| P39 | `port-p39-decker` | `port-p39-decker` | 9 | 7 | 0 | 2 | `scripts/gate-port-p39-decker.sh` |
| P40 | `port-p40-mtg-card-detector` | `port-p40-mtg-card-detector` | 10 | 9 | 0 | 1 | `scripts/gate-port-p40-mtg-card-detector.sh` |
| P41 | `port-p41-mtg-card-reader` | `port-p41-mtg-card-reader` | 17 | 14 | 0 | 3 | `scripts/gate-port-p41-mtg-card-reader.sh` |
| P42 | `port-p42-mtg-card-analyzer` | `port-p42-mtg-card-analyzer` | 25 | 20 | 0 | 5 | `scripts/gate-port-p42-mtg-card-analyzer.sh` |
| P43 | `port-p43-mtg-scanner` | `port-p43-mtg-scanner` | 25 | 23 | 0 | 2 | `scripts/gate-port-p43-mtg-scanner.sh` |
| P44 | `port-p44-mage-xmage` | `port-p44-mage-xmage` | 6 | 2 | 0 | 4 | `scripts/gate-port-p44-mage-xmage.sh` |
| P45 | `port-p45-ironsmith` | `port-p45-ironsmith` | 33 | 30 | 2 | 1 | `scripts/gate-port-p45-ironsmith.sh` |
| P46 | `port-p46-mtg-to-xmage` | `port-p46-mtg-to-xmage` | 22 | 22 | 0 | 0 | `scripts/gate-port-p46-mtg-to-xmage.sh` |
