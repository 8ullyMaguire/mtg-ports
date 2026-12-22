# P22 — mtg_ssm parity port NOTICE

This crate is a clean-room, local-first Rust single-binary parity port inspired by
**gwax/mtg_ssm** (Magic: the Gathering Spreadsheet Manager, Python CLI; upstream license MIT,
per upstream `pyproject.toml`/`LICENSE.txt`). No upstream Python source, templates, spreadsheets,
JSON snapshots or other artifacts were copied into this crate. Behavior was reimplemented in
Rust from public documentation and observed CLI/format behavior.

- Upstream reference: `gwax/mtg_ssm` (spreadsheet collection manager; `create`, `update`,
  `merge`, `diff`; CSV full/terse and XLSX serializers; Scryfall set/card/migration model).
- Behaviour sources studied for parity:
  - `README.rst` and `pyproject.toml` (CLI usage, dialect registry, Python floor, MIT licence,
    Scryfall data-source notes).
  - `mtg_ssm/ssm.py` (global flags, subcommand aliases, backup/temp write sequence, stdout
    messages, filter and dialect selection).
  - `mtg_ssm/containers/{bundles,collection,counts,indexes,legacy}.py` and `mtg_ssm/mtg/util.py`
    (filter semantics, Oracle indexes, snnma legacy lookup, migrations, merge/diff counts,
    collector-number sorting and strict basics).
  - `mtg_ssm/serialization/{csv_serializer,xlsx_serializer,interface}.py` (CSV header/rows,
    XLSX sheet names, headers, formulas and read skipping of All Sets/All Cards).
  - `mtg_ssm/scryfall/{fetcher,models}.py` and upstream tests' behavioural expectations.
- Clean-room differences:
  - The upstream live Scryfall HTTP fetcher (`scryfetch`) is **not** embedded: this port has no
    network client and performs no hidden network requests. Scryfall-shaped snapshots are accepted
    explicitly through `import-scryfall` (sets JSON, cards JSON/JSON Lines, migrations JSON) or
    via the global `--import` state bundle. This matches the ports roadmap rule that network is
    optional and behind an explicit flag/importer.
  - XLSX support is a clean-room minimal SpreadsheetML ZIP writer/reader (no `openpyxl`, no
    third-party ZIP/XML crate): it emits the upstream sheet names, headers, count/value/have
    formulas, TEXTJOIN others references, and reads stored or deflated workbooks with inline or
    shared strings. Exact upstream template/style/layout byte parity is recorded as `blocked`
    until a golden upstream workbook fixture is supplied.
  - Upstream has no HTTP API or browser UI. This port adds a small embedded `rust-embed` UI, a
    JSON API, saved collections in SQLite and `/healthz`, all clean-room surfaces documented in
    the parity matrix; upstream CLI verbs/flags/aliases/stdout messages are preserved.
- Upstream licence notice: MIT (gwax/mtg_ssm). This crate's own code and authored fixtures are
  released under the workspace licence **GPL-3.0-only**.

## Data provenance and fixture policy

No scraping, no hidden telemetry, no invented upstream data, no copied upstream code or data.
All committed fixtures under `fixtures/` are **small clean-room authored test data** for this
parity port. Card names, set codes and basic format names are public MTG facts; identifiers,
multiverse ids, artists ("Test Artist …"), prices and metadata values are synthetic authored
test values, not Scryfall or market snapshots. Every seeded/imported input is SHA-256 hashed and
appended to `<data-dir>/provenance.jsonl` (also logged in the `imports` table).

Committed fixture hashes (SHA-256):

- `fixtures/sets.json` — `0dc7eb591fc09070fdbfafe01235dd89c85ac038fb419535c62c1e5f9aa1ec7e`
  (12 authored set rows; public codes/names, synthetic ids/fields)
- `fixtures/cards.jsonl` — `3ac0dd30aa99770cdc03c42035fa6e0bdeb5f62f053ae9275a3dee3c9d33b45d`
  (21 authored card printings in Scryfall JSON Lines shape)
- `fixtures/migrations.json` — `b92292991ec6a52f4a1836fcb56b1d12b5decc6686c28f8e35d1ccb699761945`
  (one merge and one delete migration)
- `fixtures/legacy_collection.csv` — `63c7d3f467129481effbb6ffffdecfa94689f19fbd2447e043d3c128f3c1975c`
  (legacy CSV coercion: set/name/number/multiverseid/artist + copies/foils)
- `fixtures/expected_create.csv` — `148f21da10e7bcc876cce3cbba236f0db36c745c8abe91646dbb6bf10308760e`
  (byte-exact expected output of `create collection.csv`, CRLF)
- `fixtures/compressed_sample.xlsx` — `bb7d2e775ad9bac0c9b1e222a68ec786faf79c230570788e4a1099b15c8416f6`
  (clean-room deflated workbook with sharedStrings, exercising the reader)

Embedded assets/migrations hashes:

- `assets/index.html` — `ff63b5071069fd3ae114e16edc03755db28f00e8b8ef574dae8cced7b0eff384`
- `assets/app.css` — `4ff95e2fdd1ec6208914d08077ab8c21888858bcc832b0d6f4d6993be817b58f`
- `assets/app.js` — `54de78e0f8b26306fee459fc17088861a1262e97869d9f1dd6f1562c95f0184f`
- `migrations/0001_init.sql` — `46472750949c33435ecdbe8b11edf0f3981dc6ee5f67c8acbf64594f43379aee`

## Parity rows

`parity/P22-mtg-ssm.csv` maps all 12 rows of `docs/port-features/P22-mtg-ssm.md`: 10 `pass`,
2 `blocked` (exact formulas/template fixture and exact column layout/stylesheet fixture).
