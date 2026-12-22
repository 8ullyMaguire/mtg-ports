# P05 — EDHREC clean-room parity port

`port-p05-edhrec` is a lightweight single-binary, clean-room product-shape port of the
EDHREC commander-statistics surface. EDHREC (edhrec.com) is a closed site with **no official
API**. No EDHREC source code, JSON payloads, decklists, statistics, tags, budget/salt values or
assets are copied, scraped, fetched or ingested by this crate or its gate. The binary contains
no network client and never scrapes EDHREC, Archidekt, Moxfield or Scryfall.

## Behavior source

- Feature inventory: `mtg-platform/docs/port-features/P05-edhrec.md` (17 rows).
- Measured public product shape: `mtg-platform/docs/REFERENCE-PLATFORMS.md` (EDHREC section:
  per-card `synergy`, `lift`, `num_decks`, `potential_decks`, `trend_zscore`; type-grouped
  `cardlists`; `tag_counts`, `budget_counts`, `bracket_counts`, `savedate_counts`; `similar`;
  commander pages, directory, average decks, search/autocomplete, top pages).
- Roadmap / parity bar: `mtg-platform/docs/PORT-ROADMAP.md` (P05 row and drop-in parity bar).

## Data and provenance

- Every number is computed locally from the embedded synthetic sample corpus
  `crates/port-p05-edhrec/fixtures/corpus.json` or from corpora the user imports explicitly with
  `--import` / `POST`-free local files. The embedded fixture is a **synthetic clean-room
  sample** authored only for parity tests and is **not sourced from EDHREC** and contains no
  EDHREC data.
- On first open the fixture SHA-256 is recorded in SQLite (`imports`, `meta`) and appended to
  `<data-dir>/provenance.jsonl`. Every user import is hashed and recorded the same way.
- Card names, Oracle-text fragments and Magic: The Gathering are trademarks of Wizards of the
  Coast; this project is not affiliated with or endorsed by Wizards. Card records in the
  fixture are short hand-authored facts, not copied databases.

## Our own definitions (clean-room, documented)

- **Inclusion** = `num_decks / potential_decks` for a commander's filtered deck set.
- **Baseline** = a card's inclusion share across the filtered corpus universe.
- **Synergy** = `inclusion - baseline` (rounded 4 dp).
- **Lift** = `inclusion / baseline` when baseline > 0, else `0`.
- **Trend / trend_zscore** = recent-half inclusion minus older-half inclusion of a commander's
  decks (ordered by `saved_at`, ties by deck id), divided by the two-proportion standard error.
- **Budget bands** (own bands): `budget` < 100 USD, `middle` 100–499.99, `expensive` >= 500.
- **Tags** are derived from card type/oracle/keyword predicates (`TAG_RULES`); no EDHREC tag
  data is used. **Salt** is a deterministic phrase-count heuristic (`SALT_PHRASES`) over local
  oracle text, not EDHREC's salt score.
- **Similar cards** use Jaccard co-occurrence over local deck membership; **similar commanders**
  use cosine similarity over local card-frequency vectors; **combos** use pair co-occurrence
  lift/synergy over local decks; **average deck** selects cards in >= 50% of decks and averages
  copies (capped at 99 cards).
- **New Cards** = cards released within 180 days of the latest `saved_at` in the local corpus.

## Licence

GPL-3.0-only, matching the `mtg-ports` workspace.
