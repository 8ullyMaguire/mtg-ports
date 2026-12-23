mtg-ports
=========

[![ci](https://github.com/8ullyMaguire/mtg-ports/actions/workflows/ci.yml/badge.svg)](https://github.com/8ullyMaguire/mtg-ports/actions/workflows/ci.yml)
[![port-gates](https://github.com/8ullyMaguire/mtg-ports/actions/workflows/port-gates.yml/badge.svg)](https://github.com/8ullyMaguire/mtg-ports/actions/workflows/port-gates.yml)
[![a11y](https://github.com/8ullyMaguire/mtg-ports/actions/workflows/a11y.yml/badge.svg)](https://github.com/8ullyMaguire/mtg-ports/actions/workflows/a11y.yml)
[![release](https://github.com/8ullyMaguire/mtg-ports/actions/workflows/release.yml/badge.svg)](https://github.com/8ullyMaguire/mtg-ports/actions/workflows/release.yml)

46 clean-room Rust ports of the portable platform inspirations listed in
`mtg-platform/docs/REFERENCE-PLATFORMS.md`, built to `mtg-platform/docs/PORT-ROADMAP.md`.
Every port is one self-contained binary with embedded SQLite/WAL migrations, embedded UI
assets, an offline fixture/import boundary, a parity CSV, a gate script and a mutation battery.
No runtime JVM, Node, Python, PHP or Ruby; no live scraping or invented card data.

## Status

- **46 ports, P01–P46**, each under `crates/port-pXX-*` with `parity/PXX-*.csv`,
  `scripts/gate-port-pXX-*.sh`, `scripts/mutate-pXX-*.sh` and a crate-local `NOTICE.md`.
- **Parity:** `parity ok: 46 files, 812 rows, pass=674 blocked=2 out-of-scope=136`.
  The two blocked rows are deliberate protocol/security non-goals for this release
  (P45-25 WebRTC/LAN transport, P45-30 ZKP/mental-poker verified mode); see
  `docs/BLOCKED-ROWS.md` for the audited boundary and `docs/LICENCE-DECISIONS.md` /
  `docs/SYNTHETIC-FIXTURES.md` for clean-room fixture decisions.
- **Gates:** 46/46 port gate scripts pass including mutation batteries; workspace gate builds
  all release binaries and checks `/healthz` on 46/46; 46/46 visual checks and 46/46
  accessibility checks pass at 1280×900 and 390×844.
- **CI:** `.github/workflows/ci.yml` (parity + workspace tests), `port-gates.yml` (46-job
  matrix), `a11y.yml` (Playwright accessibility gate), `release.yml` (`v*` tags: 46-binary
  tarball, checksums and `install-port.sh`). Recent runs are linked from the badges above.

## Install and run

New here? **`TESTING.md`** is a plain-English manual test guide for all 46 ports: how to install,
start each one, compare it side by side with the original, and every behaviour to test.

From a release (recommended):

```sh
gh release download --repo 8ullyMaguire/mtg-ports --pattern 'mtg-ports-linux-x86_64-binaries.tar.gz' --pattern 'ARCHIVE-SHA256SUMS' --pattern 'SHA256SUMS' --pattern 'install-port.sh' -D mtg-ports-release
cd mtg-ports-release
sha256sum -c ARCHIVE-SHA256SUMS
mkdir -p bin
tar xzf mtg-ports-linux-x86_64-binaries.tar.gz -C bin
bash install-port.sh p01-scryfall --source bin --checksums SHA256SUMS --prefix "$HOME/.local/bin"
port-p01-scryfall --help
```

From source:

```sh
CARGO_TARGET_DIR="$PWD/target" cargo build --release --workspace --bins --locked
CARGO_TARGET_DIR="$PWD/target" bash scripts/gate-ports-workspace.sh
./target/release/port-p01-scryfall --data-dir /tmp/p01 serve --addr 127.0.0.1:18101
curl http://127.0.0.1:18101/healthz
```

Each port exposes `--data-dir DIR`, `--headless`, `serve --addr HOST:PORT`, `/healthz`,
`/` embedded UI, and `/api/*` routes (see the per-port sections below and `docs/INDEX.md`).
Without `--data-dir`, state lives under `~/.local/share/mtg-ports/<port>/`. No runtime
JVM/Node/Python/PHP/Ruby; no live scraping; imports are user-supplied files or embedded
clean-room fixtures with provenance in `<data-dir>/provenance.jsonl`.

## Ports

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
CLI+web, P42 MTG card analyzer, P43 MTG Scanner, P44 Mage/XMage reference-oracle harness,
P45 ironsmith, P46 MTG-To-XMage.

The complete per-port table (crate, binary, rows, pass/blocked/out-of-scope, gate script)
is in `docs/INDEX.md`; close-out details, visual passes and per-port evidence are in
`docs/PORT-HANDOFF.md`.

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
No-flag invocation (`port-p46-mtg-to-xmage` / `run` / the installed shortcuts) reuses usernames
saved in `config.json`; `--help`/`-h` print the legacy argparse help. The embedded UI adds deck
filtering, a deck detail panel with `.dck` view/copy/download, and import history.
Gate: `bash scripts/gate-port-p46-mtg-to-xmage.sh` (22-row parity: pass=22; 15 unit tests;
no-network dependency check; release build; CLI + legacy flags + HTTP + UI smoke walk; 10-kill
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

Parity: `parity/P45-ironsmith.csv` — 37 rows, pass=34, blocked=2, out-of-scope=1.
The two blocked rows are accepted protocol/security non-goals for this release:
P45-25 (no WebRTC/LAN transport; local HTTP long-poll relay instead) and
P45-30 (no ZKP/mental-poker verified mode; only SHA-256 timeout certificates).
P45-11 is out-of-scope (no drag/alternative-cost/adventure faces on the authored card set).
Gate: `bash scripts/gate-port-p45-ironsmith.sh` (parity validation, blocked-row
absence greps, fixture hashes, 29 unit tests, release build, wasm32 build with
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
metadata (`fixtures/contracts.json`) that records the two absent inputs —
the full XMage card-interaction oracle corpus (P44-03) and the full XMage
rules/card-text corpus (P44-05), both absent from the workspace and not
licensed for bundling. `P44-01` (user-facing XMage client/server), `P44-02`
(rule/corpus comparisons), `P44-03` and `P44-05` are out-of-scope per the
roadmap; `P44-04` (the harness) and `P44-06` (no Java runtime or copied code) pass.

```sh
cargo run -p port-p44-mage-xmage -- --data-dir /tmp/p44 --headless --help
cargo run -p port-p44-mage-xmage -- --data-dir /tmp/p44 serve --addr 127.0.0.1:18144
curl http://127.0.0.1:18144/healthz
```

Parity: `parity/P44-mage-xmage.csv` — 6 rows, pass=2 blocked=0 out=4.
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
- `docs/BLOCKED-ROWS.md` — parity status audit: 2 blocked protocol/security rows, 136 out-of-scope rows with measured reasons and fixture/licence decisions.
- `docs/LICENCE-DECISIONS.md`, `docs/SYNTHETIC-FIXTURES.md` — clean-room asset and fixture policies.
- `docs/UPSTREAM-LICENSES.md` — per-port upstream licence notes and licence files.
- `docs/visual-pass/audit-2026-12-23/` — latest 46-port desktop+mobile screenshots; `docs/visual-pass/a11y/latest.json` — accessibility baseline.
- CI: `.github/workflows/ci.yml` (parity + workspace tests), `port-gates.yml` (46-port gate matrix), `a11y.yml` (Playwright accessibility gate), `release.yml` (`v*` release packaging).
- `scripts/visual-audit/` — re-runnable Playwright visual and accessibility gates (46/46 pass each).
- Announcements (EN/ES): [Lemmy EN](https://reddthat.com/post/78819977) · [Lemmy ES](https://reddthat.com/post/78819978) · [Bluesky EN](https://bsky.app/profile/criticalnexus.bsky.social/post/3n5djyypa7f23) · [Bluesky ES](https://bsky.app/profile/criticalnexus.bsky.social/post/3n5djyzbvwe2i) · [Mastodon EN](https://leftist.network/@jorvex609/117835556134691222) · [Mastodon ES](https://leftist.network/@jorvex609/117835556166158927).

Screenshots:

| P01 Scryfall | P02 Archidekt |
|---|---|
| ![P01](docs/visual-pass/p01-desktop.png) | ![P02](docs/visual-pass/p02-desktop.png) |
| P03 CubeCobra | P05 EDHREC |
| ![P03](docs/visual-pass/p03-desktop.png) | ![P05](docs/visual-pass/p05-desktop.png) |
