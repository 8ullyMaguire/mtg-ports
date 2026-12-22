# P10 — Gatherling clean-room port notice

`port-p10-gatherling` is a clean-room single-binary Rust port of the user-visible
tournament-runner behavior of **PennyDreadfulMTG/gatherling** (PHP/MySQL site).
No upstream PHP code, SQL schema, HTML templates or assets are copied. The behavior
source is `mtg-platform/docs/port-features/P10-gatherling.md`,
`docs/REFERENCE-PLATFORMS.md` and `docs/PORT-ROADMAP.md` plus observed upstream
behavior (event/series/deck/match/standings semantics, `api.php` action names and
JSON field names). The port uses its own SQLite WAL schema, JSON HTTP API, legacy
`.php` page routes and embedded web UI.

## Fixtures and provenance

- `fixtures/cards.jsonl`: the committed clean-room card fixture copied from P06
  (originally derived from `mtg-platform/data/m35_bulk_fixture.jsonl`; 11 real
  card records attributed by their original `uri`/`scryfall_uri` fields). No card
  data is scraped or invented. Additional card records may be imported by the user
  with `import-cards`; every import is hashed and appended to
  `<data-dir>/provenance.jsonl`.
- `fixtures/formats.json`: format allow-list with Gatherling format columns
  (`singleton`, `commander`, card-count limits, legality key) and the upstream
  default limits (0/2000/0/15); format names are facts from upstream's rating
  format list.
- `assets/index.html`: port-specific embedded UI authored for this port.

## Data policy

Data comes only from user input, committed fixtures, or a permitted importer. No
site scraping, no external PHP/MySQL runtime, no hidden telemetry. SMTP email
delivery is marked `blocked` in `parity/P10-gatherling.csv`: invitation records
and a local outbox file are implemented, but actual delivery needs user-supplied
SMTP credentials/permission.

## Licence

GPL-3.0-only (same as mtg-ports workspace). Upstream Gatherling is MIT-licensed
(Copyright (c) 2009 WoCoNation, Michael Janssen, Daniel K Billett Jr, Katelyn
Gigante); no upstream code or schema is copied. Magic: The Gathering is a
trademark of Wizards of the Coast; this project is not affiliated with or
endorsed by Wizards.
