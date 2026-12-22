# P16 — port-p16-validator-badaro NOTICE

- **Port:** `port-p16-validator-badaro` (crate `crates/port-p16-validator-badaro`,
  binary `port-p16-validator-badaro`), part of the `mtg-ports` workspace.
- **Upstream inspiration:** `Badaro/validator` (“Card validator for nostalgia MTG
  formats”, https://badaro.github.io/validator). The P16 inventory records this upstream as
  a README-only behavior reference (`docs/port-features/P16-validator-badaro.md`,
  `docs/REFERENCE-PLATFORMS.md` §8ullyMaguire/mtg).
- **Clean-room statement:** This crate is a clean-room behavior port. No upstream source
  code, scripts, HTML/JS or format JSON files were copied, fetched into runtime, or scraped.
  No network access is performed by the binary or its gate. The feature inventory contains
  no exact upstream UI/API specification, which is reported as the `P16-09` blocked row.
- **Rules/format facts only:** `fixtures/formats.json` is a small, hand-written static
  format fixture compiled from public format facts (Premodern: 29 legal sets, Fourth
  Edition through Scourge, and the published 33-card banned list; Old School 93/94:
  Unlimited, Arabian Nights, Antiquities, Legends, and banned ante/dexterity cards).
  `fixtures/cards.jsonl` is a 50-row sample card catalogue used only to exercise the
  validator; it is not a complete card database and no card data is invented. Fixture
  bytes are hashed with SHA-256 at seed time and appended to `<data-dir>/provenance.jsonl`.
- **User imports:** Additional formats/cards enter only through explicit user-supplied
  JSON files or HTTP definitions, are validated before storage, hashed, and recorded in
  the provenance log under `import-format:*` / `import-cards:*` sources.
- **Licence:** GPL-3.0-only (same as the `mtg-ports` workspace); the upstream repository
  metadata lists MIT for `Badaro/validator`, used here only as a behavior reference with no
  copied code or data. Shared `port-core` and `port-ui` code is part of this workspace.
- **Assets:** The local UI (`assets/index.html`, `assets/app.css`, `assets/app.js`) is
  authored for this port and embedded with `rust-embed`; no CDN or external runtime is
  used. Shared `port-ui` assets are embedded as well.
