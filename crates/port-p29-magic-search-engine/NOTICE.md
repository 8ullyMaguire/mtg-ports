# NOTICE — port-p29-magic-search-engine (P29)

This crate is a **clean-room behavior port** of `taw/magic-search-engine` (the Ruby
card-search engine behind mtg.wtf, upstream license MIT). No upstream source code,
Rails views/controllers/assets, database, card data dumps, or scraped pages are copied,
linked, fetched, or embedded. The single Rust binary is self-contained and makes no
external network requests. No runtime Ruby, Rails, JVM, Node, Python, or PHP is required.

## Data and fixtures

All card data is a hand-authored **clean-room fixture**, `fixtures/cards.json`, written
for this port. Card names, mana costs, type lines, Oracle text and format legality facts
are public Magic: The Gathering game facts; `oracle_id` values use the
`p29-fixture-*` prefix and deliberately do not claim to be Scryfall/MTGJSON identifiers.
Prices and artist credits in the fixture are synthetic fixture values (clearly labelled
`Fixture Artist A/B/C`) and are not live market or credit data. No card images, image
URLs or scraped records are included (`image_path` is intentionally null everywhere).

`fixtures/expected-search.json` and `fixtures/expected-card.json` are exact byte
fixtures for the `/cardapi/search?q=lightning+bolt` and `/cardapi/m10/146` responses;
they are produced by this port's binary and asserted byte-for-byte in the test suite and
the gate smoke walk.

Fixture hashes (SHA-256) and provenance are also written to
`<data-dir>/provenance.jsonl` on first seed and on every imported fixture/state.

| Fixture | SHA-256 |
|---|---|
| `fixtures/cards.json` | `9f33ea80285b7bf7101c663bb2d62ad026b3a9dde5235a4b9fe4f73b60752d13` |
| `fixtures/expected-search.json` | `21aa67e41bac66380e1bee4ceb82fc98a8c05914e1e798a83f4a53726f108d41` |
| `fixtures/expected-card.json` | `9cef8863a1f0144b1804f66d7f7fb86e9fab31d264220b8343a4536281caff6b` |
| `migrations/0001_init.sql` | `bd0160251bf6bc2070806a3b84c26043d0b3479daa15028397e43041a67af517` |

## Behavior sources

- `taw/magic-search-engine` public behavior and the mtg.wtf help/syntax documentation:
  case-insensitive card query grammar (bare name/quoted phrase, `!exact`, `name` comparisons,
  type equality/superset/subset, `o:`/`fo:` Oracle+flavour search with `~` self-reference,
  artist/keyword/ruling/set/collector-number/rarity/color/identity/mana/mana-value/power/
  toughness/loyalty/pt/produces/cast/legal/banned/restricted/watermark/year/prints/sets/block/
  layout/is predicates, implicit AND, `OR`, comma `OR`, parentheses, unary `-`, `any:` text),
  metadata (`sort`, `direction`, `unique`, `prefer`, `view`), random ordering/seed, search
  pagination, card detail with printings/legalities/rulings/prices, set pages, format pages,
  card-name autocomplete, random card page, CLI name/verbose/checklist output and the
  `/cardapi/search`, `/cardapi/:set/:id` JSON shapes.
- `docs/REFERENCE-PLATFORMS.md` and `docs/port-features/P29-magic-search-engine.md` for the
  port scope; `docs/PORT-ROADMAP.md` drop-in parity bar for the common binary surface
  (`--data-dir`, `--headless`, `serve`, `/healthz`, import/export, provenance).
- The local SQLite index uses bundled SQLite in WAL mode with an FTS5 table (`cards_fts`)
  backing `/api/fts`; schema migrations are embedded and idempotent.

## Deliberate exclusions / out-of-scope rows

- **Exact mtg.wtf Rails HTML/markup parity** is `out-of-scope`: this is a clean-room
  behavior port with embedded vanilla HTML/CSS/JS (`rust-embed`), not a copy of the Rails
  layouts, Haml/ERB views, Sprockets assets or JavaScript bundle. Compatible route shapes,
  query keys, JSON fields, status codes and empty/error states are provided.
- **Ruby on Rails UI/static pages** are `out-of-scope`: no Rails runtime, controllers,
  views or asset pipeline are shipped; the equivalent browser surface is served by Axum
  from embedded static assets.
- **Live upstream/scraped bulk downloads** are not performed: the bulk import pipeline
  accepts only user-supplied JSON fixtures/state documents (or the embedded fixture) and
  hashes them into provenance; no network importer or scraper is included.
- Some upstream regex-valued fields (`a:/.../`, `o:/.../`) and rare promo/booster
  condition classes are not implemented; the supported operators and examples are listed
  on `/help/syntax` and in the parity CSV. Unknown fields are rejected as `bad_query`
  rather than silently ignored.

## Licensing

The port crate is distributed under the workspace license GPL-3.0-only. Upstream
`magic-search-engine` is MIT-licensed (Copyright (c) 2015-2023 Tomasz Wegrzanowski);
attribution is recorded here for behavioral reference only. Magic: The Gathering is a
trademark of Wizards of the Coast; this port is not affiliated with or endorsed by
Wizards of the Coast.
