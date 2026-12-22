mtg-ports
=========

Lightweight single-binary Rust ports of the portable platform inspirations listed in
`mtg-platform/docs/REFERENCE-PLATFORMS.md`, built to `mtg-platform/docs/PORT-ROADMAP.md`.

- Shared crates: `port-core` (data dir, bundled SQLite/WAL/migrations, hashing, provenance,
  health payload) and `port-ui` (rust-embed assets).
- Ports live in `crates/port-pXX-*`; each has its own binary, embedded migrations/fixtures,
  `parity/<port>.csv`, and `scripts/gate-port-<port>.sh`.
- Storage: SQLite under `--data-dir` (default `~/.local/share/mtg-ports/<port>/`). No runtime
  JVM/Node/Python/PHP/Ruby. No live scraping; imports are user-supplied files or embedded
  clean-room fixtures with provenance recorded in `<data-dir>/provenance.jsonl`.

## Implemented wave 1 checkpoints

P01 Scryfall, P02 Archidekt, P03 CubeCobra, P04 Draftmancer, P05 EDHREC, P06
Cockatrice+Servatrice, P07 Forge, P08 phase, P09 Penny Dreadful Tools, P10 Gatherling,
P11 legality_checker, P12 Heirloom, P13 Best-MTG-Deck, P14 deck migration tool,
P15 GoldfishScrape, P16 validator-badaro, P17 mtg-mcp-server, P18 deckscraper,
P19 MTG Desktop Companion, P20 mtgap, P21 mtgtools, P22 mtg-ssm, P23 macaco,
P24 mtgas/mtgnode/senseis-top suite, P25 mtg-ryansaxe, P26 landlord/mtgoncurve,
P27 Manabase, P28 MTG Recommender, P29 magic-search-engine, P30 MTG Hunter,
P31 MagicTCGPriceAPI, P32 mtg-mazz3rr, P33 whatsinstandard, P34 magic-preconstructed-decks,
P35 printable labels, P36 CardConjurer, P37 mana/mtg-font/react-mana suite,
P38 WordPress MTG tooltips, P39 Decker, P40 MTG card detector, P41 card reader
CLI+web, P42 MTG card analyzer, P43 MTG Scanner, P46 MTG-To-XMage.
Each has `crates/port-pXX-*`, `parity/PXX-*.csv`, `scripts/gate-port-pXX-*.sh`,
`scripts/mutate-pXX-*.sh`, and a crate-local `NOTICE.md`. Every checkpoint was
independently gated in its worktree before merge; `scripts/gate-ports-workspace.sh`
builds the workspace and validates all parity files.

## P01 — Scryfall API port (pilot)

Binary: `port-p01-scryfall` (alias suggestion: `scryfall-port`).

```sh
cargo run -p port-p01-scryfall -- --headless search 'set:mdd'
cargo run -p port-p01-scryfall -- --headless named --exact 'Abrupt Decay'
cargo run -p port-p01-scryfall -- --headless export cards.jsonl
cargo run -p port-p01-scryfall -- serve --addr 127.0.0.1:18101
curl http://127.0.0.1:18101/healthz
curl 'http://127.0.0.1:18101/cards/search?q=set:mdd'
```

Routes: `/healthz`, `/cards/search`, `/cards/random`, `/cards/named`, `/cards/autocomplete`,
`/cards/collection`, `/cards/manifest`, `/cards/migrations`, `/cards/{id}`,
`/cards/{id}/rulings`, `/cards/{id}/legalities`, `/sets`, `/sets/{code}`, `/symbology`,
`/catalog/{name}`, `/bulk-data`, `/prices`, and embedded `/` search UI.

Gate: `bash scripts/gate-port-p01-scryfall.sh` (parity check + unit tests + release build +
CLI/HTTP smoke walk + mutation battery).

Provenance: cards/sets/symbology/catalogs are derived from the committed fixture supplied in
`mtg-platform/data/m35_bulk_fixture.jsonl`; no rows are invented and no network scraping occurs.
See `NOTICE`.

## P06 — Cockatrice + Servatrice combined port (pilot)

Binary: `port-p06-cockatrice` — one binary with `serve` (HTTP + WebSocket + embedded web UI) and
`client` (headless CLI verbs). Data lives in SQLite (WAL, embedded migration) under `--data-dir`
(default `~/.local/share/mtg-ports/p06-cockatrice/`).

