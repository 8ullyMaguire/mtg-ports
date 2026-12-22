# P19 — MTG Desktop Companion clean-room port notice

`port-p19-mtgdesktopcompanion` is a clean-room single-binary Rust port of the
user-visible collection/deck management behavior of **nicho92/MtgDesktopCompanion**
(Java desktop companion). No upstream Java source, resources, icons, web assets,
fixtures or card snapshots are copied. The behavior source is
`mtg-platform/docs/port-features/P19-mtgdesktopcompanion.md`,
`docs/REFERENCE-PLATFORMS.md`, `docs/PORT-ROADMAP.md` P19 and the M11/M17 design
summaries in `mtg-platform/docs/ROADMAP.md`.

## Fixtures and provenance

- `fixtures/cards.json`: a committed clean-room **synthetic sample catalogue**
  authored for this port's tests. Real Magic card names are used only as
  identifiers; set codes, collector numbers, rarities, rules text and metadata are
  synthetic sample data, not a Scryfall snapshot and not scraped data.
- `fixtures/prices.csv`: synthetic vendor price book (tcgplayer USD, cardkingdom
  USD, cardmarket EUR; normal/foil/etched finishes) authored for tests. Prices are
  not market-derived or scraped.
- `fixtures/formats.json`: synthetic sample format definitions (`standard`,
  `modern`, `commander`) used for the local legality checker; these are fixture
  rules, not a claim about real-world event legality.
- `fixtures/providers.json`: local provider manifests for the provider registry
  (`cards`, `cache`, `notifications`, `shops`, `dashboards`). Network providers are
  disabled by policy; this port never calls the network.
- `fixtures/collection-sample.csv`, `fixtures/deck-mtga.txt`: synthetic example
  inputs for the importers and smoke walk.
- `migrations/0001_init.sql`: own SQLite schema (cards, prices, collection, stock,
  wishlist, decks/deck cards, alerts, formats, providers, accounts, trades, store
  orders, cache entries, notifications). Applied once and tracked in
  `schema_migrations`; SQLite runs in WAL mode with foreign keys and 0600 file mode
  under `--data-dir`.
- `assets/index.html`, `assets/app.js`, `assets/style.css`: port-specific embedded
  UI authored for this port (no CDN, no external URLs, no runtime asset directory).

Every embedded fixture is SHA-256 hashed and appended to
`<data-dir>/provenance.jsonl` on first seed. User imports (collection CSV, deck
text/CSV, price CSV, provider cache) are hashed and appended too and are summarised
by `GET /provenance` and `provenance`.

## No scraping / no invented data

The port has no network client and no scraping code. Data comes only from embedded
fixtures, user-supplied collection/deck/price files, or local API input. Cards not
present in the fixture catalogue are rejected by name (`unknown_card`), unpriced
cards are reported as missing and never costed as zero, and foil/etched finishes
without an explicit price row are reported missing rather than substituted. The
upstream plugin import API row in the parity matrix is `blocked` because the
inventory marks that API as "until defined" and no upstream schema/fixture is
available.

## CLI and HTTP surface

The upstream is a Java desktop GUI with embedded web/JSON servers. This port keeps
the collection/deck workflow as a documented CLI (`--headless` verbs: `collection`,
`stock`, `wishlist`, `deck`, `search`, `card`, `dashboard`, `alerts`, `prices`,
`sealed`, `providers`, `accounts`, `store`, `trades`, `formats`, `stats`,
`provenance`, `export`; global `--data-dir`, `--import`, `--export`, `--version`;
exit 0 success, 1 runtime/validation/refusal, 2 usage) plus `serve` (default
`127.0.0.1:18119`). The single embedded UI is reachable at `/` and section paths
(`/search`, `/collection`, `/decks`, `/prices`, `/wishlist`, `/stock`, `/trades`,
`/shop`, `/admin`) and is backed by JSON endpoints under `/api/*`
(`/healthz`, `/provenance`, `/api/cards`, `/api/search`, `/api/collection`,
`/api/stock`, `/api/wishlist`, `/api/decks`, `/api/prices`, `/api/dashboard`,
`/api/alerts`, `/api/sealed`, `/api/providers`, `/api/accounts`, `/api/store`,
`/api/trades`) with `400 bad_query`/`bad_request`/`source_refused` and `404
not_found` error envelopes. Desktop GUI keyboard workflow parity is provided in
the embedded browser UI (`/` focus, `g` section jumps, `n` new deck, `Escape`,
accessible labels, skip link and focus-visible styling).

## Licence

GPL-3.0-only (same as the mtg-ports workspace). Upstream
`nicho92/MtgDesktopCompanion` is referenced for behavior only; no upstream code or
data is copied. Magic: The Gathering is a trademark of Wizards of the Coast; this
project is not affiliated with or endorsed by Wizards.
