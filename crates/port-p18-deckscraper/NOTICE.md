# P18 — deckscraper clean-room port notice

`port-p18-deckscraper` is a clean-room single-binary Rust port of the user-visible
reverse collection search behavior of **ynvaser/deckscraper** (Java 17). No upstream
Java code, resources, scraped payloads or fixtures are copied. The behavior source is
`mtg-platform/docs/port-features/P18-deckscraper.md`,
`docs/REFERENCE-PLATFORMS.md` (the deckscraper README summary) and
`docs/PORT-ROADMAP.md` P18 plus observed behavior documented by the M39 design:
collection CSV in, ownership percentage and missing counts, filters, commander
grouping, `_average` and `_cube` outputs.

## Fixtures and provenance

- `fixtures/corpus.json`: a committed clean-room **synthetic sample corpus** authored
  for this port's tests. Real Magic card names are used only as identifiers;
  quantities and `price_cents` values are synthetic test data, not scraped,
  market-derived or copied from EDHREC/CubeCobra. User corpora can be imported from
  JSON files or the HTTP API; every import is SHA-256 hashed and appended to
  `<data-dir>/provenance.jsonl`.
- `fixtures/collection-sample.csv`: a clean-room Moxfield-shaped collection CSV
  fixture for smoke testing the parser and reports.
- `migrations/0001_init.sql`: own SQLite schema (collections, corpus decks/cubes,
  prices, cache entries). Applied once and tracked in `schema_migrations`.
- `assets/index.html`, `assets/app.js`, `assets/style.css`: port-specific embedded UI
  authored for this port (no CDN, no external URLs).

## Scraping policy and disabled sources

EDHREC and CubeCobra scraping is deliberately **not adopted** under
`docs/FORMAT-RULESETS.md` §8a (EDHREC statistics only; no deck ingestion; the
CubeCobra source requires explicit permission). This port never fetches the network.
The source registry marks `edhrec` and `cubecobra` as permission mode `disabled`;
any CLI/API request to cache or read them is refused by name with
`source_refused`. A local disk cache is implemented only for permitted inputs
(`fixture`, `user_import`) under `<data-dir>/cache/`. The EDHREC/CubeCobra disk-cache
row is therefore recorded as `blocked` in `parity/P18-deckscraper.csv` pending a
documented permission mode/approved API.

## CLI and HTTP surface

The upstream is a CLI. This port keeps the collection-to-reverse-search workflow as
documented CLI verbs/flags/exit codes: `import-collection`, `import-corpus`,
`reverse`, `report`, `average`, `collections`, `decks`, `cubes`, `cache`, `sources`,
`stats`, `provenance`, `export`, `batch`, plus `--headless`, global
`--import`/`--export`, `--data-dir`, `--version`, and `serve` (default
`127.0.0.1:18118`). Because upstream has no HTTP surface, `serve` adds a documented
local JSON API (`/healthz`, `/provenance`, `/api/reverse`, `/api/collection`,
`/api/corpus`, `/api/cache`, `/api/decks`, `/api/cubes`, `/api/collections`,
`/api/sources`, `/api/stats`, `/api/export`, `/api/sample-collection`) and an
embedded UI at `/`.

## Batch input/output folder workflow

Observed black-box from the packaged upstream release (`28a88b1`): collection CSVs
are placed in `input/`, settings live in `application.properties`, and results are
written under `output/<commander>/<pct>_<hash>.txt`,
`output/_average/<pct>_<tribe-or-budget>_<hash>.txt` and
`output/_cube/<pct>_<cube-name>_<cube-id>.txt` (with an optional `_cube/_popular`
subfolder for cubes above a follower threshold). The port's `batch` verb reproduces
that folder/file layout and parses the observed config keys
(`normalDeckThreshold`, `monthsToLookBack`, `skipNormalDeckLookup`, `maxLands`,
`averageDeckThreshold`, `searchUnownedCommanders`, `skipCubeLookup`,
`cubeThreshold`, `popularCubeFollowerCount`, `ownAllLands`, `minCubeCardCount`,
`disableNormalDecks`, `disableAverageDecks`, `disableCubes`) using clean-room code.
The output file bodies are authored by this port (the original bodies were not
observable without scraping). The local corpus has no follower metadata, so no
`_popular` subfolder is emitted; `monthsToLookBack`/`searchUnownedCommanders` are
accepted for config compatibility but have no scraping effect because this port
never fetches the network. Invalid inventory headers report the observed upstream
guidance text naming the accepted quantity and card-name columns.

## Licence

GPL-3.0-only (same as the mtg-ports workspace). Upstream `ynvaser/deckscraper` is a
Java reference whose README behavior is described in `docs/REFERENCE-PLATFORMS.md`;
no upstream source is copied. Magic: The Gathering is a trademark of Wizards of the
Coast; this project is not affiliated with or endorsed by Wizards.
