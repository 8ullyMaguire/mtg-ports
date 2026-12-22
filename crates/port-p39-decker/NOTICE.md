# P39 — decker parity port NOTICE

`port-p39-decker` is a clean-room, local-first Rust single-binary parity port of the
user-visible behavior of **Splizard/decker** (Tabletop Simulator `.deck` deck-file parser and
`DeckCustom` save exporter, game-header identify, CLI and local HTTP serving). The upstream
repository is licensed **GPL-2.0**; this port copies **no upstream Go code, no upstream deck
files, no upstream assets and no upstream card art**. All parsing, TTS export/load validation,
storage, HTTP and UI code in this crate is authored for the port from observed behavior and the
TTS file schema. No Go runtime, ImageMagick, network client, scraping or external service is
used at build or run time.

## Behavior source (clean-room)

- `mtg-platform/docs/port-features/P39-decker.md` (feature inventory rows 1-9)
- `mtg-platform/docs/PORT-ROADMAP.md` P39 row and drop-in parity bar
- `mtg-platform/docs/REFERENCE-PLATFORMS.md` decker entry
- Observed upstream behavior studied for parity only:
  - `.deck` text format: first line is the game header; card lines are `N Name`, `Nx Name` or
    `xN Name`; comments/blank lines ignored; card names trimmed/whitespace-normalized, names
    sorted alphabetically and duplicate lines summed into a copies count;
  - header identify map (`Magic: The Gathering`/`Magic`/`MTG` -> `magic`, plus `text`,
    `custom`, `pokemon`, `yugioh`, `cardfight`, `wow`; unknown -> `none`);
  - CLI surfaces: positional deck file generation, `-o` output, `-I` identify game, `-g` game
    override, no-argument local HTTP server that serves deck image/JSON files;
  - Tabletop Simulator `DeckCustom` save JSON: `ObjectStates` wrapper, `DeckCustom` object
    with `DeckIDs`, `CustomDeck` map, one `ContainedObjects` Card per physical copy, `CardID`
    grouped by CustomDeck key (`key * 100 + 1`), `Nickname`, `Transform`, `FaceURL`/`BackURL`;
  - M22 load validation error code `tts_mismatch` for inconsistent DeckIDs / ContainedObjects /
    CardID / CustomDeck references and `BackIsHidden` hidden-back flag.

## Data provenance and fixture policy

No scraping, no third-party dataset mirroring, no hidden telemetry, no invented card/deck
rows, and no bundled card art. Upstream uses external ImageMagick `montage` to render 4096x4096
JPEG deck sheets and downloads card images from Scryfall/custom URLs; this single-binary port
performs no network fetches and bundles no licensed card art, so deck-sheet image/PDF export is
recorded `blocked` on the missing licensed art fixtures and external ImageMagick runtime, and
bundling/injecting into the external Tabletop Simulator runtime is `out-of-scope`.

Committed fixtures (hashed at seed/import time; embedded fixture hashes are appended to
`<data-dir>/provenance.jsonl`):

- `fixtures/decks/sample_magic.deck`: authored clean-room fixture deck (real Magic card names
  from the rules facts, not copied from upstream deck files) used for parser, export, editor
  and smoke tests.
- `fixtures/tts/expected_sample.json`: authored clean-room expected `DeckCustom` save JSON for
  `Sample Magic`, used for byte-for-byte export comparison.

- `assets/index.html`, `assets/app.css`, `assets/app.js`: authored for this port (embedded via
  `rust-embed`; no CDN or runtime asset tree).
- SQLite schema `migrations/0001_init.sql`: authored for this port.
- User-provided `.deck`, deck JSON (`decker-deck-v1`) and Tabletop Simulator `DeckCustom` save
  JSON files are accepted through `--import`, CLI subcommands and HTTP endpoints; every import
  is SHA-256 hashed and recorded in `<data-dir>/provenance.jsonl`.

## Licence

GPL-3.0-only (same as the mtg-ports workspace). Magic: The Gathering is a trademark of
Wizards of the Coast; this project is not affiliated with or endorsed by Wizards. Tabletop
Simulator is a product of Berserk Games; this project is not affiliated with or endorsed by
Berserk Games.