```sh
cargo run -p port-p06-cockatrice -- --headless --data-dir /tmp/p06 client register root pw --role admin
cargo run -p port-p06-cockatrice -- --headless --data-dir /tmp/p06 client room-create "Friday table" --owner root
cargo run -p port-p06-cockatrice -- --headless --data-dir /tmp/p06 client join room-1 root
cargo run -p port-p06-cockatrice -- --data-dir /tmp/p06 serve --addr 127.0.0.1:18106
curl http://127.0.0.1:18106/healthz
```

CLI verbs cover register/login/logout, rooms/join/leave, private rooms/passwords and spectator
policies, seats/life/counters/colours, permanents/tokens with P/T and annotation overrides,
attach/detach, dice/coin, sideboard, undo/redo, chat/history/presence, buddies/ignores,
notifications, MOTD/admin roles/bans/audit, replay share/fetch, log export and card import/search.
HTTP mirrors these under `/api/*`; WebSocket `/ws?user=…&room=…` accepts JSON
`chat`, `life`, `dice`, `presence`, `ping` actions and broadcasts room events. `/healthz` returns
the port-core health payload; `/` serves the embedded web UI (rust-embed fallback via `port-ui`).

Gate: `bash scripts/gate-port-p06-cockatrice.sh` (39-row parity validation + unit tests + release
build + CLI/HTTP/WebSocket/`/healthz`/UI/restart smoke walk + 5-kill mutation battery
`scripts/mutate-p06-cockatrice.sh`).

Provenance: clean-room behavior port from `mtg-platform/docs/port-features/P06a-cockatrice.md`,
`P06b-servatrice.md` and `PORT-ROADMAP.md`; no Cockatrice code or assets are copied. The embedded
card fixture `crates/port-p06-cockatrice/fixtures/cards.jsonl` is copied from the committed P01
fixture derived from `mtg-platform/data/m35_bulk_fixture.jsonl`, recorded in
`<data-dir>/provenance.jsonl`; additional cards come only from user-supplied JSONL imports. No
network scraping or invented rows. See `NOTICE`.

## P43 — MTG Scanner port

Binary: `port-p43-mtg-scanner` — headless CLI + HTTP `serve` + embedded web UI, SQLite (WAL,
embedded migration) under `--data-dir`. Pure-Rust BMP decode and bitmap-glyph OCR over an embedded
authored 5x7 font; no Tesseract/OpenCV/Python and no network at runtime.

```sh
cargo run -p port-p43-mtg-scanner -- --data-dir /tmp/p43 scan fixture:images/m20_common.bmp
cargo run -p port-p43-mtg-scanner -- --data-dir /tmp/p43 parse 'M20 EN 032/269 C'
cargo run -p port-p43-mtg-scanner -- --data-dir /tmp/p43 filters set --index 3 --type c --ext m20
cargo run -p port-p43-mtg-scanner -- --data-dir /tmp/p43 regression
cargo run -p port-p43-mtg-scanner -- --data-dir /tmp/p43 serve --addr 127.0.0.1:18143
curl http://127.0.0.1:18143/healthz
```

CLI verbs: `scan` (path / `fixture:` / base64 / OCR text), `parse`, `filters list|set|clear`,
`config get|list|set` (angle), `batch <dir> --out results.json`, `queue list|batch`, `scans
list|get`, `sets`, `workflow`, `regression`, `provenance`, `export|import`, `serve`. HTTP mirrors
these under `/api/*` (24 routes) with embedded `/` UI (`/assets/app.js`, `/assets/style.css`, no
external URLs).

Gate: `bash scripts/gate-port-p43-mtg-scanner.sh` (25-row parity validation: pass=23, out=2 —
conveyor/camera hardware and exact machine parity; fixture hashes; 12 unit tests; release build;
Python-driven CLI/HTTP/UI smoke walk; 7-kill mutation battery). Conveyor/camera hardware is out of
scope by design; the software workflow models upstream's ~2 s/card timing. See
`crates/port-p43-mtg-scanner/NOTICE.md`.

## P46 — MTG-To-XMage port

