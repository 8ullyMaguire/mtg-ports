# P38 — wordpress_mtg_tooltips parity port NOTICE

`port-p38-wordpress-mtg-tooltips` is a clean-room, local-first Rust single-binary parity
port of the user-visible behavior of **deckbox/wordpress_mtg_tooltips** (Magic the
Gathering Card Tooltips WordPress plugin, upstream version 3.8.0, author Sebastian Zaha).
The upstream plugin is MIT-licensed; this port **copies no upstream PHP, JavaScript, CSS,
TinyMCE, bbPress loader, screenshot or fixture code**. It is written from observed public
behavior, the plugin readme and the behaviors described by the upstream PHPUnit tests.
No PHP, WordPress, JVM, Node, Python or Ruby runtime is used at build or run time; the
binary makes no outbound network requests and performs no scraping.

Magic: The Gathering is a trademark of Wizards of the Coast; this port is not affiliated
with or endorsed by Wizards of the Coast.

## Behavior source (clean-room)

- `mtg-platform/docs/port-features/P38-wordpress-mtg-tooltips.md` (12-row feature inventory)
- `mtg-platform/docs/REFERENCE-PLATFORMS.md` and `mtg-platform/docs/PORT-ROADMAP.md` (P38 row)
- Observed upstream behavior reproduced:
  - shortcode tags `mtg_card`/`card`/`c` and `mtg_deck`/`deck`/`d`, attributes
    `style="embedded"` on cards and `title`/`style` on decks;
  - card/deck parsing of `Name (SET) NUMBER`, `Name (SET)` and plain names; set codes
    upper-cased case-insensitively; display text is the card name only; generated link
    shape `https://deckbox.org/mtg/<name>[?set=SET[&nr=NUM]]` with HTML-escaped `&amp;`;
  - embedded card `<img>` markup and deck `<table class="mtg_deck mtg_deck_<style>">`
    layout, `mtg_deck_title` heading, `<h3>` title escaping (`&#039;`, `&amp;`, `&lt;`,
    `&gt;`), category totals, `&nbsp;` card rows, `<br />` separators, column break
    `</td><td>` before the first `Sideboard`/`Lands` category, `.card_box`/`img.on_page`
    first-card image in embedded style, and strip-tags/trim/blank-line cleanup;
  - WordPress option `deckbox_tooltip_options` with `tooltip[0]` fields `style`,
    `deck_width`, `font_size`, `line_height`; defaults/effective style (1 tooltip,
    2 embedded, 0/empty -> tooltip), 510 / 100 / 140 sizing defaults, `absint()`
    sanitization and empty/zero fallback; nonce-protected settings postback message
    `settings saved`;
  - upstream tooltip hover extension behavior (`.mtg_deck_embedded a` hover updates
    `img.on_page`; `a.deckbox_link:has(img)` handling), reimplemented locally against the
    port's `/api/tooltip` endpoint instead of the external deckbox.org script.

The upstream quirks are reproduced deliberately for HTML parity, including the embedded
card image `src` concatenation without `?` before `set=` (observed in upstream
`parse_mtg_card`) and the embedded deck table's extra `</td>` after the `.card_box` cell
(observed in upstream `parse_mtg_deck`/`parse_mtg_deck_lines`). The standalone UI/JS adds
local tooltip metadata on hover/click without changing the generated shortcode HTML.

## Data provenance and fixture policy

No scraping, no third-party dataset mirroring, no hidden telemetry and no invented card
rows. Card/tooltip metadata comes only from committed clean-room fixtures already part of
this ports workspace, copied unmodified, plus user-supplied imports:

- `fixtures/cards_p27.json` (sha256 `573129d3512c20e5b3d48f5b71678530fed53d58901aca2c606cb8506b04f2c7`,
  8,534 bytes): unmodified copy of `crates/port-p27-manabase/fixtures/cards.json`, the
  authored clean-room 29-card fixture from P27 (mana costs, types/subtypes, oracle text,
  no images/identifiers/URLs). Type lines are mechanically derived from
  supertypes/types/subtypes; image fields stay null.
