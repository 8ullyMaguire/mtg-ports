# P24 — mtgas + mtgnode + senseis-top combined clean-room port notice

`port-p24-mtg-analysis-suite` is a clean-room single-binary Rust port covering the
user-visible behavior of three upstream references in one combined crate/binary:

- **P24a — spider312/mtgas** (PHP web deck simulator/tabletop): browser tabletop,
  shared rooms, card draw/play zones/tap/attack, deck import/shuffle, life counter,
  chat/presence, share room link and game log.
- **P24b — Yomguithereal/mtgnode** (Node/socket.io browser tabletop): main lobby
  listing hosted games, deck builder with card search and user decks, debug/self-play
  zone, create/join game rooms, chat/presence, card zones and drag/drop, local card
  image sources, player accounts/session, and a shared event protocol.
- **P24c — alexzaworski/senseis-top** (web life counter with shared rooms): life
  counter +/- controls, shared room code/URL, multiplayer seat life totals,
  general table counters, turn/player name/colour customization, reset/restart,
  spectator page, mobile-friendly UI, room presence/reconnect and game history/log.

No upstream PHP, JavaScript, React, CSS, templates, images, card data or fixtures
are copied. The behavior source is
`mtg-platform/docs/port-features/P24a-mtgas.md`, `P24b-mtgnode.md`,
`P24c-senseis-top.md`, `docs/REFERENCE-PLATFORMS.md` and `docs/PORT-ROADMAP.md`
P24, plus observed public behavior of the three upstream projects (routes, room
concepts, room size 5, action/error vocabulary). All code, UI markup, CSS and
scripts in this crate are authored for this port.

## Fixtures and provenance

- `fixtures/cards.json`: authored **synthetic sample card catalog** (17 cards).
  Real Magic card names, mana costs and type lines are used as game identifiers;
  set/collector identifiers are fixture values. It is **not** a Scryfall/MTGJSON
  snapshot, was not scraped, and contains no market prices. The fixture SHA-256 is
  recorded in `<data-dir>/provenance.jsonl` and `/provenance`.
- `fixtures/decks.json`: authored synthetic sample deck used to seed an empty
  database once; its provenance record is appended at seed time.
- `fixtures/sample-deck.txt`: authored deck-list fixture used by tests and smoke.
- `fixtures/local-card.svg`: authored synthetic placeholder for local card image
  import tests. It is not card art. No card images are bundled or fetched.
- `migrations/0001_init.sql`: own SQLite schema (users, sessions, decks, rooms,
  room events, local images), applied once through `port-core` and tracked in
  `schema_migrations`.
- `assets/index.html`, `assets/app.js`, `assets/style.css`: port-specific embedded
  UI (rust-embed), no CDN and no external URLs.
- Export snapshots use schema `port-p24-mtg-analysis-suite.export.v1` with
  `schema`, `attribution`, `rooms`, `decks`, `users` and `images` sections; import
  validates the schema before applying a transaction and records the file hash.

User-supplied decks, images and JSON export snapshots are SHA-256 hashed and
appended to `<data-dir>/provenance.jsonl` with their source. Local card images
are imported only from user files or explicit API content under `<data-dir>/images/`;
there is no network fetching, scraping or hidden telemetry.

## Upstream limitations recorded honestly

- senseis-top's README explicitly lists commander damage and poison counters as
  unsupported; commander damage is therefore `out-of-scope` in
  `parity/P24-mtg-analysis-suite.csv`. General table counters are provided as the
  mtg-platform/M16-shaped capability row.
- Exact upstream DOM/screenshot parity (mtgas/Node views and senseis-top React UI)
  and the exact Socket.IO/engine.io wire capture are `blocked` rows pending a
  captured upstream snapshot/protocol transcript; this port ships a documented
  shared JSON WebSocket room protocol instead of claiming byte-level Socket.IO or
  pixel-level parity.
- mtgnode's remote image drivers (mtgimage, magiccards.info, gatherers) are
  deliberately not adopted; only local user-supplied card images are served.

## Observed originals (strictly black-box)

- **senseis-top**: live site `https://senseis.top` observed in headless Chromium at
  1280x900 and 390x844: Life Totals page (large life total, -/+ pair, Reset Life),
  Rooms list + Create room form (Room name / Your display name / Room password),
  Settings (Default life total, Help), dark-purple theme with tab bar. No upstream
  assets or markup are copied.
- **mtgas**: `http://mogg.fr` responded to HTTP clients; headless Chromium could not
  load the plain-HTTP origin directly, so rendered pages were observed through the
  Wayback snapshot `https://web.archive.org/web/20260814183418/http://mogg.fr/` plus
  the live HTML response: header nav, Shoutbox, Tournaments (Join/Create/Options/View),
  Duels and Decks (New deck / From your computer / From your website) sections.
- **mtgnode**: no live deployment was found and the upstream is a Node/Sails/socket.io
  app; only the rendered public GitHub README (`Yomguithereal/mtgnode`, version 0.3.0)
  was used as a visual reference — no upstream checkout or source file was read.

## UI workflow coverage (clean-room embedded UI)

The embedded UI exposes the parity workflows directly: create/join/leave/share rooms,
WebSocket presence + live lobby, +/- and exact set-life controls, spectator join,
next turn, seat rename/colour, table counters, reset, card search, deck picker/load,
shuffle/draw, drag-and-drop plus keyboard-accessible per-card buttons for Play,
Tap/Untap, Attack target seat, and moves between hand/battlefield/graveyard/exile,
chat, game log and room history summary, lobby join/spectate, self-play debug zone,
local account register/login/sign-out, saved deck list with View/Delete/load,
set browsing, deck-list parser with unresolved reporting, and local card image
import/gallery (SVG/PNG/JPG/WEBP/GIF via `content_base64`, local-only). No remote
fetching is involved.

## CLI and HTTP surface

The single binary supports `--version`, `--data-dir`, `--headless`, `--import`,
`--export`, `serve` (default `127.0.0.1:18124`), `/healthz`, `/provenance`,
`/api/*`, upstream-compatible route aliases (`/lobby`, `/deck-builder`,
`/playground/{id}`, `/user/create`, `/card/{id}`, `/cards/search`, `/sets`,
`/set/{id}`, `/set/{id}/cards`, `/deck/parse`, `/user/{id}/decks`,
`/ajax/login/authenticate`, `/index.php`, `/play.php`, `/deckbuilder.php`,
`/ws_server.php`), shared-room links (`/r/{code}`, `/spectate/{code}`) and a
WebSocket endpoint at `/ws` (and `/ws_server.php`). Headless verbs cover rooms,
life/counters/turn/reset/chat/draw/play/move/tap/attack/shuffle/load-deck, deck
import/shuffle/search, accounts/session, local image import, cards/sets, log,
history, share, export and import.

## Licence

GPL-3.0-only (same as the mtg-ports workspace). Upstream names are credited as
behavior references only; no upstream source is copied. Magic: The Gathering is a
trademark of Wizards of the Coast; this project is not affiliated with or endorsed
by Wizards.
