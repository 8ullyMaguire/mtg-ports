# P03 — CubeCobra parity port — NOTICE

`port-p03-cubecobra` is a clean-room, lightweight Rust single-binary parity port of the
user-visible CubeCobra cube-building, analytics, history, playtest, drafting, pick-record,
browse/follow and community surfaces.

- **Upstream reference:** CubeCobra (dekkerglen/CubeCobra). Behavior was studied from public
  documentation and the source tree as a behavior reference only. No upstream source code,
  templates, assets, card-rating data or database rows are copied, bundled or scraped.
- **License:** this port is GPL-3.0-only, matching the mtg-ports workspace.
- **Data:** embedded card records in `fixtures/cards.jsonl` are copied from the committed
  `mtg-ports` P01 fixture derived from `mtg-platform/data/m35_bulk_fixture.jsonl` (real card
  records separately attributed by their original `uri`/`scryfall_uri` fields). The embedded
  fixture cube in `fixtures/cube.json` is a clean-room fixture assembled from those real records;
  it is not upstream CubeCobra data. All other cubes/cards/records arrive only from user-supplied
  files and imports with their SHA-256 recorded in `<data-dir>/provenance.jsonl`.
- **No scraping / no invented rows:** the binary has no network fetch/scrape path. Cards not in
  the local catalogue can only be added as explicitly user-authored custom cards/tokens. Missing
  upstream ML/rating data is marked `blocked` in `parity/P03-cubecobra.csv` with the exact missing
  fixture; non-ported upstream grammar/UI/algorithm details are marked `out-of-scope` with reasons.
- **Trademarks:** Magic: The Gathering and card names are trademarks of Wizards of the Coast;
  CubeCobra is the upstream project name. This project is not affiliated with or endorsed by
  either.
