# P11 — legality_checker parity port NOTICE

This crate is a clean-room, local-first Rust single-binary parity port inspired by
**8ullyMaguire/mtg — `legality_checker`** (Flask deck validator for custom formats).
The upstream project has **no licence file**; therefore no upstream source code, Python
modules, templates or JSON fixtures were copied. Only behaviour, format names, rule
numbers and public documentation facts were studied. This crate contains no Python/Flask
runtime and requires no network, external service or browser-side build at run time.

## Upstream attribution and behaviour sources

- Upstream reference: `8ullyMaguire/mtg`, subproject `legality_checker` (owner-supplied
  clone; no top-level or subproject licence file measured). Clean-room behaviour port only:
  no copied code or data.
- Behaviour sources studied for parity:
  - `legality_checker/app.py`: Flask routes `/`, `/search`, `/validator` (GET+POST) and
    `/format_cards/<format_key>`; default format `standard.json`.
  - `legality_checker/utils/deck_utils.py`: `capitalize`, deck line normalization
    (`4 Name`, `2x Name`, `#` comments, `Deck:`/`Sideboard:` headers, `(SET)` and `*promo*`
    markers) and banned-before-illegal validation.
  - `legality_checker/utils/filter_utils.py`: `safe_float`, `get_threshold` percentile index
    `ceil(len * percentage) - 1`, global/rarity threshold computation and `CardFilter`
    (`usd`/`tix`, price thresholds per rarity, banned, allowed rarities, allowed sets,
    legality).
  - `legality_checker/shared/configuration.py`: policy facts — `MAX_USD_PRICE=1.0`,
    `MAX_TIX_PRICE=0.1`, `TARGET_PERCENTAGE=0.9`, `RARITY_TARGET_PERCENTAGE=0.8`,
    `UPDATE_THRESHOLD_DAYS=14`, Heirloom caps common 0.13 / uncommon 0.25 / rare 0.50 /
    mythic 1.00 (usd and tix), and the Moxfield CSV header names.
  - `legality_checker/utils/build_utils.py`, `utils/moxfield_utils.py`,
    `utils/update_formats.py`, `utils/search_engine.py` and the upstream utility tests:
    builder output shape `{sets, cards, banned}`, Moxfield CSV row defaults,
    whatsinstandard `{name, enterDate.exact}` release-trigger behaviour and the local
    Scryfall-style search grammar.
- Upstream licence note: the source repository is unlicensed; no upstream code or fixture
  JSON was reproduced. This crate's own code and authored fixtures are released under the
  workspace licence **GPL-3.0-only**.

## Data provenance and fixture policy

No scraping, no hidden telemetry, no invented upstream data. All committed fixtures under
`fixtures/` are **small clean-room test data authored for this parity port** (card names and
set codes are public MTG facts; prices, legalities and fixture sets are synthetic test
values, not real market or Scryfall snapshots). Every seeded/imported input is SHA-256
hashed and appended to `<data-dir>/provenance.jsonl`.

Committed fixture hashes:

- `fixtures/oracle_cards.json` — sha256 `68620d1a142ffbfa1ecbb19a38664f4e8ab6fc07d5b21945b1c0adbb512fda38`
  (17 clean-room card rows with prices/legalities for filter, percentile, search and CSV tests).
- `fixtures/format_definitions/standard.json` — sha256 `17cba18b7dd086d315cb9e4eec5a552ed1bfec45dab5d9337e91ae924c06067a`
  (empty sets/cards/banned definition; built with standard legality and default caps).
- `fixtures/format_definitions/premodern.json` — sha256 `d8c33d093624837e456bd3a757a4eaa6dfad383a8157b92db88de58348a3c736`
  (authored set list + bans for builder tests; not copied from upstream snapshots).
- `fixtures/format_definitions/heirloom.json` — sha256 `88a6b7ac783c86b663393351c633bb29e7d3ffd9ce75bc2e744c54be21427566`
  (authored ban list for Heirloom rarity-threshold tests).
- `fixtures/whatsinstandard.json` — sha256 `fa52dbd67286fd11319889942f4aa056a4e70436cede5dafc60e344b249d5c64`
  (offline whatsinstandard-shaped set release fixture for update-trigger tests).
- `fixtures/moxfield_collection.csv` — sha256 `8023995d649a15102fb35963d283325e179fc9f49f8dc2c74b68c682ea842b79`
  (Moxfield-shaped collection CSV for import tests).
- `fixtures/expected_premodern.csv` — sha256 `e329ef9a357b26e4d685a85681651cee3d75e94a2459047bb315fbac466a3852`
  (expected Moxfield export for the built premodern fixture format).
- `assets/app.css` — sha256 `f142d0c0077555a5e422d0ef4465ae62270e8b9d1a7224e6a3face6533061bb2`
  (embedded stylesheet still served at `/static/app.css`; the rendered pages use the
  observed plain browser-default inline style instead, matching the original UI).
- `migrations/0001_init.sql` — sha256 `27ce5e9c942d7130f8f8204829744732ab5a6fb887ce0ca442dcec7b079908bf`
  (embedded idempotent SQLite schema).

## Scope notes

- Implemented: format JSON layout `{sets, cards, banned}` with on-disk `formats/*.json` and
  `format_definitions/*.json`; allowed sets/rarities/legality, banned cards with capitalized
  sorted output; per-card `usd`/`tix` caps and deck-level budget totals; global 90% and
  per-rarity 80% percentile rules; Heirloom per-rarity caps; deck parsing shapes and
  `validate` CLI/API; Moxfield CSV export/import; Scryfall-style local search; offline
  whatsinstandard release trigger (`14` days), format rebuild and hashed snapshot records;
  CLI + HTTP + embedded UI; SQLite under `--data-dir`; import/export state snapshots and
  provenance.
- Network Scryfall Oracle bulk download/import is deliberately **not** performed; the
  builder CLI works over a user-supplied oracle JSON snapshot (`import-oracle`,
  `--input`). The parity row for the runtime downloader is marked `blocked` with the exact
  missing input/permission instead of fabricating or scraping data.
- Upstream `git add/commit/push` in the update loop is replaced by a local hashed
  `format-refresh` snapshot record; no network or git side effects occur.
- Unknown HTTP routes/objects return named JSON error envelopes
  (`{error, code, detail}`) with 400/404 statuses; unsupported input is rejected rather
  than invented.
