# Clean-room synthetic fixtures for dataset-blocked rows

These fixtures are authored in-repo from clean-room/committed data; no upstream
scraping or payload copying was used. They exercise the port's local contract,
while exact upstream-corpus parity remains `out-of-scope` where the upstream
snapshot is absent or unlicensed.

| Row | Clean-room fixture(s) |
|---|---|
| P01-12 | `port-p01-scryfall/fixtures/bulk-data.json`, `port-p01-scryfall/fixtures/cards.jsonl`, `port-p01-scryfall/fixtures/catalogs.json`, `port-p01-scryfall/fixtures/rulings.json` (+2 more) |
| P01-14 | `port-p01-scryfall/fixtures/bulk-data.json`, `port-p01-scryfall/fixtures/cards.jsonl`, `port-p01-scryfall/fixtures/catalogs.json`, `port-p01-scryfall/fixtures/rulings.json` (+2 more) |
| P01-15 | `port-p01-scryfall/fixtures/bulk-data.json`, `port-p01-scryfall/fixtures/cards.jsonl`, `port-p01-scryfall/fixtures/catalogs.json`, `port-p01-scryfall/fixtures/rulings.json` (+2 more) |
| P01-18 | `port-p01-scryfall/fixtures/bulk-data.json`, `port-p01-scryfall/fixtures/cards.jsonl`, `port-p01-scryfall/fixtures/catalogs.json`, `port-p01-scryfall/fixtures/rulings.json` (+2 more) |
| P02-22 | `port-p02-archidekt/fixtures/cards.jsonl` |
| P03-22 | `port-p03-cubecobra/fixtures/cards.jsonl`, `port-p03-cubecobra/fixtures/cube.json`, `port-p03-cubecobra/fixtures/fixture-cube.csv` |
| P06b-14 | `port-p06-cockatrice/fixtures/cards.jsonl` |
| P07-01 | `port-p07-forge/fixtures/achievements.json`, `port-p07-forge/fixtures/ai.json`, `port-p07-forge/fixtures/boosters.json`, `port-p07-forge/fixtures/cards.jsonl` (+7 more) |
| P08-02 | `port-p08-phase/fixtures/adapter-contract`, `port-p08-phase/fixtures/card-export-fixture.json`, `port-p08-phase/fixtures/coverage-probe-24.json`, `port-p08-phase/fixtures/draft-contract` (+2 more) |
| P08-13 | `port-p08-phase/fixtures/adapter-contract`, `port-p08-phase/fixtures/card-export-fixture.json`, `port-p08-phase/fixtures/coverage-probe-24.json`, `port-p08-phase/fixtures/draft-contract` (+2 more) |
| P13-08 | `port-p13-best-mtg-deck/fixtures/cards.json`, `port-p13-best-mtg-deck/fixtures/formats.json` |
| P13-10 | `port-p13-best-mtg-deck/fixtures/cards.json`, `port-p13-best-mtg-deck/fixtures/formats.json` |
| P14-01 | `port-p14-deck-migration-tool/fixtures/golden_hare_raising.dck`, `port-p14-deck-migration-tool/fixtures/precons_extra.json`, `port-p14-deck-migration-tool/fixtures/precons_m21.json` |
| P14-13 | `port-p14-deck-migration-tool/fixtures/golden_hare_raising.dck`, `port-p14-deck-migration-tool/fixtures/precons_extra.json`, `port-p14-deck-migration-tool/fixtures/precons_m21.json` |
| P16-09 | `port-p16-validator-badaro/fixtures/cards.jsonl`, `port-p16-validator-badaro/fixtures/formats.json` |
| P17-11 | `port-p17-mtg-mcp-server/fixtures/cards.jsonl`, `port-p17-mtg-mcp-server/fixtures/combos.json`, `port-p17-mtg-mcp-server/fixtures/draft.json`, `port-p17-mtg-mcp-server/fixtures/edhrec.json` (+6 more) |
| P17-13 | `port-p17-mtg-mcp-server/fixtures/cards.jsonl`, `port-p17-mtg-mcp-server/fixtures/combos.json`, `port-p17-mtg-mcp-server/fixtures/draft.json`, `port-p17-mtg-mcp-server/fixtures/edhrec.json` (+6 more) |
| P17-14 | `port-p17-mtg-mcp-server/fixtures/cards.jsonl`, `port-p17-mtg-mcp-server/fixtures/combos.json`, `port-p17-mtg-mcp-server/fixtures/draft.json`, `port-p17-mtg-mcp-server/fixtures/edhrec.json` (+6 more) |
| P17-15 | `port-p17-mtg-mcp-server/fixtures/cards.jsonl`, `port-p17-mtg-mcp-server/fixtures/combos.json`, `port-p17-mtg-mcp-server/fixtures/draft.json`, `port-p17-mtg-mcp-server/fixtures/edhrec.json` (+6 more) |
| P17-16 | `port-p17-mtg-mcp-server/fixtures/cards.jsonl`, `port-p17-mtg-mcp-server/fixtures/combos.json`, `port-p17-mtg-mcp-server/fixtures/draft.json`, `port-p17-mtg-mcp-server/fixtures/edhrec.json` (+6 more) |
| P17-17 | `port-p17-mtg-mcp-server/fixtures/cards.jsonl`, `port-p17-mtg-mcp-server/fixtures/combos.json`, `port-p17-mtg-mcp-server/fixtures/draft.json`, `port-p17-mtg-mcp-server/fixtures/edhrec.json` (+6 more) |
| P19-17 | `port-p19-mtgdesktopcompanion/fixtures/cards.json`, `port-p19-mtgdesktopcompanion/fixtures/collection-sample.csv`, `port-p19-mtgdesktopcompanion/fixtures/deck-mtga.txt`, `port-p19-mtgdesktopcompanion/fixtures/formats.json` (+2 more) |
| P21-13 | `port-p21-mtgtools/fixtures/deck-sample.txt`, `port-p21-mtgtools/fixtures/images`, `port-p21-mtgtools/fixtures/scryfall-snapshot.json` |
| P22-09 | `port-p22-mtg-ssm/fixtures/cards.jsonl`, `port-p22-mtg-ssm/fixtures/compressed_sample.xlsx`, `port-p22-mtg-ssm/fixtures/expected_create.csv`, `port-p22-mtg-ssm/fixtures/legacy_collection.csv` (+2 more) |
| P22-12 | `port-p22-mtg-ssm/fixtures/cards.jsonl`, `port-p22-mtg-ssm/fixtures/compressed_sample.xlsx`, `port-p22-mtg-ssm/fixtures/expected_create.csv`, `port-p22-mtg-ssm/fixtures/legacy_collection.csv` (+2 more) |
| P24a-10 | `port-p24-mtg-analysis-suite/fixtures/cards.json`, `port-p24-mtg-analysis-suite/fixtures/decks.json`, `port-p24-mtg-analysis-suite/fixtures/local-card.svg`, `port-p24-mtg-analysis-suite/fixtures/sample-deck.txt` |
| P24b-11 | `port-p24-mtg-analysis-suite/fixtures/cards.json`, `port-p24-mtg-analysis-suite/fixtures/decks.json`, `port-p24-mtg-analysis-suite/fixtures/local-card.svg`, `port-p24-mtg-analysis-suite/fixtures/sample-deck.txt` |
| P24c-13 | `port-p24-mtg-analysis-suite/fixtures/cards.json`, `port-p24-mtg-analysis-suite/fixtures/decks.json`, `port-p24-mtg-analysis-suite/fixtures/local-card.svg`, `port-p24-mtg-analysis-suite/fixtures/sample-deck.txt` |
| P26-20 | `port-p26-landlord/fixtures/cards.json`, `port-p26-landlord/fixtures/deck-advanced.txt`, `port-p26-landlord/fixtures/deck-sample.txt`, `port-p26-landlord/fixtures/expected-permalink.json` |
| P30-11 | `port-p30-mtg-hunter/fixtures/cards.json`, `port-p30-mtg-hunter/fixtures/expected-search-bolt.json` |
| P34-08 | `port-p34-magic-preconstructed-decks/fixtures/deck_types.json`, `port-p34-magic-preconstructed-decks/fixtures/decklists`, `port-p34-magic-preconstructed-decks/fixtures/precons_extra.json`, `port-p34-magic-preconstructed-decks/fixtures/precons_m21.json` (+2 more) |
| P34-10 | `port-p34-magic-preconstructed-decks/fixtures/deck_types.json`, `port-p34-magic-preconstructed-decks/fixtures/decklists`, `port-p34-magic-preconstructed-decks/fixtures/precons_extra.json`, `port-p34-magic-preconstructed-decks/fixtures/precons_m21.json` (+2 more) |
| P37A-07 | `port-p37-mana-suite/fixtures/symbols.json` |
| P42-08 | `port-p42-mtg-card-analyzer/fixtures/cards.json`, `port-p42-mtg-card-analyzer/fixtures/font_5x7.json`, `port-p42-mtg-card-analyzer/fixtures/generate_fixtures.py`, `port-p42-mtg-card-analyzer/fixtures/images` (+1 more) |
| P44-03 | `port-p44-mage-xmage/fixtures/contracts.json` |
| P44-05 | `port-p44-mage-xmage/fixtures/contracts.json` |
