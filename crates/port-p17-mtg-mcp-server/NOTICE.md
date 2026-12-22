# NOTICE — port-p17-mtg-mcp-server

This crate is a **clean-room, single-binary parity port** of the behaviour and
surface area of [`j4th/mtg-mcp-server`](https://github.com/j4th/mtg-mcp-server)
(MIT licensed). No upstream source code, prompt text, documentation text, or
site data is copied, vendored, scraped, or downloaded. The upstream project is
used only as a behavioural reference for tool names, schemas, annotations,
prompt names/arguments, resource URI templates, format rules and provider
feature flags.

- Port licence: **GPL-3.0-only** (this workspace).
- Upstream reference: j4th/mtg-mcp-server, MIT, "composed MCP front end:
  Scryfall, Spellbook, 17Lands, EDHREC, Moxfield, Spicerack, MTGGoldfish
  (69 tools, 19 prompts, 21 resources)".
- Runtime: Rust single binary only. No Python, Node, JVM or other runtime is
  required; no network calls are made. Live provider endpoints are never
  contacted.

## Embedded fixtures and data provenance

Every fixture is either derived from the already-provenanced mtg-platform
fixture or was authored as a clearly labelled synthetic sample for local
parity tests. None is upstream or scraped data. SHA-256 values are recorded at
seed time in `<data-dir>/provenance.jsonl` by `port-core`.

| File | Origin | Notes |
| --- | --- | --- |
| `fixtures/cards.jsonl` | copied from `port-p01-scryfall` (derived from mtg-platform `data/m35_bulk_fixture.jsonl`) | 11 card records used for Scryfall/bulk/workflow responses |
| `fixtures/sets.json`, `fixtures/rulings.json` | copied from `port-p01-scryfall` | 8 sets; empty rulings map |
| `fixtures/combos.json` | synthetic, authored in this crate (`port-p17.combos.v1`) | **not** Commander Spellbook data |
| `fixtures/draft.json` | synthetic, authored in this crate (`port-p17.draft.v1`) | **not** 17Lands data |
| `fixtures/edhrec.json` | synthetic, authored in this crate (`port-p17.edhrec.v1`) | **not** EDHREC data |
| `fixtures/moxfield.json` | synthetic, authored in this crate (`port-p17.moxfield.v1`) | never fetched from Moxfield |
| `fixtures/spicerack.json` | synthetic, authored in this crate (`port-p17.spicerack.v1`) | **not** Spicerack data |
| `fixtures/goldfish.json` | synthetic, authored in this crate (`port-p17.goldfish.v1`) | never scraped from MTGGoldfish |
| `fixtures/rules.json` | clean-room rules facts authored in this crate (`port-p17.rules.v1`) | concise summaries, **not** official Comprehensive Rules text |

## Parity boundary

Tools, prompts and resources are implemented locally against the fixtures
above. Live/complete upstream data that is not present as a permitted fixture
(17Lands win-rate corpus, EDHREC commander data, Moxfield public decks,
Spicerack tournaments, MTGGoldfish metagame, Scryfall bulk downloads, official
Comprehensive Rules text) is represented by labelled synthetic samples for
behaviour tests, or reported as `blocked` with the exact missing input in
`parity/P17-mtg-mcp-server.csv`. Definitions/annotations are telemetry-free and
answers always carry `_provenance`, `Data Sources` text and
`provenance.jsonl` entries.

## Upstream trademark notice

Magic: The Gathering is a trademark of Wizards of the Coast. This port is an
unofficial, unaffiliated local tool and includes no Wizards artwork, card
images or proprietary text.
