# P12 — Heirloom v1 + v2 parity port NOTICE

This crate is a clean-room, local-first Rust single-binary parity port inspired by
**8ullyMaguire/mtg** `heirloom_v1` (PHP/MySQL site) and `heirloom_v2` (Flask/SQLAlchemy site).
The upstream repository has no top-level licence file for these subprojects, so this port
adopts the documented rules, numbers and formats as behavior facts only: no upstream PHP,
Python, SQL, JSON fixture, asset or HTML was copied, and no runtime depends on PHP, Python,
MySQL, Flask or network access.

## Upstream attribution and behavior sources

- Upstream reference: `8ullyMaguire/mtg`, subprojects `heirloom_v1` and `heirloom_v2`
  (no licence file in the repository; reference/behavior study only).
- Heirloom v1 rules and numbers were read as public format facts from upstream README/source:
  MTGO origin caps common $0.05 / uncommon $0.10 / rare $0.20 / mythic $1.00, one cheap
  eligible printing makes a card legal, promo/precon printings evaluated at original highest
  rarity from a legal set, paper EUR variant caps 0.15 / 0.25 / 0.40 / 0.40, monthly legality
  refresh idea, trend price compared with low/high, and the observed MySQL loader thresholds
  (common usd<=0.25 & tix<=0.13; uncommon 0.35/0.25; rare/special 0.60/0.50; mythic 1.00/1.00;
  basic lands always legal).
- Heirloom v2 rules and schema shape were read from upstream `price_grabber.py`,
  `legality_list_creator.py`, `schema.py`, `models.py` and Flask routes: per-card
  `heirloom_legal` flag from `usd <= 0.5 and tix <= 0.2`, lowest price seen across sets,
  price history, per-set printing prices, search page filtering Heirloom legality, and the
  `/`, `/index`, `/search`, `/user/<name>`, 404 routes.
- MTGGoldfish per-set scraping in upstream is deliberately **out of scope** under the
  project data policy (no scraping, no bypassing terms). Local committed fixture price books
  and user-supplied JSON price-book imports replace it; network is never used.

## Data provenance and fixture policy

No scraping, no hidden telemetry, no invented claims about live card data. All data comes
from the committed clean-room fixtures under `fixtures/` or user-supplied imports; every
seed/import is SHA-256 hashed and appended to `<data-dir>/provenance.jsonl`.

- `fixtures/pricebook.json` (sha256 `9559829b4fb2363b6d89ca08fcbca9d66211f2c3b18b243bfa37ee59f0af5d66`):
  clean-room **synthetic** test price book authored for parity tests (12 cards, 5 synthetic
  sets, promo/precon printings, 3-currency prices and price history). It is not upstream
  data and not a claim about actual card prices.
- `fixtures/deck-sample.txt` (sha256 `c00ec5c060c6f505c0c04d87ae149a69fd7bfe90d64f77d5320a09b871708fa1`):
  clean-room synthetic decklist used by the smoke walk to show the v1/v2 legality difference
  (Sunlit Archive is v1-legal but v2-illegal).
- `migrations/0001_init.sql` (sha256 `53832e22c30cd84c1c24ef601f2071c4a959c40250c3594b3a1ce52b440f34ac`):
  embedded idempotent SQLite schema (cards, sets, printings, card_prices, price_history,
  snapshots, legality_snapshots, imports, `v2_card` view).
- `assets/app.css` (sha256 `18738a5380e9c1e1900082bc22aec6173e5a9c3be171c3bc942e710e38e7076c`):
  original embedded stylesheet (rust-embed); shared assets come from `port-ui`
  (`/assets/README.txt`).

## Scope notes

- CLIs/HTTP APIs cover v1 per-rarity policies (`v1-mtgo`, `v1-paper-eur`, `v1-mysql`),
  one-cheap-printing legality, promo/precon original-rarity handling, monthly frozen
  snapshots with explicit refresh, v2 per-card `heirloom_legal`, lowest-price-seen across
  sets, per-set printing prices, price history, trend vs low/high views, deck checker,
  legal-list endpoints/pages, imports/exports and both v1/v2 UI routes.
- Live MTGO seller/cardbot price feeds and MTGGoldfish scraping are absent by design:
  the corresponding parity rows are `blocked` (live MTGO seller feed) or `out-of-scope`
  (scraping under data policy). Local price-book import is the supported data path.
