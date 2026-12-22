# NOTICE — port-p06-cockatrice (P06)

Clean-room single-binary port of the Cockatrice client and Servatrice server
user-visible surfaces. Cockatrice/Servatrice are separate upstream projects; no
upstream source code, protocol framing/compression, config files, or assets are
copied. Behavior source: the feature inventory in
`mtg-platform/docs/port-features/P06a-cockatrice.md` and `P06b-servatrice.md` plus
`docs/PORT-ROADMAP.md`. The embedded card fixture
`crates/port-p06-cockatrice/fixtures/cards.jsonl` is copied from the committed P01
fixture derived from `mtg-platform/data/m35_bulk_fixture.jsonl` (real card records
attributed by their original `uri`/`scryfall_uri` fields); additional records come
only from user-supplied JSONL imports with provenance under `--data-dir`. No card
data is scraped or invented.

Upstream licence: Cockatrice/Servatrice upstream licence is not copied; behaviour
reference only. Port distribution licence: GPL-3.0-only (workspace LICENSE).
