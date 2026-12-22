# NOTICE — port-p28-mtgrecommender (P28)

This crate is a **clean-room behavior port** of `StrikingLoo/MtGRecommender`
(K-means card/deck recommender), the P28 reference source in
`docs/REFERENCE-PLATFORMS.md` / `docs/port-features/P28-mtgrecommender.md`.

The upstream repository contains a Jupyter notebook (`mtg_recommending.ipynb`) and
777 files under `processed_decks/`, and has **no LICENSE file** (measured in the local
shallow clone). It is therefore used as a **behavior reference only**. No upstream
notebook code, Python source, decklist data from `processed_decks/`, compiled
artifacts, or scraped records are copied, linked, embedded, fetched, or imported by
this crate. The single Rust binary is self-contained and makes no external network
requests. No runtime Python, numpy, JVM, Node, PHP, or Ruby is required.

## Behavior sources

- Upstream notebook workflow, studied for behavior only: plain-text deck files with
  `quantity Card Name` lines, deck-to-vector conversion over the union of card names,
  K-means clustering of deck vectors (`Dask` KMeans upstream; deterministic Lloyd
  K-means with k-means++ initialization here), per-card cluster apparition ratios
  (`apparition_ratio`), Euclidean distance between apparition-ratio vectors for
  `closest_cards`, and cluster-spread card ranking (`versatile_cards`).
- The P28 inventory asks for the full recommender surface around those ingredients:
  card co-occurrence/feature pipeline, K-means clustering of decks and cards,
  card recommendations from a deck or commander, deck recommendations, explainable
  output, local-corpus input and card similarity, offline weights/artefacts, an
  evaluation/benchmark harness, a Rust single binary, and permitted local data only.
  Those additions are implemented here as clean-room behavior with documented
  weights and reasons, not copied from upstream.
- Upstream has no CLI/HTTP API. This port exposes the shared `mtg-ports` binary
  surface (`--version`, `--data-dir`, `--headless`, `--import`/`--export`, `serve`,
  `/healthz`, headless commands and HTTP routes) plus an embedded browser UI.

## Data and fixtures

All deckdata is a hand-authored **clean-room fixture**, `fixtures/corpus.json`:
16 small decks across four public archetypes (burn, control, green aggro, Omnath
ramp with commander) using public card names and quantities written for this port.
`fixtures/corpus-mini.json` is a two-deck import fixture and
`fixtures/sample-deck.txt` is a four-line recommendation smoke input. Card names are
public game facts; no card prices, images, URLs, or upstream `processed_decks` rows
are included. Fixture hashes and provenance are written to
`<data-dir>/provenance.jsonl` on first seed and on every corpus/model import.

| Fixture | SHA-256 |
|---|---|
| `fixtures/corpus.json` | `6d38b85dafca05b3ae8cb7ff92e1703120f6771923ac6bd1350539fc69dd21ce` |
| `fixtures/corpus-mini.json` | `4b2643cb80022446bf9030b23cd3281d3f2b856ae36528d3eaa79b417c1a3ac5` |
| `fixtures/sample-deck.txt` | `eeee4bd478d1d422817b7a2f6e6a484df97e06c0db773e474271973b930e2b5d` |
| `migrations/0001_init.sql` | `10b7363a9e90792534fc0717f48e498c77ed3e6977eb82f400988260863ad317` |

## Deliberate choices / exclusions

- Upstream notebook uses `KMeans(n_clusters=8, oversampling_factor=5)`. This port
  defaults to 4 clusters over its 16-deck fixture and exposes
  `--clusters/--seed/--iterations` (and the same HTTP parameters) for deterministic
  reproduction; imported corpora with fewer decks adapt the default cluster count.
- Card recommendation, deck recommendation, explainability, offline model artefacts
  and the evaluation harness are port surfaces requested by the P28 inventory;
  upstream does not ship them, so their scoring weights (documented in every output)
  are this port's clean-room behavior.
- Upstream decklists are scraped professional decks. None are copied or fetched.
  Users may import their own local corpus JSON (`import-corpus`, `--import`,
  `/api/import-corpus`); network URLs as import sources are explicitly refused.
- No trained statistical weights from upstream exist; offline artefacts are the
  deterministic JSON models trained from the local corpus (vocab, centroids,
  assignments, inertias and card apparition profiles) with a SHA-256 digest.

## Licensing

The port crate is distributed under the workspace license GPL-3.0-only. Upstream
`StrikingLoo/MtGRecommender` has no licence file; no code or data from it is adopted.
Magic: The Gathering is a trademark of Wizards of the Coast; this port is not
affiliated with or endorsed by Wizards of the Coast.
