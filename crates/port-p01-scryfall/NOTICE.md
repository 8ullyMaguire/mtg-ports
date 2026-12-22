# NOTICE — port-p01-scryfall (P01)

Clean-room API-compatible local port of the Scryfall site/API. Scryfall is a closed
site/API; no Scryfall source code is copied. Behavior reference is public API
documentation and the committed fixture snapshot derived from
`mtg-platform/data/m35_bulk_fixture.jsonl` (real card records separately attributed
by their original `uri`/`scryfall_uri` fields). Card names and Magic: The Gathering
are trademarks of Wizards of the Coast; this project is not affiliated with or
endorsed by Wizards. Sensitive/absent upstream data (keyrune icons, tagger tags, bulk
archive, image cache) is blocked in the parity matrix until a user supplies a
permitted snapshot; nothing is scraped or invented.

Upstream licence: closed site/API (no open-source licence); behaviour reference only.
Port distribution licence: GPL-3.0-only (workspace LICENSE).