Binary: `port-p46-mtg-to-xmage` — legacy-compatible CLI (`-moxfield/-mtggoldfish/-archidekt/
-tappedout user`, `-o path`, `-v/-vv`, `help-legacy`), a modern subcommand CLI (`fetch`, `run`,
`import-deck`, `decks`, `config`, `sources`, `install-wrappers`, `provenance`, `export|import`),
HTTP `serve` (18 routes) and an embedded offline UI. SQLite (WAL, embedded migration) under
`--data-dir`; `<data-dir>/config.json` mirrors the upstream `folder` + per-source username keys.

```sh
cargo run -p port-p46-mtg-to-xmage -- --data-dir /tmp/p46 fetch moxfield fixture_mage --json
cargo run -p port-p46-mtg-to-xmage -- --data-dir /tmp/p46 -moxfield fixture_mage -o /tmp/p46/decks -v
cargo run -p port-p46-mtg-to-xmage -- --data-dir /tmp/p46 config set folder /tmp/p46/decks
cargo run -p port-p46-mtg-to-xmage -- --data-dir /tmp/p46 import-deck moxfield alice deck1 --file deck.json
cargo run -p port-p46-mtg-to-xmage -- --data-dir /tmp/p46 serve --addr 127.0.0.1:18146
curl http://127.0.0.1:18146/healthz
```

Decks come only from the embedded authored fixtures (`fixture_mage`) or user-supplied payloads —
there is no HTTP client and no scraping. `.dck` files are written as `QTY [SET:NR] Name` with
per-source subfolders and `<format>/` subdirs; commander decks write commanders as `SB:` lines.
Gate: `bash scripts/gate-port-p46-mtg-to-xmage.sh` (22-row parity: pass=22; 14 unit tests;
no-network dependency check; release build; CLI + legacy flags + HTTP + UI smoke walk; 8-kill
mutation battery). See `crates/port-p46-mtg-to-xmage/NOTICE.md`.

## P45 — ironsmith port

Binary: `port-p45-ironsmith` — a clean-room deterministic rules engine with an
Oracle-text compiler (36 authored cards, set `P45`), a 12-phase stack/priority/
combat/trigger/replacement/CR 613 layer engine, deck parser/catalogue/legality
over the authored offline snapshot, puzzles with `ironsmith://puzzle/…` share
links, local lobbies (up to 4 seats, ready/start/rematch/chat), a local
long-poll relay with hide-IP payloads, disconnect grace/forfeit/reconnect,
chess + tournament clocks with SHA-256 timeout certificates, replay-based
resync, custom cards/boards, keyboard shortcuts, persisted settings, auto-pass and
hold-priority toggles, Playing-as seat selection and goldfish mode (opponent
auto-passes/skips), click-to-target overlay with SVG arrows and multi-target
pickers backed by engine `target_options`, Objects decision panels, and a
RustEmbed UI. The library also builds for `wasm32-unknown-unknown` and exports
`p45_alloc`/`p45_free`/`p45_call`/`p45_last_len` (pure Rust, no Node runtime).

```sh
cargo run -p port-p45-ironsmith -- --data-dir /tmp/p45 cards --query ember
cargo run -p port-p45-ironsmith -- --data-dir /tmp/p45 compile --oracle "Flying, Trample"
cargo run -p port-p45-ironsmith -- --data-dir /tmp/p45 new-game --seed 45 --players Alice,Bob
cargo run -p port-p45-ironsmith -- --data-dir /tmp/p45 puzzles
cargo run -p port-p45-ironsmith -- --data-dir /tmp/p45 wasm version
cargo run -p port-p45-ironsmith -- --data-dir /tmp/p45 serve --addr 127.0.0.1:18145
curl http://127.0.0.1:18145/healthz
cargo build -p port-p45-ironsmith --lib --target wasm32-unknown-unknown --release
```

HTTP: 45 routes (`/healthz`, `/api/cards`, `/api/compile`, `/api/cards/custom`,
`/api/decks/{catalogue,parse,legality}`, `/api/puzzles…`, `/api/games…`
including `legal`, `action`, `auto-pass`, `layers/{perm}`, `resync`, `clock`, `mana-plan`,
`mana-undo`, `/api/wasm`, `/api/wasm/call`, `/api/help`, `/api/settings`,
`/api/lobbies…` including `relay`, `/api/export`, `/api/import`) plus `/`,
`/app.js`, `/style.css`, `/assets/*`.

