# NOTICE — port-p27-manabase (P27)

This crate is a **clean-room behavior port** of **Chris-Cunningham/Manabase**
(upstream license GPL-2.0), the Python mana-base Monte Carlo simulator. The upstream
project is used for behavioral reference only.

No upstream Python source code, compiled artifacts, `AllCards.json`, card images, or
other upstream data files are copied, linked, embedded, fetched, or scraped by this
crate. The single Rust binary is self-contained, makes no external network requests,
and requires no Python, JVM, Node, PHP, Ruby, Elasticsearch, or database server runtime.
Magic: The Gathering is a trademark of Wizards of the Coast; this port is not affiliated
with or endorsed by Wizards of the Coast.

## Data and fixtures

All card facts are a hand-authored **clean-room fixture**, `fixtures/cards.json`: 29
cards (5 basics, multicolor/check/shock/fetch/scry lands, fetch-all Evolving Wilds,
Urborg, Chained to the Rocks, mana dorks, mana rocks, Satyr Wayfinder, Courser of
Kruphix and ordinary spells) written for this port. Card names, mana costs, types and
oracle wording are public game facts; no card prices, images, identifiers, URLs or
scraped records are included.

`fixtures/deck-sample.txt` (60 cards, 32 lands + 10 non-land mana sources) and
`fixtures/deck-fetch.txt` (60 cards, 32 lands incl. fetchall/check/fetch/shock) are
authored fixtures exercising parsing, source counts, mulligan, land drops, fetch
targets, checklands, scry, Urborg, Chained to the Rocks, Satyr Wayfinder, Courser and
mana dorks/rocks. `fixtures/expected-benchmarks.json` is the deterministic output of
the port's clean-room hypergeometric benchmark calculator for a 60-card/24-land deck;
it is compared byte-for-byte in tests and the gate.

Fixture and migration hashes (SHA-256):

| File | SHA-256 |
|---|---|
| `fixtures/cards.json` | `573129d3512c20e5b3d48f5b71678530fed53d58901aca2c606cb8506b04f2c7` |
| `fixtures/deck-sample.txt` | `0608f54d816024c002be9e9f2c5035519bba43f586ba31c15361c142e488f22d` |
| `fixtures/deck-fetch.txt` | `5f517494820a0fb71fac82d1114cc03e6226ca773a8c9a6f082329c883ec2733` |
| `fixtures/expected-benchmarks.json` | `a8657f3553ee47024e0f3e389d7c3816edcdd70f288650bacc1ffd9995ba8df0` |
| `migrations/0001_init.sql` | `db63064ea7b27efb1a1db048894b5a6305b47957209abd218c8f8809edfe05af` |

The embedded fixture is seeded into SQLite on first start and every fixture/import hash
is recorded in `<data-dir>/provenance.jsonl`. User card JSON can be imported as a
versioned snapshot (`import-cards` / `POST /api/import-cards`); no data is downloaded or
invented by the port.

## Behavior sources

Upstream public behavior reproduced (or intentionally documented as out of scope):

- Decklist parsing: lines of `count name`, `4x Name`, tabs, comments skipped, `Sideboard`
  line ends the main deck, duplicate lines overwrite as upstream, unknown names fail.
- Mana cost/pool parsing: `{W}{U}{B}{R}{G}`, generic numbers, `{X}` as zero, symbols
  emitted colored pips then generic; sources tap for one mana; greedy colored assignment
  in source-breadth order with `can_pay`.
- Mulligan strategy: 7-card hands with 0/1/6/7 lands, 6-card with 0/1/5/6, 5-card with
  0/5, never 4-card; redraw full hand from the library on each mulligan.
- Shuffle/draw/simulation loop: seeded deterministic RNG, one land drop per turn, draw
  step skip on turn 1 when on the play, cast phases before and after the land drop,
  lines tracked as hand/deck/plays per turn, cumulative cast flags recorded per trial.
- Colored-source counting and source report: lands, mana dorks/rocks, any-color, fetch
  and check effects labelled; direct colored-source totals plus total mana sources.
- Castability by spell/turn: per tracked non-land card (CMC <= maxturns, plus everything
  when ramp is present), `casts_by_turn` cumulative and probabilities over draws; printed
  report with per-hand-size kept percentages, per-card cast-by-turn table, binomial
  confidence interval markers, HTML table and Reddit-markdown renderers.
- Lines-of-play exploration and print/silent mode: `lines` / `POST /api/lines` forces
  printed first-trial lines; normal runs are silent (`lines` omitted/empty).
- Lands: fetchlands restricted to legal basic types/basic supertype, fetching removes
  target from library without shuffling (turns untapped; Evolving Wilds enters tapped),
  scrylands add scry-1 bottom branch on play and on Courser fetch, checklands enter
  tapped unless a matching subtype is controlled, shocklands are treated as untapped via
  the pay-2-life option, explicit ETB-tapped lands unavailable on their play turn.
- Corner cases: Urborg lets every land tap for `{B}`; Chained to the Rocks requires a
  Mountain permanent in play; Satyr Wayfinder digs 4 for the first land; Courser of
  Kruphix allows playing the top land and adds a scry branch to fetches; Evolving Wilds
  fetches any basic; Nykthos-style unspecified effects are not modelled (upstream also
  does not support Nykthos).
- Mana dorks and mana rocks: creatures are summoning sick on their entry turn unless
  haste; non-creature artifacts are usable immediately; both count as non-land mana
  sources and are cast before land drops to enable curved plays.
- Monte Carlo aggregation: per-deck totals merge across runs (casts/draws/hand totals,
  trials, max turns), re-running with a changed decklist archives the previous result
  snapshot and resets totals; state export/import carries snapshots, decks, archives,
  totals and simulation history.
- Hypergeometric benchmark calculator for 60-card/24-land etc. matches upstream's
  keep-probability and cast-on-time tables (verified against published values and
  `fixtures/expected-benchmarks.json`).
- Clean-room single binary: one crate/one binary, embedded migrations/fixtures/assets,
  SQLite under `--data-dir`, `--headless` CLI plus `serve`, `/healthz`, JSON API, embedded
  UI and provenance ledger; no Python runtime required.

## Deliberate exclusions / blocked rows

- **P27-14 (exact input/output parity) — out-of-scope**: upstream is an interactive
  Python prompt using Python's Mersenne-Twister RNG and free-form printed output. Byte-
  exact stdout/random sequences are not portable to a clean-room Rust single binary
  without copying upstream code/data; semantic parity is covered by deterministic seeded
  JSON outputs, report renderers, benchmarks fixture and gate/UI smoke tests.
- Upstream's full `AllCards.json` card database is not bundled. The port ships a 29-card
  clean-room fixture and accepts user-supplied JSON snapshots with provenance; card data
  beyond the fixture is user-imported only.
- Upstream interactive terminal menu is not reproduced; CLI subcommands + embedded web UI
  expose the equivalent workflows.
