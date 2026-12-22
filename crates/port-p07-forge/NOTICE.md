# P07 — Forge port notice

`port-p07-forge` is a clean-room, lightweight, single-binary Rust port of the
user-visible Forge **game-mode** surfaces listed in
`mtg-platform/docs/port-features/P07-forge.md`.

- Upstream reference: Card-Forge/forge (Java rules engine + game modes). Forge is
  an independent project; no upstream Java source code, event/trigger engine,
  card-script corpus, assets, art, skins, sounds or configuration files were
  copied. The behavior reference is the feature inventory and public Magic game
  concepts only.
- No Java runtime is required or embedded. The port contains its own Rust rules
  core (`src/rules.rs`), SQLite WAL schema (`migrations/0001_init.sql`), embedded
  HTML UI (`src/ui.rs`) and JSON HTTP/WebSocket API (`src/main.rs`).
- The embedded fixture records under `fixtures/` are clean-room fixture data
  authored for this port (34 cards, deterministic duel scenarios, puzzles,
  tutorials, quest, shop/boosters, gauntlets, planar conquest, variants, AI and
  achievements). They are not derived from or represented as the Card-Forge
  corpus. Additional cards may only enter through explicit user JSONL import,
  recorded in `provenance.jsonl` under `--data-dir`.
- The parity matrix is `parity/P07-forge.csv` (20 rows): 15 pass, 1 blocked
  (full upstream card corpus + complete M8b scripting DSL are absent and clean-room
  policy forbids copying them) and 4 out-of-scope (art/skin/sound/UI assets, full
  event/trigger DSL, full card corpus, Android/iOS builds).
- Magic: The Gathering and related marks belong to Wizards of the Coast. This
  project is not affiliated with or endorsed by Wizards of the Coast or the
  Card-Forge project.
- License: GPL-3.0-only, matching the workspace (`LICENSE` at the repository
  root). Upstream inspirations are attributed in
  `mtg-platform/docs/REFERENCE-PLATFORMS.md`.
