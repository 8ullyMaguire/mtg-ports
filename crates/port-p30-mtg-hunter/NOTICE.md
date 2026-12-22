# NOTICE — port-p30-mtg-hunter

This crate is a **clean-room, lightweight single-binary parity port** inspired by
the user-visible behavior of **PAK90/mtg-hunter** ("MtG Hunter; a better Magic
card database", MIT licensed, Copyright (c) 2015 Pēteris Arvīds Kļaviņš).

- No upstream source code, JavaScript bundle, React/SearchKit component, or
  MongoDB/Elasticsearch index dump was copied into this crate.
- No upstream site or live network endpoint is fetched at build time or runtime.
  The binary contains no network client and performs no scraping.
- Card records in `fixtures/cards.json` are a small, hand-authored clean-room
  fixture used to prove search, facets, card detail, import/export, deals and
  hunter-alert behavior. Card names, oracle rules, set codes and legality
  statuses are public game facts; **prices, artists, fixture multiverse ids and
  flavor snippets are deterministically authored fixture values**, not live
  market data or a snapshot copied from Gatherer/Scryfall/MTGJSON/TCGplayer.
- Card artwork is copyrighted and is **not** bundled, fetched or invented.
  Printings carry a nullable `image_uri` field and the UI renders a text
  placeholder; the image/art inventory row is marked `blocked` on that exact
  missing input.
- Elasticsearch/Java/Node/React/SearchKit are replaced by an embedded SQLite
  database with FTS5, Axum HTTP routes and a vanilla embedded UI.
- Behavior references: public upstream `README.md` / UI labels / field names
  observed in the MIT repository at `~/code/upstream/mtg/mtg-hunter` and
  `docs/port-features/P30-mtg-hunter.md`; behavior only, no code or data copied.

Attribution: MtG Hunter concept and interface inspiration — PAK90/mtg-hunter
(MIT). Magic: The Gathering is a trademark of Wizards of the Coast; this port is
unaffiliated and ships no Wizards assets.
