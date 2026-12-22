# NOTICE — port-p37-mana-suite (P37)

This crate is a **clean-room combined behavior port** of three coupled upstream
symbol projects into one single Rust binary:

- [`andrewgioia/mana`](https://github.com/andrewgioia/mana) 1.18.0 — mana symbol
  font + CSS (`mana.css` is MIT; `mana.ttf/woff/woff2/eot/svg` fonts are SIL OFL
  1.1; the underlying mana/tap/card symbol artwork is copyright Wizards of the
  Coast).
- [`AlexandreArpin/mtg-font`](https://github.com/AlexandreArpin/mtg-font) 0.1.0 —
  iconic Magic font/CSS (MIT; bundled Mplantin / Matrix-Bold / magic-font binaries
  are not redistributable clean-room inputs).
- [`Saeris/react-mana`](https://github.com/Saeris/react-mana) 1.0.3 — React
  wrapper for Mana (MIT).

The port is distributed under the workspace license GPL-3.0-only. It reimplements
the public symbol class/codepoint inventory, symbol metadata, CSS class generation,
`<Mana>` component markup/attributes, mana cost parsing/rendering and a local
asset/HTTP surface in Rust. **No upstream font binary (ttf/woff/woff2/eot/svg
font), SVG artwork, JavaScript/JSX source, npm package or build script is copied,
linked or executed.** The single binary requires no Node, Sass, fontastic or
network access.

## Data, fixtures and clean-room glyphs

Only interface metadata — class names, Unicode private-use codepoints / CSS
`content` values, documented labels/categories and the documented react-mana prop
matrix — was measured from the MIT-licensed upstream CSS/docs/source. The committed
fixture is our own normalized JSON representation of those facts, not copied CSS or
JS source:

- `fixtures/symbols.json` — 560 mana glyph classes, 50 mtg-font glyph classes,
  12 react-mana categories / 108 icon labels, and upstream utility helper class
  inventories (sizes, cost/shadow/half/fw, loyalty/saga/defense, split/duo,
  mtg-font helpers). Interface metadata only; no glyph outlines.
  SHA-256 `befd3f89ea614b7dc215135399981992b4842387944014d57a642b657f123c88`.
- `migrations/0001_init.sql` — local SQLite schema for catalog snapshots,
  symbols and react-mana label groups.
  SHA-256 `ddf9befc5098cd938b300fed6c75a9b918dcacb5a53471d45832f7299660ff13`.
- `assets/glyphs/**/*.svg` — **original, hand-authored clean-room geometric
  glyphs** (circle/diamond/rounded-square shapes plus short class labels) for core
  symbols. Every other symbol's SVG is deterministically rendered in-binary by
  `glyph_svg()` from the same clean-room metadata. All generated SVGs carry
  `data-origin="clean-room-p37"` and contain no upstream path data.
- `assets/index.html`, `assets/app.js`, `assets/style.css`,
  `assets/mana-element.js` — original vanilla/HTML/CSS/JS UI and `<mana-symbol>`
  custom element (no React, no CDN).

Every seed/import is SHA-256 hashed and appended to
`<data-dir>/provenance.jsonl`. Runtime data (SQLite WAL database, provenance) lives
under `--data-dir` with `0700` directory and `0600` file modes.

## Behavior sources

- Upstream `mana/css/mana.css` + `mana/docs/icons.html`: 560 `.ms-*::before`
  content selectors/codepoints and labels/categories; utility attributes
  `.ms-cost`, `.ms-shadow`, `.ms-half`, `.ms-fw`, `.ms-2x..6x`, `.ms-split`,
  `.ms-duo`, loyalty/saga/defense number overlays.
- Upstream `mtg-font/css/magic-font.css` + `README.md` + `examples.html`: 50
  `.mi-*` content classes, `.mi-mana`/`.mi-mana-*` colour circles, `.mi-split`
  half-circle composition, sizes/rotation/flip/fw helpers. Upstream README
  wishlist confirms no set symbols/rare-mythic gradients exist; fonts were built
  with closed fontastic.me tooling.
- Upstream `react-mana/src/mana.js`, `src/symbols.js`, `src/__TEST__/mana.spec.js`
  and `README.md`: exact `<i>` markup classes order, title/alt labels from the
  icon map, `aria-hidden`, boolean prop implications (`shadow`/`half` imply
  `cost`), valid sizes `2x..6x`, loyalty only for loyalty symbols in `0..20`,
  custom `className`, and invalid-prop no-op behavior.
- M22 cost-string form (`{W}{U}`, hybrid, phyrexian, generic, X/Y/Z, snow,
  colourless, energy, tap/untap, loyalty) is implemented as a clean-room parser;
  `{POISON}`/`{TOXIC}` map to the upstream `ability-toxic` glyph.

## Deliberate exclusions / blocked / out-of-scope rows

- `P37A-01`, `P37A-07`, `P37A-08`, `P37B-05`, `P37B-08` are **blocked**: binary
  font files (ttf/woff/woff2/eot/svg font), the npm/Sass/Less + font-compiler
  build pipeline, and exact glyph-outline parity would require copying
  Wizards-of-the-Coast-owned symbol artwork / third-party card fonts or using a
  font compiler that is not part of the restricted single-binary runtime. Clean-room
  SVG glyph assets + exact class/codepoint parity are provided instead.
- `P37B-01`, `P37B-06` are **out-of-scope**: upstream mtg-font has no set symbol
  fonts/icons and no rare/mythic variant behaviour to port (README wishlist only).

Magic: The Gathering is a trademark of Wizards of the Coast; this port is not
affiliated with or endorsed by Wizards of the Coast.
