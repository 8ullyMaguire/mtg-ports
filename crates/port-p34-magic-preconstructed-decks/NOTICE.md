# P34 — magic-preconstructed-decks parity port NOTICE

`port-p34-magic-preconstructed-decks` is a clean-room, local-first Rust single-binary parity
port of the user-visible behavior of **taw/magic-preconstructed-decks** (plain-text
preconstructed decklist dataset, parser/validators and JSON build). The upstream repository
has **no LICENSE file**, so this port copies **no upstream code, no upstream Ruby scripts, no
upstream dataset rows and no upstream generated `decks.json`**. No Ruby runtime, network
access, scraping or external service is used at build or run time.

## Behavior source (clean-room)

- `mtg-platform/docs/port-features/P34-magic-preconstructed-decks.md` (feature inventory)
- `mtg-platform/docs/REFERENCE-PLATFORMS.md` and `mtg-platform/docs/PORT-ROADMAP.md` (P34 row)
- Observed upstream behavior studied for parity only:
  - deck file layout `data/<deck-type>/<set-code>/<Deck Name>.txt` and metadata comment lines
    `// NAME:`, `// SOURCE:`, `// DATE:`, `// DISPLAY:`, `// LANGUAGES:`;
  - sections `Main Deck` (default), `Sideboard`, `Commander`, `Display Commander`,
    `Planar Deck`, `Scheme Deck`, `Tokens` and `COMMANDER:` card-prefix lines;
  - card annotations `[SET]`, `[SET:number]`, flags `[foil]`, `[etched]`, `[token]`, trailing
    `*` markers, and two-printing double-faced tokens;
  - duplicate merging by card fields except `count`;
  - `validate_card_names` whitelist check with did-you-mean Levenshtein suggestions and
    duplicate-entry warnings (skipped under `demo/` paths);
  - `validate_metadata` source/title/filename/all-caps checks (all-caps allowed for
    `sld`/`msh`);
  - `build_jsons` output schema (array sorted by `set_code`, `name`; `cards` section map;
    card `set`/`number` fields only when annotated; `type`/`category`/`format` derived from
    deck-type config; deck-type section size/range validation including
    `Main Deck + Commander`).

## Data provenance and fixture policy

No scraping, no third-party dataset mirroring, no hidden telemetry and no invented card/deck
rows. The full upstream dataset (`3173` plain-text decklists, ~17 MB, repo has no `LICENSE`)
and the 1,694-deck `8ullyMaguire/mtg` `deck_migration_tool/decks_v2.json` are **not**
redistributed; both ingestion rows are `blocked` in the parity matrix on the exact missing
inputs. Users may import their own JSON payload with `--import`, `import`, or
`POST /api/import`; every seed/import is SHA-256 hashed and appended to
`<data-dir>/provenance.jsonl`.

- `fixtures/precons_m21.json` (sha256 `c63ac5f2bb64c26180840b1a0694a270722f9d3e959100019ae7252ced137544`,
  18,968 bytes): the committed, unmodified P14 clean-room fixture precon subset (4 real
  Standard decks: Hare Raising, Blue-Black, Red-White, Pirates), copied from
  `crates/port-p14-deck-migration-tool/fixtures/precons_m21.json`. It was itself copied from
  `mtg-platform/data/calendar/precons.json` (from the `magic-preconstructed-decks-data`
  dataset), source <https://github.com/taw/magic-preconstructed-decks-data>.
- `fixtures/precons_extra.json` (sha256 `48f52c95c5e255d92b8faf8ec910dd1bdc1defbeb76a174139e1051db72760b3`,
  13,865 bytes): the committed, unmodified P14 clean-room fixture with two real
  preconstructed decks (`Enchantress Rubinia`, `Call of the Kor - Advanced Deck`) mechanically
  converted from `taw/magic-preconstructed-decks` plain-text decklists
  (`data/cmd-mtgo/td0/Enchantress Rubinia.txt`,
  `data/advanced/sth/Call of the Kor - Advanced Deck.txt`).
- `fixtures/decklists/enchantress_rubinia.txt` (sha256
  `d53b757c31f8a71b0084f97d10765388796ea3794b9624235a57a8539ef4acc2`, 1,547 bytes) and
  `fixtures/decklists/call_of_the_kor.txt` (sha256
  `68b3299e9be4885b960c4c88020f9a17e3e60230abcdf1739a94a9e091ea0564`, 489 bytes): plain-text
  decklist fixtures generated mechanically from the two committed P14 extra fixtures (same
  real card data, no new cards invented) in the observed upstream file layout; used for
  byte-for-byte text export, parse/validation/build tests.
- `fixtures/sets.json` (sha256 `bf10a7f0ac01261bf87446b9b16cf9b25de064a1bcede4771c91e46c3873502d`,
  609 bytes): authored clean-room set code/name facts for the ten sets used by the committed
  fixtures, matching upstream `lib/sets.rb`. No set symbol artwork exists in upstream, so
  symbol fields stay null rather than inventing icons.
- `fixtures/deck_types.json` (sha256 `7e9cd2fed5d77432a9acad6e967218debcafb929784839cb4ed30fd324602808`,
  850 bytes): authored clean-room deck-type validation config matching the observed shape and
  values for the four fixture deck types.
- `fixtures/valid_card_names.txt` (sha256
  `5b25d0dd943b6cd96734888bd4e2dbc35a69bda876a1d9dc77f9b94454f952df`, 2,759 bytes): card
  name whitelist subset derived from the committed clean-room fixtures (173 exact names), not
  copied from upstream `lib/valid_card_names.txt`.
- `assets/index.html`, `assets/app.css`, `assets/app.js`: authored for this port (embedded via
  `rust-embed`; no CDN or runtime asset tree).
- SQLite schema `migrations/0001_init.sql`: authored for this port.

## Licence

GPL-3.0-only (same as the mtg-ports workspace). Magic: The Gathering is a trademark of
Wizards of the Coast; this project is not affiliated with or endorsed by Wizards.
