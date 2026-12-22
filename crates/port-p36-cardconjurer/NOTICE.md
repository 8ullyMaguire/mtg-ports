# NOTICE — port-p36-cardconjurer

This crate is a **clean-room behavioral parity port** of the custom card generator
[`shopglobal/cardconjurer`](https://github.com/shopglobal/cardconjurer) (also known as
"Kyle's Card Imager" / CardConjurer), built as part of the `mtg-ports` workspace.

## What was not copied

No upstream source code, HTML, JavaScript, images, mana symbols, frames, card templates,
font files, sample cards, or data files are redistributed in this crate. The port was
written from a feature inventory and observed behavior of the upstream tool. Upstream
ships Wizards of the Coast trademark art (mana symbols, frames, set symbols) and
CC BY-NC-SA 2.5 art/fonts under a personal-use Terms of Use; those assets are not
redistributable here and are deliberately absent.

All card frames, mana symbols, art placeholders and textures in this crate are original
procedural drawings rendered by the Rust code in `src/render.rs` at 745x1040. Fixture
cards, fixture templates and reference renders under `fixtures/` are handwritten,
clean-room test data created for this port; no real card names, texts, artists or art
are included. The glyph table in `src/font.rs` is a DejaVu Sans Mono derived 8x12
bitmap table (Bitstream Vera / DejaVu license, free to embed) inherited from the
in-workspace `mtg-platform` crate `mtg-custom`; `port-serif` is a thin procedural
variant (9px advance) rendered by the same glyph code, not a third-party font file.

## Upstream attribution

- Project: CardConjurer — https://github.com/shopglobal/cardconjurer
- Upstream license file: GNU GPL-3.0; upstream README describes a Pre-M15 ("8th") and
  M15 frame card imager.
- Upstream `Disclaimer.txt` states that Wizards of the Coast owns the mana symbols,
  card frames and other trademarked elements; upstream `TermsOfUse.txt` limits use to
  personal, non-commercial purposes. This port therefore implements behavior only.

## What this port implements

- Custom card model: name, mana cost (`{W/U}`, `{W/P}`, `{X}`, `{E}`, generic), type line,
  rules text, power/toughness, loyalty, defense, rarity, set code, collector number,
  artist, set symbol badge, watermark, color identity, 11 frames, 2 frame styles,
  5 borders, foil/nyx/miracle/rarity-stamp overlays, DFC back, token-of.
- Clean-room SVG and PNG rendering (745x1040) with deterministic output, a hand-written
  PNG codec and bounded inflate decoder, plus validated `data:` URL uploads for artwork
  and watermark images (PNG and SVG, local-only, placement x/y/scale).
- Single-card PDF and multi-card A4 sheet PDF (3x3 grid of 63x88 mm slots, 9 per page).
- SQLite store under `--data-dir` (WAL, bundled SQLite, 0700 dir / 0600 db), embedded
  migrations, fixtures, provenance (`provenance.jsonl` + `imports`), template CRUD with
  read-only built-ins, JSON import/export, headless CLI, HTTP API and embedded UI assets.
- Clean-room template layouts (editable geometry: art box, text box, title offset,
  accent, font) and two embedded font assets with SVG previews.

## Blocked parity

Row 15 of `parity/P36-cardconjurer.csv` is `blocked`: exact CardConjurer template and
pixel-for-pixel render parity requires the upstream template/frame/font art assets and
WotC mana symbol images, which are not licensed for redistribution. No such assets are
invented or scraped.

## License

GPL-3.0-only, matching the workspace and the upstream project license.
