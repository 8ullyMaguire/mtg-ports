# P23 — macaco clean-room port notice

`port-p23-macaco` is a clean-room single-binary Rust parity port of the user-visible
behavior of **shagu/macaco** (Magic Card Collection, MIT, Copyright (c) 2023-2026
Eric Mauser (Shagu)). The upstream is an Electron/Node desktop organiser. No
upstream JavaScript source, assets, card images, metadata database, locale dump or
scraped payload is copied or bundled.

## Behavior sources

- Upstream repository `~/code/upstream/mtg/macaco` (MIT) was read for feature
  behavior only: filename convention, folder scanning, duplicate copy suffix,
  text file formats, metadata locale pointer resolution, price selection, filter
  grammar, statistics, settings defaults and theme registry.
- `mtg-platform/docs/port-features/P23-macaco.md` (12-row inventory),
  `docs/REFERENCE-PLATFORMS.md` and `docs/PORT-ROADMAP.md` P23.
- Upstream licence notice (MIT):
  Copyright (c) 2023-2026 Eric Mauser (Shagu). Permission is hereby granted, free
  of charge, to any person obtaining a copy of this software and associated
  documentation files (the "Software"), to deal in the Software without
  restriction, including without limitation the rights to use, copy, modify,
  merge, publish, distribute, sublicense, and/or sell copies of the Software, and
  to permit persons to whom the Software is furnished to do so, subject to the
  following conditions: The above copyright notice and this permission notice
  shall be included in all copies or substantial portions of the Software. THE
  SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND.

## Fixtures and provenance

- `fixtures/metadata.json` and `fixtures/sets.json`: clean-room **synthetic
  fixture data** authored for this port. Real Magic card and set names are used
  only as identifiers; rules text is shortened/paraphrased, and prices, artists,
  locale strings and sample printings are synthetic test values. Nothing is
  scraped or copied from MTGJSON, Scryfall, macaco's nightly databases or card
  art.
- `fixtures/sample-collection/`: committed clean-room sample folder tree matching
  macaco's `Name [edition.number.language(.foil)].jpg` convention, including a
  duplicate copy, a foil copy, nested user folders, hidden/ignored files and a
  malformed bracket file. `fixtures/sample-manifest.json` lists their SHA-256
  hashes; `GET /api/sample-collection` returns it byte-identically.
- `fixtures/backside.jpg`, `fixtures/images/sol-ring.jpg` and all sample JPEGs are
  small solid-colour synthetic JPEG fixtures (ff d8 ff header) authored for tests;
  they are not card art. Card art is never bundled.
- `fixtures/import-macaco.txt`, `fixtures/import-manabox.txt`,
  `fixtures/import-deckstats.dec`: clean-room text import fixtures.
- `fixtures/delver-schema.sql`: clean-room schema description for user-supplied
  Delver Lens backup/mapping SQLite files.
- Every embedded seed/import is SHA-256 hashed and appended to
  `<data-dir>/provenance.jsonl`; SQLite lives under `--data-dir` (port.sqlite3,
  WAL, foreign keys, 0600/0700 modes) with embedded idempotent migrations.

## Network, images and blocked parity row

The upstream downloads card images from Scryfall and metadata from GitHub
nightlies. This port is local-first and **never contacts the network**: no HTTP
client exists. The Scryfall image URL/language-alias mapping (`sp->es`, `jp->ja`,
`kr->ko`, `cs->zhs`, `ct->zht`), cache key scheme (`full_[id].jpg` /
`preview_[id].jpg`), JPEG magic validation, foil cache naming, fallback to the
fixture backside and set missing-image planning are implemented and tested.
Live Scryfall image fetching is recorded as `blocked` in
`parity/P23-macaco.csv` because no licensed Scryfall card-image fixture/snapshot
or network permission is supplied; no image data is invented. Users can supply
their own JPEGs via `cache --import`, `POST /api/cache/import`, `add --image` or
the UI drag/drop/cache form. The foil pixel overlay from Electron's `nativeImage`
is not reimplemented; foil copies keep the `.f` identifier/selection/cache
behavior.

## Surface

Upstream is an Electron desktop app with IPC handlers. This port keeps the same
operations as CLI verbs (`scan`, `collection`, `add`, `move`, `delete`,
`preview`, `sets`, `set-cards`, `search`, `card`, `mkdir`, `cache`, `images`,
`import-text`, `import-delver`, `export`, `import-metadata`, `settings`,
`set-settings`, `statistics`, `duplicates`, `provenance`, `imports`, `fixture`,
`serve`) with global `--data-dir`, `--headless`, `--import`, `--export`,
`--version`, exit 0 success / 1 validation-policy / 2 usage, plus a documented
local JSON API under `serve` (`/healthz`, `/provenance`, `/stats`, `/api/*`) and
an embedded browser UI with accessible forms, filter, sets browser, statistics,
settings/themes, import/export, cache upload and drag/drop. Local additions are
clean-room extensions; native desktop window chrome is not reproduced.

## Licence

GPL-3.0-only (same as the mtg-ports workspace). Magic: The Gathering is a
trademark of Wizards of the Coast; this project is not affiliated with or
endorsed by Wizards.
