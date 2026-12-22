# NOTICE — port-p42-mtg-card-analyzer (P42)

This crate is a **clean-room behavior port** of
[`dills122/MTG-Card-Analyzer`](https://github.com/dills122/MTG-Card-Analyzer)
(MTG Card Analyzer, upstream version 0.2.1, MIT-licensed; copyright Dylan Steele),
distributed under the workspace license GPL-3.0-only. No upstream JavaScript,
npm dependency, Tesseract model (`eng.traineddata`), compiled artifact, test image
or fixture file is copied, linked, embedded or executed. The port is a lightweight
single Rust binary that preserves the documented CLI verbs, local-first storage
split, scan options, output shape and error behavior using its own implementation.

Magic: The Gathering is a trademark of Wizards of the Coast; this port is not
affiliated with or endorsed by Wizards of the Coast.

## Behavior sources

- Upstream `Readme.md`, `docs/cli-reference.md`, `docs/configuration.md`:
  commands `scan` (and bare image path shorthand), `names seed`, `log dump`,
  `log stats`, `collection update`, `collection remove`, `migrate`,
  `diagnostics`, `config list/get/set`, `serve`/HTTP extension for this ports
  program, and scan options.
- Upstream `src/config/schema.mjs`, `src/config/index.mjs`,
  `src/config/value-parsers.mjs`: settings `storageAdapter` (`nedb|rds`),
  `cardNamesDbPath`, `cardHashDbPath`, `localCacheEnabled`, `collectionEnabled`,
  `queryingEnabled`, `prettyLogging`, `debugLogging`; precedence CLI > env > file
  > defaults; `MTG_CONFIG_PATH`, `./mtg.config.json`,
  `~/.mtg-card-analyzer/config.json`; strict boolean literals for `config set`.
- Upstream `src/fuzzy-matching/match-policy.mjs`, `name-index.mjs`,
  `title-matcher.mjs`: 5x7 name normalization, Dice-coefficient similarity,
  combined score (0.6 similarity + 0.3 token coverage + 0.1 first-token
  similarity), policy thresholds 0.7 minimum / 0.95 high confidence / 5 matches.
- Upstream `src/console/format-scan-results.mjs`,
  `src/matcher/print-candidate.mjs`: pretty scan result blocks with card name,
  sets and verified/unverified printing labels.
- Upstream `src/db-local/ops-log.mjs`: scan log fields, reverse sequence order,
  since/limit filters, stats (`total`, `byDecision`, `errorCount`,
  `avgTopConfidence`).
- Upstream image input limits (Readme, CLI reference): JPEG/PNG/GIF/BMP only,
  32 MiB, 12,000 pixels per axis, 40 megapixels; signature and dimensions checked
  before decoding.
- Upstream `docs/regression-testing.md` and `scripts/run-regression.mjs` filter
  shape for the local regression manifest runner.

## Data and fixtures

All committed fixtures were authored for this clean-room port and are **not**
copied from upstream:

- `fixtures/cards.json` — 10-record clean-room fixture catalog (card names,
  mana costs, type lines, oracle text, color identity and set/collector metadata
  for the fixture images). It is explicitly a fixture catalog, not a complete
  card database; card names and rules facts are public game facts and set/
  collector values are fixture-scoped.
- `fixtures/font_5x7.json` — the port's own 5x7 bitmap font.
- `fixtures/images/*.bmp` — deterministic 1-bit BMP card images rendered from
  the port font by `fixtures/generate_fixtures.py`.
- `fixtures/regression/manifest.json` — expected extraction values for each
  fixture image.

No data is scraped, fetched or invented at runtime. The required local name
index is seeded from the embedded fixture catalog (or a user-supplied catalog
JSON import); each seed/import is SHA-256 hashed and appended to
`<data-dir>/provenance.jsonl`.

## Deliberate limits / blocked and out-of-scope rows

- **Real-photo OCR / Tesseract model**: the port has no bundled Tesseract model
  and does not copy upstream's `eng.traineddata` or test images. The image
  pipeline is a clean-room layout/bitmap-glyph recognizer evaluated on the
  committed fixture corpus; real-photo OCR accuracy parity is blocked on an
  openly licensed OCR model and permitted real-card image corpus.
- **Exact report schema parity**: upstream's internal report JSON shape is not
  a documented public contract and no captured upstream report fixture is
  available; this port defines `p42-report-v1` with all documented fields.
- **Scryfall network seeding and printing search**: no network calls are made;
  live Scryfall catalog seeding is blocked because the port must not scrape or
  require an external service. Local catalog import (`names seed --file`) is
  supported instead.
- **Image hashes**: the port computes its own deterministic 8x8 dHash cache
  (`p42-dhash-8x8-v1`) for local caching; upstream's remote PDQ/Blockhash
  comparison is not reproduced.
- **Legacy MySQL/RDS adapter and `migrate --to rds`**: requires an external
  MySQL server; accepted as a named configuration value only and the migration
  command refuses with `unsupported_adapter`. SQLite is the single local store.
- **Batch image processing, HTTP API and browser UI** are ports-program
  extensions (`batch`, `serve`, `/api/*`, embedded UI) over the same pipeline;
  upstream is CLI-only.
