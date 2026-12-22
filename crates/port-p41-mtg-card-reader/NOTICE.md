# P41 — MTG-Card-Reader + MTG-Card-Reader-Web parity port NOTICE

`port-p41-mtg-card-reader` is a clean-room, local-first Rust single-binary parity port of the
user-visible behavior of **TrifectaIII/MTG-Card-Reader** (P41a: Python/PyQt5 webcam card
reader using OpenCV ORB features) and **TrifectaIII/MTG-Card-Reader-Web** (P41b: Python/Bottle
web card reader with browser webcam upload). Neither upstream repository carries a LICENSE
file; therefore this port copies **no upstream source code, no OpenCV descriptors, no OCR
models/traineddata, no MTGJSON `AllPrintings.json`, no Scryfall/Gatherer card images, no
upstream `cardsInfo.json`/`sets.json` rows and no UI static assets (React/Choices/Skeleton/
FileSaver/cardback/loading GIFs)**. No Python, OpenCV, Node, WebRTC relay or network access is
used at build or run time; scraping is not implemented.

## Behavior source (clean-room)

- `mtg-platform/docs/port-features/P41a-mtg-card-reader.md` (9-row feature inventory)
- `mtg-platform/docs/port-features/P41b-mtg-card-reader-web.md` (8-row feature inventory)
- `mtg-platform/docs/REFERENCE-PLATFORMS.md` and `mtg-platform/docs/PORT-ROADMAP.md` (P41 row)
- Observed upstream behavior studied for parity only:
  - P41a: set selection, camera frame read, card image comparison by binary descriptors
    with a 0.75 Hamming ratio test and best-match count, card name display, add/remove
    1/4/10 copies into a deck-list text area, `Sideboard:` / `==========` dividers,
    text load/save/copy/paste/clear, refusal/crash behavior on unreadable frames;
  - P41b: `GET /`, `GET /static/<filepath>`, `POST /identify_card` form fields `image`
    (base64 data URI) and `setcode`, plain-text sfid response, HTTP 400
    `Failed to parse data into valid image.` and HTTP 404 `No card match found.`;
    browser camera enumeration via `getUserMedia`, canvas capture/crop and upload,
    set list from `/static/sets.json`, card preview/error/loading states, add/remove
    1/4/10/remove-all controls, `Start Sideboard`, `Save to File`, `Clear All`,
    and scan results.

## Clean-room fixtures and model policy

All embedded fixtures (`fixtures/cards.json`, `fixtures/sets.json`,
`fixtures/images/fixture_*.png`) are **synthetic images and labels generated for this
port**; they are clearly marked `clean-room-generated-fixture` and are not upstream card
data, MTGJSON data, Scryfall data or copied card artwork. The recognition pipeline
(pure-Rust PNG/PGM/BMP decode, card-region detection, average perceptual hash and
BRIEF-like keypoint descriptors with a 0.75 ratio test) is implemented from scratch in
`src/image.rs`; it does not use OpenCV or trained OCR models. Users can register their own
cards with `--import`, `import` or `POST /api/import`, optionally with their own image
data URI and OCR tokens. Every seed/import is SHA-256 hashed and appended to
`<data-dir>/provenance.jsonl`.

The following inventory rows are `blocked` on exact missing inputs, never invented:

- real physical webcam/V4L2 capture fixture/device for CLI camera parity (P41a-01);
- exact upstream MTGJSON/Scryfall/Gatherer set image + descriptor corpus and real card
  metadata (P41a-03, P41a-09);
- OpenCV ORB descriptors and OCR model/traineddata fixtures for exact pipeline parity
  (P41a-09).
