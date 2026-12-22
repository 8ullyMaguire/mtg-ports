# P14 — Deck Migration Tool parity port NOTICE

`port-p14-deck-migration-tool` is a clean-room, local-first Rust single-binary parity
port of the user-visible behavior of **8ullyMaguire/mtg `deck_migration_tool`**
(`migrate_decks.py`). The upstream repository has no top-level LICENSE and the
`deck_migration_tool` subproject has no licence file, so this port copies **no upstream
code, no upstream `decks_v2.json` rows and no upstream generated outputs**. No Python
runtime, network access, scraping or external service is used at build or run time.

## Behavior source (clean-room)

- `mtg-platform/docs/port-features/P14-deck-migration-tool.md` (feature inventory)
- `mtg-platform/docs/REFERENCE-PLATFORMS.md` and `mtg-platform/docs/PORT-ROADMAP.md` (P14 row)
- Observed upstream behavior studied for parity only: deck-name formatting
  (`format_deck_name`: lowercase, spaces/hyphens to underscores, keep `[a-z0-9_]`),
  `.dck` header/body text layout (`// <name>`, `// Set: <set_name> (<SET>)`,
  `// Release Date: <date>`, `N [<set>:<number>] <card>`, blank line, `SB:`),
  output tree `Preconstructed Decks/<type>/<SET>/<name>.dck`, and missing-field decks
  collected into `error_decks.json`. The `.dck` output has no commander section upstream;
  the `commander` list field is preserved in JSON import/export and indexed in the local
  precon pool.

## Data provenance and fixture policy

No scraping, no third-party dataset mirroring, no hidden telemetry and no invented rows.
The full upstream frozen dataset (`decks_v2.json`, 1,694 decks, unlicensed) is **not**
redistributed; the parity matrix records that ingestion as `blocked` on the exact missing
input. Users may import their own JSON payload with `--headless import`,
`--headless migrate`, `--import`, or `POST /api/import`. Every seed/import is SHA-256
hashed and appended to `<data-dir>/provenance.jsonl`.

- `fixtures/precons_m21.json` (sha256 `c63ac5f2bb64c26180840b1a0694a270722f9d3e959100019ae7252ced137544`,
  18,968 bytes): the committed M21 fixture precon subset copied from
  `mtg-platform/data/calendar/precons.json`, itself real preconstructed decks copied
  from the `magic-preconstructed-decks-data` dataset (4 Standard decks: Hare Raising,
  Blue-Black, Red-White, Pirates). Source attribution:
  <https://github.com/taw/magic-preconstructed-decks-data>.
- `fixtures/precons_extra.json` (sha256 `48f52c95c5e255d92b8faf8ec910dd1bdc1defbeb76a174139e1051db72760b3`,
  13,865 bytes): two real preconstructed decks mechanically converted from the
  `taw/magic-preconstructed-decks` plain-text decklists
  (`data/cmd-mtgo/td0/Enchantress Rubinia.txt` and
  `data/advanced/sth/Call of the Kor - Advanced Deck.txt`) for commander and sideboard
  field coverage. Card collector numbers come from explicit `[SET:NUM]` annotations;
  unannotated cards use `*` as an explicit unknown collector number.
- `fixtures/golden_hare_raising.dck` (sha256 `5eb638e7414de7b5e1b7117a554afa4770791a0d7eee501ffda3fca53905b588`,
  653 bytes): clean-room golden `.dck` expected output generated from the Hare Raising
  fixture using the observed upstream format behavior for byte-for-byte parity tests.
- `assets/index.html`, `assets/app.css`, `assets/app.js`: authored for this port
  (embedded via `rust-embed`; no CDN or runtime asset tree).
- SQLite schema `migrations/0001_init.sql`: authored for this port.

## Licence

GPL-3.0-only (same as the mtg-ports workspace). Magic: The Gathering is a trademark of
Wizards of the Coast; this project is not affiliated with or endorsed by Wizards.
