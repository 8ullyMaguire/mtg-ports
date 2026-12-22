# P04 Draftmancer port — NOTICE

This crate is a clean-room, single-binary Rust parity port of the behavior of
upstream **Senryoku/Draftmancer** (upstream package `draftmancer` 1.0.0, MIT
license; see the upstream repository's `LICENSE` and `package.json`).

- **No upstream source code was copied.** The Rust implementation in `src/` is
  an independent reimplementation of the documented/observed room, draft,
  timer, bot, log, custom-card-list and export behaviors.
- **No upstream assets or data files were copied or scraped.** No Draftmancer
  web client bundle, web fonts, card database, CubeCobra/Scryfall calls or
  external bot services are included. The port makes no network calls and has
  no telemetry and no Node runtime.
- **Fixtures are synthetic, embedded, clean-room inputs** authored for this
  port and hashed into `<data-dir>/provenance.jsonl` on first run:

  | fixture | sha256 |
  | --- | --- |
  | `fixtures/cards.jsonl` | `dcd25a6fd06a1a6259befdf2b821ebd5ca5c948dcfa3dda9d818e9d67221650c` |
  | `fixtures/cube-cobra.json` | `f4a70a882e4b48b571829841a76d32f889b010af66de44d63ee29303d6093b02` |
  | `fixtures/custom-card-list.json` | `53f8f6daebeac3ee3f148827acee178c5f5207c8d43bd7d6eb525cfc3e7d1962` |
  | `fixtures/custom-card-list.txt` | `5585c447c146c8686aedffde750b887f65fee80ada87970a5dda93c567991f87` |
  | `fixtures/draftmancer-log-v2.1.json` | `9b4528e841a5f4158aed6514997d6ef4f2f7597f1815ac3d5a6b2ac70db53442` |
  | `fixtures/jumpstart.json` | `89fbdd7e5c681e5f8ef5e6526a5eea32fedc59d834f0ac68f3ca249d08f69822` |
  | `fixtures/mtgo-log.txt` | `51ea6ce4eec9f50fa40cd22b063b39b16c4e98b62a098ee9a6de39441bfe4102` |

- **Basic land MTGO CatIDs** (Plains 104600, Island 104604, Swamp 104608,
  Mountain 104612, Forest 104616) are the well-known Magic Online basic-land
  catids used for MTGO `.dek` export, baked in so the port never contacts
  Scryfall or any other service.
- **Non-goals and boundaries** (parity rows 28–32): no Draftmancer bot service
  protocol, no exact Draftmancer Socket.IO protocol or route parity (a small
  HTTP API plus a documented `p04-websocket-v1` WS surface is provided
  instead), no web-client UI parity, no log fields beyond those used here, and
  no custom booster/sheet editor.
- Validation: `scripts/gate-port-p04-draftmancer.sh`,
  `scripts/mutate-p04-draftmancer.sh`, and `parity/P04-draftmancer.csv`.