Parity: `parity/P45-ironsmith.csv` — 33 rows, pass=30, blocked=3 (no todo; each
blocked row names its measured reason: no drag/alternative costs, no WebRTC/LAN
transport, no ZKP/mental-poker Verified mode).
Gate: `bash scripts/gate-port-p45-ironsmith.sh` (parity validation, blocked-row
absence greps, fixture hashes, 28 unit tests, release build, wasm32 build with
export inspection, CLI + HTTP + UI + wasm + lobby smoke walk, and
`scripts/mutate-p45-ironsmith.sh` mutation battery). See
`crates/port-p45-ironsmith/NOTICE.md`.

## P44 — Mage/XMage reference-oracle harness

Binary: `port-p44-mage-xmage` — a local reference-oracle comparison harness for
the P44 phase/mage inventory, not an XMage client/server and not a rules
engine (engine parity is owned by P07/P08). It validates, SHA-256 hashes and
stores user-supplied `card_interaction`, `rules_text`, and `rules_behavior`
oracle snapshots and engine snapshots, then compares cases exactly (canonical
JSON equality plus path diffs, missing/extra case detection) with a
`parity`/`divergent` verdict. Ships `--headless` CLI, `serve` HTTP API,
embedded UI, `/healthz`, provenance and state export/import; bundled SQLite/WAL.

No MTG data is invented or fetched: the only embedded fixture is the contract
metadata (`fixtures/contracts.json`) that records the two blocked inputs —
the full XMage card-interaction oracle corpus (P44-03) and the full XMage
rules/card-text corpus (P44-05), both absent from the workspace and not
licensed for bundling. `P44-01` (user-facing XMage client/server) and `P44-02`
(rule/corpus comparisons) are out-of-scope per the roadmap; `P44-04` (the
harness) and `P44-06` (no Java runtime or copied code) pass.

```sh
cargo run -p port-p44-mage-xmage -- --data-dir /tmp/p44 --headless --help
cargo run -p port-p44-mage-xmage -- --data-dir /tmp/p44 serve --addr 127.0.0.1:18144
curl http://127.0.0.1:18144/healthz
```

Parity: `parity/P44-mage-xmage.csv` — 6 rows, pass=2 blocked=2 out=2.
Gate: `bash scripts/gate-port-p44-mage-xmage.sh` (7 unit tests, release build,
CLI + HTTP + UI smoke with synthetic non-MTG harness self-test snapshots,
5/5 mutations killed). See `crates/port-p44-mage-xmage/NOTICE.md`.

## Programme handoff

`docs/PORT-HANDOFF.md` lists all 46 ports (P01–P46) with their port commit, parity CSV
counts, recorded gate output, and every `blocked` / `out-of-scope` row with its measured
reason. The close-out workspace gate (46 parity files, 812 rows, release build of every
binary, `/healthz` on 46/46) passes via `bash scripts/gate-ports-workspace.sh`.

## Upstream licences

Every crate is GPL-3.0-only with a crate-local `LICENSE` and `NOTICE.md`; the
per-port upstream-reference table is `docs/UPSTREAM-LICENSES.md`.

## Documentation map

- `docs/INDEX.md` — all 46 ports: crate, binary, parity counts, gate script.
- `docs/PORT-HANDOFF.md` — close-out record, visual passes, per-port notes.
- `docs/BLOCKED-ROWS.md` — the 70 blocked rows triaged by blocker type and action.
- `docs/UPSTREAM-LICENSES.md` — per-port upstream licence notes and licence files.
- `docs/visual-pass/` — screenshots of P01/P02/P03/P05/P43–P46 desktop+mobile.
- CI: `.github/workflows/ci.yml` (parity + workspace tests) and
  `.github/workflows/port-gates.yml` (per-port gate matrix, path-triggered/manual).

Screenshots:

| P01 Scryfall | P02 Archidekt |
|---|---|
| ![P01](docs/visual-pass/p01-desktop.png) | ![P02](docs/visual-pass/p02-desktop.png) |
| P03 CubeCobra | P05 EDHREC |
| ![P03](docs/visual-pass/p03-desktop.png) | ![P05](docs/visual-pass/p05-desktop.png) |
