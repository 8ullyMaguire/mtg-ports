# P25 — mtg-ryansaxe clean-room port notice

`port-p25-mtg-ryansaxe` is a clean-room single-binary Rust parity port of the
user-visible behavior of **RyanSaxe/mtg** (draft transformer + deckbuilder AI
tooling). No upstream Python/TensorFlow code, model weights, training data or
assets are copied. The behavior source is
`mtg-platform/docs/port-features/P25-mtg-ryansaxe.md`,
`mtg-platform/docs/REFERENCE-PLATFORMS.md` (the mtg-ryansaxe survey row),
`mtg-platform/docs/PORT-ROADMAP.md` P25 and the public README/CLI flag surface of
the upstream repository (Apache-2.0 licensed, © Ryan Saxe; no code is copied).

## Fixtures and provenance

- `fixtures/expansion.json`: a committed clean-room **synthetic fixture** authored
  for this port. Real Magic card names and simplified card metadata are used as
  identifiers from public Magic knowledge; ratings, picks, decks and games are
  synthetic test data, **NOT 17Lands data** and not derived from any scraped or
  unlicensed source. The fixture records its own attribution and note.
- `fixtures/draft-data.csv`: 17Lands-shaped synthetic draft CSV fixture used to
  exercise permitted imports, importance weighting and exploration.
- `fixtures/game-data.csv`: 17Lands-shaped synthetic BO1 game CSV fixture used
  to exercise permitted game imports.
- `fixtures/ratings.csv`: synthetic ratings CSV fixture (matches a subset of the
  expansion ratings) used to exercise permitted ratings imports.
- Every embedded fixture and every user import is SHA-256 hashed and appended to
  `<data-dir>/provenance.jsonl`. User imports may be supplied as JSON/CSV files
  or via the HTTP API; URL/network sources are refused with `source_refused`.
- `migrations/0001_init.sql`: own SQLite schema (meta, cards, ratings, picks,
  decks, models, imports, dataset_rows). Applied once and tracked in
  `schema_migrations`.
- `assets/index.html`, `assets/app.js`, `assets/style.css`: port-specific
  embedded UI authored for this port (no CDN, no external URLs).

## 17Lands and scraping policy

The upstream project downloads 17Lands public datasets / card-rating API data
using a user API token. This port **never scrapes and never performs network
fetches**: the source registry marks `17lands_api` and `17lands_scrape` as
permission mode `disabled`, any CLI/API request naming them is refused with
`source_refused`, and imports are limited to user-supplied or embedded synthetic
CSV/JSON payloads. The 17Lands exploration/visualisation surface works on the
permitted corpus only, computing our own statistics and charts.

## Model parity and offline inference

The upstream README states that no pretrained Draft AI or DeckBuilder instance is
provided; exact TensorFlow SavedModel weight parity is therefore not claimed.
This port implements deterministic feature extraction, deterministic lightweight
training/evaluation over the permitted corpus, offline model weights stored in
SQLite and exportable as JSON, and Rust-only inference (no Python, TensorFlow,
JVM or Node runtime). The deterministic evaluation metrics are reproducible
across runs.

## Live Arena application UI

The upstream repository contains no live Arena application code; its README
defers the Arena UI to an external repository and lists `mtg/app/` as a TODO.
Integrating a live Arena client/log is deliberately outside the scope of this
offline clean-room single-binary port (it would need Arena client hooks, live
log/network interaction and posting permissions not present in the repository).
This port instead ships an embedded local UI for offline draft recommendation,
deck building, feature / rating exploration and charts. The live-Arena row is
recorded as `out-of-scope` in `parity/P25-mtg-ryansaxe.csv`.

## CLI and HTTP surface

The port preserves the documented upstream script flags (`preprocess.py`,
`train_drafter.py`, `train_builder.py`: `--expansion_fname`, `--model_name`,
training hyperparameters, etc.) as CLI verbs and adds deterministic headless
verbs (`features`, `recommend`/`infer`, `draft-sim`, `build-deck`, `eval`,
`explore`, `viz`, `import-data`, `sources`, `stats`, `provenance`, `export`,
`models`), global `--data-dir`/`--headless`/`--import`/`--export`/`--version`,
and `serve` (default `127.0.0.1:18125`). Because upstream has no HTTP surface,
`serve` adds a documented local JSON API (`/healthz`, `/provenance`,
`/api/features`, `/api/cards`, `/api/ratings`, `/api/explore`, `/api/viz`,
`/api/models`, `/api/recommend`, `/api/draft-sim`, `/api/build-deck`,
`/api/eval`, `/api/import`, `/api/train-drafter`, `/api/train-builder`,
`/api/preprocess`, `/api/export`, `/api/sources`, `/api/stats`) and an embedded
UI at `/`.

## Licence

GPL-3.0-only (same as the mtg-ports workspace). Upstream `RyanSaxe/mtg` is
Apache-2.0; it is a behavior reference only and no upstream source, weights or
data are copied. Magic: The Gathering is a trademark of Wizards of the Coast;
this project is not affiliated with or endorsed by Wizards or the upstream
author.
