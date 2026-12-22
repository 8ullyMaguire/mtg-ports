# NOTICE — port-p32-mtg-mazz3rr (P32)

This crate is a **clean-room behavior port** of `mazz3rr/mtg` (mtg-mazz3rr), the
Python deck data scraping/normalising tool. Upstream license: MIT, Copyright (c) 2023
piotr.mazik@protonmail.com. Upstream repository is used as a behavioral reference only
(see `docs/port-features/P32-mtg-mazz3rr.md`, `docs/REFERENCE-PLATFORMS.md`).

No upstream source code, compiled artifacts, scraped decklists, images, or Scryfall bulk
data are copied, linked, embedded, fetched, or scraped by this crate. The single Rust
binary is self-contained and has no HTTP client: it never fetches YouTube, deck sites,
or Scryfall. No Python (or JVM/Node/PHP/Ruby) runtime is required.

Port license: GPL-3.0-only (workspace license). Upstream MIT attribution is recorded here
for the behavior reference; no upstream code is incorporated.

## Data and fixtures

All embedded data is hand-authored clean-room fixture data under `fixtures/`. Card names,
mana costs, set codes and type lines are public Magic: The Gathering game facts; IDs use
the `p32-cleanroom-*` prefix and deliberately do not claim to be Scryfall identifiers.
No card prices, images, URLs or scraped records are included.

| Fixture / embedded file | SHA-256 |
|---|---|
| `fixtures/cards.json` | `c77f45e45cbf2460911eb64698ecc86e552331fec2cead40683b86810903372a` |
| `fixtures/deck-arena.txt` | `401c5ec2aa39df31d0e1a3ac6bfc54b994e7bbd5ca40c95ebebfb3e24bc49be7` |
| `fixtures/deck-commander.txt` | `0f1a898ef37c20657edb01af8ed41210ede1f02c0f6bb6de80d57ca828a18aee` |
| `fixtures/expected-extended.txt` | `b74df934409c30cda6b97a4f618e01516c9aee1210abf9d137be7f87b4dcc797` |
| `fixtures/expected-regular.txt` | `0f90d4ced0c9f48b098b699e1028b0d2d292a7d7a1ccc133f728e86504b4329b` |
| `fixtures/sources.json` | `e3f91bfc66a61391c8203122544af7d37c4ca5f446fad97819b25d234307ef4f` |
| `migrations/0001_init.sql` | `fae94f66f24ed7fa7758e11a06eac426ac3ab6d8e9933fa58abb30ed26b1e674` |
| `assets/app.js` | `1f69af7b5c70523f7df8471f28eea68e29fb29beddb253e876e7965b97c68c25` |
| `assets/index.html` | `a037d51bb6697211013e1b9fca6504e0502fbd8f0831e6dff602eb3f6a76d5f1` |
| `assets/style.css` | `2e27b12c9ee7c9a142865c961bc4f76f02c6ad964a152869f172ba8c9ce3c9de` |

The same fixture hashes are reported by `status` / `/healthz` (`fixture_hashes`) and
written to `<data-dir>/provenance.jsonl` on first seed and on every accepted import.
Decklist content hashes use SHA-256; regular/extended decklist IDs are the first 32 hex
digits rendered in 8-4-4-4-12 UUID form, matching upstream `getid` behavior.

## Behavior sources

- `docs/port-features/P32-mtg-mazz3rr.md` (10-row feature inventory; P32-01..P32-10)
- `docs/REFERENCE-PLATFORMS.md` and `docs/PORT-ROADMAP.md` (mtg-ports parity bar)
- Upstream public behavior studied from its source: Arena/MTGO `LinesParser` section
  headers (About/Name/Deck/Sideboard/Commander/Companion incl. multilingual aliases),
  regular/extended/inverted playset lines, `4x`, `SB:`, comments, duplicate-line merge;
  card resolution (set+collector agreement then name, multiface first-face fallback);
  deck validation (minimum 60 maindeck+commander, 4-of max or commander singleton,
  basic lands unlimited, sideboard cut to 15, commander sideboard discard, companion
  validation/insertion), normalisation/stats (colors, color identity, type/rarity/set
  counts, average CMC excluding zero-cost cards, archetype/theme heuristics, warnings),
  content-hash dedupe, and exports (arena regular/extended, JSON, Forge, XMage).

## Deliberate exclusions / blocked rows

- P32-01 YouTube decklist scraping — **out-of-scope** (live scraping is not portable;
  `youtube` is registered disabled and refused with `source_disabled`).
- P32-02 43 deck-site scrapers (Aetherhub/Archidekt/17Lands/etc.) — **out-of-scope**
  (all site names are registered disabled and refused by name; no network client).
- No rows are `blocked`: Scryfall bulk data is handled only via explicit user-supplied
  snapshots (`import-cards` / `--import` / `POST /api/import-cards`), with embedded
  clean-room fixtures for offline parity tests. No licensed or scraped fixture is needed.
- The upstream `mtg.zones` live site scraping/URL metadata fetch is not ported; this port
  accepts local files and explicit source modes only (`user-supplied`,
  `permitted-fixture`, `permitted-snapshot`).
