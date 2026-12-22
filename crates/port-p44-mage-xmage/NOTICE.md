# NOTICE — port-p44-mage-xmage (P44)

This crate is a **clean-room reference/test-oracle harness** for
[`magefree/mage`](https://github.com/magefree/mage) (XMage, the Java Magic: The
Gathering rules engine and client/server). Upstream is MIT-licensed; this port is
distributed under the workspace license GPL-3.0-only.

XMage is a **reference/test oracle only** in the mtg-platform roadmap. There is no
separate user-facing XMage client/server port: engine and rule/card-corpus parity is
owned by P07 (Forge) and P08 (phase). No upstream Java source, card corpus, card
interaction fixtures, rules text, protocol fixtures, compiled artifacts or build scripts
are copied, linked or executed. The single Rust binary is self-contained and makes no
network requests; the JVM is not a runtime dependency.

## What this binary implements

- Store and list user-supplied oracle (`p44-oracle-snapshot-v1`) and engine
  (`p44-engine-snapshot-v1`) snapshot documents in local SQLite under `--data-dir`.
- Validate document schema, case ids, duplicate ids, case surfaces
  (`card_interaction`, `rules_text`, `rules_behavior`) and required `expected`/`actual`
  values before accepting a snapshot.
- Compare an oracle snapshot with an engine snapshot (all surfaces or one surface):
  exact JSON/text equality (object key order ignored), deterministic path diffs,
  `missing_engine` / `extra_engine` case classification and a `parity` / `divergent`
  verdict.
- Headless CLI verbs plus axum HTTP API, embedded HTML/JS/CSS UI, `/healthz`,
  state export/import, SHA-256 fixture hashes and `<data-dir>/provenance.jsonl`.

## Data and fixtures

The only embedded fixture is `fixtures/contracts.json`: a schema/contract and blocker
manifest (document schemas, surface names, and the exact missing upstream inputs for
rows P44-03 and P44-05). It contains **no card names, Oracle text, rules data, card
interaction outcomes or other invented MTG data**.

All oracle and engine snapshot rows arrive only from user-supplied files or HTTP
bodies. Every imported snapshot and the embedded contract are SHA-256 hashed and
appended to `<data-dir>/provenance.jsonl`. No data is scraped or fetched at runtime.

| Fixture | SHA-256 |
|---|---|
| `fixtures/contracts.json` | `ab0cd01c4c5df4bb44a50cca9b3a5f90fde9f21c12edd85602087ada54def736` |
| `migrations/0001_init.sql` | `6a9e784a4ba2d0eb9ba693390e1b0c9bef3fcc3607874f9308c399b69a08d27a` |

## Blocked inventory rows

The P44 inventory rows that require the absent upstream corpus are `blocked`, not
fabricated:

- **P44-03 Card interaction oracle fixtures** — missing full XMage card-interaction
  oracle fixture corpus from `magefree/mage`; upstream reference clone/corpus is absent
  from the ports workspace and no licensed snapshot was supplied.
- **P44-05 Rules/card text oracle** — missing full XMage rules/card text oracle corpus
  from `magefree/mage`; upstream reference clone/corpus is absent from the ports
  workspace and no licensed snapshot was supplied.

## Deliberate exclusions / out-of-scope rows

- **P44-01 User-facing XMage client/server port** — out of scope by roadmap/P44
  inventory: XMage is a reference/test oracle only; no separate client/server is
  ported.
- **P44-02 Rule/card-corpus behaviour comparisons for native scripts** — out of scope:
  engine parity is covered by P07/P08; this crate ships no rules engine.

Magic: The Gathering is a trademark of Wizards of the Coast; this port is not affiliated
with or endorsed by Wizards of the Coast.
