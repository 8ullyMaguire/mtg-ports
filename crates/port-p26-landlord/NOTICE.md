# NOTICE — port-p26-landlord (P26)

This crate is a **clean-room behavior port** of the on-curve simulator pair:

- **P26a** `mtgoncurve/landlord` (Rust on-curve Monte Carlo engine; upstream license MIT) — behavior reference only.
- **P26b** `mtgoncurve/mtgoncurve.com` (web calculator front end; upstream license MIT) — behavior reference only.

No upstream source code, compiled artifacts, npm packages, or Scryfall bulk data
(`all_cards.landlord` / Scryfall bulk JSON) are copied, linked, embedded, fetched, or
scraped by this crate. The single Rust binary is self-contained and makes no external
network requests. No runtime JVM, Node, Python, PHP, or Ruby is required.

## Data and fixtures

All card data is a hand-authored **clean-room fixture**, `fixtures/cards.json`, written
for this port. Its `oracle_id` values use the `p26-cleanroom-*` prefix and deliberately do
not claim to be Scryfall identifiers. Card names and mana/type facts are public game facts;
numeric simulation results come solely from the committed fixtures below. No card prices,
images, URLs, or scraped records are included (`image_uri` is intentionally empty).

The decklists `fixtures/deck-sample.txt` and `fixtures/deck-advanced.txt` are authored
fixtures used to exercise the parser, London mulligan, auto-tapper, castability
probabilities and the `#M` / `#T` / `#X` modifiers.

Fixture hashes (SHA-256) and provenance are also written to
`<data-dir>/provenance.jsonl` on first seed and on every imported snapshot/state.

| Fixture | SHA-256 |
|---|---|
| `fixtures/cards.json` | `2c797170f674c3e13ea32571bd3bd5cf7c72f7fa0551ca19a6d4c70bfb4e7d0f` |
| `fixtures/deck-sample.txt` | `f7d915cbaeaabe191f241326772dadf4b5540c7438b43aa991096b42b81ba0e9` |
| `fixtures/deck-advanced.txt` | `21a274a14edb3188659fe38c789fd92d922dd2f3084da95745dce4f38ccea8a0` |
| `fixtures/expected-permalink.json` | `e72e6e88d9c1f8cd192d1098a559cc45d3db9c77b58b45c7ed94df6a7efef70e` |
| `migrations/0001_init.sql` | `db410f896228a8de050ba9f2360b6f6a6641d1bd29760de1f2e8e1adc1392b21` |

## Behavior sources

- `mtgoncurve/landlord` public behavior: decklist parsing, London mulligan (never /
  always / London toward a land-count filter and acceptable-hand list), opening hand and
  draw simulation, land/non-land mana counting, maximum bipartite-matching auto-tap,
  castability `P(mana|turn)`, `P(mana)`, `P(play)`, card observations and land buckets
  (`BasicLand`, `TapLand`, `CheckLand`, `ShockLand`, `OtherLand`, `ForcedLand`).
- `mtgoncurve/mtgoncurve.com` public behavior: textarea deck input, London mulligan
  selector, mulligan-on-lands checkboxes (default 0,1,6,7), play/draw toggle, hidden
  "cards to keep" hand filter, `?v0=` base64 JSON permalink, results table with
  `P(mana|turn)` / `P(mana)` / `P(play)` and >=90% highlight, Mana Sources table,
  deck statistics tags, recommended-land-count formula, explanations/about content,
  advanced `#T` / `#M` / `#X` modifiers, chart and responsive layout.
- Upstream ships `scryfall2landlord` to build its card database from Scryfall bulk data.
  This port keeps that capability via user-supplied JSON snapshots
  (`import-cards` / `POST /api/import-cards`) and records source, byte hash, version and
  count as versioned snapshots. It never downloads or bundles Scryfall data itself.

## Deliberate exclusions / blocked rows

- The mtgoncurve.com upstream ships a legacy Vue/Webpack JavaScript bundle. No JS
  third-party runtime is installed; the behavior is reimplemented as an embedded vanilla
  static-asset UI served by Axum (`rust-embed`), matching the skill's static-assets rule.
- Live Scryfall database downloads and upstream scraping are out of scope; the importer
  accepts only user-supplied local files.
- Vancouver mulligan parity is `out-of-scope` because upstream `landlord` leaves
  `mulligan/vancouver.rs` as `unimplemented!()`; the port exposes only implemented
  London variants (`london`, `never`, `always`).

## Licensing

The port crate is distributed under the workspace license GPL-3.0-only. Upstream
`landlord` and `mtgoncurve.com` are MIT-licensed; attribution is recorded here for
behavioral reference. Magic: The Gathering is a trademark of Wizards of the Coast; this
port is not affiliated with or endorsed by Wizards of the Coast.
