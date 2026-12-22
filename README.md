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
