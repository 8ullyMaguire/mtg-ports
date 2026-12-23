# Licence decisions for blocked asset/font/art rows

Decision recorded 2026-12-23 after the 46-port audit. No upstream licence or asset
snapshot was supplied for any of these 18 rows, so the rows are reclassified
`out-of-scope` (clean-room policy) rather than left blocked: the ports ship original
clean-room fixtures/UI and do not redistribute upstream art, fonts, symbols or
proxied images. Re-open a row only if the owner supplies a written licence decision
or a licence-compatible snapshot.

| Row | Licence/asset decision |
|---|---|
| P01-20 | No keyrune SVG licence snapshot supplied; icon_svg_uri stays null; no keyrune artwork copied. |
| P01-22 | No card-image snapshot/licence supplied; URLs preserved but no image is fetched or proxied. |
| P23-04 | No live image-fetch permission; local URL/alias/cache logic tested; network fetch stays disabled. |
| P30-04 | Wizards artwork copyright; no licensed image snapshot; image_uri stays null and UI explains why. |
| P35-02 | Keyrune per-set SVG glyphs are third-party GPL-3.0 artwork not copied; clean-room original glyphs retained. |
| P35-10 | Upstream Adobe image-only PDF templates/artwork/fonts not licensed or committed; clean-room PDF layout retained. |
| P36-15 | CardConjurer frames/templates/WotC mana PNGs/fonts not licensed for redistribution; original clean-room previews retained. |
| P37A-01 | Upstream WotC symbol artwork font binaries not copied; original local SVG glyphs retained. |
| P37A-08 | Exact upstream glyph outlines are WotC-owned artwork; class/codepoint parity only; originals retained. |
| P37B-05 | No open CLI font pipeline and no permission for upstream Mplantin/Matrix-Bold/magic-font binaries; no binary font shipped. |
| P37B-08 | Upstream magic-font outlines are third-party/proprietary artwork; codepoint parity only; originals retained. |
| P38-08 | deckbox.org endpoints are closed third-party services; no scraping/redistribution permission; runtime network disabled. |
| P39-03 | No licensed card-art fixtures and ImageMagick runtime disallowed; local deck-sheet rendering scope retained. |
| P40-10 | No licence for hj3yoo weights/card_pool.pck; no upstream weights or corpus redistributed; clean-room detector retained. |
| P41a-03 | MTGJSON AllPrintings.json/set images and OpenCV descriptors not licensed or supplied; synthetic fixtures only. |
| P41a-09 | No licence for upstream MTGJSON/image corpus, ORB artifacts or OCR model; clean-room detection retained. |
| P42-23 | No openly licensed Tesseract model or real-card photo corpus supplied; clean-room bitmap recognizer retained. |
| P42-24 | No permitted cached printing-image corpus or PDQ fixtures; local dHash retained; no remote search. |
