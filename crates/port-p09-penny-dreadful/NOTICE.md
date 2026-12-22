# P09 — Penny Dreadful Tools parity port NOTICE

This crate is a clean-room, local-first Rust single-binary parity port inspired by
**PennyDreadfulMTG/Penny-Dreadful-Tools** (MIT License, Copyright © Katelyn Gigante,
Thomas David Baker and affiliates). It contains no upstream Python code and requires no
Python runtime, network access, or external service at build or run time.

## Upstream attribution

- Upstream reference: `PennyDreadfulMTG/Penny-Dreadful-Tools` — MIT License.
- Upstream license text (MIT): permission is hereby granted, free of charge, to any person
  obtaining a copy of this software and associated documentation files, to deal in the
  Software without restriction, including without limitation the rights to use, copy,
  modify, merge, publish, distribute, sublicense, and/or sell copies, subject to inclusion
  of the copyright and permission notice. The Software is provided "AS IS", without
  warranty of any kind.
- Behavior sources: public upstream repository documentation/structure (seasons list and
  rotation offsets in `magic/seasons.py`, rotation model in `magic/rotation.py`, league
  trophy/scoring shape, achievement/logsite/bot command inventory). The season code list
  and rotation model behavior are facts/behavior studied for parity; no upstream source
  files were copied.

## Data provenance and fixture policy

No scraping, no hidden telemetry, no invented claims. All data comes from committed
fixtures under `fixtures/` or user-supplied imports; every seed/import is SHA-256 hashed
and appended to `<data-dir>/provenance.jsonl`.

- `fixtures/seasons.json` (sha256 `6126e91965708f3e59a1d6569fa2bd63c34b1f869222bc8655374e44acd57930`):
  clean-room season rules and a small committed test card catalogue authored for parity
  tests. Not an upstream legality snapshot and not a claim about real tournament data.
- `fixtures/leagues.json` (sha256 `aad42f13ce7aa0fa45a608382ad34d5929e41d6e170fdf72bc594abac5a79941`):
  committed clean-room league/tournament/people/deck/match test fixture.
- `fixtures/archetypes.json` (sha256 `f8599d11a0c90fc8fcb1eee51e85c03d980fa90c5bbc8b5d077ad9a40d766503`):
  committed clean-room archetype key-card definitions for classification tests.
- `fixtures/achievements.json` (sha256 `d084c37c196959305f6f56c2c53c483df2458ef44dc5fb1423156ce7d2dccd71`):
  committed clean-room achievement definitions for player-page tests.
- `fixtures/glossary.json` (sha256 `77b80c3ef05e3451d7f1530f04ce46745b73fbe743eb3249f8d60c1677cd5b4b`):
  committed clean-room glossary for bot `explain` tests.
- `fixtures/mtgo-fixture.log` (sha256 `a11582fda6394328a94d4eca5697aa986e80e9aa62c55f9416b7fa4583793c7b`):
  copied read-only with provenance from `mtg-platform/data/logs/mtgo-fixture.log`
  (committed log fixture representing MTGO match-log lines); used for MTGO log analysis
  tests and imported idempotently by SHA-256.

## Scope notes

- Seasons, legal-list derivation/hashes/history, leagues/trophies/leaderboard, tournaments
  and matches, metagame/archetypes/matchups, player pages/achievements, deck submission/
  voting/comments, MTGO log analysis, offline bot verbs, search/formats, admin moderation,
  local legality/state import-export, UI pages and JSON APIs are implemented over the
  embedded fixtures and SQLite.
- Live upstream services (real Discord gateway, MTGO client, remote website scraping or
  external database sync) are deliberately not contacted; network is never required.
- Unsupported upstream-only verbs return an honest "no fixture snapshot supplied" notice
  instead of inventing data; unknown HTTP routes return named 404 JSON envelopes.
