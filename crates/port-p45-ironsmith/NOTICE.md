# NOTICE — port-p45-ironsmith (P45)

This crate is a **clean-room, behaviour-study port** of the desktop game
Chiplis/ironsmith (upstream licence: "Other"). No upstream source code, assets,
card data or build artefacts are copied or redistributed here. The upstream
project is cited only as the behaviour reference in
`docs/port-features/P45-ironsmith.md` (in mtg-platform).

## What is authored here

- `fixtures/cards.json` — 36 authored cards, set code `P45`, collector numbers
  `001`–`036`. These are **original cards written for this port**, not Magic:
  The Gathering cards, not Wizards of the Coast Oracle text, and not Scryfall
  data. Wording follows common rules conventions so the Oracle-text compiler
  has real inputs.
- `fixtures/decks.json` — 6 authored decks (standard, pioneer, modern, legacy,
  vintage, commander) built only from the authored snapshot.
- `fixtures/puzzles.json` — 2 authored puzzles (objective, board, hand, library).
- `src/engine.rs`, `src/lib.rs` — authored deterministic rules engine, Oracle
  compiler, deck parser/legality, puzzle/link handling, lobby + relay + clock
  logic and the wasm ABI.

No card data is fetched at build or run time. There is no network client, no
scraper, no bundled Scryfall/Oracle dump and no telemetry.

## Runtime

- One native Rust binary: `port-p45-ironsmith` (axum HTTP, SQLite via rusqlite,
  embedded UI via rust-embed).
- The library also builds for `wasm32-unknown-unknown`
  (`cargo build -p port-p45-ironsmith --lib --target wasm32-unknown-unknown --release`)
  and exports `p45_alloc`, `p45_free`, `p45_call`, `p45_last_len`; that build is
  pure Rust — no Node/npm, no JVM, no Python/PHP/Ruby runner.
- The browser UI under `assets/` is plain HTML/CSS/JS served from the binary;
  building the port never invokes a JS toolchain.

## Licence

`GPL-3.0-only`, matching the workspace.

## Deliberately not ported (recorded as `blocked` / `out-of-scope` parity rows)

- Drag-and-drop casting and alternative-cost / adventure faces (`P45-11`,
  out-of-scope: the authored 36-card set has no adventure or alternative-cost
  cards)
- WebRTC P2P and LAN discovery transports — only the local HTTP long-poll relay
  exists (`P45-25`, blocked)
- Verified mode: mental-poker shuffle, zero-knowledge proofs and signed
  tournament evidence (`P45-30`, blocked). Timeout certificates are plain SHA-256
  digests over canonical JSON and are not cryptographic proofs of fair play.

The table UI is a clean-room dark game-table shell with authored card faces,
zone piles, a Play/Table/Settings/Developer menu dialog and per-phase stop
cycling; no upstream art, fonts, CSS, markup or card data is copied.
