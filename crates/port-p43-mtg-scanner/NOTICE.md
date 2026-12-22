# NOTICE — port-p43-mtg-scanner

Clean-room behaviour port of **Sigmur/MTG_Scanner** (MIT) for the `mtg-ports` workspace.

- No upstream source code, trained model, image, font file or fixture data is copied. Every
  fixture in `fixtures/` (set catalog, 5x7 bitmap font, BMP scan images, regression manifest) is
  authored for this port and is embedded in the binary.
- The set catalog (`fixtures/sets.json`) contains public MTG set codes, names, release dates and
  card counts; it is not a card database and no rows are invented beyond the authored catalog.
- OCR is pure Rust over bitmap glyph matching; the port never invokes Tesseract, OpenCV, Python,
  Node or any network call. Imports come only from user-supplied files or the embedded fixtures,
  and every import/scan is recorded in `<data-dir>/provenance.jsonl`.
- Conveyor/camera hardware control is explicitly out of scope (no hardware requirement); the
  software scan workflow models upstream's ~2 s/card timing (ROLL, IMAGE_PROCESSING, FILTER, DROP)
  without touching hardware.
- Licence: GPL-3.0-only for this port (workspace default); upstream attribution recorded above
  and in `ATTRIBUTION` in the binary.
