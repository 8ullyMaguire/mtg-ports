# P20 — mtgap clean-room port notice

`port-p20-mtgap` is a clean-room single-binary Rust port of the user-visible local
collection/search/deck behavior of **Razviar/mtgap** (MTGA Pro Tracker, MIT), an
MTG Arena log tracker. No upstream TypeScript/Electron code, UI resources, Windows
helper binaries, fonts, icons or live-service payloads are copied. The behavior
sources are `mtg-platform/docs/port-features/P20-mtgap.md`,
`mtg-platform/docs/REFERENCE-PLATFORMS.md` (mtgap row), `mtg-platform/docs/PORT-ROADMAP.md`
P20, the upstream README feature list (collection/decks import, wildcards, boosters
and vault, deckbuilding, match history), and the M20 Arena import behavior documented in
`mtg-platform/docs/ROADMAP.md`:

- `InventoryInfo`: `Cards` (grpId -> copies), `WildCard` tiers, `Boosters`, `VaultProgress`.
- `DeckSummaries`: `DeckId`, `Name`, `CardsMain1` / `CardsSideboard`.
- `MatchGameRoomStateChangedEvent`: completed `matchGameRoom` records de-duplicated by
  `matchId`; `winningTeamId` 1 = player win, 2 = player loss, other = draw/unknown.

Arena client logs record numeric `grpId`s only. Names resolve through an explicit
grpId map / catalog imported from user files or embedded fixtures. An id with no map
entry stays numeric and is listed under `unresolved_grp_ids`; no name is ever guessed.

## Fixtures and provenance

- `fixtures/player.log`: a committed clean-room **synthetic** `Player.log`-shaped file
  authored for this port's tests. It contains synthetic grpIds and quantities; card
  names are real Magic card names used only as identifiers. It is not copied or
  scraped from MTGA Pro Tracker, MTG Arena, or any live account.
- `fixtures/grp-map.json`: synthetic grpId -> card-name map for the fixture log.
- `fixtures/card-catalog.json`: synthetic catalog fixture (grpId, name, rarity, set
  code, mana value) used for search and wildcard/deckbuilding tests.
- `migrations/0001_init.sql`: own SQLite schema applied once and tracked in
  `schema_migrations`.
- `assets/index.html`, `assets/app.js`, `assets/style.css`: port-specific embedded UI
  authored for this port (no CDN, no external URLs, no telemetry).

Every import (log, deck, grpId map, embedded fixture seed) is SHA-256 hashed and
appended to `<data-dir>/provenance.jsonl`; file modes are `0600`/`0700`.

## Deliberately not ported (out of scope, not hidden)

- Live real-time `Player.log` tailing/watch and Windows/macOS `Player.log` auto-detect.
- MTGA account sync, remote upload/sharing of progress and win/loss records.
- Match/draft in-game overlay, hotkeys, desktop window locating and helper binaries.
- Draft history import, multi-account switching, auto-update checker/compatibility shim.
- No network client, no scraping and no hidden telemetry. Logs, decks, maps and
  catalogs are supplied by the user via CLI flags or the local HTTP API.

## CLI and HTTP surface

`port-p20-mtgap` keeps the local workflow as CLI verbs: `import-log`, `import-deck`,
`import-map`, `collection`, `wildcards`, `boosters`, `decks`, `deck`, `matches`,
`search`, `deckbuild`, `catalog`, `stats`, `provenance`, `export`, plus `--headless`,
global `--import`/`--export`, `--data-dir`, `--version`, and `serve` (default
`127.0.0.1:18120`). Upstream is an Electron desktop app plus a remote service, with no
local HTTP API; `serve` adds a documented local JSON API (`/healthz`, `/provenance`,
`/api/collection`, `/api/wildcards`, `/api/boosters`, `/api/decks`, `/api/decks/{id}`,
`/api/matches`, `/api/cards`, `/api/search`, `/api/catalog`, `/api/stats`,
`/api/import-log`, `/api/import-deck`, `/api/import-map`, `/api/deckbuild`,
`/api/export`, `/api/fixture-log`) and an embedded UI at `/`.

## Licence

GPL-3.0-only (same as the mtg-ports workspace). Upstream `Razviar/mtgap` is MIT
licensed; no upstream code is copied. Magic: The Gathering and MTG Arena are
trademarks of Wizards of the Coast; this project is not affiliated with or endorsed
by Wizards of the Coast.