- `fixtures/cards_p01.jsonl` (sha256 `6dd378540dacb92f95b7bc1fac74589a2ac3c7a05f1a5d9df075a99ccd0c5fcf`,
  57,630 bytes): unmodified copy of `crates/port-p01-scryfall/fixtures/cards.jsonl`, the
  committed local Scryfall-style fixture subset from P01 (11 cards with type_line,
  oracle_text, mana_cost, cmc, set/collector number and fixture `image_uris` references).
  No images are downloaded or bundled; only the fixture URL strings are exposed as image
  references.
- `fixtures/sets.json` (sha256 `2c6aabda5d358ce5060cd0f6409235f93a0be10c289b6d143ecad229bf3c3f1f`,
  3,739 bytes): unmodified copy of `crates/port-p01-scryfall/fixtures/sets.json` (8 set
  code/name/release/card-count records) for set names in printing detail.
- `fixtures/examples.json` (sha256 `0383a820c25982d89d42906d6d22570fbf5644adae9a4e89b32be65614bf9d48`,
  1,821 bytes): authored shortcode examples (public plugin readme/test examples and fixture
  card names) used by the UI/CLI/gate; contains no upstream code or data rows.
- `fixtures/expected_render.html` (sha256 `805f3f8eaeba9963133bbaf6013f1a373df647ad9596c3305232a931cf8ad345`,
  827 bytes): authored expected HTML for the `deck_title_escape` example, byte-compared
  in unit tests and the gate smoke walk.
- `migrations/0001_init.sql` (sha256 `52ad4554e8e02926431207f6bf41eaa1200def63bc9b6fdfb6fe726518288094`):
  authored SQLite schema for cards, sets, settings, imports and meta.
- `assets/index.html` (sha256 `aeb505131cd6ae9c7bb37317e0a488b23e9324aec37f41c93f96e4c83fdec505`),
  `assets/app.js` (`a45327eac8a0f1bbbe154ae8794ae1356b95d559ccc9b48521e25f4bae8a73b1`),
  `assets/tooltip.js` (`7b242639ac266062a586ee859653f9bad02dda0681c58cee556e5de1b0198c98`),
  `assets/wp_deckbox_mtg.css` (`c8346a4b86a2acc46ddbf0403c1b732b37dca579fcec953ee7512f328e6def56`),
  `assets/app.css` (`3c942b2f24afaa48ff880263eb28757a19a544fe5bee4973910e67b7cfac83a1`),
  `assets/README.txt` (`bb715cbca8c4950c54d8dca4ec9cb687d3b357994e1cdc956ed6f821b002de5a`):
  authored for this port and embedded via `rust-embed`; no CDN/runtime asset tree.

Every embedded fixture seed and user import is SHA-256 hashed and appended to
`<data-dir>/provenance.jsonl`; reopen does not duplicate provenance. User card JSON/JSONL
can be imported with `--import`, `import`, or `POST /api/import`; malformed payloads are
rejected with `bad_request` and no partial rows.

## Blocked rows

- **P38-08** exact HTTPS card lookup/image source parity: blocked on licensed/authorized
  snapshot or permission for the closed deckbox.org HTTPS `tooltip.js` / card lookup /
  card image endpoints and a licensed non-fixture card-image snapshot. No network calls,
  no image URLs invented; local fixture metadata only.
- **P38-12** exact WordPress plugin runtime parity: blocked on the WordPress 2.8.6+ PHP
  core runtime (`add_shortcode`, `do_shortcode`, `wp_enqueue_script`, `wp_nonce_field`,
  `add_options_page`), bbPress runtime and TinyMCE editor environment. Standalone
  shortcode/deck/API/UI behavior is proven against committed fixtures instead.

## Licence

GPL-3.0-only (same as the mtg-ports workspace). Upstream `wordpress_mtg_tooltips` is
MIT-licensed by Sebastian Zaha; its notice is retained here for attribution only and no
upstream code is included.
