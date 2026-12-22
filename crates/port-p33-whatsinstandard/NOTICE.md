# NOTICE — port-p33-whatsinstandard (P33)

This crate is a **clean-room behavior port** of
[`glacials/whatsinstandard`](https://github.com/glacials/whatsinstandard) (What's in
Standard? — Standard rotation reference, API v6 and static web UI). Upstream is
MIT-licensed; this port is distributed under the workspace license GPL-3.0-only.

The port reimplements the public API v6 contract, rotation/round grouping and filtering
semantics, ban filtering, local snapshot import/refresh and the embedded web UI in Rust.
No upstream JavaScript/Vue/Firebase code, npm packages, compiled artifacts or build
script is copied, linked or executed. The single Rust binary is self-contained and makes
no external network requests (set-symbol and card-image URLs in the data are inert
strings; the UI does not require them).

## Data and fixtures

The committed fixtures are **verbatim, attributed snapshots** of the MIT-licensed
upstream data files, not hand-invented rows:

- `fixtures/internal.json` — copied from upstream `web/api/internal.json`
  (the upstream "database": sets, enter/exit dates, rough dates, bans).
- `fixtures/schema.json` — copied from upstream `web/api/v6/schema.json`.
- `fixtures/standard.expected.json` — the upstream API v6 output generated from
  `internal.json` by the same field mapping as upstream `web/api/v6/generate.js`
  (`$schema`, `deprecated`, `sets`, `bans`; symbols, camelCase fields, `enterDate` /
  `exitDate` with `exact` + `rough`).

No data is scraped, fetched or invented at runtime. Imports accept user-supplied files in
the upstream internal format or the API v6 format only; every seed/import is SHA-256
hashed and appended to `<data-dir>/provenance.jsonl`.

| Fixture | SHA-256 |
|---|---|
| `fixtures/internal.json` | `b7c105314b19c71fdfdd6d5df12abd80fee4c0eddf46fb8c646fef21ce308177` |
| `fixtures/schema.json` | `10046f14ba500e2197e001c1d21dac5878831f1827d3eb8d7f5ea49a72825f3f` |
| `fixtures/standard.expected.json` | `135084dae37a2ebe6fbf2709b8fa638afff448e08c021b73b21a6c325ae5104d` |
| `migrations/0001_init.sql` | hashed at gate time |

## Behavior sources

- Upstream `web/api/README.md` and `web/api/v6/schema.json`: single endpoint
  `GET /api/v6/standard.json`, root `{ "$schema", "deprecated", "sets", "bans" }`,
  camelCase field names, `code`/`name`/`codename` nullable, symbols with
  `common`/`uncommon`/`rare`/`mythicRare` gatherer URLs, superset of Standard sets and
  bans with client-side filtering.
- Upstream `web/src/types/card/CardSet.js`, `Round.js`, `Ban.js`, `BiDate.js`:
  `hasEntered`/`isDropped` (exact date `<= now`; unknown exact date is not passed),
  round grouping by `exitDate.rough`, chronological round ordering, `relevant` keeps
  undropped rounds and the first two unreleased rounds, ban filtering by set code.
- Upstream `web/src/components/*.vue`: rotation timeline with Legal until / Illegal
  since, recently dropped toggle, banned cards with reasons/links, rules change log
  (2023-05-07 rule change), empty state when no bans.
- Upstream `web/api/v6/generate.js`: internal.json → API v6 mapping.
- Upstream `firebase/functions/detect_rotations.js` and `lib.js`: rotation change
  detection is used for a local `rotation diff`-style report; social posting
  (Twitter/Mastodon/Firebase) is not ported (no network, no credentials).

## Deliberate exclusions / out-of-scope rows

- Client libraries: upstream ships none; the API is documented plain HTTP. Nothing to
  port (row `P33-08` is `out-of-scope`).
- Social bot posting and Firebase scheduled functions are not ported: they require
  external network credentials and are outside the local-first single-binary surface.
- Upstream derives equality/visibility from the browser's local timezone. This port
  parses the timezone-less ISO 8601 timestamps as UTC (deterministic across hosts) and
  exposes an explicit `--now` / `?now=` override for tests and reproducible reports.

Magic: The Gathering is a trademark of Wizards of the Coast; this port is not affiliated
with or endorsed by Wizards of the Coast.
