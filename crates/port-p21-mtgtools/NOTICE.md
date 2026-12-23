# P21 — mtgtools clean-room port notice

`port-p21-mtgtools` is a clean-room single-binary Rust port of the user-visible
behavior of **EskoSalaka/mtgtools** (Python card/deck data tools, version 0.9.72,
MIT licensed, Copyright © 2018 Esko-Kalervo Salaka). No upstream Python code,
ZODB files, package API or scraped payloads are copied. Behavior was derived from
`mtg-platform/docs/port-features/P21-mtgtools.md`, `docs/PORT-ROADMAP.md` P21,
`docs/REFERENCE-PLATFORMS.md`, the rendered upstream README/PyPI 0.9.72 usage
guide, and black-box runs of the packaged 0.9.72 library (no source read).

## Deliberate scope boundaries

- No Python API/classes/package parity (`PCard`, `PCardList`, `PSet`, `PSetList`,
  `PRuling`, `MtgDB` are not reimplemented as Python objects).
- No ZODB database compatibility: this port owns a SQLite schema with WAL,
  foreign keys, busy timeout and `0600`/`0700` data-dir modes.
- No provider adapter interface parity: snapshot import accepts local JSON in
  Scryfall snake_case or magicthegathering.io camelCase shapes and hashes every
  import; there is no provider adapter framework.
- No Scryfall/magicthegathering.io network access, scraping or telemetry. Remote
  `http(s)` image URLs are refused by name with `network_disabled`.
- Proxy sheets are A4 (2480×3508), 3×3 cards per page, configurable margins,
  scaling and cut spacing. This dependency-free port encodes PNG sheets itself;
  JPEG requests are refused with `unsupported_format` (no Pillow/JPEG library).
- Exact upstream CLI/library API parity is recorded as `blocked`: upstream is a
  Python library with no CLI entry point, and no captured CLI/API fixtures were
  supplied. This port documents its own CLI/HTTP surface rather than claiming a
  drop-in library API.

## Fixtures and provenance

- `fixtures/scryfall-snapshot.json`: committed clean-room **synthetic snapshot**
  authored for this port. Real Magic card names are used only as identifiers;
  rules text, numbers, set metadata, rarities and image references are synthetic
  test data, not copied from Scryfall or any site.
- `fixtures/images/{small,normal,large,border_crop,art_crop}.jpg` and
  `fixtures/images/png.png`: synthetic 32×48 two-tone image fixtures generated
  for this port; no card or site imagery is copied.
- `fixtures/deck-sample.txt`: clean-room synthetic deck-list fixture.
- `migrations/0001_init.sql`: own SQLite schema (sets, cards, saved lists/decks).
- `assets/index.html`, `assets/app.js`, `assets/style.css`: port-specific embedded
  UI authored for this port (no CDN, no external URLs, no telemetry).
- Every embedded seed/import/save is SHA-256 hashed and appended to
  `<data-dir>/provenance.jsonl`.

## Licence

GPL-3.0-only (same as the mtg-ports workspace). Upstream mtgtools is MIT licensed;
its copyright and permission notice remain with the upstream project. Magic: The
Gathering is a trademark of Wizards of the Coast; this project is not affiliated
with or endorsed by Wizards.
