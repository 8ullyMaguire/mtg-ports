# NOTICE — port-p02-archidekt

`port-p02-archidekt` is a clean-room, local-first parity port of the user-visible Archidekt
deck-building workflows. Archidekt is a closed-source site; **no Archidekt source code, API
responses, deck data, site assets or copied JSON schemas are included**, and the binary never
scrapes or fetches from archidekt.com. The behavior reference is
`mtg-platform/docs/port-features/P02-archidekt.md`, `mtg-platform/docs/PORT-ROADMAP.md` and
`mtg-platform/docs/REFERENCE-PLATFORMS.md`.

## Data and fixtures

- Card records in `fixtures/cards.jsonl` are the committed clean-room fixture copied from the
  P06/P01 fixture derived from `mtg-platform/data/m35_bulk_fixture.jsonl` (11 real card records,
  each retaining its original `uri`/`scryfall_uri` attribution fields). No card rows are invented;
  other card data arrives only from user-supplied imports, hashed and recorded in
  `<data-dir>/provenance.jsonl`.
- Deck, collection, comment, account and price-book data is created by the user locally.
  No Archidekt export/API fixture is present, so the exact upstream JSON export schema row is
  `blocked` in `parity/P02-archidekt.csv`; the documented `archidekt-port-deck-v1` export shape is
  a clean-room local interchange format, not a claim of upstream schema compatibility.
- License: GPL-3.0-only, same as `mtg-platform`. Magic: The Gathering is a trademark of Wizards of
  the Coast; this project is not affiliated with or endorsed by Wizards of the Coast or Archidekt.
