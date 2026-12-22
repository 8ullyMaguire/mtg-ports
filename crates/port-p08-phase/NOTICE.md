# port-p08-phase — notices and provenance

`port-p08-phase` is a clean-room, single-binary parity surface for
**phase-rs/phase** (`https://github.com/phase-rs/phase`), pinned at source commit
`7b2e7baa436d05a26ec6136357613f8d4aea9784` (workspace version `0.148.0`).

## Upstream attribution

- **phase.rs** — Copyright 2024-2026 phase.rs contributors, licensed under
  **MIT OR Apache-2.0**. The upstream `NOTICE` credits **MTGJSON**
  (`https://mtgjson.com/`, MIT License) for card metadata and **Tabler Icons**
  (`https://tabler.io/icons`, MIT License, Copyright (c) 2020-2026 Paweł Kuna).
- The port does not copy phase engine source code, phase AI code, or the React
  client source. It reuses small, openly licensed **compatibility fixtures**
  from the pinned checkout (adapter-contract JSON, protocol baseline, draft
  contract fixture, the 3-card runtime card export fixture) with their original
  bytes preserved. Their SHA-256 digests are recorded in
  `fixtures/manifest.json` and verified by `compat verify` and the gate.
- `fixtures/coverage-probe-24.json` is a compact 24-card extraction from the
  pinned phase-published `coverage-data.json` (raw file SHA-256
  `0ab9fef835231dfdc6d5a9a7363ada9680698f824ec6b2b95049639839739135`,
  `card_data_hash 12cfd6b9ff07182c`) for the probe cards listed in
  mtg-platform `docs/phase-probe-cards.txt`. It is not a full-corpus dataset.
- The port's own HTML/JS UI, Rust engine facade, state codec, CLI, HTTP and
  WebSocket surfaces are GPL-3.0-only like the mtg-ports workspace.

## Card data and blocked rows

The pinned phase card-data snapshot is 101,934,633 bytes,
`card-data-12cfd6b9ff07182c.json`, SHA-256
`12cfd6b9ff07182c083cd6f0162de627dfb402e003a525c794e39bb5ad683ea2`,
from `https://data.phase-rs.dev/card-data-12cfd6b9ff07182c.json` (phase commit
`7b2e7baa436d05a26ec6136357613f8d4aea9784`). It is not embedded in the binary:
- `P08-02` (pinned card definitions/card-data snapshot) is **blocked** on that
  exact snapshot not fitting compactly in a single binary; the binary can load
  a user-supplied phase export via `cards import` / `POST /api/cards/import`
  and hash it, but bundles only the 3-card phase runtime export fixture.
- `P08-13` (full phase card-corpus coverage) is **blocked** on the same
  snapshot plus the 69,219,182-byte `coverage-data.json`; the port ships only
  the 24-card probe extraction and makes no full-corpus claim.

Phase's own engine crates require nightly cargo (`cargo-features` in the
workspace manifest); this port remains a stable-toolchain, lightweight Rust
facade around fixtures and user-supplied data rather than linking the
1.8M-line engine. No JVM, Node, Python, PHP or Ruby is used at runtime.
