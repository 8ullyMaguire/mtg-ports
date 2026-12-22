# P13 — Best-MTG-Deck clean-room parity port

This crate is an independent Rust single-binary clean-room behavior port of
**Best-MTG-Deck** (`ElLorans/Best-MTG-Deck`, Apache-2.0) and the
**8ullyMaguire/mtg `best_deck_local` / `best_deck_ellorans`** fork (Apache-2.0),
also studied as `docs/REFERENCE-PLATFORMS.md` and `docs/port-features/P13-best-mtg-deck.md`
describe.

- Upstream code is **not copied**. Behavior was reimplemented from the public
  Apache-2.0 source and documented feature inventory (collection line parsers,
  format tiers, deck parser/formatter, USD/EUR prices, rarity/type metadata,
  MTGA plain-text export and wildcard counting).
- No scraping and no network requests are performed at runtime. There is no
  Python, Flask, Node, JVM or external database runtime; the single binary uses
  bundled SQLite (via `port-core`) and embedded assets/fixtures.
- **Fixtures only:** `fixtures/cards.json` and `fixtures/formats.json` are a
  minimal deterministic behavioral fixture snapshot derived from the
  Apache-2.0 upstream data snapshot (one or two tier decks per format, plus the
  exact per-card prices/rarity/type records needed by those decks and basic
  lands). They are **not** the full upstream/scraped decklist or card corpus and
  no missing values were invented. Full corpus parity is recorded as a
  `blocked` parity row.
  - `fixtures/cards.json` sha256:
    `78334f755293c1381e40c96ac2a554b04c84825d60cebf9ea6ec600f7cbf5448`
  - `fixtures/formats.json` sha256:
    `1ddda6e88ea2ed71ac9b522fdf5473f2e223e289ebd48dca8ab5f36a4c8b20b3`
- **Translations:** the upstream localization dictionary was not embedded; the
  translation/localization parity row is `blocked` with that exact missing input.
- **Windows exporter executable** (`OrensMTGA-EasyExporter*.exe`) was not ported
  (`/download1.3` returns a named 404); MTGA plain-text export is implemented.
- Upstream route/page behavior shapes are preserved in the legacy page routes
  (`/sign`, `/<format>/<currency>`, `/calc/...`, `/value`, `/value_result`,
  `/decklist_formatter`) plus a clean-room JSON API and embedded UI. Upstream
  has no documented CLI, so CLI output is a clean-room JSON surface.
- License: GPL-3.0-only (same as mtg-platform). Upstream attribution and
  Apache-2.0 notice are recorded here; no upstream code or unlicensed data is
  included.
