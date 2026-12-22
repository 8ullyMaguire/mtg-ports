# NOTICE — port-p40-mtg-card-detector

Clean-room, behaviour-only Rust parity port of `hj3yoo/mtg_card_detector`
(clone `~/code/upstream/mtg/mtg_card_detector`, commit `7ca5abf`).
The upstream repository has **no LICENSE file**, so no upstream code, model
weights, configuration files or card datasets are copied, bundled or scraped.
Only documented behaviour was used as a reference (README notes, the public
CLI flags of `opencv_dnn.py`, and the mtg-platform M18 scan-index behaviour
shape).

## What this port implements itself

- Pure-Rust PNG decode/encode (`flate2` zlib only; no Python/OpenCV/PIL).
- Classical-CV rectangle detection (background segmentation + connected
  components + card aspect/fill filtering).
- Perceptual fingerprints (64-bit dHash, 64-bit aHash, 4x4 RGB colour
  signature) and nearest-match scoring with explicit refusals
  (`not_card`, `unknown_card`, `ambiguous_match`, `empty_index`).
- SQLite index under `--data-dir` (bundled rusqlite, WAL, 0600 db / 0700 dir,
  embedded migration), manifest import/export and SHA-256 provenance.
- Deterministic `transform-data` training/test scene generation with labels.
- Generic tiny-YOLO `.cfg` parser; inference is blocked because no model
  weights are bundled.
- CLI (`--headless` verbs), HTTP API, embedded HTML/JS/CSS UI and `/healthz`.

## Fixtures (clean-room synthetic, generated for this port)

All PNG fixtures are synthetic test patterns created locally by the port
author. They are **not** real MTG card images, Scryfall data or copies of
upstream `test_file/` assets.

| Fixture | SHA-256 |
|---|---|
| `fixtures/cards/card_a.png` | `f4adea3e5ddf29d4b09c76557daed56957ec63f05b72ceaf43ed0c87a6002281` |
| `fixtures/cards/card_b.png` | `6e06b0870202f2aaed48e6886e164de3b6ccb85fd035b518db93c77fbe665636` |
| `fixtures/cards/card_c.png` | `04293ac34ff6c3703c6a5331cb02a8748134393b0c91f6099820ddae1102445d` |
| `fixtures/cards/card_degraded.png` | `ab67bfb49fa36cde0c736c5a8703930027be2fe4844f337bbe4a6ba5aa83ee86` |
| `fixtures/cards/card_unknown.png` | `91864ffeee45cdb1e659897b9575780780483b514ed3f0057db1d2b119f6b3c9` |
| `fixtures/scenes/scene_one.png` | `07ac764a942575ff7154404ce32a7730fd4948f96fe451330df9b140d07c08fc` |
| `fixtures/scenes/scene_two.png` | `ac5856f358083a0c01b8413a3e2869a6ca7f9d4954bd30bdb57059e3ff5f2fd6` |
| `fixtures/scenes/scene_degraded.png` | `fd8b0a056aefddd03fdb903edc62a80803407664911f55eb0d537944f7364fcb` |
| `fixtures/scenes/scene_scaled.png` | `cb18588493106aa2ed46aa234b28f506104915640dc4c5f3eace7e3590c0fa79` |
| `fixtures/scenes/scene_unknown.png` | `5c423993f4ddedc87623f7987f7d622b157de5160863a2f534341e636335176a` |
| `fixtures/scenes/non_card.png` | `651017543a14ee1ca4d502deabb58337f55c747672775e35b5dc7e4f4246e9ff` |
| `fixtures/index_manifest.json` | `743599f9a66cc41000a1255b474ef8b2cbda1462d75dcf00304e9e0d0e62aebc` |
| `fixtures/yolo_tiny.cfg` | `6af1dfe1b541fb85023a608cfaeee60905f0624f1b5f905109e24dac8a46b4ed` |

Every embedded fixture hash is recorded in `<data-dir>/provenance.jsonl` when
an empty data directory is seeded. User imports additionally hash the manifest
bytes and each imported image.

## Blocked upstream assets (never fabricated)

- `weights/second_general/tiny_yolo_final.weights` (and all other upstream
  `weights/*/*.weights`, ~63 MB each) — upstream has no LICENSE; binary model
  weights are not redistributed. Tiny-YOLO inference is therefore `blocked`
  with HTTP 501 / CLI exit 1 `blocked_missing_weights`.
- `card_pool.pck` (~78 MB precomputed upstream card-hash pickle) and the
  upstream `test_file/` corpus — no LICENSE; not copied, not scraped. Exact
  YOLO/model evaluation on that corpus is `blocked`.
- Live Scryfall image/bulk downloads are not performed by the single binary;
  users import their own Scryfall-shaped manifest via `import` /
  `POST /api/import`, and the import is hashed into provenance.

## Limitations

The port preserves the known upstream fragility documented in the reference
README and ages better only where explicitly implemented:

- Partially obscured cards (only a fraction visible) are not detected.
- Glaring or strongly varying lighting is fragile; only mild brightness
  degradation is covered by fixtures.
- Skewed/rotated cards are not detected; detections are axis-aligned rectangles.
- Overlapping cards are not split into separate boxes.
- Tiny-YOLO inference is blocked pending licensed model weights; the `.cfg`
  parser is generic and does not imply model parity.
- Fingerprint matching is a clean-room dHash/aHash/colour approximation of the
  upstream perceptual-hash idea, evaluated on committed synthetic fixtures, not
  a claim of exact pHash/library parity.

Licence: GPL-3.0-only (same as the mtg-ports workspace).
