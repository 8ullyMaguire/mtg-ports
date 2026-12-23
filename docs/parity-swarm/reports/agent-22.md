# Agent 22 — P40 MTG Card Detector (parity close)

- **Port:** P40 (MTG Card Detector) · `port-p40-mtg-card-detector`
- **Branch:** `parity/p40-mtg-card-detector`
- **Commit:** `3236c2ea70e1add80148978ea9484605aa341976`
- **Worktree:** `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p40-mtg-card-detector`
- **Verdict:** gate PASS (9 unit tests, CLI/HTTP smoke, mutation 6/6); a11y PASS issues=0; visual audit PASS; parity CSV 10 rows, check-parity PASS. Not merged or pushed.

## Original observation (black box only)

`github.com/hj3yoo/mtg_card_detector` is a Python/OpenCV CLI with no web UI. Observed via rendered GitHub README, reference detection figure (`P40-before-orig-demo-detection.png`) and YouTube demo page, then by running the downloaded release CLI **unmodified** through a thin runtime-shim launcher (`python3 opencv_dnn.py -i <scene> -o <dir> -hs 16`; shim adapted modern OpenCV `findContours`/`putText` and mapped the `.avi` output extension to `.png`; `-dsp` unavailable headless). No upstream source or checkout was read/grepped/inspected; no upstream art, card data, weights, fonts or fixtures were copied. X11 `computer_use` was unavailable, so browser evidence used `browser_exec` headless Chromium session `swarm-p40` at 1280x900 and 390x844.

Original CLI on local synthetic scenes produced gray-background PNGs with **bright-green boxes (rgb 0,255,0), green label bands and white labels**: `scene_one` → `Skred`; `scene_two` → `Skred` + `Restore the Peace` (`P40-before-orig-cli-scene-{one,two}.png`). Real card names come from the upstream private corpus and cannot be copied; the local port labels its own clean-room index honestly (`Fixture Card A/B`).

## What changed

1. **Upstream-style annotated PNG output** — new pure-Rust `src/annotate.rs` (5x7 bitmap font; 3px green box, green label band, white name/reason text; untouched pixels outside annotations). Exposed via CLI `identify --out` / `detect --out` and `POST /api/annotate?mode=identify|detect`; response PNG is byte-identical between CLI and HTTP for `scene_one`.
2. **Real interactive UI** replacing the bare form — embedded sample scene buttons from new `GET /api/fixtures` (+ safe `GET /api/fixtures/{*path}` serving the 6 scenes and 5 card PNGs), uploaded-image preview with instant SVG green boxes/name labels, results cards (thumbnails, box geometry, confidence meter, combined/dHash/aHash/colour distance), status chips, filterable index with thumbnails, Download annotated PNG, Clear, raw JSON disclosure, limitations and API link sections.
3. **Visual pass** — clean-room dark-green header/hero, cream panels, card-art hero, AA contrast, skip link, visible focus rings, scoped table headers/caption, labelled file/mode controls, responsive mobile stack. Fixed a mobile `.field` flex gap that created dead space and a 4.44:1 hero label contrast (now 5.88:1).
4. **Tests/gate/parity** — new `p40_annotate_draws_green_boxes_and_labels` test (green pixels, box corners, white text pixels, untouched pixels, zero-box non-card, error semantics, fixture catalog/traversal refusals); gate smoke extended for CLI `--out`, `/api/annotate` PNG dimensions/bytes, `/api/fixtures` catalog/bytes/404s and UI/JS/CSS needles; P40-01/P40-08 CSV rows updated (still exactly 10 rows).

Files: `src/annotate.rs` (new), `src/lib.rs`, `src/main.rs`, `tests/parity.rs`, `assets/index.html`, `assets/app.css`, `assets/app.js`, `parity/P40-mtg-card-detector.csv`, `scripts/gate-port-p40-mtg-card-detector.sh`, `docs/visual-pass/parity-close-2026-12-23/` (README section, P40 before/after PNGs, a11y/audit dirs).

## Evidence

- Browser before: `P40-before-local-home-{desktop,mobile}.png` (bare upload/select/run/table page); original: `P40-before-orig-readme-{desktop,mobile}.png`, `P40-before-orig-demo-{detection,video}.png`, `P40-before-orig-cli-scene-{one,two}.png`.
- Browser after: `P40-after-local-home-{desktop,mobile}.png`, `P40-after-local-identify-{desktop,mobile}.png` (2 boxes, labels Fixture Card A/B, distance 0, result cards), `P40-after-local-detect-desktop.png`.
- Functional re-drive: scene_two identify → status “Matched 2 card(s) from the local index.”, 2 SVG boxes, 2 result cards; detect → 2 generic boxes; no horizontal overflow (desktop 1265/1265, mobile 390/390). `scene_one --out` annotates 360x240 PNG with 4664 pure green pixels; non-card 0 boxes and unchanged pixels.
- A11y: before/after `PASS port-p40-mtg-card-detector issues=0` / `AUDITED 1 passed=1 failed=0`.
- Visual audit: before/after `PASS` at 1280x900 and 390x844.
- Gate: `bash scripts/gate-port-p40-mtg-card-detector.sh` → `P40 gate: PASS`; cargo 9 tests pass; smoke CLI + HTTP + restart PASS; `mutation battery: 6/6 killed`.
- `bash scripts/check-parity.sh` → `parity ok: 46 files, 820 rows, pass=682 blocked=2 out-of-scope=136`.

## Remaining / blocked

- **P40-10 (out-of-scope):** exact upstream model/corpus parity cannot be claimed — upstream weights, `card_pool.pck` and test corpus are absent/unlicensed; original real card names (`Skred`, `Restore the Peace`) are not reproduced, only synthetic fixture names.
- Original Python/OpenCV video/webcam (`-dsp`) and `.avi` output were not runnable headless; observed via `-o` image output with runtime shims only. Shipped port remains Rust single-binary, no Python/OpenCV/TensorFlow/network.
- X11 `computer_use` unavailable; all web evidence captured with headless Chromium at required viewports.
- Worktree had unrelated modified files in other crates; agent 22 staged and committed **only** P40 paths (plus P40 docs/parity/gate). No merge or push performed.
