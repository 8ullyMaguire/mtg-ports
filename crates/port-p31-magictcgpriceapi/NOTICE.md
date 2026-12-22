# NOTICE — port-p31-magictcgpriceapi (P31)

This crate is a **clean-room behavior port** of:

- **Upstream:** `bedoherty/MagicTCGPriceAPI` (Python 2.7 / Google App Engine
  `webapp2` price checking API, MIT License, Copyright (c) 2013 Brian Doherty).

No upstream source code, HTML, scraped pages, or market-price data are copied,
embedded, fetched, or linked by this crate. The single Rust binary is
self-contained (embedded SQLite migrations, fixtures and UI assets) and makes no
external network requests. No Python, PHP, Node, Java or database server is
required at runtime.

## Behavior sources

- Public README API documentation and upstream `main.py` route behavior:
  - `GET /` -> `Hello world`
  - `GET /api/tcgplayer/price.json?cardname=&cardset=` -> `["$low", "$mid", "$high"]`
  - `GET /api/ebay/price.json?cardname=&cardset=` -> `["$lowest"]`
  - `GET /api/cfb/price.json?cardname=&cardset=` -> `["$price"]` (the README example
    uses `setname=ravnica`; the port accepts `cardset` and also the `setname` alias)
  - `GET /api/images/imageurl.json?cardname=&cardset=` -> `["<image url>"]`
  - 300-second memcache-style caching keyed `TCG`/`Ebay`/`CFB`/`Image` plus card
    name and optional set.
- Upstream `ndbmodels.py` defines a `Card` model with repeated `cardPrices` and
  `cardPriceDates`; the port exposes that shape as local per-observation price
  history (`/api/history/price.json`, CLI `history`).
- The four legacy vendor scrapers (TCGPlayer, eBay, Channel Fireball,
  magiccards.info) are **not** replicated: no scraping and no live network fetch.
  They are replaced by user-supplied local price books imported through
  `--import`, `import`, `POST /api/import` or the embedded UI.

## Data and fixtures

`fixtures/price-book.json` is an authored clean-room sample price book. Its
latest documented example quotes mirror the upstream README examples
(`Tarmogoyf` Modern Masters `["$97.25", "$115.20", "$149.98"]`, `Restoration
Angel` promo `["$11.99"]`, `Dark Confidant` ravnica `["$59.99"]`, `Pillar of
Flame` fnmp image URL `http://magiccards.info/scans/en/fnmp/150.jpg`). Other
observations (the earlier Tarmogoyf series, TCGPlayer/CFB/eBay values for the
remaining cards and the two Lightning Bolt printings) are synthetic fixture
values for exercising parsing, per-printing lookup, history, caching and
imports; they are **not** claimed to be real market data. Image URLs under
`fixtures.invalid` are non-routable placeholders.

`fixtures/expected-*.json` are exact legacy-response byte fixtures. All
fixtures, migrations, imports and state snapshots are SHA-256 hashed and
recorded in `<data-dir>/provenance.jsonl`.

| Fixture | SHA-256 |
|---|---|
| `fixtures/price-book.json` | `ae76cebd1c69800c0142f7ea7ac76fb17437d38f07dd6bd3bca99122f43f4211` |
| `fixtures/expected-tcgplayer.json` | `41062d4fd2f9f2c3720e66cca93bdaa07e77318320f428240fd6f4df5915f434` |
| `fixtures/expected-ebay.json` | `dd2d564033997f601a8d3d34cad4e7173eeff892ba93b3853dc708d61d2e6f96` |
| `fixtures/expected-cfb.json` | `5d5db4e855fe17c5cb10d818b1cdea1f19ac20e2a3cf20daf1f5f9a7fe290cd9` |
| `fixtures/expected-image.json` | `d268d17229816b7e0b1508f647cfbad251fee1dd509b69826b4142d73b2cea39` |
| `migrations/0001_init.sql` | `805bd7542804cd18f2d43f3211e62457bd1a417652f6d441ab8a72ed24322cd1` |

## Blocked row

- **P31-08 vendor feed adapters (terms/permission-gated):** blocked. Exact
  missing input: written vendor permission/terms clearance and licensed offline
  feed snapshots for TCGPlayer, eBay, Channel Fireball and magiccards.info (the
  four sites the upstream scrapers read). This port performs no scraping or live
  fetch; users may import price books they are entitled to use.

## Licensing

The port crate is distributed under the workspace license GPL-3.0-only.
Upstream `MagicTCGPriceAPI` is MIT-licensed (Copyright (c) 2013 Brian Doherty);
attribution is recorded here for behavioral reference. Magic: The Gathering is
a trademark of Wizards of the Coast; this port is not affiliated with or
endorsed by Wizards of the Coast.
