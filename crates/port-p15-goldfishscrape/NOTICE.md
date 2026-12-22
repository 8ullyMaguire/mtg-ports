# P15 — GoldfishScrape (8ullyMaguire/mtg scraper) parity port NOTICE

This crate is a clean-room, local-first Rust single-binary parity port inspired by
**8ullyMaguire/mtg `scraper` (GoldfishScrape)** (MIT License, per
`docs/REFERENCE-PLATFORMS.md`). It contains no upstream Python code or copied upstream
data, requires no Python runtime, makes no network requests, and never scrapes
MTGGoldfish, AetherHub or MtgaZone. All deck, price and format pages are computed from
the embedded clean-room fixture corpus or explicit user-supplied/permitted imports.

## Upstream attribution and behavior source

- Upstream reference: `8ullyMaguire/mtg` subproject `scraper` (`GoldfishScrape`), MIT
  License. Upstream behaviour studied from `docs/REFERENCE-PLATFORMS.md` and
  `docs/port-features/P15-goldfishscrape.md`: MTGGoldfish/AetherHub/MtgaZone decklist
  scraping (explicitly not portable), decklist dict/normalisation, `clean_database()`
  card-name cleanup rules, and the candidate deck-source naming for M32.
- No upstream source files were copied. Live-site scraping is deliberately out of
  scope: the source modes `mtggoldfish`, `aetherhub` and `mtgazone` are registered as
  disabled and refused by name with `source_disabled`; there is no HTTP client or
  network code in the binary.
- MIT License notice (upstream license): Permission is hereby granted, free of charge,
  to any person obtaining a copy of this software and associated documentation files
  (the "Software"), to deal in the Software without restriction, including without
  limitation the rights to use, copy, modify, merge, publish, distribute, sublicense,
  and/or sell copies of the Software, and to permit persons to whom the Software is
  furnished to do so, subject to the following conditions: The above copyright notice
  and this permission notice shall be included in all copies or substantial portions of
  the Software. THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
  OR IMPLIED.

## Data provenance and fixture policy

No scraping, no hidden telemetry, no invented claims about real tournament or market
data. The files under `fixtures/` are small **clean-room synthetic test fixtures**
authored for parity tests, not upstream snapshots and not claims about real MTGGoldfish
prices, decklists or format legality. Every embedded fixture seed and explicit import is
SHA-256 hashed and appended to `<data-dir>/provenance.jsonl`; repeated imports are
deduped by content hash.

- `fixtures/decks.json` (sha256 `ad2e5ae94f40ee9e0bcbdb8bbabbabe4339a28919de62e40d8f5035cec70a27a`):
  five clean-room deck fixtures across standard/modern/commander with mainboard,
  sideboard and commander sections.
- `fixtures/prices.json` (sha256 `194fd85d2f8e22e368c45293a36e882f551b20caa2dd5390d84d046c9f1bf515`):
  twenty clean-room printing price rows (nineteen card names) used for deck valuation
  and price pages.
- `fixtures/formats.json` (sha256 `280ee01780d7b1135abe10a0272b84d80aa92f51d36daceb934933c78efb189c`):
  four clean-room format fixtures (standard/modern/pioneer/commander) with legal-set
  lists and banned lists used for legality and meta-share computation.
- `fixtures/aliases.json` (sha256 `64f5213b42b402e20a1fd4b44fb1418d791f395af0cb0498b0cdaa952c0d071b`):
  clean-room misspelling aliases for `clean_database()` card-name cleanup tests.
- `fixtures/sources.json` (sha256 `2595e695c81fe94942ac9403c6355e3e30095bcec7d6d1362c1cc8709f6be63f`):
  explicit source-mode registry (three permitted modes; three disabled live-scraping
  source names).
- `assets/app.css` (sha256 `7c77dafa7d211a6ac8ae5093677a56a630aad0c5f6b7a0a78d8fef18424d9ee1`):
  own embedded UI stylesheet; shared `port-ui` assets remain in the shared crate.
- `migrations/0001_init.sql` (sha256 `03bb1b782dcd86f64b88f1e394cf0c1bfa596b76c87c0a3856bd9c04fe394bc4`):
  embedded SQLite schema applied idempotently under `--data-dir`.

## Scope notes

- Implemented: deterministic deck-list parser/normaliser (sections, quantities, set and
  collector, foil, comments, rejection rules, canonical hash), `clean_database()`
  name-cleanup/merge with dry-run and apply, explicit source modes with named refusal,
  content-hash dedupe and provenance, deck/price/format JSON APIs and embedded UI pages,
  export/import round-trip, `--headless` CLI, `serve`, `/healthz`, SQLite WAL/foreign
  keys/modes via `port-core`.
- Out of scope by policy: live scraping of MTGGoldfish, AetherHub and MtgaZone and any
  default network activity.
