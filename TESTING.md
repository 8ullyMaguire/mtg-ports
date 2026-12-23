# How to test every MTG port (plain-English manual)

This file is for **you** — the human tester. It lists, for every one of the 46 ports, what the port is, how to open it, what to compare it with, and every behaviour you should try. You do **not** need to know Rust, HTTP or how the automated tests work.

**Snapshot:** 845 parity rows — 707 to test by hand (pass), 5 genuinely blocked, 133 out of scope.

> **Important about the download:** the public `v0.1.0` release is older than the look-and-feel/functional fixes from 2026-12-23. To test what is in the repository now, use the freshly built binaries on this machine (`target/release/`) or rebuild from source. See ‘1. Get the programs’ below.

---

## 0. The 10-minute version

1. Install the 46 binaries (section 1).
2. Pick a port from the table in section 4 and run the one command in its chapter.
3. Open the address it prints (usually `http://127.0.0.1:181XX/`) in Firefox or Chrome.
4. Open the original beside it (each chapter tells you the URL, or says there is no public original and what to use instead).
5. Do the same 2–3 main tasks in both. Then check each box in the chapter checklist.
6. Write PASS or FAIL in the sign-off line, or fill the worksheet at the end of this file.
7. If something fails: take a screenshot, write the row ID (for example `P12a-03`) and what you saw. That is all that is needed to file a report.

---

## 1. Get the programs

### On this machine (easiest — current code)

The current binaries are already built in the repository. Open a terminal and run:

```sh
cd /home/alvaro/code-local/rust/mtg-ports
mkdir -p ~/.local/bin
for b in target/release/port-p*; do
  [ -f "$b" ] && [ -x "$b" ] && install -m 755 "$b" ~/.local/bin/
done
port-p01-scryfall --version
```

If `port-p01-scryfall --version` prints a version, you are ready. If the command is not found, close and reopen the terminal (or run `export PATH="$HOME/.local/bin:$PATH"`).

### Rebuild from source (if `target/release` is missing)

```sh
cd /home/alvaro/code-local/rust/mtg-ports
CARGO_TARGET_DIR="$PWD/target" cargo build --release --workspace --bins --locked
```
This takes several minutes; then repeat the install loop above.

### The public release (for other computers, but currently older)

Download from https://github.com/8ullyMaguire/mtg-ports/releases/tag/v0.1.0: `mtg-ports-linux-x86_64-binaries.tar.gz`, `ARCHIVE-SHA256SUMS`, `SHA256SUMS` and `install-port.sh` into one folder, then in a terminal in that folder:

```sh
sha256sum -c ARCHIVE-SHA256SUMS
mkdir -p bin
tar xzf mtg-ports-linux-x86_64-binaries.tar.gz -C bin
for b in bin/port-p*; do
  bash install-port.sh "$(basename "$b")" --source bin --checksums SHA256SUMS --prefix "$HOME/.local/bin"
done
```

Remember: this published archive predates today's parity work, so some look/feel fixes will be missing there. Prefer the local build for testing the current claims.

### Starting and stopping any port

Every port has the same shape. Example for P01:

```sh
mkdir -p ~/mtg-test/p01
port-p01-scryfall --headless --data-dir ~/mtg-test/p01 serve --addr 127.0.0.1:18101
```

- Leave that terminal open while you test. Open `http://127.0.0.1:18101/` in your browser.
- Stop it with `Ctrl+C` in the terminal. Starting it again keeps your data in `~/mtg-test/p01`.
- To start fresh, stop it, delete `~/mtg-test/p01`, and start it again.
- If the address is already in use, change the last number of `--addr` (for example `:19101`).
- Each port chapter below gives the exact command with the right binary and default port.
- Nothing here contacts the internet or needs an account. Data comes from fixtures inside the binary or files you import yourself.

### If you want to see the automated proof

You do not need to run these, but every port has an automated gate and a mutation battery. The close-out notes are in `docs/parity-swarm/reports/` and `docs/parity-swarm/LEDGER.md`. A gate can be run from the repo with `bash scripts/gate-port-p01-scryfall.sh` (it rebuilds Rust code, so it is slow). Our manual pass is about judging the experience, not re-running CI.

---

## 2. How to check parity (the method)

**Parity means:** the port lets you do the same things, gives you the same kind of result, and looks/feels close enough that someone who knows the original feels at home. It does **not** mean pixel-identical, and it does not mean the same live data.

### Before you judge a port, know these differences (they are expected)

- **Small fixture data:** the port ships a small offline sample of cards/decks/sets. The original has live or huge data. Compare *behaviour* (search works, filters apply, pages render, errors make sense), not whether every live card or deck is present.
- **No copied art, fonts or logos:** the port was built clean-room. Colours, layout and structure should be similar; artwork and exact typefaces will differ.
- **No live network:** the original may show live prices/news/community data; the port shows its embedded fixtures or your imported files. The port should never need the internet at runtime.
- **Different packaging for desktop/CLI originals:** many originals are desktop apps or command-line tools. The port is usually a single binary with a web page. Compare the workflow and the result, not the window frame.
- **Out-of-scope rows** are things we deliberately did not copy (for example scraping a live site, using a licensed dataset, hardware). Do not test those; they are listed per port.

### The four checks

1. **Look** — open both side by side at normal desktop size (about 1280×900). Are the same major regions there (header/nav, main area, side panels, footer)? Do the main colours and typography style feel similar (not exact)? Are buttons and labels readable and in sensible places?
2. **Feel / behave** — do the same action in both: hover a card, open a menu, submit a form, pick a filter, click a button, use Tab/Enter on the keyboard. Controls should react, focus should be visible, loading/empty/error states should make sense. Nothing should be stuck, dead, or unclickable.
3. **Workflows** — do 2–3 complete jobs from start to finish using the chapter checklist. Example: search for a card → open its page; or import a file → see the result → export it. The result should mean the same thing in both.
4. **Narrow screen (mobile)** — make the browser window about 390 px wide (or use the browser's mobile device view). The page should stack vertically, nothing should run off the right edge, and buttons/links should still be clickable. Every port was checked at 390 px; a sideways scrollbar or clipped text is a bug.

### Checklist symbols

- `[ ]` = you have not tested this row yet; tick it when you have.
- `[Web UI]` = do it in the port's browser page.
- `[App]` = a behaviour/rule; test it through the page or CLI feature that uses it.
- `[API]` = route/response check. You can open GET routes in the browser; POST/PUT routes need a tool like curl or the page's own form. If you are not comfortable with that, skip — the automated gate covers these.
- `[CLI]` = terminal command check; run `port-pXX-... --help` to see the commands. Skip if you only want to test the web page.
- `[Data]` = storage/persistence/export detail; tested automatically and by reload/restart.

### What counts as PASS / FAIL / BLOCKED

- **PASS** — every pass row you tested behaves as written, the main workflow completes, and desktop + narrow screen look recognisably like the original.
- **FAIL** — a row is missing or does the wrong thing; a button does nothing; the page overflows sideways; text is unreadable; a workflow cannot finish. Write the row ID, what you did, what you expected, what happened, and a screenshot.
- **BLOCKED** — you could not test because the original is offline/private, needs licensed data, needs hardware, or needs a desktop app you cannot run. This is not a port failure; write why.
- **OUT OF SCOPE** — the row is marked out-of-scope in the port's list; no action.

### A quick side-by-side routine for every port

1. Start the port; open the URL.
2. Open the original (or reference screenshot) in a second window.
3. Take a desktop screenshot of each (`PXX-orig-desktop.png`, `PXX-port-desktop.png`).
4. Do the first three checklist rows in both.
5. Resize both to ~390 px wide; check the same pages.
6. Tick rows, write the verdict, save your screenshots in a folder.

---

## 3. Port index

| Port | What it is | Program | Open in browser | Rows (test / blocked / out) |
|---|---|---|---|---|
| [P01](#p01-scryfall) | Scryfall — Card search and card-data API (the API many deck tools use). | `port-p01-scryfall` | http://127.0.0.1:18101/ | 20 / 0 / 6 |
| [P02](#p02-archidekt) | Archidekt — Deck builder with folders, categories, stats and playtesting. | `port-p02-archidekt` | http://127.0.0.1:18102/ | 22 / 0 / 1 |
| [P03](#p03-cubecobra) | CubeCobra — Cube building and cube-drafting community site. | `port-p03-cubecobra` | http://127.0.0.1:18103/ | 21 / 0 / 7 |
| [P04](#p04-draftmancer) | Draftmancer — Browser draft simulator (create a room, draft packs with bots or frie… | `port-p04-draftmancer` | http://127.0.0.1:18104/ | 33 / 0 / 0 |
| [P05](#p05-edhrec) | EDHREC — Commander deck recommendations (commander pages, synergies, themes). | `port-p05-edhrec` | http://127.0.0.1:18105/ | 18 / 0 / 0 |
| [P06](#p06-cockatrice-servatrice) | Cockatrice + Servatrice — Desktop Magic table client plus the server that hosts rooms, chat and… | `port-p06-cockatrice` | http://127.0.0.1:18106/ | 27 / 0 / 12 |
| [P07](#p07-forge) | Forge — Single-player Magic game engine and deck editor (desktop Java app). | `port-p07-forge` | http://127.0.0.1:18107/ | 16 / 0 / 5 |
| [P08](#p08-phase) | phase — Browser Magic rules engine, deck builder and draft client. | `port-p08-phase` | http://127.0.0.1:18008/ | 10 / 0 / 9 |
| [P09](#p09-penny-dreadful-tools) | Penny Dreadful Tools — Penny Dreadful league site: tournaments, decks, metagame and standing… | `port-p09-penny-dreadful` | http://127.0.0.1:18109/ | 20 / 0 / 0 |
| [P10](#p10-gatherling) | Gatherling — Tournament and league management site (events, players, decks, rating… | `port-p10-gatherling` | http://127.0.0.1:18110/ | 24 / 0 / 1 |
| [P11](#p11-legality-checker) | legality_checker — Deck legality checker and card search. | `port-p11-legality-checker` | http://127.0.0.1:18111/ | 17 / 0 / 1 |
| [P12](#p12-heirloom) | Heirloom — Budget-price card legality (Heirloom v1/v2 price caps, legal lists, p… | `port-p12-heirloom` | http://127.0.0.1:18112/ | 24 / 0 / 2 |
| [P13](#p13-best-mtg-deck) | Best-MTG-Deck — Deck finder: search decks by format/card/budget, see card prices and… | `port-p13-best-mtg-deck` | http://127.0.0.1:18113/ | 10 / 0 / 4 |
| [P14](#p14-deck-migration-tool) | Deck Migration Tool — Converts preconstructed decks to .dck (Forge/Cockatrice) and JSON exp… | `port-p14-deck-migration-tool` | http://127.0.0.1:18114/ | 10 / 0 / 3 |
| [P15](#p15-goldfishscrape) | GoldfishScrape — Metagame and price pages from MTGGoldfish. | `port-p15-goldfishscrape` | http://127.0.0.1:18115/ | 7 / 0 / 3 |
| [P16](#p16-validator-badaro) | validator-badaro — Deck validator and card list checker (light, simple page). | `port-p16-validator-badaro` | http://127.0.0.1:18116/ | 9 / 0 / 1 |
| [P17](#p17-mtg-mcp-server) | mtg-mcp-server — MCP server for AI assistants: tools, prompts and resources for Magic… | `port-p17-mtg-mcp-server` | http://127.0.0.1:18117/ | 17 / 0 / 9 |
| [P18](#p18-deckscraper) | deckscraper — Command-line tool that scrapes deck lists and writes JSON/CSV files. | `port-p18-deckscraper` | http://127.0.0.1:18118/ | 17 / 0 / 2 |
| [P19](#p19-mtg-desktop-companion) | MTG Desktop Companion — Collection and deck manager with a bundled web UI. | `port-p19-mtgdesktopcompanion` | http://127.0.0.1:18119/ | 16 / 0 / 1 |
| [P20](#p20-mtgap-mtg-arena-tool) | mtgap (MTG Arena Tool) — MTG Arena collection, deck, match history and draft tracker. | `port-p20-mtgap` | http://127.0.0.1:18120/ | 8 / 0 / 9 |
| [P21](#p21-mtgtools) | mtgtools — Magic analysis library/tools for prices, decks and images. | `port-p21-mtgtools` | http://127.0.0.1:18121/ | 6 / 1 / 7 |
| [P22](#p22-mtg-ssm) | mtg-ssm — Collection spreadsheet manager: creates/updates Excel collection shee… | `port-p22-mtg-ssm` | http://127.0.0.1:18022/ | 12 / 0 / 0 |
| [P23](#p23-macaco) | macaco — Desktop Magic collection/deck browser with an update checker. | `port-p23-macaco` | http://127.0.0.1:18123/ | 11 / 0 / 1 |
| [P24](#p24-mtgas-mtgnode-senseis-top-suite) | mtgas / mtgnode / senseis-top suite — Unified analysis suite: life totals, deck analytics and a web lobby (… | `port-p24-mtg-analysis-suite` | http://127.0.0.1:18124/ | 32 / 0 / 4 |
| [P25](#p25-mtg-ryansaxe) | mtg-ryansaxe — Draft and deck-building experiments/tools (documented CLI/library). | `port-p25-mtg-ryansaxe` | http://127.0.0.1:18125/ | 10 / 0 / 2 |
| [P26](#p26-landlord-mtgoncurve) | landlord / mtgoncurve — Mana-base and land calculator for a decklist. | `port-p26-landlord` | http://127.0.0.1:18126/ | 17 / 0 / 3 |
| [P27](#p27-manabase) | Manabase — Interactive CLI that recommends land counts and mana bases. | `port-p27-manabase` | http://127.0.0.1:18127/ | 15 / 0 / 1 |
| [P28](#p28-mtg-recommender) | MTG Recommender — Card/deck recommender experiments (clustering, similarity). | `port-p28-mtgrecommender` | http://127.0.0.1:18128/ | 10 / 0 / 0 |
| [P29](#p29-magic-search-engine) | magic-search-engine — MTG card search site with query syntax and deck export. | `port-p29-magic-search-engine` | http://127.0.0.1:18129/ | 15 / 0 / 2 |
| [P30](#p30-mtg-hunter) | MTG Hunter — Card search with filters and facets. | `port-p30-mtg-hunter` | http://127.0.0.1:18330/ | 9 / 0 / 2 |
| [P31](#p31-magictcgpriceapi) | MagicTCGPriceAPI — Simple JSON price API for Magic cards. | `port-p31-magictcgpriceapi` | http://127.0.0.1:18131/ | 12 / 0 / 1 |
| [P32](#p32-mtg-mazz3rr) | mtg-mazz3rr — Decklist parser/importer/exporter (Forge/XMage formats). | `port-p32-mtg-mazz3rr` | http://127.0.0.1:18132/ | 8 / 0 / 2 |
| [P33](#p33-whatsinstandard) | whatsinstandard — Standard format rotation tracker (which sets are legal when). | `port-p33-whatsinstandard` | http://127.0.0.1:18133/ | 9 / 0 / 1 |
| [P34](#p34-magic-preconstructed-decks) | magic-preconstructed-decks — Browser for preconstructed decklists by set. | `port-p34-magic-preconstructed-decks` | http://127.0.0.1:18134/ | 8 / 0 / 2 |
| [P35](#p35-mtg-printable-labels) | MTG Printable Labels — Printable label sheets for set symbols (PDF). | `port-p35-mtg-printable-labels` | http://127.0.0.1:18135/ | 9 / 0 / 2 |
| [P36](#p36-cardconjurer) | CardConjurer — Custom Magic card image creator with frames, text and art. | `port-p36-cardconjurer` | http://127.0.0.1:18136/ | 14 / 0 / 1 |
| [P37](#p37-mana-suite) | mana suite — Mana symbol icons, fonts and CSS helpers. | `port-p37-mana-suite` | http://127.0.0.1:18137/ | 18 / 0 / 7 |
| [P38](#p38-wordpress-mtg-tooltips) | WordPress MTG tooltips — Hover tooltips for Magic card names on WordPress/Deckbox-style pages. | `port-p38-wordpress-mtg-tooltips` | http://127.0.0.1:18138/ | 14 / 0 / 2 |
| [P39](#p39-decker) | Decker — Decklist to tabletop/TTS exporter (image sheet + JSON). | `port-p39-decker` | http://127.0.0.1:18139/ | 8 / 2 / 1 |
| [P40](#p40-mtg-card-detector) | MTG card detector — Detects Magic cards in a photo (OpenCV CLI). | `port-p40-mtg-card-detector` | http://127.0.0.1:18140/ | 9 / 0 / 1 |
| [P41](#p41-mtg-card-reader) | MTG Card Reader — Reads card names from images (CLI + web). | `port-p41-mtg-card-reader` | http://127.0.0.1:18141/ | 14 / 0 / 3 |
| [P42](#p42-mtg-card-analyzer) | MTG Card Analyzer — Analyzes card scans and reports names, sets and card details. | `port-p42-mtg-card-analyzer` | http://127.0.0.1:18142/ | 20 / 0 / 5 |
| [P43](#p43-mtg-scanner) | MTG Scanner — Camera/conveyor card sorter (hardware project) with OCR/queue feature… | `port-p43-mtg-scanner` | http://127.0.0.1:18143/ | 23 / 0 / 2 |
| [P44](#p44-mage-xmage) | Mage/XMage — Reference-oracle harness for XMage rules/cards (desktop Java game ori… | `port-p44-mage-xmage` | http://127.0.0.1:18144/ | 2 / 0 / 4 |
| [P45](#p45-ironsmith) | Ironsmith — Browser Magic tabletop/engine: hands, phases, stack, life totals. | `port-p45-ironsmith` | http://127.0.0.1:18145/ | 34 / 2 / 1 |
| [P46](#p46-mtg-to-xmage) | MTG-To-XMage — Converts decklists to XMage .dck files. | `port-p46-mtg-to-xmage` | http://127.0.0.1:18146/ | 22 / 0 / 0 |

*(Click a port in a Markdown viewer; in a plain terminal just search for its heading.*)

---

## 4. Port-by-port checklists

### P01 Scryfall

**What it is:** Card search and card-data API (the API many deck tools use).

**Program:** `port-p01-scryfall`

**Compare with:** Live: https://scryfall.com/ — open it in a browser tab next to the port. The local port has a small fixture card set, so compare search behaviour, filters, card pages and labels, not whether a specific live card exists.

**Start it:**

```sh
mkdir -p ~/mtg-test/p01
port-p01-scryfall --headless --data-dir ~/mtg-test/p01 serve --addr 127.0.0.1:18101
```

Open **http://127.0.0.1:18101/** . The terminal stays open while you test.

**Matrix:** 26 rows — 20 to test (pass), 0 blocked, 6 out of scope.

**5-minute smoke test (do these first):**

- **P01-26** — Home page exposes working clean-room Advanced Search, Syntax Guide, All Sets and Random Card tools plus grouped local footer links
- **P01-01** — Operators, OR/AND, parentheses, negation, quoted phrases, colour/type/legal/price/date filters
- **P01-24** — embedded HTML search page
**Reference screenshots:** see `docs/visual-pass/audit-2026-12-23/` and `docs/visual-pass/audit-2026-12-22/`.

**Detailed work report:** `docs/parity-swarm/reports/P01.md`.

**Complete checklist — tick every row you test (20 pass rows):**

- [ ] **P01-01** `[Web UI]` **search grammar** — Operators, OR/AND, parentheses, negation, quoted phrases, colour/type/legal/price/date filters
- [ ] **P01-02** `[API]` **GET /cards/search** — query q, unique cards|art|prints, order, dir, page; list object with total_cards/has_more/data
- [ ] **P01-03** `[API]` **GET /cards/random and /cards/named** — random card; named exact/fuzzy, 404 error object
- [ ] **P01-04** `[API]` **GET /cards/{id} and /cards/{oracle_id}** — lookup by card UUID or oracle id, 404 not_found
- [ ] **P01-05** `[API]` **GET /cards/{id}/rulings and /legalities** — rulings list envelope; legalities object with format statuses
- [ ] **P01-06** `[API]` **GET /sets and /sets/{code}** — set list envelope and code/id lookup with 404
- [ ] **P01-07** `[API]` **GET /symbology and /catalog/{name}** — card symbol list and catalog objects
- [ ] **P01-08** `[API]` **GET /bulk-data** — bulk-data metadata list; no live download/scrape
- [ ] **P01-09** `[API]` **GET /cards/autocomplete** — catalog of matching names
- [ ] **P01-10** `[API]` **POST /cards/collection** — batch identifiers lookup with not_found list
- [ ] **P01-11** `[API]` **POST /cards/manifest and GET /cards/migrations** — manifest card identity list and migration list envelope
- [ ] **P01-13** `[API]` **GET /prices and card price history** — per-card price fields and local price listing
- [ ] **P01-16** `[CLI]` **multilingual/variation flags** — lang, finishes, variation and related card fields preserved
- [ ] **P01-17** `[Data]` **exact JSON object schema/field parity** — upstream-shaped card/list/error objects with object/status/code fields
- [ ] **P01-19** `[Web UI]` **UUID/oracle-id stability fixture gate** — fixture UUID/oracle-id lookups remain stable
- [ ] **P01-21** `[App]` **image URI variants** — art_crop/back face/dragon shield image URI fields
- [ ] **P01-23** `[Web UI]` **local query refusal messages** — bad_query 400 errors for empty/malformed queries
- [ ] **P01-24** `[Web UI]` **browser search UI** — embedded HTML search page
- [ ] **P01-25** `[App]` **drop-in comparison fixture gate** — fixture outputs compared and hashed in gate
- [ ] **P01-26** `[Web UI]` **browser home tools** — Home page exposes working clean-room Advanced Search, Syntax Guide, All Sets and Random Card tools plus grouped local footer links

**Out of scope — no action (6):**

- **P01-12** **GET /cards/{id}/rulings pagination/variant parity** — upstream paging/variant behavior when rulings exist _(no permitted rulings snapshot with pagination fixtures supplied; embedded fixture has zero rulings)_
- **P01-14** **GET /bulk-data compressed download/stream parity** — upstream bulk archive download/stream _(no bulk archive snapshot supplied and policy forbids live scraping; download_uri is null by design)_
- **P01-15** **tags/tagger API** — upstream tagger data API _(no permitted tagger snapshot supplied; clean-room implementation cannot invent tags)_
- **P01-18** **rate-limit/error-code/header parity** — upstream rate-limit headers and HTTP error semantics _(exact upstream rate-limit/header contract not supplied as fixture; local port exposes local limits and Scryfall-shaped errors)_
- **P01-20** **exact set icon/keyrune asset parity** — upstream keyrune SVG assets _(no licensed keyrune asset snapshot supplied; icon_svg_uri remains null)_
- **P01-22** **image proxy and cache** — local image proxy/cache _(no user-supplied card image snapshot supplied; image URLs are preserved but never fetched)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P02 Archidekt

**What it is:** Deck builder with folders, categories, stats and playtesting.

**Program:** `port-p02-archidekt`

**Compare with:** Live: https://archidekt.com/ — open the home page and a public deck (for example https://archidekt.com/decks/29560738/xtra_pain). You do not need to log in; the local port uses its own fixture account/data.

**Start it:**

```sh
mkdir -p ~/mtg-test/p02
port-p02-archidekt --headless --data-dir ~/mtg-test/p02 serve --addr 127.0.0.1:18102
```

Open **http://127.0.0.1:18102/** . The terminal stays open while you test.

**Matrix:** 23 rows — 22 to test (pass), 0 blocked, 1 out of scope.

**5-minute smoke test (do these first):**

- **P02-23** — Clean-room local /api/* namespace for decks/boards/categories/collections/share/playtest/import-export with Archidekt-shaped error objects; no upstream route payloads copied
- **P02-05** — Deck view with collection returns per-card owned/owned_qty and deck ownership summary; embedded UI renders owned/missing badges
- **P02-13** — Text parser (N Name, Nx Name, Name N, set suffix, board headers) + clean-room archidekt-port-deck-v1 JSON export/import roundtrip + CLI export/import
**Reference screenshots:** see `docs/visual-pass/audit-2026-12-23/` and `docs/visual-pass/audit-2026-12-22/`.

**Detailed work report:** `docs/parity-swarm/reports/agent-2.md`.

**Complete checklist — tick every row you test (22 pass rows):**

- [ ] **P02-01** `[CLI]` **deck editor boards** — Multiple boards main, side, maybeboard, considering and command with add/move/remove and persistence
- [ ] **P02-02** `[App]` **categories and structured conditions** — Category rules with any/all/none operators over tag/type/name/color/text/mana_cost conditions and apply-to-deck
- [ ] **P02-03** `[App]` **card tags, notes and custom categories** — Per-card tags, note and custom category preserved through deck read/update/export
- [ ] **P02-04** `[App]` **cards owned / collection matching** — User collections store card quantities/finishes; deck cards match owned quantities case-insensitively
- [ ] **P02-05** `[Web UI]` **owned indicators in deck editor** — Deck view with collection returns per-card owned/owned_qty and deck ownership summary; embedded UI renders owned/missing badges
- [ ] **P02-06** `[App]` **per-vendor price display and deck total** — TCGPlayer/Cardmarket/MTGO/CardKingdom per-card prices from fixture fields with finish-aware foil pricing and per-vendor mainboard totals/missing counts
- [ ] **P02-07** `[App]` **mana curve, type/colour/pip distribution, average CMC, land counts** — Deck stats compute mana curve bins, type buckets, pip counts, colour identity, average CMC, land count and board counts
- [ ] **P02-08** `[Web UI]` **legality check per format with named errors** — Modern/Standard/Pioneer/Legacy/Vintage/Pauper/Commander/Brawl/Casual checks with too_few_cards, too_many_copies, singleton_violation, illegal_card, missing_commander, color_identity named errors
- [ ] **P02-09** `[App]` **goldfish / playtest simulator** — Deterministic seeded shuffle, opening hand, draw, play to battlefield, turn advance and goldfish turn log
- [ ] **P02-10** `[App]` **deck compare/diff and version history/restore** — Version snapshots on create/card/rule/deck changes; diff between versions; compare two decks; restore any version creating a new version
- [ ] **P02-11** `[Web UI]` **share links, visibility, comments, likes, fork** — Share token/public view, public/private/unlisted visibility, comments list/add, like/unlike, fork copies cards/categories/rules and notifies owner
- [ ] **P02-12** `[Data]` **accounts, sessions, profiles, public user deck lists** — Register/login/logout with hashed passwords and SQLite sessions; profile/settings; public user deck list filtered by visibility
- [ ] **P02-13** `[CLI]` **deck import/export shapes** — Text parser (N Name, Nx Name, Name N, set suffix, board headers) + clean-room archidekt-port-deck-v1 JSON export/import roundtrip + CLI export/import
- [ ] **P02-14** `[Web UI]` **folder/tag organisation and deck search** — Nested slash folders with tree/counts, deck tags and owner/folder/tag/q/card-name search
- [ ] **P02-15** `[Web UI]` **browse/discovery UI parity** — Local public-deck browse/discovery API and embedded Browse section with search (no scraping; local public decks only)
- [ ] **P02-16** `[Web UI]` **drag/drop visual deck editor parity** — Embedded deck editor with draggable card rows, board tabs main/side/maybeboard/considering/command, add/move controls and owned badges; upstream styling/assets not copied
- [ ] **P02-17** `[Web UI]` **category colour/folder tree UI parity** — Category colour persisted and returned in category summaries; nested folder tree rendered in embedded UI
- [ ] **P02-18** `[Web UI]` **playtest table visual parity** — Embedded playtest table showing library/hand/battlefield/turn and backend visual-state session endpoints
- [ ] **P02-19** `[CLI]` **comment notifications/activity feed** — Comments/likes/forks create persisted notifications and activity rows; notification list/mark-read and activity feed APIs/CLI
- [ ] **P02-20** `[App]` **account settings/notifications parity** — Profile display name/bio and notification preference settings update with session token enforcement; preferences suppress matching notifications
- [ ] **P02-21** `[Web UI]` **permission-gated URL import** — URL import requires explicit permission=true; network URLs refuse unless started with --allow-network; file:// user-supplied files import with provenance hash; unsupported schemes rejected
- [ ] **P02-23** `[API]` **route/API namespace parity (clean-room only)** — Clean-room local /api/* namespace for decks/boards/categories/collections/share/playtest/import-export with Archidekt-shaped error objects; no upstream route payloads copied

**Out of scope — no action (1):**

- **P02-22** **exact Archidekt JSON export schema** — Exact upstream Archidekt JSON export schema parity _(no permitted Archidekt JSON export schema fixture supplied and clean-room policy forbids copying site payloads; clean-room export shape archidekt-port-deck-v1 is documented in NOTICE.md and tested, but exact upstream schema is not claimed)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P03 CubeCobra

**What it is:** Cube building and cube-drafting community site.

**Program:** `port-p03-cubecobra`

**Compare with:** Live: https://cubecobra.com/ — home, search and a public cube/list. The port contains a small fixture cube, not the live cube catalogue.

**Start it:**

```sh
mkdir -p ~/mtg-test/p03
port-p03-cubecobra --headless --data-dir ~/mtg-test/p03 serve --addr 127.0.0.1:18103
```

Open **http://127.0.0.1:18103/** . The terminal stays open while you test.

**Matrix:** 28 rows — 21 to test (pass), 0 blocked, 7 out of scope.

**5-minute smoke test (do these first):**

- **P03-06** — Exact 21-column CSV_HEADER, CRLF rows, RFC4180 quoting, formula-injection neutralization, round-trip import
- **P03-14** — Create/join/start rooms, seeded packs, pick validation, pack rotation after full round, persisted state and draft_pick broadcast
- **P03-16** — Private owner-only, unlisted direct-link, public browse/list visibility with actor override
**Reference screenshots:** see `docs/visual-pass/audit-2026-12-23/` and `docs/visual-pass/audit-2026-12-22/`.

**Detailed work report:** `docs/parity-swarm/reports/agent-10.md`.

**Complete checklist — tick every row you test (21 pass rows):**

- [ ] **P03-01** `[App]` **cube records and ownership** — Create/list/show/delete cube records with owner, slug, description, tags, default status; owner-only edits/deletes
- [ ] **P03-02** `[App]` **cube cards with real oracle ids or custom rows** — Add catalogue cards resolved against the embedded real-card fixture (card_id/oracle_id) or custom rows with null ids
- [ ] **P03-03** `[App]` **mainboard/maybeboard/considering boards** — Three boards with counts, per-board listing, board move edits and validation
- [ ] **P03-04** `[App]` **tags, categories, notes on cards** — Card tags, slash-separated category paths, notes, category folder tree/counts and ordering
- [ ] **P03-05** `[Data]` **custom cards and tokens** — Custom card schema subset (type_line, cmc, colors, rarity, artist, image, notes, tags, voucher/voucher_cards) and token flags/token_of
- [ ] **P03-06** `[Web UI]` **21-column CSV import/export** — Exact 21-column CSV_HEADER, CRLF rows, RFC4180 quoting, formula-injection neutralization, round-trip import
- [ ] **P03-07** `[App]` **plaintext and adapter import** — Plaintext quantities/comments/set-collector suffix with missing-name reporting; JSON adapter cards with explicit custom rows; forge/xmage/mtgo/versions/txt export
- [ ] **P03-08** `[App]` **cube analytics** — Curve buckets, type counts, colour/colour-category counts, rarity, board counts, creatures/lands/custom/tokens and legality summary
- [ ] **P03-09** `[Web UI]` **legality view against catalogue facts** — Per-card legalities from embedded real card snapshot and supported-format summary; custom rows reported unknown
- [ ] **P03-10** `[App]` **version history, snapshot, compare and changelog** — Initial + per-change version snapshots, changelog list/get/text, restore version, compare cubes, diff versions
- [ ] **P03-11** `[Data]` **seeded sample packs and daily P1P1** — Deterministic seeded pack generation (normal/balanced), daily date-keyed pack persistence, per-user P1P1 votes
- [ ] **P03-12** `[App]` **pick record import and pick stats** — JSON/CSV pick record import with provenance and per-card/user/pack/draft pick stats
- [ ] **P03-13** `[App]` **bot draft over cube main board** — Seeded multi-bot, multi-round draft over mainboard with rarity/colour heuristic, per-bot pools and draft log
- [ ] **P03-14** `[App]` **multiplayer cube draft rooms with live pick state** — Create/join/start rooms, seeded packs, pick validation, pack rotation after full round, persisted state and draft_pick broadcast
- [ ] **P03-15** `[App]` **public cube browse, slug publish, likes and follows** — Browse public cubes with owner/tag/query filters, slug publish/unpublish, idempotent likes and follows, following list
- [ ] **P03-16** `[Web UI]` **visibility (private/unlisted/public)** — Private owner-only, unlisted direct-link, public browse/list visibility with actor override
- [ ] **P03-17** `[App]` **cube compare and diff** — Compare two cubes (only_a/only_b/both) and diff two snapshots with added/removed/changed card fields
- [ ] **P03-20** `[Web UI]` **tags directory/tag pages** — Tag directory with cube/card counts over public+unlisted cubes and tag page listing cubes and tagged cards
- [ ] **P03-21** `[App]` **community blog/forum/profile parity** — Local profiles (display name/bio/owned cubes), blog posts with comments, forum threads with replies
- [ ] **P03-25** `[App]` **draft log JSON parity** — Bot draft result includes log JSON version 2.1 with users, picks, carddata, cube_id and seed
- [ ] **P03-28** `[Web UI]` **changelog text format parity** — Changelog text uses upstream-observed Mainboard:/Maybeboard:/Considering: with Added/Removed/Swapped/Edited sections

**Out of scope — no action (7):**

- **P03-18** **cube search grammar/filter syntax parity** — Local clean-room filter grammar: tag/category/board/color/cmc<=/rarity/type/set/status/finish/legal/is/notes, quoted terms, -, and/or, parentheses; upstream CubeCobra query syntax not ported field-for-field _(Deliberate scope: upstream client query grammar/vectors not supplied or ported; local grammar is tested in p03_analytics_legality_and_filter_grammar and used by /api/cubes and /api/cubes/{id}/cards)_
- **P03-19** **cube category folder-tree/drag UI parity** — Category tree API with slash paths, counts and persisted ordering; browser drag-and-drop interaction not portable to the embedded single-page UI _(Deliberate scope: drag-and-drop DOM interaction is outside a single-binary clean-room port; tree/ordering covered by p03_boards_tags_categories_custom_cards_and_tokens)_
- **P03-22** **card rating/ML bot data parity** — CubeCobra Elo/card-rating and ML draft-bot data not present; port bot uses documented rarity + colour heuristic only _(No permitted CubeCobra card-rating/ML bot dataset snapshot supplied; clean-room policy forbids scraping or inventing ratings. Bot heuristic covered by p03_bot_draft_and_draft_log)_
- **P03-23** **custom card exact schema parity** — Clean-room custom_data subset (custom_name, type_line, cmc, colors, rarity, mana_cost, oracle_text, stats, artist, notes, tags, voucher/voucher_cards, token flags); full upstream CardDetails schema not ported _(Deliberate scope: upstream full CardDetails (prices, EDHREC, set/print fields) not ported; subset schema is tested in p03_boards_tags_categories_custom_cards_and_tokens)_
- **P03-24** **export field-for-field parity beyond 21-column CSV** — 21-column CSV plus clean-room forge/xmage/mtgo/versions/txt/json adapters and --export whole-DB JSON; other upstream export formats (deck exports, CubeCobra JSON export) not ported field-for-field _(Deliberate scope: only the measured 21-column CSV and documented plaintext adapters are parity targets; covered by p03_csv_export_import_roundtrip_and_plaintext_adapters and p03_whole_database_export_import_roundtrip)_
- **P03-26** **daily pack algorithm parity beyond documented seed** — Deterministic SHA-256 seeded pack/daily-P1P1 algorithm documented and tested; upstream seedrandom/balanced-pack algorithm not reproduced field-for-field _(Deliberate scope: upstream JS seedrandom sequence not ported; documented deterministic seed is tested in p03_sample_pack_daily_p1p1)_
- **P03-27** **cube playtest UI parity** — Interactive playtest drag UI not portable; playtest data APIs (sample pack, daily P1P1, bot draft, live draft rooms) implemented and tested _(Deliberate scope: browser drag-and-drop playtest DOM outside single-binary port; underlying APIs covered by p03_sample_pack_daily_p1p1, p03_bot_draft_and_draft_log and p03_draft_room_live_picks)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P04 Draftmancer

**What it is:** Browser draft simulator (create a room, draft packs with bots or friends).

**Program:** `port-p04-draftmancer`

**Compare with:** Live: https://draftmancer.com/ — start a room and try a draft. The local port uses fixture cards and offline bots.

**Start it:**

```sh
mkdir -p ~/mtg-test/p04
port-p04-draftmancer --headless --data-dir ~/mtg-test/p04 serve --addr 127.0.0.1:18104
```

Open **http://127.0.0.1:18104/** . The terminal stays open while you test.

**Matrix:** 33 rows — 33 to test (pass), 0 blocked, 0 out of scope.

**5-minute smoke test (do these first):**

- **32** — Custom lists are validated and stored atomically from JSON/text, read-only summary exposes name/sheet names/hasCustomCards without layouts editor payload; edits after draft start…
- **11** — Ready states Unknown/Ready/NotReady/DontCare validated; ready-check owner-only returns per-user states and all_ready; lobby_users presence list
- **24** — Set decklist validates card ids and lands; MTGA text groups cards with set fix DOM->DAR, basics by color, sideboard and sideboard basics; MTGO .dek XML with baked-in basic CatIDs…
**Reference screenshots:** see `docs/visual-pass/audit-2026-12-23/` and `docs/visual-pass/audit-2026-12-22/`.

**Detailed work report:** `docs/parity-swarm/reports/agent-12.md`.

**Complete checklist — tick every row you test (33 pass rows):**

- [ ] **1** `[API]` **HTTP /api/rooms; CLI room-create/join/leave** — Create a room with owner/options, join/leave players and spectators, preserve seat order, named room_exists and session_full errors
- [ ] **2** `[API]` **HTTP POST /api/rooms/{room}/options; CLI set-bots** — Owner changes bot count adding/removing bot-N seats before drafting; mid-draft mutation refused already_drafting
- [ ] **3** `[API]` **HTTP POST /api/rooms/{room}/owner; CLI set-owner** — Only owner may transfer ownership; owner-not-player rooms move the old owner into player seats; session_owner events emitted
- [ ] **4** `[API]` **HTTP POST /api/rooms/{room}/kick; CLI kick/replace-disconnected** — Owner kicks spectators/players; before draft removes and reseats; during draft marks disconnected+replaced and runs bot picks; owner cannot be kicked; manual replace refused for connected/already-replaced
- [ ] **5** `[API]` **HTTP POST /api/rooms/{room}/takeover; CLI takeover** — Takeover requires at least 5 players; non-owner actor; votes string false gives named takeover_refused; repeat request gives takeover_cooldown
- [ ] **6** `[API]` **HTTP POST /api/rooms/{room}/randomize and /seating; CLI randomize-seating/set-seating** — Seeded deterministic shuffle of canonical human ids; explicit seating validates every human exactly once; invalid_seating refusal; non-owner forbidden
- [ ] **7** `[API]` **Rooms options maxTimer/tournamentTimer; GET /api/rooms/{room} timers** — Tournament timer ladder 0,5,5,5,5,10,10,15,20,20,25,25,30,35,40; pick timer floor formula over remaining pack; pick + burn updates pool and pick record
- [ ] **8** `[CLI]` **room options reviewTimer; GET timers.reviewTimer; CLI set-timers** — reviewTimer configurable >=0, negative refused invalid_option, exposed in room timers; no separate review-phase UI parity
- [ ] **9** `[API]` **GET /api/rooms/{room}/state?viewer=; GET /api/rooms/{room}/log; fixtures** — hidePicks redacts other pools/picks in live state while own view remains; personalLogs owner recipient gives owner full log, player own-only; personalLogs=false strips cards/picks/carddata/boosters
- [ ] **10** `[API]` **POST /api/rooms/{room}/join; POST options maxPlayers** — Joins above maxPlayers refused 409 session_full with full (N/N players); spectators exempt; maxPlayers>=1; drafting rooms refuse new players session_drafting
- [ ] **11** `[API]` **POST /api/rooms/{room}/ready and /ready-check; CLI ready/ready-check** — Ready states Unknown/Ready/NotReady/DontCare validated; ready-check owner-only returns per-user states and all_ready; lobby_users presence list
- [ ] **12** `[API]` **POST /api/rooms/{room}/reconnect and /log/retrieve; CLI reconnect/retrieve-logs** — Reconnect sets rejoined and returns draftLog; retrieveUpdatedDraftLogs returns log for matching timestamp, no_updated_log for unchanged/wrong timestamp, not_found for mismatched logSessionID
- [ ] **13** `[API]` **POST /api/rooms/{room}/pause and /resume; CLI pause/resume** — Owner pause sets paused; picks refused draft_paused; non-owner forbidden; resume clears paused; not_drafting/not_paused named errors
- [ ] **14** `[API]` **POST join role=spectator; GET state?viewer=; WS /ws** — Spectators see live draftState with spectator=true, redacted player packs/pools/picks and extra={redacted:true}; cannot pick; WS hello identifies spectator and broadcasts room events
- [ ] **15** `[API]` **POST /api/rooms/{room}/disconnect,/sweep,/replace-disconnected; CLI disconnect/sweep** — Disconnect during draft records grace; sweep before expiry no-op; owner manual replace marks replaced and bot picks; sweep after expiry auto-replaces; already_replaced named refusal
- [ ] **16** `[CLI]` **draft engine auto picks; GET state; CLI start/pick** — Bot and replaced seats auto-pick via local SimpleBot scoring, pass remaining pack, chain continues until packs exhausted; picks marked auto internally and stripped from logs
- [ ] **17** `[API]` **GET /api/rooms/{room}/suggest?user=; CLI suggest** — Suggestion score = card.rating + 0.35 * pickedColors[color]; local_simple_bot with externalServices=false; disableBotSuggestions and non-self refused forbidden; no network or training upload
- [ ] **18** `[API]` **GET /api/rooms/{room}/log?format=draftmancer; POST /api/logs/import; CLI log/log-import** — Log version 2.1 exported with users/picks/cards/boosters/carddata; embedded fixture-session byte-exact; v2.0 refused linked_log; malformed pick refused invalid_log; import stored and re-exported
- [ ] **19** `[API]` **GET /api/rooms/{room}/log?format=csv|cube|draftmancer; GET /stats; CLI log/stats** — CSV header and per-pick rows; cube JSON players/picks; stats complete/userCount/totalPicks/cardCounts; draftLogRecipients none/everyone with personalLogs strips or shares; invalid format named
- [ ] **20** `[API]` **POST /api/rooms/{room}/custom-card-list; CLI custom-card-list** — Parse custom JSON sheets/layouts/customCards and text card-list syntax; normalize to CRLF; unknown_card and invalid_custom_card_list named; draft uses custom sheet cards and carddata resolves Custom_0
- [ ] **21** `[API]` **POST options customBoosters; CLI set-custom-boosters** — customBoosters selects per-round set packs (dom then m21); unknown set refused invalid_custom_boosters; length mismatch vs boostersPerPlayer refused at start with named message
- [ ] **22** `[API]` **POST /api/rooms (setRestriction); POST options; CLI set-restriction** — Unknown set refused invalid_set_restriction with not marked as primary; empty refused; restricted draft packs only include allowed set cards
- [ ] **23** `[API]` **POST /api/rooms/{room}/import-cube; CLI import-cube with fixture cube-cobra.json** — Import Cube Cobra mainboard/maybeboard into default/maybeboard sheets with cubeCobraID; unknown service invalid_service; empty mainboard empty_cube; unknown card unknown_card; imported cube drafts
- [ ] **24** `[API]` **GET /api/rooms/{room}/deck?user=&format=; CLI deck-export** — Set decklist validates card ids and lands; MTGA text groups cards with set fix DOM->DAR, basics by color, sideboard and sideboard basics; MTGO .dek XML with baked-in basic CatIDs 104600/104604/104608/104612/104616; no Scryfall fetch
- [ ] **25** `[API]` **POST /start mode=...; POST pick or action; room state** — Booster passes packs and burns; Sealed picks stay in own pack; Grid turn-based single grid; Rochester shared pack turn-based; Rotisserie snake order; Solomon organizer piles then chooser picks pile; totals verified and finished set
- [ ] **26** `[API]` **POST /start mode=...; POST action pick/take/skip** — Bots receive named bots_not_supported for all seven no-bot formats; Winston take/skip piles; Winchester split 3 piles with 9-card packs; Housman hands/revealed/deck pick with range validation and finish; Minesweeper 4x4 grid mines at i%5==4, duplicate cell_revealed, minesHit count
- [ ] **27** `[API]` **POST /start mode=...; POST action bid/pick; room state/log** — Silent Auction sealed bids, funds deduction, unbid discarded, named invalid_bid/insufficient_funds; Team Sealed shared teamPool and current pack; Team Draft teamDraft flag and teamPools; Jumpstart distributes 2 packets per player (40 cards) and logs type Jumpstart
- [ ] **28** `[CLI]` **provenance.jsonl; /healthz; CLI provenance** — Port embeds 7 synthetic fixtures with sha256 and bytes, records provenance.jsonl; no external bot services, no network calls, no telemetry, no Node runtime; suggestions local only
- [ ] **29** `[API]` **WS /ws?room=&user=; HTTP fallback named 404** — Custom lightweight live-room WS: hello protocol p04-websocket-v1, ping/pong, room-filtered event broadcasts, spectator marker; unsupported WS actions return ws_action_unsupported explaining exact Draftmancer socket protocol is out of scope; unknown HTTP routes named not_found 404
- [ ] **30** `[API]` **GET /; GET /healthz; embedded port-ui assets** — Embedded self-describing HTML title Draftmancer port (P04) lists API/WS and no Node runtime; port-ui assets served with mime; unknown assets named 404; healthz reports storage sqlite, fixtures embedded, ui true, draft_log_version 2.1 and format list
- [ ] **31** `[Data]` **Draftmancer log v2.1 exported fields; SQLite persistence** — Only used log v2.1 fields emitted (version,type,sessionID,time,users,picks with packNum/pickNum/pick/booster,boosters,carddata,setRestriction,customBoosters,personalLogs,delayed,teamDraft); rooms/logs/fixtures persist across SQLite reopen without duplicate seed
- [ ] **32** `[API]` **POST custom-card-list only; read-only customCardList summary in room info** — Custom lists are validated and stored atomically from JSON/text, read-only summary exposes name/sheet names/hasCustomCards without layouts editor payload; edits after draft start refused already_drafting; malformed zero-count sheet invalid_custom_card_list
- [ ] **33** `[API]` **GET /; embedded HTML/CSS/JS client** — Two-bar dark header, player bar, welcome hero, pack grid with click-select and click/double-click pick, local bot suggestion scores, deck/sideboard panels with MTGA/MTGO/log exports, Additional Session Settings dialog backed by /options, Game Logs dialog backed by /api/logs, WS live updates and responsive 390x844 layout

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P05 EDHREC

**What it is:** Commander deck recommendations (commander pages, synergies, themes).

**Program:** `port-p05-edhrec`

**Compare with:** Live: https://edhrec.com/ — open the home page and any commander page. Local fixture data is smaller; compare layout, sections and interactions.

**Start it:**

```sh
mkdir -p ~/mtg-test/p05
port-p05-edhrec --headless --data-dir ~/mtg-test/p05 serve --addr 127.0.0.1:18105
```

Open **http://127.0.0.1:18105/** . The terminal stays open while you test.

**Matrix:** 18 rows — 18 to test (pass), 0 blocked, 0 out of scope.

**5-minute smoke test (do these first):**

- **P05-12** — Local deck list/detail pages, per-commander deck aggregation, imported user corpus support; never ingests EDHREC decks
- **P05-03** — Derived tag_counts per commander, tag list page and tag detail page with decks/cards/commanders counts
- **P05-05** — Jaccard co-occurrence similarity over local deck membership with co_decks/num_decks/potential_decks and card page similar list
**Reference screenshots:** see `docs/visual-pass/audit-2026-12-23/` and `docs/visual-pass/audit-2026-12-22/`.

**Detailed work report:** `docs/parity-swarm/reports/agent-1.md`.

**Complete checklist — tick every row you test (18 pass rows):**

- [ ] **P05-01** `[App]` **per-card synergy/lift/num_decks/potential_decks/trend** — Per-card exposure-aware metrics computed from the local corpus: num_decks, potential_decks, inclusion, synergy (inclusion minus baseline), lift (ratio), trend and trend_zscore
- [ ] **P05-02** `[App]` **type-grouped cardlists** — New Cards, Top Cards, Creatures, Instants, Sorceries, Utility Artifacts, Mana Artifacts, Enchantments, Planeswalkers, Battles, Utility Lands, Lands, Other grouped lists; commander excluded from lists
- [ ] **P05-03** `[Web UI]` **tag pages and theme counts** — Derived tag_counts per commander, tag list page and tag detail page with decks/cards/commanders counts
- [ ] **P05-04** `[App]` **budget bands and savedate/bracket counts** — Own budget bands (<100 budget, 100-499 middle, >=500 expensive), saved_at month counts and bracket 1..5 counts
- [ ] **P05-05** `[Web UI]` **similar cards** — Jaccard co-occurrence similarity over local deck membership with co_decks/num_decks/potential_decks and card page similar list
- [ ] **P05-06** `[CLI]` **similar commanders** — Cosine similarity over local card-frequency vectors for commanders with num_decks and colour identity
- [ ] **P05-07** `[Web UI]` **average deck generation** — Average quantity per card across commander decks, inclusion >= 0.5 threshold, capped at 99 cards, JSON and decklist output
- [ ] **P05-08** `[CLI]` **commander pages with colour/theme metadata** — Commander page exposes colour identity, themes, cardlists, counts, similar commanders and tab list
- [ ] **P05-09** `[CLI]` **commander directory/ranking pages** — Commander directory sorted by deck count with rank, colour/budget/theme/salt filters and limit
- [ ] **P05-10** `[Web UI]` **high-synergy/combos/popular-tag pages** — High-synergy card ranking per commander or global, co-occurrence combo pairs, popular tag list
- [ ] **P05-11** `[Data]` **tab/panel route parity** — Commander tabs endpoint plus cards/decks/tags/budgets/brackets/savedates/similar/average-deck/high-synergy panel routes
- [ ] **P05-12** `[Web UI]` **public deck-list aggregation (own permitted corpus only)** — Local deck list/detail pages, per-commander deck aggregation, imported user corpus support; never ingests EDHREC decks
- [ ] **P05-13** `[Data]` **card name/slug/URL compatibility** — Slugify names (apostrophes stripped, punctuation dashed), resolve by slug/name/id and emit /cards and /commanders URLs
- [ ] **P05-14** `[Data]` **EDHREC JSON schema parity (clean-room product shape only)** — EDHREC-shaped page JSON with container.json_dict.cardlists and per-card metric keys plus top-level tag/budget/bracket/savedate counts and similar; clean-room values only
- [ ] **P05-15** `[Web UI]` **search/autocomplete** — Substring search across cards and commanders with bad_query errors and autocomplete name list
- [ ] **P05-16** `[CLI]` **top cards/top commanders rankings** — Global top card inclusion ranking and top commander ranking with potential_decks
- [ ] **P05-17** `[Web UI]` **budget/salt/theme filters** — Budget band, theme/tag, colour and salt_min filters on directory, cardlists and commander sub-resource panels (decks/tags/budgets/brackets/savedates/high-synergy) plus 400 bad_request for invalid filters
- [ ] **P05-18** `[Data]` **embedded UI routes panels and navigation** — Single-binary clean-room SPA renders search, overview, commander/card/deck pages, tag/top/high-synergy/combos/provenance views with keyboard tablist, mobile nav, structured tables/chips/bars, no raw JSON dumps and no external requests

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P06 Cockatrice + Servatrice

**What it is:** Desktop Magic table client plus the server that hosts rooms, chat and games.

**Program:** `port-p06-cockatrice`

**Compare with:** Original is a desktop app (Cockatrice 3.1.2, Flatpak) from https://cockatrice.com/ — not a website. If running it is impractical, compare the port with the checklist and the reference screenshots under docs/visual-pass/parity-close-2026-12-23/ (files starting P06-).

**Start it:**

```sh
mkdir -p ~/mtg-test/p06
port-p06-cockatrice --headless --data-dir ~/mtg-test/p06 serve --addr 127.0.0.1:18106
```

Open **http://127.0.0.1:18106/** . The terminal stays open while you test.

**Matrix:** 39 rows — 27 to test (pass), 0 blocked, 12 out of scope.

**5-minute smoke test (do these first):**

- **P06a-01** — register/login/logout, room create/list/info, join as player or spectator, leave; shared DB for CLI and serve
- **P06a-02** — seats 1..8 with colour, life totals, arbitrary named player counters and lobby seat list
- **P06a-22** — lobby room list, seat colours, life and player counters persisted per room
**Reference screenshots:** see `docs/visual-pass/audit-2026-12-23/` and `docs/visual-pass/audit-2026-12-22/`.

**Detailed work report:** `docs/parity-swarm/reports/agent-7.md`.

**Complete checklist — tick every row you test (27 pass rows):**

- [ ] **P06a-01** `[CLI]` **connect/login/room/join/leave APIs** — register/login/logout, room create/list/info, join as player or spectator, leave; shared DB for CLI and serve
- [ ] **P06a-02** `[App]` **table view with seats, life totals, counters** — seats 1..8 with colour, life totals, arbitrary named player counters and lobby seat list
- [ ] **P06a-03** `[App]` **permanent/token create, counters, P/T overrides, annotations** — create permanent or token from name/card fixture, set P/T and annotation overrides, permanent counters
- [ ] **P06a-04** `[App]` **attach/detach cards and relate objects** — attach card permanent to another permanent or seat:N, reject self-attach, detach clears relation
- [ ] **P06a-05** `[App]` **dice and coin rolls** — roll N dice with 2..1000 sides (1..100 count) and flip 1..100 coins, range-validated
- [ ] **P06a-06** `[App]` **sideboard management** — add/remove cards with quantities and list per room/user
- [ ] **P06a-07** `[App]` **restart/concede/undo/redo** — start, concede, restart resets table, undo/redo state actions
- [ ] **P06a-08** `[CLI]` **table log, replay export and game log** — append-only room events, CLI log export to JSONL, replay share token and replay fetch by token
- [ ] **P06a-09** `[App]` **chat with history, presence and ignore list** — room chat with persisted history, presence lists and ignore filtering per viewer
- [ ] **P06a-10** `[App]` **buddies and ignore lists** — add/remove/list buddies and ignores; reject self and missing users
- [ ] **P06a-11** `[Web UI]` **MOTD and admin controls** — admin-only MOTD get/set, admin role enforcement and audit trail
- [ ] **P06a-12** `[App]` **user levels/admin/ban list (binary admin; no moderator tier)** — only user/admin roles, moderator rejected, role promotion/demotion restricted, bans listed/removed
- [ ] **P06a-13** `[App]` **passworded/private rooms or visibility policy** — private rooms need password, hidden from non-member list/info, visible after join
- [ ] **P06a-14** `[App]` **watcher/spectator policy parity** — spectator policies all/none/allowlist with owner/admin allowlist management
- [ ] **P06a-21** `[Web UI]` **replay viewer parity** — embedded UI replay share/view and replay API over recorded events
- [ ] **P06a-22** `[App]` **multiplayer lobby/seat colour/player counters parity** — lobby room list, seat colours, life and player counters persisted per room
- [ ] **P06a-23** `[App]` **buddy presence notifications outside rooms** — buddy login creates persisted notification and online buddy presence list
- [ ] **P06b-01** `[App]` **room/game APIs and room chat** — REST+WS room lifecycle, game start/concede/restart and room chat endpoints
- [ ] **P06b-02** `[CLI]` **presence lists (clients/players/spectators/nicks)** — presence returns online clients, nicks, room players/spectators and room clients
- [ ] **P06b-03** `[Data]` **buddies/ignores and ignore filtering** — buddy/ignore persistence and viewer-specific chat ignore filtering
- [ ] **P06b-04** `[App]` **bans/admin/MOTD (no moderator tiers)** — admin-only MOTD, binary user/admin roles, user and IP bans with expiry/removal
- [ ] **P06b-07** `[Data]` **server-side room/game state restore** — rooms, seats, permanents and events survive DB reopen under --data-dir
- [ ] **P06b-08** `[App]` **spectator visibility/passworded room policies** — private room passwords and spectator all/none/allowlist policies
- [ ] **P06b-09** `[CLI]` **server log/audit console** — append-only audit_log with admin-only listing over CLI and HTTP
- [ ] **P06b-10** `[App]` **game lobby/start/seat assignment parity** — start game, assign seats with colours, concede and restart
- [ ] **P06b-11** `[Data]` **replay recording/storage parity** — events persisted in SQLite and replay share tokens stored with event snapshot count
- [ ] **P06b-12** `[Data]` **IP/card database/ban expiry/role persistence parity** — IP bans with expiry, role persistence and card registry seeded/imported from user or fixture data

**Out of scope — no action (12):**

- **P06a-15** **Cockatrice card image downloader/import UX** — upstream image downloader/import UX _(excluded by mtg-ports data policy: no runtime image downloader or bundled card art; P01 owns card image reference data and user-supplied images)_
- **P06a-16** **visual deck editor/stats parity** — upstream visual deck editor and deck stats _(deck editing/stats are assigned to P02 Archidekt in docs/PORT-ROADMAP.md; P06 keeps tabletop and sideboard only)_
- **P06a-17** **card search/tabbed deck building** — upstream card search and tabbed deck builder _(card search is owned by P01 Scryfall and deck building by P02; P06 exposes only the local card registry lookup used for table permanents)_
- **P06a-18** **copy/paste decklist parser parity** — upstream decklist paste parser _(decklist ingestion is assigned to P02/P14; P06 sideboard takes explicit card entries and does not invent decklist rows)_
- **P06a-19** **sounds/animations/theme UI** — upstream desktop sounds, animations and themes _(P06 ships a single embedded browser UI with no desktop audio/animation/theme subsystem)_
- **P06a-20** **Cockatrice XML/network protocol parity** — upstream Cockatrice XML and binary network protocol _(clean-room policy forbids copying Cockatrice protocol code; P06 uses its own JSON HTTP/WebSocket API)_
- **P06a-24** **Cockatrice desktop UI** — upstream Qt desktop client _(P06 provides an embedded server-rendered web UI in the single binary; no Qt/desktop client is built)_
- **P06b-05** **Cockatrice protocol framing/message/compression parity** — upstream Cockatrice protocol framing and compression _(clean-room port uses JSON over HTTP/WebSocket and copies no Cockatrice framing/compression code)_
- **P06b-06** **client/server auth handshake/hash parity** — upstream Cockatrice auth handshake/hash _(upstream protocol handshake/hash is not copied; local auth-lite register/login/logout uses sha256-derived local hashes (covered by p06_auth_login_register))_
- **P06b-13** **plugin/extension hooks** — upstream plugin/extension hooks _(single-binary port has no runtime plugin ABI or external interpreter by design)_
- **P06b-14** **exact servatrice config keys/defaults/CLI parity** — upstream servatrice.ini keys/defaults and CLI flags _(no permitted servatrice.ini/config-key/CLI fixture exists in workspace; clean-room policy forbids copying upstream config files; local flags are documented as --data-dir/--headless/serve)_
- **P06b-15** **servatrice database schema compatibility** — upstream MySQL schema compatibility _(P06 uses port-core SQLite WAL schema and embedded migrations instead of copying upstream MySQL schema)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P07 Forge

**What it is:** Single-player Magic game engine and deck editor (desktop Java app).

**Program:** `port-p07-forge`

**Compare with:** Original is the Forge desktop app (release forge-2.0.16, https://github.com/Card-Forge/forge/releases) — a Java Swing window, not a website. Compare workflows/layout if you can run it; otherwise use the checklist and committed screenshots.

**Start it:**

```sh
mkdir -p ~/mtg-test/p07
port-p07-forge --headless --data-dir ~/mtg-test/p07 serve --addr 127.0.0.1:18107
```

Open **http://127.0.0.1:18107/** . The terminal stays open while you test.

**Matrix:** 21 rows — 16 to test (pass), 0 blocked, 5 out of scope.

**5-minute smoke test (do these first):**

- **P07-21** — Grouped Play Mode/Quests/Puzzles/Gauntlets/Deck Editor/Online sidebar mirroring Forge's desktop lobby, content title banners, Constructed duel scenario list/seed/run wired to /api…
- **P07-11** — Card search/filter/get/import, deck CRUD/add/remove, generated decks, mana curve/colors/type/legality stats, embedded tabbed HTML UI wired to live APIs
- **P07-02** — Profile gold, shop listing with unlock predicates, booster purchase/open with deterministic slots, collection unlock, achievement evaluation/rewards
**Reference screenshots:** see `docs/visual-pass/audit-2026-12-23/` and `docs/visual-pass/audit-2026-12-22/`.

**Detailed work report:** `docs/parity-swarm/reports/agent-5.md`.

**Complete checklist — tick every row you test (16 pass rows):**

- [ ] **P07-02** `[CLI]` **M15 gold, shop, boosters, unlocks, achievements** — Profile gold, shop listing with unlock predicates, booster purchase/open with deterministic slots, collection unlock, achievement evaluation/rewards
- [ ] **P07-03** `[CLI]` **M15 quest chapter/map/event progression parity** — Embedded quest map with chapters, prerequisite-gated event nodes, win/loss outcomes, chapter completion, booster unlocks, rewards and completion stats
- [ ] **P07-04** `[CLI]` **M15 puzzle mode (preconstructed puzzle definitions, solution check)** — Three fixture preconstructed puzzles checked by the Rust rules core against supplied action sequences with objective/legal/reward/achievement evaluation
- [ ] **P07-05** `[CLI]` **Tutorial campaigns / scripted lessons** — Fixture tutorial lessons with per-step action validation, progress persistence, completion rewards and student achievement
- [ ] **P07-06** `[CLI]` **M15 gauntlet mode partial** — Fixture gauntlets with multi-round opponent sequences, win/loss outcomes, elimination on loss and persisted run status/history
- [ ] **P07-07** `[CLI]` **M15 gauntlet trophy/tournament progression** — Trophy awards for completed gauntlets, trophy list/history, gold and champion achievement rewards
- [ ] **P07-08** `[CLI]` **Planar conquest / planechase campaign** — Fixture planar campaign with current plane, conquer gate, adjacency graph moves, per-plane rewards and final crown trophy
- [ ] **P07-09** `[CLI]` **Planechase / Archenemy / Vanguard / Commander variants** — Variant setup from embedded fixtures: plane deck/die, archenemy scheme roles/life 40, vanguard avatar life/hand, commander zone/tax/21-damage matrix
- [ ] **P07-10** `[CLI]` **AI difficulty tiers / deckbuilding AI** — Four difficulty tiers with mistake rate, lookahead and attack threshold; deterministic AI action chooser; color/format constrained deck generation for constructed/limited
- [ ] **P07-11** `[Web UI]` **Deck editor / card browser / deck generation / stats UI** — Card search/filter/get/import, deck CRUD/add/remove, generated decks, mana curve/colors/type/legality stats, embedded tabbed HTML UI wired to live APIs
- [ ] **P07-12** `[CLI]` **M13/M15 limited sealed/draft modes** — Deterministic sealed pool/deck builder and multi-seat draft with bot picks, pack rounds, pool/log tracking and pick validation
- [ ] **P07-13** `[CLI]` **M13/M16 multiplayer net/server/client** — SQLite-backed net rooms: create/list/show/join, chat messages, shared action/turn state, HTTP API and live WebSocket chat/action broadcast
- [ ] **P07-14** `[CLI]` **M16/M22 replay viewer/export and game log** — Append-only game log recording across modes, replay creation from logs, replay list/show, JSON/JSONL export with provenance and embedded viewer panel
- [ ] **P07-15** `[Data]` **M15 achievements/quest inventory save parity** — SQLite persistence plus JSON profile snapshot export/import of profile, stats, collection, packs, unlocks, achievements, quest, tutorials, puzzles, gauntlet history and trophies; restart restore
- [ ] **P07-20** `[Data]` **Java runtime / Rust rules core required** — Single Rust binary embeds fixtures/migrations/UI and runs without JVM; Rust GameState rules core executes clean-room scenarios; health reports rust-single-binary/cards/rules_core/java_runtime=false
- [ ] **P07-21** `[Web UI]` **Constructed play-mode lobby + Forge-style grouped navigation UI** — Grouped Play Mode/Quests/Puzzles/Gauntlets/Deck Editor/Online sidebar mirroring Forge's desktop lobby, content title banners, Constructed duel scenario list/seed/run wired to /api/duels, ARIA tabs with roving tabindex, explicit labels on all controls, focus-visible outlines, reduced-motion support and a single-column mobile breakpoint

**Out of scope — no action (5):**

- **P07-01** **M8b rules engine / card scripting DSL and card corpus** — Lightweight deterministic Rust rules core over 34 clean-room fixture cards: mana, land drops, casting, scripted deal_damage/pump, combat, turn/life/win checks; full Forge DSL/corpus explicitly not claimed _(Fixture subset passes unit tests and CLI duel smoke (bolt_kill expected_match=true); blocked: full Card-Forge/forge card corpus and complete M8b scripting-DSL data are not present in the workspace and clean-room policy forbids copying upstream Java/data (only…)_
- **P07-16** **Card art / skins / sound / UI assets** — Upstream binary/art/skin/sound assets are not embedded; port ships a clean-room text-only HTML/CSS UI using fixture symbols only _(Clean-room fixtures-only policy forbids copying upstream assets; no art/skin/sound asset input is present and none are invented; functional UI is covered by p07_deck_editor_browser_ui and smoke:ui)_
- **P07-17** **Full Forge event/trigger DSL parity** — Only a small deterministic fixture script-op subset (mana/land/cast/deal_damage/pump/combat/end_turn) is implemented; the full Java event/trigger engine is not ported _(Row explicitly targets full Forge event/trigger DSL; lightweight Rust core tests cover the fixture subset only and do not claim event/trigger parser parity)_
- **P07-18** **Full Forge card corpus parity (never claim parser coverage alone)** — 34 clean-room fixture cards only; no upstream card corpus imported or claimed; explicit user card JSONL import remains available _(Fixtures-only policy and corpus size: 34 fixture cards plus explicit user card import path; no full Card-Forge corpus data exists in workspace and parser coverage is never claimed)_
- **P07-19** **Android/iOS builds** — Single Rust binary targets desktop CLI/server only; no Android/iOS toolchain, packaging or mobile UI _(Port scope is a lightweight single binary with embedded web UI; no mobile build targets or mobile assets are present)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P08 phase

**What it is:** Browser Magic rules engine, deck builder and draft client.

**Program:** `port-p08-phase`

**Compare with:** Live: https://phase-rs.dev/ (source: https://github.com/phase-rs/phase). Compare the dark starfield shell, navigation, and the deck/draft/play views by eye.

**Start it:**

```sh
mkdir -p ~/mtg-test/p08
port-p08-phase --headless --data-dir ~/mtg-test/p08 serve --addr 127.0.0.1:18008
```

Open **http://127.0.0.1:18008/** . The terminal stays open while you test.

**Matrix:** 19 rows — 10 to test (pass), 0 blocked, 9 out of scope.

**5-minute smoke test (do these first):**

- **P08-12** — Headless CLI verbs: compat verify/list, cards validate/import/search/get, probe list/card/matrix, coverage report, codec hash/full/delta/apply, game/client, replay, deck-check, pa…
- **P08-19** — Dark app shell with desktop rail and mobile bottom nav: Home hero/feature cards/active deck/coverage dashboard, Play match setup/table/codec, Online lobby/replays, Draft contract/…
- **P08-17** — Authoritative state export with host token and hash, state import with hash validation, replay share tokens/action frames, replay export/import and restore
**Reference screenshots:** see `docs/visual-pass/audit-2026-12-23/` and `docs/visual-pass/audit-2026-12-22/`.

**Detailed work report:** `docs/parity-swarm/reports/agent-9.md`.

**Complete checklist — tick every row you test (10 pass rows):**

- [ ] **P08-01** `[App]` **engine API/state/protocol adapter** — Deterministic fixture-backed GameState/GameAction/priority/legal_actions/apply_action/viewer projection with adapter DTO shape
- [ ] **P08-03** `[CLI]` **parser/ability AST card support probes** — Probe CLI/HTTP/UI over compact 24-card pinned coverage extraction with supported flags, gap counts and gap labels
- [ ] **P08-07** `[App]` **state codec** — Exact JSON WireState SHA-256, revisioned FULL frames, integrity-checked DELTA frames with stale-base/result-hash rejection and size selection
- [ ] **P08-08** `[CLI]` **phase server WebSocket/client protocol** — WS /ws with ServerHello/ClientHello protocol 159, raw/gzip envelope threshold 256, CreateGame/JoinGame/Action/StateUpdate/ActionRejected/Pong/LobbyUpdate and REST/CLI mirror
- [ ] **P08-09** `[CLI]` **React client/draft UI** — Embedded single-binary HTML/JS client UI for lobby, table state/actions, card/probe, codec, replay, fixture/draft preview plus Home/Play/Online/Draft/Decks shell
- [ ] **P08-12** `[CLI]` **phase CLI/probe parity** — Headless CLI verbs: compat verify/list, cards validate/import/search/get, probe list/card/matrix, coverage report, codec hash/full/delta/apply, game/client, replay, deck-check, parser-gap-analyzer plus serve aliases
- [ ] **P08-14** `[Web UI]` **phase test suite/compatibility fixtures** — Embedded exact phase adapter-contract (12 JSON), protocol baseline, draft contract and 3-card runtime export fixtures verified by SHA-256 manifest
- [ ] **P08-15** `[Data]` **phase multiplayer/server modes** — Full/LobbyOnly/SingleUser modes, lobby listing, create/join seats with tokens, reconnect token persistence, SQLite restore, game_changed WS updates, /info and /healthz
- [ ] **P08-17** `[Data]` **phase replay/state export parity** — Authoritative state export with host token and hash, state import with hash validation, replay share tokens/action frames, replay export/import and restore
- [ ] **P08-19** `[CLI]` **client shell/navigation (Home, Play, Online, Draft, Decks, What's New)** — Dark app shell with desktop rail and mobile bottom nav: Home hero/feature cards/active deck/coverage dashboard, Play match setup/table/codec, Online lobby/replays, Draft contract/fixture browser, Decks card library/deck-check/import/probe, What's New/Settings/Load-state dialogs

**Out of scope — no action (9):**

- **P08-02** **pinned card definitions/card-data snapshot loading** — Load phase card export metadata and bundle phase 3-card runtime export fixture; full pinned 101,934,633-byte snapshot is not embedded _(EXACT MISSING INPUT: pinned card-data-12cfd6b9ff07182c.json (101,934,633 bytes, sha256 12cfd6b9ff07182c083cd6f0162de627dfb402e003a525c794e39bb5ad683ea2) from data.phase-rs.dev cannot be embedded compactly; loader accepts a user-supplied phase export with sha2…)_
- **P08-04** **phase AI module/learned weights** — n/a (out of scope) _(phase-ai (254k lines/31M) and learned-weights AI are not imported; P08 exposes a deterministic fixture legal-action policy only; AI opponent depth is deferred separate work (P07/P45 cover AI/engine breadth))_
- **P08-05** **WASM engine bindings** — n/a (out of scope) _(single native Rust binary serves HTTP/WS/UI; no wasm32 artifact or browser WASM bindings are built; browser engine parity belongs to P45/P07 surfaces)_
- **P08-06** **draft-core module** — n/a (out of scope) _(draft-core/draft-wasm are not rewritten; P04 Draftmancer owns draft rooms/picks; P08 only embeds and verifies the phase draft compatibility fixture)_
- **P08-10** **WebRTC P2P** — n/a (out of scope) _(no native WebRTC/browser peer transport or signaling dependency; local HTTP/WS server plus client CLI cover networked play; P2P excluded from the single-binary parity surface)_
- **P08-11** **Tauri desktop shell** — n/a (out of scope) _(single binary provides serve plus embedded browser UI; no Tauri/WebView desktop shell or GUI toolkit is built)_
- **P08-13** **full phase card-corpus coverage claim** — No full-corpus coverage claim; only 24-card probe extraction with explicit blocked metadata _(EXACT MISSING INPUT: full card-data-12cfd6b9ff07182c.json (101,934,633 bytes) and coverage-data.json (69,219,182 bytes, sha256 0ab9fef835231dfdc6d5a9a7363ada9680698f824ec6b2b95049639839739135) are not embedded; fixture metadata records total_cards 36409/suppo…)_
- **P08-16** **phase AI difficulty/deckbuilding** — n/a (out of scope) _(AI difficulty tiers and deckbuilding AI are not implemented; deterministic fixture engine policy only; no learned weights or phase-ai dependency)_
- **P08-18** **phase plugin/skills/checklists product features** — n/a (out of scope) _(phase's .claude skills/checklists and plugin host are authoring docs/tooling, not runtime product features; P08 ships no plugin ABI or skill/checklist interpreter)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P09 Penny Dreadful Tools

**What it is:** Penny Dreadful league site: tournaments, decks, metagame and standings.

**Program:** `port-p09-penny-dreadful`

**Compare with:** Live: https://pennydreadfulmagic.com/ — compare the home sections, deck/tournament pages and navigation. The local port has a small fixture league.

**Start it:**

```sh
mkdir -p ~/mtg-test/p09
port-p09-penny-dreadful --headless --data-dir ~/mtg-test/p09 serve --addr 127.0.0.1:18109
```

Open **http://127.0.0.1:18109/** . The terminal stays open while you test.

**Matrix:** 20 rows — 20 to test (pass), 0 blocked, 0 out of scope.

**5-minute smoke test (do these first):**

- **P09-14** — Cross-entity search over cards/decks/people/archetypes/seasons and Penny Dreadful format list/detail pages with legal cards
- **P09-09** — People list, player page with decks/matches/trophies/record, computed achievements from league/tournament/archetype/match data and achievement aggregation
- **P09-10** — Submit deck with automatic archetype classification, vote counter and comment create/list/delete plus deck detail pages
**Reference screenshots:** see `docs/visual-pass/audit-2026-12-23/` and `docs/visual-pass/audit-2026-12-22/`.

**Detailed work report:** `docs/parity-swarm/reports/agent-16.md`.

**Complete checklist — tick every row you test (20 pass rows):**

- [ ] **P09-01** `[Web UI]` **seasons and rotation legality by rule** — Season rules list codes, starts/ends, rotating legal set window, supplemental sets, bans, additions and base formats; legality is derived by rule at a requested date/season
- [ ] **P09-02** `[Web UI]` **legal list derivation with reasons and hash** — Each season's legal card list records a per-card reason (banned, addition, printing:SET, format:fmt, restricted, not_in_legal_pool) and a SHA-256 hash of sorted legal names
- [ ] **P09-03** `[App]` **card legal history across seasons** — Per-card legality and reason for every season plus transition count
- [ ] **P09-04** `[App]` **leagues/trophies/leaderboard** — League and tournament competitions, league entries with records and points, 5-0 trophy rule, leaderboard ranking and trophy list
- [ ] **P09-05** `[CLI]` **tournaments and match records** — Tournament competitions with decks, matches, rounds, game scores and per-match detail API/CLI
- [ ] **P09-06** `[App]` **league entry/trophy scoring parity** — Deck submission creates league entries, per-deck match record computes wins/losses/draws/points, and 5-0 with zero losses awards a trophy
- [ ] **P09-07** `[Web UI]` **metagame/archetype pages and matrix** — Metagame deck shares by archetype (plus unclassified bucket), archetype detail page with decks/matchups, matchup matrix
- [ ] **P09-08** `[Web UI]` **archetype classification and matchup win rates** — Key-card classification requires at least two matching key cards else unclassified; matchup win rates computed from recorded matches
- [ ] **P09-09** `[Web UI]` **player pages and achievements** — People list, player page with decks/matches/trophies/record, computed achievements from league/tournament/archetype/match data and achievement aggregation
- [ ] **P09-10** `[Web UI]` **deck submission/voting/comments pages** — Submit deck with automatic archetype classification, vote counter and comment create/list/delete plus deck detail pages
- [ ] **P09-11** `[App]` **MTGO log analysis and import** — Parse MTGO match/game headers, rolls, mulligans, keeps, lands played, spells cast/targets, game and match winners, score; idempotent hashed import, stats and per-player stats
- [ ] **P09-12** `[CLI]` **Discord bot commands/verbs** — Offline bot verb router covering the upstream command inventory; legal/rotation/history/whois/status/version/explain/randomcard/randomdeck/odds/quality/pd500/swiss/tournament/hype/time plus honest no-fixture responses
- [ ] **P09-13** `[Web UI]` **admin panel/moderation tools** — Token-gated admin actions to ban a card in a season, retire a deck and delete a comment, with append-only admin action log and UI panel
- [ ] **P09-14** `[Web UI]` **site search and format pages** — Cross-entity search over cards/decks/people/archetypes/seasons and Penny Dreadful format list/detail pages with legal cards
- [ ] **P09-15** `[App]` **legal set/banlist sync** — Local import of legality snapshots (bans/additions/legal sets/supplemental sets) and full state snapshots, SHA-256 provenance and export round-trip; no network sync
- [ ] **P09-16** `[CLI]` **scoreboard/person/match APIs parity** — JSON endpoints for scoreboard, person, match, matches and related CLI verbs with named error envelopes
- [ ] **P09-17** `[CLI]` **no Python runtime; Rust single binary** — Single release binary embeds migrations, fixtures, UI assets and shared port-ui assets; SQLite under --data-dir; --headless CLI, serve, --version and /healthz
- [ ] **P09-18** `[Web UI]` **PDT web UI/route parity** — Embedded server-rendered UI routes for home/seasons/season/rotation/rotation changes/league/leaderboard/trophies/metagame/archetype/archetypes/matchups/people/person/achievements/decks/deck/submit/search/formats/logs/log/bot/admin with working forms
- [ ] **P09-19** `[Web UI]` **PDT Discord bot or logsite parity** — Offline bot verb surface and logsite match list/detail/stats/player routes and pages; live Discord gateway/network is out of scope by local-first policy
- [ ] **P09-20** `[Web UI]` **PDT shell and home dashboard** — Dismissible intro card with FAQ links, icon-rail sidebar with submenus and dark-mode toggle, mobile hamburger drawer with scrim, banner search, multi-section home dashboard (top league decks, tournament top 8, latest decks, metagame, top cards, competitions, activity, season/community stats) and footer

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P10 Gatherling

**What it is:** Tournament and league management site (events, players, decks, ratings).

**Program:** `port-p10-gatherling`

**Compare with:** Live: https://gatherling.com/ — compare banner/nav, home cards, event/deck/player pages. The local port uses fixture tournament data.

**Start it:**

```sh
mkdir -p ~/mtg-test/p10
port-p10-gatherling --headless --data-dir ~/mtg-test/p10 serve --addr 127.0.0.1:18110
```

Open **http://127.0.0.1:18110/** . The terminal stays open while you test.

**Matrix:** 25 rows — 24 to test (pass), 0 blocked, 1 out of scope.

**5-minute smoke test (do these first):**

- **P10-24** — decksearch.php renders filters (Player Name, Card Name, Format, Archetype, Series, Medals) and a Most Played Decks/Search Results table (Played, Player Name, Deck Name, Archetype,…
- **P10-19** — Home page renders flame banner, two-row nav, welcome, Active/Upcoming Events, statistics (unique decks, matches, events, registered/verified players), local API-key login panel, r…
- **P10-03** — Parse quantity decklists (incl. pipe/collector suffix), validate card existence, format legality, 4-of/singleton, sideboard, min/max; exact upstream error messages; reject banned…
**Reference screenshots:** 32 files starting `P10-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P10-after-local-deck-desktop.png, P10-after-local-deck-mobile.png, P10-after-local-decksearch-desktop.png, P10-after-local-eventreport-active-desktop.png` (and 28 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-17.md`.

**Complete checklist — tick every row you test (24 pass rows):**

- [ ] **P10-01** `[CLI]` **CLI+HTTP event-create/event-register, players, series** — Create series/event with format allow-list, host auth, rounds structures, registration entries; rejects invalid format/host
- [ ] **P10-02** `[CLI]` **CLI+HTTP players/profile** — Register/update players, password hash, email privacy, timezone, discord/mtgo/mtga identities, super flag, API key auth, profile page
- [ ] **P10-03** `[CLI]` **CLI+HTTP deck register/validate** — Parse quantity decklists (incl. pipe/collector suffix), validate card existence, format legality, 4-of/singleton, sideboard, min/max; exact upstream error messages; reject banned series players
- [ ] **P10-04** `[CLI]` **CLI+HTTP deck show/download** — Deck repr with main/side maps, counts, errors, valid flag, archetype/notes, download .txt with Content-Disposition, HTML deck page, event finalist deck view
- [ ] **P10-05** `[CLI]` **CLI+HTTP pair-next-round/pair-add** — Swiss/Single Elimination/League structures, standings-order pairing with rematch avoidance, odd-player BYE, initial byes, manual pair/result codes 2-0/2-1/1-2/0-2/D/P/BYE
- [ ] **P10-06** `[CLI]` **CLI+HTTP standings/recalculate** — Score 3/1/0, BYE 3 points excluded from matches_played, game win/loss accumulation, OMW/PGW/OGW with 0.33 floor, byes excluded, .333 draw weight, sorted standings
- [ ] **P10-07** `[CLI]` **CLI+HTTP match report/rounds** — Player A/B reports W20/W21/L20/L21/D; agreement verifies and sets result A/B/D; disagreement sets failed; unresolved check; auto-resolve round then pair next or finalize with medals/ratings; round summary endpoint
- [ ] **P10-08** `[CLI]` **CLI+HTTP event pages/eventreport** — Event page shows schedule, format, round structures, client/room, rules text, standings, pairings, entries/decks, finalists; eventreport lists/filters events by format/series/season; legacy routes
- [ ] **P10-09** `[CLI]` **CLI+HTTP series/formats** — Series create/show/list with active, day/time, room, organizers, organizers add/remove, bans/unbans, season format/master link; 11 embedded format definitions incl. singleton/commander and legality keys
- [ ] **P10-10** `[CLI]` **CLI+HTTP admin/auth tools** — Super-user/host/cohost/organizer/player auth checks, series bans, drop/undrop/remove player, reset event, repair current round, medals/finalists override, finalize, player super/verified/API key management, admin-only create_series
- [ ] **P10-12** `[CLI]` **CLI+HTTP exports** — Event/standings/pairings/decks/series exports as JSON, CSV and text; deck .txt download; JSON event snapshot and repr; export writes file and reports bytes+sha256
- [ ] **P10-13** `[Data]` **Rust single binary port** — Single Rust binary `port-p10-gatherling` with axum/tokio/rusqlite/rust-embed, SQLite WAL under --data-dir, embedded migration/fixtures/UI, no PHP/MySQL/Node/Python runtime, --version/--headless/serve//healthz
- [ ] **P10-14** `[Data]` **Clean-room schema + legacy API/HTML** — Own documented SQLite schema; legacy /api.php?action= api_version, eventinfo/event_info, deckinfo/deck_info, seriesinfo/series_info, addplayer/add_player, delplayer/delete_player, dropplayer/drop_player, add_deck, start_event, create_pairing, active/recent/upcoming events, whoami/whois/find_player, generate_apikey, known_cards_catalog, cardname_from_id; JSON field names match reprs; legacy .php page routes
- [ ] **P10-15** `[CLI]` **CLI+HTTP timer/coverage extension** — Round timer start/status/pause/resume/stop with remaining seconds/expired state; coverage notes with kind/player/note listing. Upstream tree has no timer/coverage implementation: port extension, documented as such
- [ ] **P10-16** `[CLI]` **CLI+HTTP judge-call extension** — Open judge call/dispute with event/round/match/table/player/reason, list by event/status, resolve with resolution+status+timestamp. Upstream tree has no judge/dispute implementation: port extension
- [ ] **P10-17** `[Web UI]` **League + series season tables** — League mainstruct accepted; season_points adjustments; series_season_standings aggregates finalized/event standings + adjustments sorted by points; event season/number; series season format/master link; repeat-opponent avoidance
- [ ] **P10-18** `[CLI]` **Ratings calc + history CLI/HTTP** — Elo new=old+K*(pts-winProb), winProb=1/(10^((opp-old)/400)+1), ceil rising/floor falling, default 1600; Composite + matching format or Other Formats; per-match wins/losses; ratings history table and player page history
- [ ] **P10-19** `[Web UI]` **Home portal layout + statistics API** — Home page renders flame banner, two-row nav, welcome, Active/Upcoming Events, statistics (unique decks, matches, events, registered/verified players), local API-key login panel, recent winners with deck links; /api/stats exposes counters
- [ ] **P10-20** `[Web UI]` **Event report page (metagame, finalists, privacy)** — Event report shows date, format/players/decks, round structure, host, finalists (TOP N) or Registered Players with privacy note before finalize, Metagame Stats percentages, Metagame Breakdown, Current Standings with 3-decimal tiebreaks, Tiebreakers Explained, pairings, entries and deck links
- [ ] **P10-21** `[Web UI]` **Deck page (groups, matchups, mana stats)** — Deck page shows Deck Database title, download button, maindeck/sideboard counts, finish and record, maindeck grouped into Creatures/Spells/Lands, matchups with outcomes and opponent decks, mana symbol totals, casting-cost curve + Avg CMC, other decklists with same name, comments
- [ ] **P10-22** `[Web UI]` **Series directory + detail page** — series.php lists all series (Hosted by, Format, Regular Time, Rules, Most Recent Event, Next Event); series.php?series= shows series detail and styled events table
- [ ] **P10-23** `[Web UI]` **Ratings leaderboard page** — ratings.php renders format selector (Composite + formats), ratings-as-of note, ranked Rank/Player/Rating/Record table from latest rating per player; /api/ratings leaderboard helper
- [ ] **P10-24** `[Web UI]` **Deck search + most played decks** — decksearch.php renders filters (Player Name, Card Name, Format, Archetype, Series, Medals) and a Most Played Decks/Search Results table (Played, Player Name, Deck Name, Archetype, Format, Created); /api/decks search endpoint
- [ ] **P10-25** `[CLI]` **Register, login and forgot-password pages (local auth)** — register.php posts to /api/players with 8-char password check/timezone/email privacy; login.php and home login panel authenticate with player API key via whoami; forgot.php explains email recovery is unavailable locally (SMTP out of scope) and points to player-api-key CLI

**Out of scope — no action (1):**

- **P10-11** **invitation queue + local outbox** — Invitation records queued per event/player with message, status, and local mail.outbox.jsonl append; NO SMTP delivery is attempted _(Local invite CLI/POST /api/events/{name}/invite + invitations works; SMTP delivery blocked: needs user-supplied SMTP host/port/credentials and permitted sender address (never fabricated))_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P11 legality_checker

**What it is:** Deck legality checker and card search.

**Program:** `port-p11-legality-checker`

**Compare with:** No public live site (the original repo is private/404; the original was run privately). Compare with the checklist and docs/visual-pass/parity-close-2026-12-23/P11-*; the port deliberately looks plain/browser-default.

**Start it:**

```sh
mkdir -p ~/mtg-test/p11
port-p11-legality-checker --headless --data-dir ~/mtg-test/p11 serve --addr 127.0.0.1:18111
```

Open **http://127.0.0.1:18111/** . The terminal stays open while you test.

**Matrix:** 18 rows — 17 to test (pass), 0 blocked, 1 out of scope.

**5-minute smoke test (do these first):**

- **P11-12** — Original Flask UI is plain browser-default HTML titled “🐴 MTG Tool” with nav Card Search/Deck Validator, / = search (h1 MTG Card Search, placeholder Enter Scryfall query..., h2 Re…
- **P11-02** — CardFilter restricts pool to allowed sets and removes banned names; build_format merges definition bans with capitalized sorted output
- **P11-09** — normalize_card_line handles quantity prefixes (4/2x/1x), # comments, Deck:/Sideboard: headers, (SET) markers and *promo* markers; parse_deck_entries retains quantities
**Reference screenshots:** 28 files starting `P11-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P11-after-local-home-desktop.png, P11-after-local-home-mobile.png, P11-after-local-search-desktop.png, P11-after-local-search-mobile.png` (and 24 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-43.md`.

**Complete checklist — tick every row you test (17 pass rows):**

- [ ] **P11-01** `[Data]` **formats/*.json {sets,cards,banned}** — Custom format files serialize exactly sets/cards/banned; definitions build formats into data-dir/formats/<id>.json and DB records carry SHA-256 hashes
- [ ] **P11-02** `[Web UI]` **allowed set list + ban list** — CardFilter restricts pool to allowed sets and removes banned names; build_format merges definition bans with capitalized sorted output
- [ ] **P11-03** `[CLI]` **card name ban/restriction** — Deck validation flags banned cards before illegal cards case-insensitively; check-card API/CLI reports legal/banned/illegal and in_pool
- [ ] **P11-04** `[App]` **price thresholds (usd/tix per-card/per-deck)** — Per-card usd/tix caps in CardFilter and deck-level usd/tix totals with max-deck thresholds producing over_budget issues
- [ ] **P11-05** `[App]` **price percentile rules (cheapest 90%, rarity 80%)** — get_threshold uses ceil(len*percentage)-1 index; global threshold default 0.9 and per-rarity default 0.8
- [ ] **P11-06** `[Web UI]` **allowed rarities/legality filter** — CardFilter supports allowed_rarities and legalities '<format>'=='legal'; build-format accepts rarities/legality flags
- [ ] **P11-07** `[CLI]` **dynamic percentile mode** — percentile report and build-rarity CLI/API compute global or rarity thresholds over legality-filtered pool and save resulting format
- [ ] **P11-08** `[API]` **Moxfield CSV export header** — Moxfield CSV writer emits exact header Count,Name,Edition,Condition,Language,Foil,Collector Number,Alter,Playtest Card,Purchase Price and one row per card with set fallback/lang default/foil/purchase price
- [ ] **P11-09** `[App]` **deck parsing shapes (4 Name, 2x Name, comments, Deck/Sideboard)** — normalize_card_line handles quantity prefixes (4/2x/1x), # comments, Deck:/Sideboard: headers, (SET) markers and *promo* markers; parse_deck_entries retains quantities
- [ ] **P11-10** `[Web UI]` **format update trigger N days after newest set** — get_latest_released_set picks newest non-future set; check_for_update returns true on no saved state or when newest set differs and age >= UPDATE_THRESHOLD_DAYS=14
- [ ] **P11-11** `[Web UI]` **refresh-and-record/snapshot loop** — update-check rebuilds seeded formats and records a hashed format-refresh snapshot plus last_updated setting; no git push or network
- [ ] **P11-12** `[Web UI]` **No Flask web UI parity** — Original Flask UI is plain browser-default HTML titled “🐴 MTG Tool” with nav Card Search/Deck Validator, / = search (h1 MTG Card Search, placeholder Enter Scryfall query..., h2 Results (N), ul li <strong>Name</strong> - type - cost), /validator (h1 Deck Validator, Select format: label, select values <id>.json, View allowed cards link to /format_cards/<id>.json, textarea, Validation Results h2, ok/error list and ✅/❌ message); local adds /formats and /format/<id> convenience pages and keeps /static/app.css served
- [ ] **P11-13** `[CLI]` **No update_formats.py whatsinstandard poller CLI parity** — Offline update-check CLI accepts supplied whatsinstandard JSON (or embedded fixture), latest-set release trigger and force flag; network polling is deliberately not performed
- [ ] **P11-14** `[Data]` **No format JSON file layout compatibility** — Format definitions and built formats round-trip as {sets,cards,banned} JSON files under data-dir/format_definitions and data-dir/formats; export-format/import-format preserve layout
- [ ] **P11-16** `[Web UI]` **No leaderboard/checker web pages** — Checker pages /validator, /search, /formats, /format/<id>, /format_cards/<key> and search results are embedded and reachable; measured upstream app.py has no leaderboard route
- [ ] **P11-17** `[CLI]` **No Python/Flask runtime; Rust single binary** — Single release binary embeds migrations, fixtures, assets and shared port-ui assets; SQLite under --data-dir; --headless CLI, serve, --version, /healthz and provenance.jsonl
- [ ] **P11-18** `[API]` **No exact HTTP route/JSON response parity** — Measured Flask routes /, /search, /validator GET+POST, /format_cards/<key> plus JSON API/CLI verbs and named error envelopes {error,code,detail} with 400/404 statuses

**Out of scope — no action (1):**

- **P11-15** **No Scryfall bulk downloader/formats builder CLI parity** — Builder CLI over user-supplied oracle JSON (build-format/build-formats/build-heirloom/build-rarity, import-oracle) is implemented; runtime Scryfall bulk downloader is not implemented _(blocked: exact missing input is a permitted Scryfall Oracle bulk snapshot (oracle_cards.json) and permission to fetch it; import-oracle over a user-supplied snapshot works, but the no-network local-first gate forbids contacting api.scryfall.com and upstream J…)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P12 Heirloom

**What it is:** Budget-price card legality (Heirloom v1/v2 price caps, legal lists, price trends).

**Program:** `port-p12-heirloom`

**Compare with:** No public live site (http://heirloom.heliohost.org/ does not resolve and the author's GitHub is 404; a local copy of the v2 Flask app was run black-box). Compare with the checklist, crates/port-p12-heirloom/NOTICE.md, and reference screenshots starting P12- in docs/visual-pass/parity-close-2026-12-23/.

**Start it:**

```sh
mkdir -p ~/mtg-test/p12
port-p12-heirloom --headless --data-dir ~/mtg-test/p12 serve --addr 127.0.0.1:18112
```

Open **http://127.0.0.1:18112/** . The terminal stays open while you test.

**Matrix:** 26 rows — 24 to test (pass), 0 blocked, 2 out of scope.

**5-minute smoke test (do these first):**

- **P12a-08** — Decklist parser supports count Name, 2x Name, comments, Deck/Sideboard/Commander headers and printing annotations; v1/v2/both checks per-card and reports errors; UI form /check an…
- **P12a-12** — v1 checker page exposes cardSearch input, color[] checkboxes W/U/B/R/G/C, format select Heirloom/Penny Dreadful/Standard/Modern/Legacy, rarity[] C/U/R, showOnlyNames, results card…
- **P12b-10** — v2 routes /, /index, /search, /user/<name> and 404 page are server-rendered; search form select Heirloom/Standard/Modern/Legacy filters Heirloom legality, table shows NAME/COST/US…
**Reference screenshots:** 73 files starting `P12-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P12-after-local-404-desktop.png, P12-after-local-404-mobile.png, P12-after-local-admin-desktop.png, P12-after-local-admin-mobile.png` (and 69 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-44.md`.

**Complete checklist — tick every row you test (24 pass rows):**

- [ ] **P12a-01** `[App]` **per-rarity price caps** — MTGO-origin caps common 0.05 / uncommon 0.10 / rare 0.20 / mythic 1.00 tix, v1-mtgo policy; v1-mysql observed loader thresholds usd+tix; basic lands always legal
- [ ] **P12a-02** `[App]` **one eligible printing makes a card legal** — A card is v1-legal when any legacy-legal printing passes the policy cap; every printing is evaluated independently (any cheap printing wins, all-expensive rejects)
- [ ] **P12a-03** `[App]` **promo/precon original-rarity policy** — Promo and precon printings are evaluated at their original highest rarity instead of the printed rarity; reason records promo_original_rarity or precon_original_rarity
- [ ] **P12a-04** `[App]` **monthly legality refresh** — Legality stays frozen in monthly snapshots; an explicit refresh --month creates/updates a snapshot, updates current_month and next_refresh, and leaves old month verdicts immutable; live price rises flip v1 only after refresh
- [ ] **P12a-05** `[Web UI]` **price trend vs low/high views** — Trend = mean of latest up to 3 observations compared against all-time low/high/latest per currency; trend endpoint and UI table expose low/high/latest/trend/observations
- [ ] **P12a-06** `[App]` **paper EUR variant caps** — v1-paper-eur policy applies 0.15 / 0.25 / 0.40 / 0.40 EUR per-rarity caps with the same one-printing/promo/precon/legacy rules
- [ ] **P12a-07** `[API]` **Heirloom legal list endpoint/page** — Legal list endpoint returns month/mode/policy, count/total and SHA-256 of sorted legal names; UI renders the legal-list table with mode/policy/month filters
- [ ] **P12a-08** `[Web UI]` **Heirloom deck checker web UI** — Decklist parser supports count Name, 2x Name, comments, Deck/Sideboard/Commander headers and printing annotations; v1/v2/both checks per-card and reports errors; UI form /check and POST /api/check-deck
- [ ] **P12a-09** `[Web UI]` **price history table** — price_history table stores observed_at/set/currency/price/source per import; card detail, /api/history, /api/prices/history/<card>, /api/prices/table and /history UI present history and stats
- [ ] **P12a-10** `[CLI]` **admin update/import scripts** — CLI verbs import-pricebook, refresh, admin update and admin legality plus HTTP POST /api/import/pricebook, /api/refresh, /api/admin/update, /api/admin/legality; every import hashed and logged
- [ ] **P12a-11** `[Data]` **PHP/MySQL runtime replaced by Rust single binary** — One release binary owns embedded SQLite migrations, fixtures, CSS and server-rendered UI; no PHP, MySQL, network or external runtime needed; --version, --data-dir, --headless, serve and /healthz supported
- [ ] **P12a-12** `[Web UI]` **Heirloom v1 route/HTML parity** — v1 checker page exposes cardSearch input, color[] checkboxes W/U/B/R/G/C, format select Heirloom/Penny Dreadful/Standard/Modern/Legacy, rarity[] C/U/R, showOnlyNames, results cardTable sorted by USD desc and last-update footer; /v1, /v1/index, /v1/search.php routes
- [ ] **P12b-01** `[App]` **Heirloom legality usd<=0.5 and tix<=0.2** — v2 policy marks a card legal iff lowest usd <= 0.5 and lowest tix <= 0.2; no legacy-legal gate in v2
- [ ] **P12b-02** `[CLI]` **per-card heirloom_legal flag** — cards.heirloom_legal is recomputed on every import/seed from lowest seen prices and exposed as integer flag in v2 API/schema; snapshot freezes v2 verdicts per month
- [ ] **P12b-03** `[App]` **lowest-price-seen-across-sets tracking** — card_prices keeps a monotonic minimum per card/currency across printings and imports; a price rise does not raise lowest seen, a cheaper printing lowers it
- [ ] **P12b-04** `[Data]` **per-set individual card prices** — printings table stores per-set collector number, rarity, promo/precon flags and usd/tix/eur; /api/printings?card=&set= and card detail list all sets with per-set prices
- [ ] **P12b-06** `[CLI]` **price import/refresh command parity** — Local JSON price-book import replaces scrape import; refresh recomputes monthly snapshots and legality; admin update composes import + refresh
- [ ] **P12b-07** `[Web UI]` **card price history table** — Every observation is appended to price_history keyed card/set/currency/observed_at/source; history API and UI table expose the rows
- [ ] **P12b-08** `[Web UI]` **Heirloom legality list page** — v2 legal list available via /api/legal-list?mode=v2, /api/v2/legality-list and /heirloom?mode=v2; list includes legal names and deterministic hash
- [ ] **P12b-09** `[API]` **SQLAlchemy schema/API parity** — Embedded tables mirror upstream card/color/card_color/card_color_identity/card_supertype/card_type/card_subtype/rarity fields plus price_history/printings/card_prices; v2_card view exposes card columns incl heirloom_legal/tix/usd/eur; /api/v2/schema documents mapping
- [ ] **P12b-10** `[Web UI]` **Flask web UI/routes** — v2 routes /, /index, /search, /user/<name> and 404 page are server-rendered; search form select Heirloom/Standard/Modern/Legacy filters Heirloom legality, table shows NAME/COST/USD/TIX; unknown route returns 404 HTML and /api unknown JSON 404
- [ ] **P12b-11** `[CLI]` **Python/Flask runtime replaced by Rust single binary** — Release binary embeds SQLite migration, fixture, assets and UI; headless CLI and serve HTTP API work with no Python/Flask/MySQL installed and no network
- [ ] **P12b-12** `[App]` **MTGGoldfish scraping replaced by local price book import** — Scraping is deliberately excluded; local embedded/user-supplied JSON imports update per-set prices, history and lowest-seen tracking with provenance hashes
- [ ] **P12b-13** `[API]` **exact Heirloom v2 page/API parity** — Same search/filter/table field names (NAME/COST/USD/TIX), Heirloom select behavior, per-card flag, history and lowest-seen queries exposed on v2 routes and /api/v2 endpoints

**Out of scope — no action (2):**

- **P12a-13** **MTGO seller price source parity** — Upstream MTGO seller/cardbot price source is not reachable under the data policy; the port supports local committed/user-supplied price books only _(exact missing input/permission: live MTGO seller/cardbot price feed (mtgotraders/cardbot) is not present in the repository and scraping/remote fetching is disallowed; local price-book import is documented in NOTICE and /api/template)_
- **P12b-05** **MTGGoldfish per-set scraper** — Upstream scraper requires scraping MTGGoldfish, which is not portable under the no-scraping data policy _(documented policy reason: project data policy forbids scraping/bypassing terms; NOTICE records the exclusion and the port never contacts MTGGoldfish)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P13 Best-MTG-Deck

**What it is:** Deck finder: search decks by format/card/budget, see card prices and format decklists.

**Program:** `port-p13-best-mtg-deck`

**Compare with:** Live: https://bestdeckforyou.pythonanywhere.com/ (source: https://github.com/ElLorans/Best-MTG-Deck). It can be slow; reload once. The local port uses fixture cards.

**Start it:**

```sh
mkdir -p ~/mtg-test/p13
port-p13-best-mtg-deck --headless --data-dir ~/mtg-test/p13 serve --addr 127.0.0.1:18113
```

Open **http://127.0.0.1:18113/** . The terminal stays open while you test.

**Matrix:** 14 rows — 10 to test (pass), 0 blocked, 4 out of scope.

**5-minute smoke test (do these first):**

- **P13-01** — Parse collection text, add basic lands per upstream rules, compute deck total price, value owned %, cards needed and card-by-card detail per format tier
- **P13-04** — Parse deck list with sideboard marker into boards/groups/mistakes; format grouped BBCode and HTML with title exceptions, type order and copy-desc/name sort
- **P13-05** — Export plain-text deck list with Deck/Sideboard sections and Commander section for Brawl/Historic Brawl; Arena wildcard counts for Standard/Historic/Brawl/Historic Brawl
**Reference screenshots:** 54 files starting `P13-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P13-after-local-calc-desktop.png, P13-after-local-calc-mobile.png, P13-after-local-format-desktop.png, P13-after-local-format-mobile.png` (and 50 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-35.md`.

**Complete checklist — tick every row you test (10 pass rows):**

- [ ] **P13-01** `[CLI]` **M32 collection input and cost-to-complete per format/tier** — Parse collection text, add basic lands per upstream rules, compute deck total price, value owned %, cards needed and card-by-card detail per format tier
- [ ] **P13-02** `[CLI]` **M32 format tiers** — Expose 13 tiers Standard, Modern, Pioneer, Pauper, Legacy, Vintage, Commander, Commander 1v1, Historic, Brawl, Historic Brawl, Penny, Cube with arena flags and deck lists
- [ ] **P13-03** `[CLI]` **M32 collection line parsers** — Accept int name, name int, intx name, int name (mtga) collector suffix, whitespace/curly-quote cleaning, duplicate merge, basic-land injection/override and invalid-line error message
- [ ] **P13-04** `[CLI]` **M32 deck parser/formatter** — Parse deck list with sideboard marker into boards/groups/mistakes; format grouped BBCode and HTML with title exceptions, type order and copy-desc/name sort
- [ ] **P13-05** `[CLI]` **M32 MTGA export** — Export plain-text deck list with Deck/Sideboard sections and Commander section for Brawl/Historic Brawl; Arena wildcard counts for Standard/Historic/Brawl/Historic Brawl
- [ ] **P13-06** `[CLI]` **M17/M32 per-card prices usd/eur** — Store and expose per-card USD and EUR prices; price collections and decks in the selected currency with split-card front-name fallback
- [ ] **P13-07** `[CLI]` **M32 rarity/type metadata** — Store and expose card_type and rarity metadata; use type metadata for deck grouping and rarity for Arena wildcard classes
- [ ] **P13-09** `[CLI]` **M32 deck ranking/cheapest deck selection** — Rank decks by value owned or cheapest cost to complete; expose cheapest deck selection in API/CLI/UI
- [ ] **P13-11** `[Web UI]` **M32 web front end** — Embedded HTML UI plus legacy Best-MTG-Deck page routes for collection entry (EUR/USD/MTGA options), format tier tabs, deck tables (value and MTGA wildcard modes), deck detail with MTGA/Paper sections, value and formatter
- [ ] **P13-13** `[Data]` **M32 runtime shape** — No Python/Flask runtime; single Rust binary with embedded assets, fixtures and SQLite

**Out of scope — no action (4):**

- **P13-08** **M32 scraped format decklist corpus/dataset parity** — Full upstream/scraped tier decklist corpus parity _(EXACT MISSING INPUT: full permitted/committed format decklist corpus snapshot is not supplied; clean-room policy forbids scraping and the embedded fixture is a 15-deck/13-format sample (formats.json sha256 1ddda6e88ea2ed71ac9b522fdf5473f2e223e289ebd48dca8ab5f…)_
- **P13-10** **M32 translation/localization data** — Upstream localization dictionary for card names in deck formatter _(EXACT MISSING INPUT: permitted/committed translation dictionary fixture (upstream translations.py) is not embedded in the clean-room snapshot; formatter handles canonical English card names only and no translations are invented)_
- **P13-12** **M32 scraping policy** — No scraping; no network fetch at runtime; permitted fixtures/imports only _(Scraper/GoldfishScrape is deliberately not ported (clean-room data policy); crate has no network client dependency and the gate runs offline against fixtures/imports only)_
- **P13-14** **M32 CLI/output format parity** — Exact upstream CLI/output format parity _(Upstream is a Flask web app with no documented CLI or JSON API; P13 adds clean-room CLI JSON verbs and API/legacy page shapes for behavior parity, not exact upstream CLI output)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P14 Deck Migration Tool

**What it is:** Converts preconstructed decks to .dck (Forge/Cockatrice) and JSON exports.

**Program:** `port-p14-deck-migration-tool`

**Compare with:** No public live site (the author's GitHub is 404). The original is a CLI-only tool; a packaged CLI run on clean-room fixtures produced byte-identical .dck outputs. Compare with the checklist, crates/port-p14-deck-migration-tool/NOTICE.md and reference screenshots starting P14-.

**Start it:**

```sh
mkdir -p ~/mtg-test/p14
port-p14-deck-migration-tool --headless --data-dir ~/mtg-test/p14 serve --addr 127.0.0.1:18114
```

Open **http://127.0.0.1:18114/** . The terminal stays open while you test.

**Matrix:** 13 rows — 10 to test (pass), 0 blocked, 3 out of scope.

**5-minute smoke test (do these first):**

- **P14-05** — commander list field validated, stored, exported in JSON and indexed per-deck/board; .dck output keeps observed upstream layout without a commander section; commander counts expos…
- **P14-09** — Browse and search local precon decks by q (name/formatted name/set name/set code), type, set, format, category with limit/offset pagination and total counts; HTML browse UI with l…
- **P14-04** — JSON deck export preserves fields name, type, category, format, set_code, set_name, release_date, cards, sideboard, commander; full export array round-trips through import with ex…
**Reference screenshots:** 43 files starting `P14-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P14-after-local-commander-desktop.png, P14-after-local-commander-mobile.png, P14-after-local-detail-desktop.png, P14-after-local-detail-mobile.png` (and 39 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-45.md`.

**Complete checklist — tick every row you test (10 pass rows):**

- [ ] **P14-02** `[API]` **Embedded fixtures seed + CLI list/show + HTTP /api/decks** — Seed committed M21 fixture precon subset (4 real Standard precons: Hare Raising, Blue-Black, Red-White, Pirates) into SQLite only when empty; metadata, counts and source retained
- [ ] **P14-03** `[API]` **CLI dck/export/export-all --format dck + HTTP /api/decks/{id}/dck + migrate output tree** — Exact upstream .dck layout: formatted deck name header, Set: name (SET) uppercase, Release Date, blank line, count [card_set:number] Name lines, blank line, SB: and sideboard lines; path Preconstructed Decks/<type>/<SET>/<slug>.dck; format_deck_name lowercase + drops chars outside [a-z0-9 -] (including pre-existing underscores) + maps space/hyphen to _
- [ ] **P14-04** `[API]` **CLI export --format json / export-all --format json + HTTP /api/decks/{id}/json + /api/export?format=json** — JSON deck export preserves fields name, type, category, format, set_code, set_name, release_date, cards, sideboard, commander; full export array round-trips through import with exact JSON equality
- [ ] **P14-05** `[API]` **Deck records/JSON import-export + precon pool board=commander + HTTP /api/pool?board=commander** — commander list field validated, stored, exported in JSON and indexed per-deck/board; .dck output keeps observed upstream layout without a commander section; commander counts exposed in detail/pool
- [ ] **P14-06** `[API]` **SQLite deck metadata columns + CLI show/list filters + HTTP /api/decks?set= + dck path/header** — Preserve lowercase set_code and set_name/release_date/category/format; uppercase set code in .dck Set header and output directory; browse filter by set code case-insensitively
- [ ] **P14-07** `[CLI]` **Deck cards vs sideboard fields + SQLite deck_cards board + CLI/HTTP detail + .dck SB: section** — Main deck and sideboard split preserved and counted separately (entry counts and card counts); .dck writes main cards before blank line and SB: then sideboard cards; sideboard-only field indexed in precon pool
- [ ] **P14-08** `[API]` **CLI pool + HTTP /api/pool + UI /pool** — Precon-only card pool indexed from main/sideboard/commander rows of local precon decks with q name substring, deck selector and board filters, limit/offset pagination with total counts; no out-of-dataset cards added
- [ ] **P14-09** `[API]` **CLI list/search + HTTP /api/decks + embedded UI / and /decks** — Browse and search local precon decks by q (name/formatted name/set name/set code), type, set, format, category with limit/offset pagination and total counts; HTML browse UI with labeled search form, table and deck links
- [ ] **P14-10** `[API]` **CLI migrate/migrate --no-import/import/dck/export/parse-dck + HTTP POST /api/migrate + POST /api/parse-dck** — Convert upstream-shape JSON array (or {decks:[...]}) to .dck tree under out dir; missing required fields/malformed cards collected into error_decks.json array; optional DB import/provenance; --no-import only notes migration; .dck parse mapping back to JSON fields
- [ ] **P14-12** `[CLI]` **cargo build --release -p port-p14-deck-migration-tool + CLI --version/--data-dir/--headless + serve /healthz** — Single Rust binary with embedded migrations/assets/fixtures, bundled SQLite under --data-dir (WAL, 0600/0700), default ~/.local/share/mtg-ports/p14-deck-migration-tool, --headless CLI, serve HTTP, /healthz; no JVM/Node/Python/PHP/Ruby at runtime

**Out of scope — no action (3):**

- **P14-01** **CLI --import/import/migrate + HTTP POST /api/import + provenance.jsonl** — Full frozen precon dataset decks_v2.json (~1,694 decks) ingestion and SHA-256 provenance; user-supplied JSON import is implemented, but the upstream dataset itself is unlicensed and not redistributed _(BLOCKED: exact missing input = upstream 8ullyMaguire deck_migration_tool/decks_v2.json (1694 decks, 9.8 MB, repo/subproject has no LICENSE file, not committed). User import path, provenance hashing and validation verified with clean-room fixtures; no upstream…)_
- **P14-11** **Data policy / status endpoint / no network client** — Deliberately omit scraping and third-party dataset mirroring; only committed fixtures and user-supplied files/imports are accepted; no network flag, fetch loop or telemetry exists in the binary _(out-of-scope by data policy: scraping/third-party mirroring is intentionally not implemented (docs/PORT-ROADMAP.md data policy and docs/REFERENCE-PLATFORMS.md); status reports source_policy.scraping false/network false/third_party_mirror false; no network dep…)_
- **P14-13** **Byte-for-byte upstream dataset output comparison** — Exact byte-for-byte comparison of .dck/JSON exports against upstream outputs generated from decks_v2.json cannot be produced without the unlicensed upstream dataset/reference output tree; clean-room format behavior is p… _(BLOCKED: exact missing inputs = upstream 8ullyMaguire deck_migration_tool/decks_v2.json and its generated Preconstructed Decks/ + error_decks.json reference outputs (unlicensed, not committed, no upstream LICENSE). Clean-room behavior parity proven byte-for-b…)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P15 GoldfishScrape

**What it is:** Metagame and price pages from MTGGoldfish.

**Program:** `port-p15-goldfishscrape`

**Compare with:** Live: https://www.mtggoldfish.com/ (metagame and prices pages). Cloudflare may ask you to verify you are human; if blocked, use the checklist and screenshots. The local port is offline with fixture data.

**Start it:**

```sh
mkdir -p ~/mtg-test/p15
port-p15-goldfishscrape --headless --data-dir ~/mtg-test/p15 serve --addr 127.0.0.1:18115
```

Open **http://127.0.0.1:18115/** . The terminal stays open while you test.

**Matrix:** 10 rows — 7 to test (pass), 0 blocked, 3 out of scope.

**5-minute smoke test (do these first):**

- **P15-08** — Parse quantity shapes (4 Name, 4x Name, trailing quantity), Deck/Sideboard/Commander/SB: sections, # comments, (SET) collector and foil markers; reject malformed, empty and unsupp…
- **P15-06** — Imports require an explicit source mode (permitted-fixture, user-supplied, permitted-snapshot) via CLI --source or HTTP query; decklist and dataset import plus export/import round…
- **P15-04** — Parse permitted fixture decklists into deterministic mainboard/sideboard/commander card lists, name-to-quantity dicts, counts and canonical hash; deck/price/format pages compute c…
**Reference screenshots:** 47 files starting `P15-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P15-after-local-deck-detail-desktop.png, P15-after-local-deck-detail-mobile.png, P15-after-local-decks-desktop.png, P15-after-local-decks-mobile.png` (and 43 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-3.md`.

**Complete checklist — tick every row you test (7 pass rows):**

- [ ] **P15-04** `[Web UI]` **Decklist dict/normaliser for permitted fixtures** — Parse permitted fixture decklists into deterministic mainboard/sideboard/commander card lists, name-to-quantity dicts, counts and canonical hash; deck/price/format pages compute counts, legality, fixture prices and meta shares from the embedded corpus only
- [ ] **P15-05** `[App]` **clean_database() card-name cleanup rules** — Normalise unicode punctuation/whitespace/split separators, apply fixture aliases and canonical casing, merge duplicate rows, support dry-run/apply, stay idempotent and rewrite canonical raw_decklist on apply
- [ ] **P15-06** `[CLI]` **Explicit source mode/user-supplied importer** — Imports require an explicit source mode (permitted-fixture, user-supplied, permitted-snapshot) via CLI --source or HTTP query; decklist and dataset import plus export/import round-trip never use a default network source
- [ ] **P15-07** `[Data]` **M32 content-hash/provenance dedupe** — SHA-256 every embedded fixture seed and every import, append provenance.jsonl once, and dedupe repeated decklist/dataset payloads by unique imports.sha256 returning duplicate=true and inserted=0
- [ ] **P15-08** `[Web UI]` **M32 deterministic deck-list parser** — Parse quantity shapes (4 Name, 4x Name, trailing quantity), Deck/Sideboard/Commander/SB: sections, # comments, (SET) collector and foil markers; reject malformed, empty and unsupported-section input; canonical hash independent of line order
- [ ] **P15-09** `[CLI]` **No default network scraping; disabled sources refused by name** — No network client or default scraping; import refuses missing source with source_required, unknown URLs with unknown_source and mtggoldfish/aetherhub/mtgazone with source_disabled naming the source and terms reason
- [ ] **P15-10** `[CLI]` **No Python runtime; Rust single binary** — Single release binary embeds migrations, clean-room fixtures, own UI assets and shared port-ui assets; SQLite lives under --data-dir with 0600/0700 modes; --headless CLI, serve, /healthz, UI pages and provenance work from an empty data dir

**Out of scope — no action (3):**

- **P15-01** **MTGGoldfish decklist scraping (not portable: terms/robots)** — Live MTGGoldfish decklist scraping is out of scope because upstream terms/robots do not permit automated collection; source mode mtggoldfish is refused by name with source_disabled and no network client exists _(unit test asserts source_disabled for mtggoldfish and no database mutation; gate smoke asserts CLI failure containing source_disabled and HTTP 403 source_disabled; no live site is contacted)_
- **P15-02** **AetherHub decklist scraping (not portable)** — Live AetherHub decklist scraping is out of scope because upstream terms/robots do not permit automated collection; source mode aetherhub is refused by name with source_disabled and no network client exists _(unit test asserts source_disabled for aetherhub and no database mutation; /api/sources lists aetherhub disabled with reason; no live site is contacted)_
- **P15-03** **MtgaZone decklist scraping (not portable)** — Live MtgaZone decklist scraping is out of scope because upstream terms/robots do not permit automated collection; source mode mtgazone is refused by name with source_disabled and no network client exists _(unit test asserts source_disabled for mtgazone and no database mutation; /api/sources lists mtgazone disabled with reason; no live site is contacted)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P16 validator-badaro

**What it is:** Deck validator and card list checker (light, simple page).

**Program:** `port-p16-validator-badaro`

**Compare with:** Live: https://badaro.github.io/validator/ — compare the light theme, title/instructions and validation result messages.

**Start it:**

```sh
mkdir -p ~/mtg-test/p16
port-p16-validator-badaro --headless --data-dir ~/mtg-test/p16 serve --addr 127.0.0.1:18116
```

Open **http://127.0.0.1:18116/** . The terminal stays open while you test.

**Matrix:** 10 rows — 9 to test (pass), 0 blocked, 1 out of scope.

**5-minute smoke test (do these first):**

- **P16-06** — Embedded single-page UI served at / matching the observed original light page: blue gradient navbar with 🐴 MTG Deck Validator title, white body, blue Format:/Card List:/Result: la…
- **P16-10** — Original-style card-list check accepts optional count prefixes (4 Name, 4x Name, 04 Name) or bare lines, ignores quantities, deck size, copy limits and sideboards, strips parenthe…
- **P16-02** — A card is in a format when any printing's set code is in the format set list; explicit decklist set annotations are checked for a known printing and membership; unknown cards stay…
**Reference screenshots:** 15 files starting `P16-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P16-after-local-main-desktop.png, P16-after-local-main-mobile.png, P16-after-local-mixed-view-desktop.png, P16-after-local-mixed-view-mobile.png` (and 11 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-18.md`.

**Complete checklist — tick every row you test (9 pass rows):**

- [ ] **P16-01** `[CLI]` **format fixtures CLI+HTTP** — Static nostalgia format definitions hold legal set lists, banned/restricted lists and deck rules (min maindeck, max copies, max sideboard, singleton, basic-land exemption); embedded fixtures seed empty data dirs and format show exposes counts and SHA-256
- [ ] **P16-02** `[CLI]` **CLI+HTTP card membership** — A card is in a format when any printing's set code is in the format set list; explicit decklist set annotations are checked for a known printing and membership; unknown cards stay distinct from out-of-format cards
- [ ] **P16-03** `[App]` **static list validation** — Banned cards fail validation with reason banned regardless of printing; restricted and singleton lists limit copies; set-list membership validation rejects cards with no legal printing; basic lands are exempt from copy limits
- [ ] **P16-04** `[CLI]` **CLI+HTTP decklist parser** — Parse count-prefix lines (4 Name, 2x Name), suffix lines (Name x4, Name 4), comments (#, //), Deck/Main/Sideboard/Commander headers, and trailing (SET) with optional collector number; reject malformed lines, zero quantities and empty lists with line-numbered bad_decklist errors
- [ ] **P16-05** `[CLI]` **CLI+HTTP per-card verdict** — Every unique card receives legal bool, total/board quantities, reason codes (unknown_card, banned, restricted, too_many_copies, singleton_violation, not_in_format, printing_not_in_format, unknown_printing), human-readable messages, printings and legal printings; deck-level errors report deck_too_small, deck_too_large and sideboard_too_large
- [ ] **P16-06** `[Web UI]` **embedded local web UI** — Embedded single-page UI served at / matching the observed original light page: blue gradient navbar with 🐴 MTG Deck Validator title, white body, blue Format:/Card List:/Result: labels, full-width format select, 15-row card-list textarea, read-only result textarea and full-width Validate button, responsive 390px layout, accessible focus styles and labels, with local port tools (card check, format import, loaded-format table, JSON/provenance/health links) in a secondary section; rust-embed assets plus shared port-ui asset fallback
- [ ] **P16-07** `[CLI]` **CLI+HTTP format definition import** — Import user-supplied format definition JSON files or HTTP definitions with required id/sets, normalized uppercase set codes, deduped banned/restricted lists, rule defaults, validation rejection of malformed definitions, SHA-256 hashing, upsert persistence and provenance import-format:* record
- [ ] **P16-08** `[Data]` **clean-room data policy** — No upstream source, scripts, HTML/JS or JSON files are copied or fetched at runtime; embedded fixtures are hand-written rules/format facts, card data is a small sample catalogue, user imports are hashed and recorded in provenance.jsonl; NOTICE.md documents clean-room attribution
- [ ] **P16-10** `[Web UI]` **HTTP+UI card-list validation** — Original-style card-list check accepts optional count prefixes (4 Name, 4x Name, 04 Name) or bare lines, ignores quantities, deck size, copy limits and sideboards, strips parenthetical annotations such as (4ED), skips # comments and blank lines, matches names case-insensitively, preserves the input name casing in messages, reports '<name> is banned in this format' / '<name> is not part of this format' per line in order, 'Card list is empty' for empty/comment-only lists and 'No errors found in this card list' when clean

**Out of scope — no action (1):**

- **P16-09** **exact upstream UI/API parity** — Exact upstream page markup, route map, request/response byte shapes and fixtures cannot be verified from the available README-only reference; the port ships a documented clean-room CLI/API/UI instead of claiming exact u… _(P16 inventory and REFERENCE-PLATFORMS mark Badaro/validator as README-only (no source clone or committed upstream response fixture in this workspace); exact parity requires the upstream UI/API source or captured response fixtures as explicit input)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P17 mtg-mcp-server

**What it is:** MCP server for AI assistants: tools, prompts and resources for Magic data.

**Program:** `port-p17-mtg-mcp-server`

**Compare with:** Hosted original endpoint: https://mtg-mcp-server.fastmcp.app/mcp; docs: https://github.com/j4th/mtg-mcp-server. The original has no web UI; compare the tool/prompt/resource lists and JSON-RPC responses, or use the port's demo page and checklist.

**Start it:**

```sh
mkdir -p ~/mtg-test/p17
port-p17-mtg-mcp-server --headless --data-dir ~/mtg-test/p17 serve --addr 127.0.0.1:18117
```

Open **http://127.0.0.1:18117/** . The terminal stays open while you test.

**Matrix:** 26 rows — 17 to test (pass), 0 blocked, 9 out of scope.

**5-minute smoke test (do these first):**

- **P17-18** — Format rules table (min deck, sideboard cap, copy limit, singleton, colour identity, restricted-as-one, aliases) plus per-card legality, ban list and format search
- **P17-07** — 19 prompts with exact upstream names, descriptions and required/optional arguments; prompts/list and prompts/get render messages from local guidance without copying upstream promp…
- **P17-08** — 2 static resources (mtg://rules/keywords, mtg://rules/sections) and 19 provider-prefixed mtg:// resource templates (scryfall set/card/rulings, spellbook combo, draft ratings/signa…
**Reference screenshots:** 7 files starting `P17-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P17-after-local-ui-desktop.png, P17-after-local-ui-mobile.png, P17-after-local-ui-toolcall-desktop.png, P17-before-local-ui-desktop.png` (and 3 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-28.md`.

**Complete checklist — tick every row you test (17 pass rows):**

- [ ] **P17-01** `[API]` **MCP transport** — Single Rust MCP server binary with stdio (default) and streamable HTTP POST /mcp JSON-RPC transport, initialize/tools/prompts/resources methods with listChanged capabilities, isError result for unknown tools, -32602 Invalid request parameters for unknown methods and embedded UI
- [ ] **P17-02** `[CLI]` **provider lifecycle** — Per-source Rust provider modules (providers.rs/workflows.rs/tools.rs) with startup lifespan that opens SQLite under --data-dir, applies embedded migrations and seeds embedded fixtures idempotently
- [ ] **P17-03** `[CLI]` **cache and feature flags** — Per-provider TTL cache (cards 24h, searches 1h, bulk 12h, combos 24h, draft 4h, EDHREC 24h, Moxfield 4h, Spicerack 4h, Goldfish 6h, rules 7d) and MTG_MCP_ENABLE_* / DISABLE_CACHE flags mapping to upstream env names
- [ ] **P17-04** `[Data]` **provider metadata** — Provider attribution and source metadata on every result: _provenance object, Data Sources footer, licence/network=false, NOTICE sha and SHA-256 fixture entries in <data-dir>/provenance.jsonl
- [ ] **P17-05** `[Web UI]` **tool metadata and output format** — Tool annotations (readOnlyHint/idempotentHint/openWorldHint only), domain tags (_meta.provider/tags plus _meta.fastmcp.tags) and response_format detailed|concise parameter with slim card/rating/EDHREC/combo payloads
- [ ] **P17-06** `[App]` **composed workflows** — Composed workflow tools over local providers (commander, deck analysis/validation, draft/limited, constructed metagame and sideboard planning) implemented in workflows.rs
- [ ] **P17-07** `[Web UI]` **prompts catalogue** — 19 prompts with exact upstream names, descriptions and required/optional arguments; prompts/list and prompts/get render messages from local guidance without copying upstream prompt text
- [ ] **P17-08** `[Web UI]` **resources catalogue** — 2 static resources (mtg://rules/keywords, mtg://rules/sections) and 19 provider-prefixed mtg:// resource templates (scryfall set/card/rulings, spellbook combo, draft ratings/signals, edhrec commander staples, moxfield deck, bulk format legal-cards/banned, bulk card formats/similar/card-data, spicerack tournament recent, goldfish metagame, rules number/glossary, theme, tribe staples) with text/plain contents; legacy short URI aliases still resolve
- [ ] **P17-09** `[Data]` **tools catalogue** — 69 tools across 13 domains (local ping, 6 Scryfall, 9 bulk, 4 Spellbook, 2 draft, 2 EDHREC, 4 Moxfield, 3 Spicerack, 4 Goldfish, 29 workflows, 5 rules) with upstream tool names and measured input schemas (bulk_format_legality cards[], rules_lookup query/section, bulk_format_search/random/similar filters, whats_new set_code/format/limit, staples limit, spicerack format/num_days, optional defaults null, no response_format on draft_archetype_stats/moxfield_decklist/spellbook detail tools)
- [ ] **P17-10** `[Web UI]` **Scryfall provider** — Scryfall-shaped lookup surface: search_cards query grammar, card_details fuzzy/exact, card_price, card_rulings, set_info, whats_new over the P01-derived local card/set/ruling fixture
- [ ] **P17-18** `[Web UI]` **format rules and legalities** — Format rules table (min deck, sideboard cap, copy limit, singleton, colour identity, restricted-as-one, aliases) plus per-card legality, ban list and format search
- [ ] **P17-19** `[App]` **decklist parser** — Decklist parsing of qty/name, bare names, sideboard separation, SB: prefixes, comments and unresolved cards
- [ ] **P17-20** `[Web UI]` **mana and colour helpers** — Mana pip counting, colour identity parsing (guild/shard names and letters), colour-identity subset checks and land-count suggestions (60-card and Commander formulas)
- [ ] **P17-21** `[App]` **deck analysis and Goldfish helpers** — Deck analysis (curve, pips, combos, bracket, price, lowest-synergy cards), archetype comparison/price computation and metagame tiering (T1 >10%, T2 3-10%, T3 <3%)
- [ ] **P17-22** `[Web UI]` **draft helpers** — Draft pack picks, set overview, signal reads, draft log grading and sealed pool builds over local draft fixtures
- [ ] **P17-25** `[Data]` **single binary runtime** — No Python/Node/JVM runtime; one Rust binary with embedded migrations, fixtures, NOTICE and UI assets deployable by copy
- [ ] **P17-26** `[Data]` **MCP schema and names** — Exact MCP tool names/input schemas, annotations, prompt names/args and 19 canonical provider-prefixed resource URI templates plus 2 static resources matched against upstream live black-box catalogue

**Out of scope — no action (9):**

- **P17-11** **Scryfall bulk provider** — Full Scryfall bulk in-memory lookup parity (all Oracle cards, non-playable layout filtering, 12h refresh equivalent) _(Missing input: committed full Scryfall bulk snapshot (oracle-cards/all-cards JSON with permission to redistribute) and refresh licence; only the 11-card P01-derived fixture is embedded. The 9 bulk_* tools are implemented, flagged and tested against that local…)_
- **P17-12** **Commander Spellbook provider** — Commander Spellbook combo lookup, combo details, decklist combo detection and bracket estimation _(Missing input: permitted Commander Spellbook combo snapshot/export from backend.commanderspellbook.com committed as a fixture; fixtures/combos.json contains 3 clearly labelled synthetic combos used to verify behaviour and is not Spellbook data. Live provider…)_
- **P17-13** **17Lands provider** — 17Lands card ratings, archetype win rates, pack-pick/signal/grade helpers and sealed pool building _(Missing input: committed 17Lands card_ratings/CSV dataset with permission or a user-supplied import; fixtures/draft.json is a synthetic demo set (8 ratings, 4 archetypes) used for local tests and is not 17Lands data. No undocumented endpoint is called)_
- **P17-14** **EDHREC provider** — EDHREC commander staples and per-card synergy/inclusion statistics with flag _(Missing input: permitted EDHREC commander staple snapshot (EDHREC has no official API and reverse-engineered endpoints are not fetched/scraped); fixtures/edhrec.json is a synthetic 2-commander, 8-row sample used for local tests)_
- **P17-15** **Moxfield provider** — Moxfield decklist/deck info/search/user decks keyed by deck ID or URL with feature flag _(Missing input: written permission or user-supplied Moxfield export / committed public deck snapshot; fixtures/moxfield.json is a synthetic 3-deck sample, no reverse-engineered Moxfield endpoint is called and no bulk fetch is implemented)_
- **P17-16** **Spicerack provider** — Spicerack recent tournaments, standings and format decklists with feature flag _(Missing input: permitted Spicerack public API export snapshot (api.spicerack.gg export-decklists) or user-supplied export committed as a fixture; fixtures/spicerack.json is a synthetic 3-tournament sample, no live API call is made)_
- **P17-17** **MTGGoldfish provider** — MTGGoldfish metagame, archetype decklist, format staples and deck price estimates with flag; never scrapes MTGGoldfish _(Missing input: committed/permitted metagame snapshot (MTGGoldfish has no JSON API and HTML scraping is prohibited); fixtures/goldfish.json is a synthetic 2-format metagame sample used by local tests and card prices are computed from the local card fixture)_
- **P17-23** **local-first and optional remote providers** — Local catalogue first with feature flags and explicit local-fixture provenance; optional remote provider fetching parity behind flags _(Missing input: network access permission and approved provider credentials/terms for Scryfall, Spellbook, 17Lands, EDHREC, Moxfield, Spicerack and MTGGoldfish. Local-first catalogue, flags, caching and provenance are implemented and pass, but optional remote…)_
- **P17-24** **provider failure semantics** — Provider failure/timeout/rate-limit/Retry-After and retry/backoff structured-log parity _(Missing input: live provider endpoints and network permission to exercise real timeout/429/Retry-After/backoff behaviour; this port performs no network I/O. Local provider_disabled and validation errors use structured JSON envelopes and JSON-RPC error codes,…)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P18 deckscraper

**What it is:** Command-line tool that scrapes deck lists and writes JSON/CSV files.

**Program:** `port-p18-deckscraper`

**Compare with:** Original is a Java CLI: https://github.com/ynvaser/deckscraper (release zip) — no original web UI. Compare CLI options, folder layout and outputs; if you don't want to run Java, use the checklist and screenshots.

**Start it:**

```sh
mkdir -p ~/mtg-test/p18
port-p18-deckscraper --headless --data-dir ~/mtg-test/p18 serve --addr 127.0.0.1:18118
```

Open **http://127.0.0.1:18118/** . The terminal stays open while you test.

**Matrix:** 19 rows — 17 to test (pass), 0 blocked, 2 out of scope.

**5-minute smoke test (do these first):**

- **P18-19** — Read collection files from --input-dir (default input), parse observed config keys (normalDeckThreshold, monthsToLookBack, skipNormalDeckLookup, maxLands, averageDeckThreshold, se…
- **P18-01** — Detect and parse the six named export header shapes plus generic count/amount/quantity/qty with name/card_name/card headers and plain qty/name lines; skip comments/blank rows, sum…
- **P18-16** — Verbs import-collection/import-corpus/reverse/report/average/collections/decks/cubes/cache/sources/stats/provenance/export/serve; global --data-dir/--headless/--import/--export/--…
**Reference screenshots:** 15 files starting `P18-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P18-after-local-decks-desktop.png, P18-after-local-decks-mobile.png, P18-after-local-error-desktop.png, P18-after-local-home-desktop.png` (and 11 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-38.md`.

**Complete checklist — tick every row you test (17 pass rows):**

- [ ] **P18-01** `[CLI]` **CLI+HTTP collection import and reverse input** — Detect and parse the six named export header shapes plus generic count/amount/quantity/qty with name/card_name/card headers and plain qty/name lines; skip comments/blank rows, sum duplicate names, support explicit --collection-format and reject unknown formats
- [ ] **P18-02** `[CLI]` **CLI+HTTP import-corpus/export, embedded fixture seeding** — Seed embedded reachable corpus when empty; validate user corpus JSON (schema, ids, non-empty cards, positive qty, cube visibility); upsert decks/cubes/prices; export/import round-trip; SHA-256 provenance per input
- [ ] **P18-03** `[CLI]` **CLI+HTTP reverse search owned_pct** — owned_pct = owned_required/required*100 rounded to one decimal with owned capped at needed; required==0 yields 100.0; basic lands excluded from the owned denominator
- [ ] **P18-04** `[CLI]` **CLI+HTTP reverse search missing/basics fields** — Compute missing copies per non-basic card, complete flag, basics_excluded and cards_total separately, per-card owned/needed/missing cost lines; never cost unpriced missing cards as zero
- [ ] **P18-05** `[CLI]` **CLI+HTTP --min-owned-pct filter** — Inclusive minimum on one-decimal rounded owned_pct; 80.0 passes an 80.0 threshold, 80.1 excludes it; reject non-finite or out-of-range values
- [ ] **P18-06** `[CLI]` **CLI+HTTP --max-missing/--budget-cents/--price-cap-cents** — Inclusive max missing count; inclusive budget on costed missing total with unpriced candidates excluded; optional per-card printing price cap turns over-cap cards unpriced
- [ ] **P18-07** `[CLI]` **CLI+HTTP --commander filter and grouping input** — Case-insensitive exact commander match by deck commander field or a card in the deck; partial commander names do not match; filtered decks stay commander-grouped
- [ ] **P18-08** `[CLI]` **CLI+HTTP `_average` JSON/text/CSV and average verb** — Per-commander average deck (inclusion >= min_inclusion default 0.5, rounded average qty) scored for ownership/missing/cost, filtered by same thresholds; emitted as `_average` array and average command
- [ ] **P18-09** `[CLI]` **CLI+HTTP `_cube` JSON/text/CSV and cube visibility filter** — Cube candidate corpus with required/owned_pct/missing/basics/cost fields, visibility public|owned|private; default public+owned, private excluded, explicit public/owned/all filter, `_cube` output array
- [ ] **P18-10** `[CLI]` **CLI+HTTP groups map, text/CSV grouping, embedded web UI** — Group deck hits by commander in JSON groups, text [commander] sections and CSV group column; embedded UI renders accessible filter form and commander-grouped deck tables plus _average/_cube tables
- [ ] **P18-11** `[CLI]` **CLI+HTTP cache status/refresh/clear and source registry** — Disk cache under <data-dir>/cache for permitted sources only (fixture,user_import) with sha256/bytes/provenance; EDHREC/CubeCobra marked disabled and refused by name; status and clear supported
- [ ] **P18-14** `[CLI]` **CLI+HTTP cube corpus and collection storage** — Candidate cubes carry public|owned|private visibility and are included only per visibility filter (public/owned by default); user corpus import and stored collections (counts + raw CSV) feed reverse queries by collection_id
- [ ] **P18-15** `[CLI]` **CLI text/CSV/JSON reports and --out** — reverse --format json|text|csv, report default text, average default json, --out FILE writes report and returns size/sha-free metadata; text has Collection/Filters/Decks/_Average/_Cube sections; CSV has 14 columns for deck/average/cube rows
- [ ] **P18-16** `[CLI]` **Clap CLI verbs/flags and exit codes** — Verbs import-collection/import-corpus/reverse/report/average/collections/decks/cubes/cache/sources/stats/provenance/export/serve; global --data-dir/--headless/--import/--export/--version; exit 0 success, 1 runtime/validation/source refusal, 2 usage error
- [ ] **P18-17** `[CLI]` **Rust single binary port-p18-deckscraper** — Single Rust binary with axum/tokio/rusqlite/rust-embed/port-core/port-ui, embedded migration/assets/fixtures, SQLite WAL/foreign keys/0600 under --data-dir, no JVM/Python/Node runtime
- [ ] **P18-18** `[CLI]` **Documented local HTTP extension + embedded UI** — Upstream is a CLI; port adds documented JSON API: /healthz, /provenance, /api/reverse, /api/average, /api/collection, /api/corpus, /api/cache(+refresh), /api/collections, /api/decks, /api/cubes, /api/sources, /api/stats, /api/export, /api/sample-collection and embedded UI, with 400 bad_query/bad_request/source_refused and 404 not_found envelopes
- [ ] **P18-19** `[CLI]` **CLI batch verb + application.properties + output folder tree** — Read collection files from --input-dir (default input), parse observed config keys (normalDeckThreshold, monthsToLookBack, skipNormalDeckLookup, maxLands, averageDeckThreshold, searchUnownedCommanders, skipCubeLookup, cubeThreshold, popularCubeFollowerCount, ownAllLands, minCubeCardCount, disableNormalDecks, disableAverageDecks, disableCubes), and write output/<commander>/<pct>_<hash>.txt, output/_average/<pct>_<label>_<hash>.txt, output/_cube/<pct>_<name>_<id>.txt; empty input refuses with the observed message

**Out of scope — no action (2):**

- **P18-12** **out-of-scope source policy** — Would fetch/scrape EDHREC decks; deliberately not implemented: no scraping code or network calls, source edhrec permission mode disabled and refused with source_refused _(Deliberately out of scope by docs/FORMAT-RULESETS.md 8a (EDHREC statistics-only, never a deck source); source registry marks edhrec disabled; CLI cache --refresh edhrec and POST /api/cache/refresh refuse with source_refused; NOTICE documents policy)_
- **P18-13** **out-of-scope source policy** — Would fetch/scrape CubeCobra cubes; deliberately not implemented: no scraping code or network calls, source cubecobra permission mode disabled and refused with source_refused _(Deliberately out of scope by docs/FORMAT-RULESETS.md 8a and P18 inventory; source registry marks cubecobra disabled; CLI/HTTP cache refresh refuses with source_refused; NOTICE documents policy)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P19 MTG Desktop Companion

**What it is:** Collection and deck manager with a bundled web UI.

**Program:** `port-p19-mtgdesktopcompanion`

**Compare with:** Original is the MtgDesktopCompanion desktop app (https://github.com/nicho92/MtgDesktopCompanion); its own Web UI Server ran on port 18080. Compare the dark-sidebar dashboard pages and collection/deck workflows; otherwise use the checklist/screenshots.

**Start it:**

```sh
mkdir -p ~/mtg-test/p19
port-p19-mtgdesktopcompanion --headless --data-dir ~/mtg-test/p19 serve --addr 127.0.0.1:18119
```

Open **http://127.0.0.1:18119/** . The terminal stays open while you test.

**Matrix:** 17 rows — 16 to test (pass), 0 blocked, 1 out of scope.

**5-minute smoke test (do these first):**

- **P19-02** — Foil and etched are distinct collection rows from normal; condition normalized NM/LP/MP/HP/DM and part of the unique key; invalid values refused
- **P19-04** — Auto-detect and parse MTGA, MTGO text, Moxfield CSV and plain text; render back MTGA/MTGO/Moxfield/plain; resolve prints against catalogue and refuse unknown cards
- **P19-15** — Keyboard workflow (/ search, g then c/d/p/w/s/t/h/a navigation, n new deck, Escape clear), labels/aria-live/skip-link/focus-visible styling; native Swing window chrome is not repr…
**Reference screenshots:** 27 files starting `P19-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P19-after-local-collection-desktop.png, P19-after-local-collection-mobile-nav.png, P19-after-local-collection-mobile.png, P19-after-local-decks-desktop.png` (and 23 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-11.md`.

**Complete checklist — tick every row you test (16 pass rows):**

- [ ] **P19-01** `[API]` **CLI collection/stock/wishlist + SQLite + /api/collection,/api/stock** — Collection and stock CRUD with conditions/finishes, upsert on identical key, remove, wishlist rows, persisted in --data-dir SQLite
- [ ] **P19-02** `[App]` **collection_items/stock_items/wishlist_items/deck_cards + CSV import/export** — Foil and etched are distinct collection rows from normal; condition normalized NM/LP/MP/HP/DM and part of the unique key; invalid values refused
- [ ] **P19-03** `[API]` **CLI deck create/add/remove/list/show + /api/decks** — Constructed and sealed deck records with commander, board classification (main/side/commander), card printing resolution and CRUD
- [ ] **P19-04** `[API]` **CLI deck import/export + /api/decks/import + deck export API** — Auto-detect and parse MTGA, MTGO text, Moxfield CSV and plain text; render back MTGA/MTGO/Moxfield/plain; resolve prints against catalogue and refuse unknown cards
- [ ] **P19-05** `[API]` **CLI dashboard + /api/dashboard + /dashboard UI** — Vendor price valuation for collection, stock, wishlist and decks; per-vendor totals, cheapest-currency mix, missing finish/vendor prices reported not zero-costed
- [ ] **P19-06** `[API]` **CLI alerts create/list/evaluate/delete + /api/alerts + /api/alerts/evaluate** — Threshold alerts above/below per card/set/vendor, crossing-state firing, re-arm on recross, missing price reported, triggered persistence
- [ ] **P19-07** `[API]` **serve + embedded assets + 57 routes incl /healthz /api/*** — Single-binary embedded UI and JSON API with health, provenance, collection/deck/price/search/sealed/store/trade endpoints; 400 bad_query/bad_request/source_refused and 404 not_found envelopes
- [ ] **P19-08** `[API]` **same HTTP server endpoints /api/collection /api/store /api/store/orders /api/trades; CLI store/trades** — Collection, store listing/order and trade proposal workflow exposed through local JSON endpoints and CLI (one embedded server replaces three Java servers; documented extension)
- [ ] **P19-09** `[API]` **providers list/enable/disable/run + /api/providers + fixtures/providers.json** — Provider registry across cards/cache/notifications/shops/dashboards kinds with manifests, enable/disable, local run for fixture cards/cache/notifications/shop/dashboards; network providers disabled and refused
- [ ] **P19-10** `[API]` **CLI search/card + /api/search /api/cards + /search UI** — Catalogue search grammar name/type/set/rarity/color/identity/cmc/text with quoted phrases, comparators, pagination, and card detail with vendor prices
- [ ] **P19-11** `[API]` **CLI wishlist/stock + /api/wishlist /api/stock + UI** — Wishlist and stock CRUD with foil/etched/condition, quantity, target/ask price, notes, persistence
- [ ] **P19-12** `[API]` **CLI deck stats/legality + /api/decks/{id}/stats /legality + UI** — Deck stats (counts, lands, creatures, spells, average cmc, curve buckets, types, colors) and format legality (deck size, copy limit, basic-land exemption, allowed sets, banned list, commander, color identity, sideboard size)
- [ ] **P19-13** `[API]` **CLI sealed generate/build + /api/sealed/generate /api/sealed/build + UI** — Deterministic seeded booster generation (10 non-land commons, 3 uncommons, 1 rare/mythic, 1 land) and 40-card/available sealed build plan persisted as deck
- [ ] **P19-14** `[API]` **CLI accounts/store/trades + /api/accounts /api/store /api/trades + UI** — Local accounts with deterministic tokens, stock listings priced from ask or catalogue, store orders decrement/deplete stock, trade proposals with catalogue validation accept/reject
- [ ] **P19-15** `[Web UI]` **embedded browser UI at / with accessible forms, tables, keyboard shortcuts** — Keyboard workflow (/ search, g then c/d/p/w/s/t/h/a navigation, n new deck, Escape clear), labels/aria-live/skip-link/focus-visible styling; native Swing window chrome is not reproduced (clean-room no upstream assets)
- [ ] **P19-16** `[CLI]` **cargo build --release -p port-p19-mtgdesktopcompanion; target/release/port-p19-mtgdesktopcompanion** — One self-contained binary owning embedded migrations/assets/fixtures, SQLite under --data-dir, CLI and serve; no JVM/Node/Python/DB server needed

**Out of scope — no action (1):**

- **P19-17** **upstream external plugin archive/import API** — Exact upstream plugin archive format and import API are not defined in the feature inventory and no clean-room schema/fixture is available; port refuses undocumented plugin archives instead of inventing data _(blocked: upstream plugin import API/schema + sample plugin fixture not defined in P19 inventory; no schema copied; local fixtures/providers.json registry is documented extension only)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P20 mtgap (MTG Arena Tool)

**What it is:** MTG Arena collection, deck, match history and draft tracker.

**Program:** `port-p20-mtgap`

**Compare with:** Original web app: https://app.mtgatool.com/ (login / continue offline) and the packaged desktop app mtgatool-desktop 7.2.4. Compare the dark shell and Home/Decks/History/Collection/Settings tabs; local port uses fixture data.

**Start it:**

```sh
mkdir -p ~/mtg-test/p20
port-p20-mtgap --headless --data-dir ~/mtg-test/p20 serve --addr 127.0.0.1:18120
```

Open **http://127.0.0.1:18120/** . The terminal stays open while you test.

**Matrix:** 17 rows — 8 to test (pass), 0 blocked, 9 out of scope.

**5-minute smoke test (do these first):**

- **P20-01** — Parse Player.log-shaped lines containing JSON records; unwrap nested JSON strings in Payload/request fields; accept direct InventoryInfo/DeckSummaries/MatchGameRoomStateChangedEve…
- **P20-06** — Parse DeckSummaries DeckId/Name/CardsMain1/CardsSideboard (pair, object and map card shapes); import deck lists from JSON or N Name text (Nx, printing suffix, Deck/Main/Sideboard…
- **P20-02** — InventoryInfo Cards map grpId->copies replaces the collection snapshot; resolve names via explicit grp map/catalog; unmapped grpIds stay numeric in unresolved_grp_ids; never inven…
**Reference screenshots:** 35 files starting `P20-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P20-after-local-collection-desktop.png, P20-after-local-collection-mobile.png, P20-after-local-deck-detail-desktop.png, P20-after-local-decks-deckbuild-desktop.png` (and 31 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-20.md`.

**Complete checklist — tick every row you test (8 pass rows):**

- [ ] **P20-01** `[API]` **CLI import-log/--import + HTTP POST /api/import-log** — Parse Player.log-shaped lines containing JSON records; unwrap nested JSON strings in Payload/request fields; accept direct InventoryInfo/DeckSummaries/MatchGameRoomStateChangedEvent objects; skip non-JSON lines; reject empty/unrecognized logs with bad_log
- [ ] **P20-02** `[API]` **CLI collection + HTTP GET /api/collection, log import** — InventoryInfo Cards map grpId->copies replaces the collection snapshot; resolve names via explicit grp map/catalog; unmapped grpIds stay numeric in unresolved_grp_ids; never invent names
- [ ] **P20-03** `[API]` **CLI wildcards + HTTP GET /api/wildcards; collection payload** — Parse WildCard/WildCards tiers Common/Uncommon/Rare/Mythic quantities from the latest InventoryInfo snapshot; canonical tier names; expose map and total
- [ ] **P20-04** `[API]` **CLI boosters (alias inventory) + HTTP GET /api/boosters; collection payload** — Parse Boosters array/map entries (SetCode/Count, uppercase set codes) and VaultProgress/Vault numeric or object progress from the latest InventoryInfo; expose per-set counts, total and vault_progress
- [ ] **P20-06** `[API]` **CLI decks/deck/import-deck + HTTP GET /api/decks, /api/decks/{id}, POST /api/import-deck** — Parse DeckSummaries DeckId/Name/CardsMain1/CardsSideboard (pair, object and map card shapes); import deck lists from JSON or N Name text (Nx, printing suffix, Deck/Main/Sideboard headers); reject unknown card names and empty/zero decks with bad_deck; upsert decks by id
- [ ] **P20-07** `[API]` **CLI matches + HTTP GET /api/matches; log import** — Import completed MatchGameRoomStateChangedEvent records only (MatchCompleted / MatchGameRoomStateType_MatchCompleted); dedupe by matchId inside a log and across imports (INSERT OR IGNORE); winningTeamId 1 win / 2 loss / other draw; ignore non-completed states
- [ ] **P20-09** `[API]` **CLI deckbuild + HTTP POST /api/deckbuild** — Compute owned/missing copies per card allocating collection main-first then sideboard; exclude basic lands from wildcard cost (basics_needed); build per-rarity wildcard plan with shortfall/craftable against tracked wildcards; unknown grpIds stay unresolved; suggest owned non-basic cards not in the deck; coverage percentage rounded to one decimal
- [ ] **P20-17** `[CLI]` **CLI + serve + /healthz + embedded UI + provenance** — Single Rust binary builds with shared port-core/port-ui, axum/tokio/rusqlite/rust-embed and embedded migrations/assets/fixtures; SQLite WAL/foreign keys/0600 under --data-dir; 0700 data dir; provenance.jsonl SHA-256 per import; runs on Linux without Windows/MTGA/Electron/Node/JVM/Python runtime

**Out of scope — no action (9):**

- **P20-05** **CLI import-log / --import + HTTP POST /api/import-log** — Deliberately no filesystem watcher or background tail; the user imports a Player.log file or text snapshot explicitly _(Out of scope per inventory row 5: portable single-binary port uses explicit import-log; no watcher/daemon; documented in crates/port-p20-mtgap/NOTICE.md)_
- **P20-08** **none (draft events skipped during log parsing)** — Draft log events are not parsed or stored; no draft tables, routes or CLI verbs _(Out of scope per inventory row 8: port stores collection/wildcards/boosters/decks/matches only; draft history import deliberately omitted, documented in NOTICE.md)_
- **P20-10** **none** — No overlay window, match/draft live display or in-game help _(Out of scope per inventory row 10: desktop overlay and Windows helper binaries deliberately not ported; documented in NOTICE.md)_
- **P20-11** **local CLI/HTTP stats and matches only** — No remote upload or sharing; all data remains in local SQLite; no network client or telemetry _(Out of scope per inventory row 11: local-only port exposes /api/matches and /stats, has no upload/sharing endpoints and health reports network disabled; documented in NOTICE.md)_
- **P20-12** **none** — No account login, token or remote sync; logs, decks and maps are user-supplied files _(Out of scope per inventory row 12: no account/auth tables or routes; documented in NOTICE.md)_
- **P20-13** **none (explicit file path/body required)** — No OS-specific Player.log discovery; import-log takes an explicit path and HTTP import-log requires log text _(Out of scope per inventory row 13: auto-detect UX omitted; explicit import-log file / POST /api/import-log body; documented in NOTICE.md)_
- **P20-14** **single local store under --data-dir** — One collection/deck/match store per data dir; no account switching _(Out of scope per inventory row 14: single-store schema without account tables; documented in NOTICE.md)_
- **P20-15** **none** — No global hotkeys, window locating or overlay helper processes _(Out of scope per inventory row 15: no Electron/Windows helper binaries or hotkey code; documented in NOTICE.md)_
- **P20-16** **none** — No auto-updater or MTGA client compatibility shim; parser accepts documented log record variants only _(Out of scope per inventory row 16: no update/network code; documented in NOTICE.md)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P21 mtgtools

**What it is:** Magic analysis library/tools for prices, decks and images.

**Program:** `port-p21-mtgtools`

**Compare with:** Original is a Python package (PyPI mtgtools 0.9.72); it has no web UI and no command-line entry point. Compare documented behaviours against the checklist; the port adds a web page for the same functions.

**Start it:**

```sh
mkdir -p ~/mtg-test/p21
port-p21-mtgtools --headless --data-dir ~/mtg-test/p21 serve --addr 127.0.0.1:18121
```

Open **http://127.0.0.1:18121/** . The terminal stays open while you test.

**Matrix:** 14 rows — 6 to test (pass), 1 blocked, 7 out of scope.

**5-minute smoke test (do these first):**

- **P21-04** — Read deck file or --text; ignore // comments and blanks; parse quantity, name, (set)/[set] before or after name with optional collector number, SB: sideboard lines; unknown lines…
- **P21-07** — Parse deck/list text or load saved list id; resolve PNG card images; nearest-neighbor scale to 745x1040*scaling_factor; place 3x3 per 2480x3508 A4 page in margins with optional 1p…
- **P21-02** — Loose where matches ANY argument (case-insensitive substring for strings, value>=attribute for numerics, element intersection for color lists); exact where_exactly matches ALL arg…
**Reference screenshots:** 35 files starting `P21-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P21-after-local-deck-desktop.png, P21-after-local-deck-mobile.png, P21-after-local-home-desktop.png, P21-after-local-home-mobile.png` (and 31 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-24.md`.

**Complete checklist — tick every row you test (6 pass rows):**

- [ ] **P21-02** `[API]` **CLI cards/sets/card + GET /api/cards, /api/cards/{id}, /api/sets, /api/sets/{code}** — Loose where matches ANY argument (case-insensitive substring for strings, value>=attribute for numerics, element intersection for color lists); exact where_exactly matches ALL arguments completely (case-insensitive equality, numeric equality, same list set); invert, all_faces, limit, sort by name/set/rarity/collector_number/id/type_line/cmc/power_num/toughness_num/loyalty_num, group by type/color/color_identity/cmc/simple_type/id/rarity
- [ ] **P21-03** `[API]` **CLI lists/decks save|list|show|delete + GET/POST /api/lists, /api/decks + GET/DELETE /api/lists/{target}, /api/decks/{target}** — Parse deck text into card copies, store kind list|deck, preserve duplicate copies and sideboard, upsert by kind+name preserving id, list summaries, show by id or name, delete by id or name, hash saves to provenance, data persists in SQLite under --data-dir
- [ ] **P21-04** `[API]` **CLI deck-parse, deck-export, --import/--export, decks/lists save FILE + POST /api/deck/parse, /api/deck/export, GET /api/sample-deck** — Read deck file or --text; ignore // comments and blanks; parse quantity, name, (set)/[set] before or after name with optional collector number, SB: sideboard lines; unknown lines warn and skip without inventing cards; only_playable excludes token/vanguard/etc; render group_by none|type|color|cmc with optional set codes; --out writes rendered text; backup export/import round-trips catalog and saved lists
- [ ] **P21-05** `[API]` **CLI random sample|card|pack + POST /api/random/sample, GET /api/random/card, POST /api/random/pack** — Deterministic seeded SplitMix-style PRNG; random sample without duplicates when possible, with duplicates when requested, and choice fallback when larger than list; random single card; booster pack default 11 commons/3 uncommons/1 rare with 1/8 mythic upgrade when mythics exist; explicit errors for missing rarity pools
- [ ] **P21-07** `[API]` **CLI proxies create + POST /api/proxies** — Parse deck/list text or load saved list id; resolve PNG card images; nearest-neighbor scale to 745x1040*scaling_factor; place 3x3 per 2480x3508 A4 page in margins with optional 1px cut spacing; deterministic spec-correct PNG encoding; page files numbered from 1; validate scaling, margins, quality 1..95, file name and format; PNG only, JPEG refused unsupported_format
- [ ] **P21-12** `[CLI]` **Single release binary port-p21-mtgtools with embedded migrations/fixtures/assets and CLI + HTTP serve** — One Rust binary embeds SQLite migration, synthetic snapshot/deck/image fixtures, NOTICE and UI assets; supports --version, --data-dir, --headless, --import, --export, serve --addr, /healthz, /provenance, /stats, /api/* and embedded UI; no JVM/Node/Python subprocess

**Blocked — do not fail the port for these (1):**

- **P21-14** **No local rulings table/route** — Oracle rulings are served by Scryfall in upstream 0.9.72 (scryfall_bulk_update(bulk_type='rulings'), card.rulings, root.rulings); this offline port has no rulings schema, route or API
  - *Why blocked:* Black-box rendered 0.9.72 README/PyPI docs and packaged-library probes show PRuling/rulings access; local port network is disabled and no ruling fixtures were supplied, and the SQLite snapshot schema has no rulings table. Not implemented and not fabricated; recorded blocked rather than inventing ruling data.

**Out of scope — no action (7):**

- **P21-01** **CLI update/--import/--export + POST /api/import, GET /api/export + SQLite catalog** — Seed embedded local snapshot when empty; update replaces cards/sets transactionally; accept Scryfall snake_case or magicthegathering.io camelCase; reject bad schema, duplicates, empty arrays and unknown set refs; hash e… _(Local snapshot update/import/export, SQLite WAL storage, SHA-256 provenance and embedded fixture seed are implemented and covered by unit tests plus CLI/HTTP gate smoke; remote Scryfall/magicthegathering.io download is blocked: no network permission and no ca…)_
- **P21-06** **CLI images download + POST /api/images/download** — Materialize chosen Scryfall image type (png|border_crop|art_crop|small|normal|large) from local fixture/file references into --out or <data-dir>/images/<type>; unique cards in first-seen order; png extension for png and… _(Local image materialization for all six types, fixture bytes/SHA, overwrite suffixing, png extension, duplicate-card dedupe, multiface face names, missing-type reporting, local source_dir paths and remote URL refusal are implemented and unit/gate smoke tested…)_
- **P21-08** **Out-of-scope Python object model** — Deliberately not implemented: no PCard/PCardList/PSet/PSetList/PRuling/MtgDB Python classes, importable package or object API; Rust CLI and HTTP equivalents are provided instead _(P21 inventory row marks no Python API parity; NOTICE.md documents the boundary; port-p21-mtgtools is a Rust binary with no Python runtime or module; unit test asserts single-binary assets and health payload)_
- **P21-09** **Out-of-scope storage format; own SQLite WAL store** — No ZODB FileStorage/root/persistent object compatibility; stores sets/cards/saved_lists in <data-dir>/port.sqlite3 with schema_migrations, WAL journal, foreign keys, busy timeout and 0600 DB / 0700 data-dir permissions _(Inventory row marks no ZODB compatibility; NOTICE.md states SQLite schema boundary; unit test asserts WAL mode, foreign_keys=1, schema_migrations row, DB mode 0600 and provenance mode 0600; gate smoke verifies persistence via SQLite data dir and restart)_
- **P21-10** **Out-of-scope provider adapter framework** — No provider adapter interface or network clients; local JSON snapshot import accepts Scryfall snake_case and magicthegathering.io camelCase field shapes, validates and hashes them; http(s) image URLs and provider downlo… _(Inventory row marks no provider adapter parity; unit test parses an mtgio camelCase snapshot (manaCost/convertedManaCost/setCode/type) alongside Scryfall fixture, rejects invalid snapshots and remote image URLs; NOTICE describes offline snapshot-only policy)_
- **P21-11** **Out-of-scope upstream card/set object model** — No persistent upstream PCard/PSet/multiverse-id object model or ZODB references; SQLite stores snapshot card id, set code/name, collector number, rarity, mana cost/cmc, type/oracle text, colors, power/toughness/loyalty… _(Inventory row marks no multiverse/card-set model parity; migration schema and NOTICE document fields; unit test checks stored card/face numeric fields and set metadata, and rejects unknown set references; no multiverse_id column or ZODB compatibility is claim…)_
- **P21-13** **CLI/library API parity claim** — Own CLI/HTTP surface is documented and validated; exact upstream CLI flags and Python library API parity are not claimed because upstream is a Python library with no CLI entry point and no captured API/CLI fixtures were… _(Unit test parses the port's own CLI verbs/flags and rejects malformed usage; gate smoke exercises actual binary CLI and HTTP routes; exact upstream CLI/library API parity is out-of-scope: black-box packaged mtgtools 0.9.72 has no console script and `python -m…)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P22 mtg-ssm

**What it is:** Collection spreadsheet manager: creates/updates Excel collection sheets.

**Program:** `port-p22-mtg-ssm`

**Compare with:** Original is a Python CLI (mtg-ssm 2.8.2, https://github.com/gwax/mtg_ssm) — no web UI. Compare CLI output tables and generated XLSX files; otherwise use the checklist and screenshots.

**Start it:**

```sh
mkdir -p ~/mtg-test/p22
port-p22-mtg-ssm --headless --data-dir ~/mtg-test/p22 serve --addr 127.0.0.1:18022
```

Open **http://127.0.0.1:18022/** . The terminal stays open while you test.

**Matrix:** 12 rows — 12 to test (pass), 0 blocked, 0 out of scope.

**5-minute smoke test (do these first):**

- **P22-02** — Write and read XLSX workbooks (All Sets, All Cards, per-set sheets with upstream headers/formulas) using a clean-room minimal SpreadsheetML ZIP writer/reader supporting stored and…
- **P22-01** — Create, update, merge and diff collection spreadsheets (CSV/XLSX) preserving counts, atomic temp write, timestamped backup on existing target, upstream stdout messages and alias v…
- **P22-03** — CSV full and terse dialects with exact header set,name,collector_number,scryfall_id,nonfoil,foil, CRLF rows sorted by set release/code and collector number parts, plus legacy CSV…
**Reference screenshots:** 12 files starting `P22-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P22-after-local-collections-desktop.png, P22-after-local-diff-desktop.png, P22-after-local-home-desktop.png, P22-after-local-home-mobile.png` (and 8 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-29.md`.

**Complete checklist — tick every row you test (12 pass rows):**

- [ ] **P22-01** `[CLI]` **spreadsheet collection management (create/update/merge/diff)** — Create, update, merge and diff collection spreadsheets (CSV/XLSX) preserving counts, atomic temp write, timestamped backup on existing target, upstream stdout messages and alias verbs c/u/m/d
- [ ] **P22-02** `[CLI]` **XLSX collection import/export** — Write and read XLSX workbooks (All Sets, All Cards, per-set sheets with upstream headers/formulas) using a clean-room minimal SpreadsheetML ZIP writer/reader supporting stored and deflated entries
- [ ] **P22-03** `[CLI]` **M32 CSV collection import/export** — CSV full and terse dialects with exact header set,name,collector_number,scryfall_id,nonfoil,foil, CRLF rows sorted by set release/code and collector number parts, plus legacy CSV coercion (copies/foils, set/name/number, multiverseid, artist, migrations)
- [ ] **P22-04** `[CLI]` **collection query/filter/search** — Query catalog and saved collections by free text, name, set, set type, layout and lang; filter exclusions for set types/card layouts/digital/foreign/promo merging; HTTP /api/query and embedded UI search
- [ ] **P22-05** `[CLI]` **M9/M35 Scryfall snapshot ingestion and schema handling** — Ingest Scryfall sets/cards/migrations snapshots (JSON list objects and JSON Lines cards), validate set_type/layout/migration schema, filter and index them; runtime network fetch replaced by explicit import-scryfall importer
- [ ] **P22-06** `[CLI]` **M17 card/set price/value lookup** — Store and expose per-card usd/usd_foil prices, set metadata, artist, rarity, type_line, card_faces and multiverse ids; compute collection value as nonfoil*usd + foil*usd_foil in cents
- [ ] **P22-07** `[CLI]` **M17 collection value summary** — Summarize have/unique/playsets/extras/nonfoil/foil/value_usd totals and per-set rows (printed, have, unique, playsets, extras, nonfoil, foil, value) matching All Sets sheet formulas
- [ ] **P22-08** `[CLI]` **M9 card name/set metadata enrichment** — Resolve card ids, names, sets, collector numbers, artists, multiverse ids and double-faced names; legacy row lookup by set/name/number/multiverseid/artist with pseudonym and alias handling
- [ ] **P22-09** `[CLI]` **spreadsheet formulas/template parity** — Exact upstream openpyxl formula/template/style parity for generated workbooks
- [ ] **P22-10** `[Data]` **GUI/web interface (port-provided)** — Serve embedded rust-embed UI, axum JSON API and actual /healthz; saved collections, value, diff, export CSV/terse/XLSX, provenance; named 404 JSON envelopes; restart persistence
- [ ] **P22-11** `[Data]` **no Python/desktop runtime; Rust single binary** — Single release binary with embedded migrations/assets/fixtures, bundled SQLite under --data-dir with 0700/0600 modes and WAL/foreign keys, no Python/Java/Node/PHP runtime or network
- [ ] **P22-12** `[CLI]` **exact spreadsheet column layout** — Exact upstream XLSX column layout, widths, hidden columns, number formats and sheet styling

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P23 macaco

**What it is:** Desktop Magic collection/deck browser with an update checker.

**Program:** `port-p23-macaco`

**Compare with:** Original is the Macaco v1.0.7 Linux AppImage desktop app (https://github.com/shagu/macaco) — no live website. Compare desktop shell/layout if you run it; otherwise use the checklist and screenshots.

**Start it:**

```sh
mkdir -p ~/mtg-test/p23
port-p23-macaco --headless --data-dir ~/mtg-test/p23 serve --addr 127.0.0.1:18123
```

Open **http://127.0.0.1:18123/** . The terminal stays open while you test.

**Matrix:** 12 rows — 11 to test (pass), 0 blocked, 1 out of scope.

**5-minute smoke test (do these first):**

- **P23-09** — "Serve an embedded local browser UI matching the observed Macaco desktop shell (top toolbar with folder/reload, mana-colour filters, search, filter/statistics/menu/settings; folde…
- **P23-10** — Parse Macaco collection/decklist, ManaBox and Deckstats text (sections, quantity expansion, foils, escaped folders), export the same formats byte-for-byte with CRLF and duplicate…
- **P23-01** — Recursively scan a user collection tree for bracketed files, parse Name [edition.number.language(.foil)].jpg, skip hidden folders and non-matching files, attach metadata and retur…
**Reference screenshots:** 24 files starting `P23-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P23-after-local-card-selected-desktop.png, P23-after-local-catalog-desktop.png, P23-after-local-export-desktop.png, P23-after-local-filter-desktop.png` (and 20 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-30.md`.

**Complete checklist — tick every row you test (11 pass rows):**

- [ ] **P23-01** `[API]` **CLI scan/collection + HTTP /api/collection/open|reload|collection + embedded UI** — Recursively scan a user collection tree for bracketed files, parse Name [edition.number.language(.foil)].jpg, skip hidden folders and non-matching files, attach metadata and return folder/cards JSON; missing/empty entries are never invented
- [ ] **P23-02** `[API]` **CLI mkdir/add/move/collection-root + HTTP /api/folders /api/cards /api/cards/move + UI folder fields** — Store files under arbitrary user folders (including nested and remembered roots) with canonical flat filename [edition.number.language(.f)].jpg; reject absolute or .. traversal; never create set-number directory hierarchies or per-card manifests
- [ ] **P23-03** `[API]` **CLI add/search/preview/card + HTTP /api/cards /api/search /api/sets/{e}/cards/{n} + embedded UI search/add forms** — "Choose a printing from metadata search or set cards, add a card into a chosen folder, or update an existing card via optional fsurl (rename/canonicalise and move folder while preserving image bytes; no-op update keeps the filename); resolve localized name and price, allocate a duplicate-safe filename, write explicit JPEG, valid cache image or fixture backside, and return card+preview payload"
- [ ] **P23-05** `[CLI]` **CLI scan/provenance + SQLite metadata_state/imports + embedded fixtures** — Keep metadata and provenance in SQLite under --data-dir (WAL, foreign keys, 0600/0700, embedded migrations) and provenance.jsonl; scanning, adding and moving cards never creates per-card manifest/metadata sidecar files
- [ ] **P23-06** `[API]` **CLI duplicates + HTTP /api/duplicates + UI folder listing** — Group owned cards by full identifier (edition.number.language.foil) and by printing (edition.number), report file/folder lists and counts so duplicate copies and language variants are both visible
- [ ] **P23-07** `[API]` **CLI move/delete/mkdir/cache--delete + HTTP /api/cards/move /api/cards/delete /api/cache/delete + UI folder move** — Move an existing card file to a user folder without rewriting image bytes, allocate (1)/(2) duplicate-safe canonical names, delete card files, create folders, and reject path traversal or missing sources; sort files/stats deterministically
- [ ] **P23-08** `[API]` **CLI import-metadata/sets/set-cards/search/card + HTTP /api/import-metadata /api/sets/* /api/search + global --import + SQLite metadata_state** — Import MTGJSON-shaped set->number->card data with schema validation, fallback fixture set names when omitted, locale pointer resolution (name/text/type/flavor), price array ordering [CK,CK foil,CM,CM foil] with currency fallback, sets/printings listing, local search including localized names/sets, SHA-256 provenance; reject empty/non-conforming metadata without corrupting existing state
- [ ] **P23-09** `[API]` **Embedded UI assets (index.html/app.js/style.css) + HTTP UI + /api/themes /api/settings + CLI settings/set-settings** — "Serve an embedded local browser UI matching the observed Macaco desktop shell (top toolbar with folder/reload, mana-colour filters, search, filter/statistics/menu/settings; folder sidebar with counts and Create New Folder; stacked card grid with price/count badges and selection; Add/Update Card detail sidebar with prices and card text; statistics popover with mana curve and Draw Seven; footer collection totals), accessible forms/labels/keyboard selection, five themes (rounded/legacy/glass/cupertino/oled), labels, schemes, mode resolution and CSS tokens; persist settings and flag rescan on language/currency changes"
- [ ] **P23-10** `[API]` **CLI import-text/import-delver/export/global --import --export + HTTP /api/import-text /api/import-delver /api/export + UI drag/drop/forms** — Parse Macaco collection/decklist, ManaBox and Deckstats text (sections, quantity expansion, foils, escaped folders), export the same formats byte-for-byte with CRLF and duplicate grouping, import Delver Lens backup+mapping SQLite with observed fallbacks (Unknown List, count 1, / -> -, English, foil truthiness), support UI drag/drop and file input, and record SHA-256 provenance
- [ ] **P23-11** `[CLI]` **Release binary port-p23-macaco (CLI + serve + /healthz + /provenance) with embedded assets/migrations/fixtures** — Ship one Rust binary using shared port-core/port-ui, axum/tokio/rusqlite/rust-embed, no Node/Electron/JVM/Python runtime, embedded SQLite migrations and fixtures, --data-dir/--headless/--import/--export/--version, real /healthz, and exit codes 0/1/2
- [ ] **P23-12** `[API]` **Embedded authored fixtures + CLI fixture + HTTP /api/sample-collection + manifest SHA-256** — Provide a clean-room sample collection fixture implementing the exact bracket filename/folder conventions (nested folders, foil, duplicate copy, hidden ignored, malformed ignored) and a byte-identical sample-manifest.json; materialize it deterministically and expose/hash its provenance

**Out of scope — no action (1):**

- **P23-04** **CLI preview/images + HTTP /api/image/{e}/{n}/{l} /api/images/plan /api/cache/import + cache keys/fallback** — Map Scryfall URLs and language aliases (sp->es,jp->ja,kr->ko,cs->zhs,ct->zht), use full_[id].jpg/preview_[id].jpg cache keys, validate JPEG magic, reuse plain cache for foil copies, plan missing set images, fall back to… _(Behavior under local control is tested (URL/alias/cache/JPEG/foil/backside/plan), but the live M22 network fetch is blocked: /api/image returns 404 not_found network_disabled for uncached images, images --download exits 1, and users import their own JPEG via…)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P24 mtgas / mtgnode / senseis-top suite

**What it is:** Unified analysis suite: life totals, deck analytics and a web lobby (three original projects).

**Program:** `port-p24-mtg-analysis-suite`

**Compare with:** Originals: live https://senseis.top (life totals), mtgas at http://mogg.fr (seen through Wayback: https://web.archive.org/web/20260814183418/http://mogg.fr/), and https://github.com/Yomguithereal/mtgnode (not hosted). Compare each section with the matching original surface; the port merges them into one purple-shell app.

**Start it:**

```sh
mkdir -p ~/mtg-test/p24
port-p24-mtg-analysis-suite --headless --data-dir ~/mtg-test/p24 serve --addr 127.0.0.1:18124
```

Open **http://127.0.0.1:18124/** . The terminal stays open while you test.

**Matrix:** 36 rows — 32 to test (pass), 0 blocked, 4 out of scope.

**5-minute smoke test (do these first):**

- **P24b-03** — Self-play debug room creates mirrored second seat for the same user with independent zones/actions, listed with selfPlay=true, and pages at /playground/debug and /playground/{code}
- **P24a-01** — Browser deck simulator/tabletop: accessible embedded local UI with shared room panel, card search, hand/battlefield/graveyard/exile zones, seat selector, attack target and local c…
- **P24a-04** — Deck list import with quantities/set/collector number/sections, unresolved-card reporting, deterministic seeded shuffle and persisted shuffle order
**Reference screenshots:** 39 files starting `P24-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P24-after-local-deckbuilder-desktop.png, P24-after-local-deckbuilder-mobile.png, P24-after-local-deckbuilder-populated-desktop.png, P24-after-local-home-desktop.png` (and 35 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-33.md`.

**Complete checklist — tick every row you test (32 pass rows):**

- [ ] **P24a-01** `[Web UI]` **browser tabletop/UI** — Browser deck simulator/tabletop: accessible embedded local UI with shared room panel, card search, hand/battlefield/graveyard/exile zones, seat selector, attack target and local card image preview
- [ ] **P24a-02** `[Data]` **shared rooms/state** — Rooms with shared game state: create room, join seats (max 1-5), shared seat/life/card state visible to all seats and persisted in SQLite
- [ ] **P24a-03** `[App]` **tabletop card interactions** — Card draw, play to battlefield, tap/untap, attack another seat, move cards between hand/battlefield/graveyard/exile/library and empty-library refusal
- [ ] **P24a-04** `[App]` **deck import and shuffle** — Deck list import with quantities/set/collector number/sections, unresolved-card reporting, deterministic seeded shuffle and persisted shuffle order
- [ ] **P24a-05** `[App]` **life counter** — Shared life counter actions: increment/decrement by delta, set life, negative values allowed, string integers accepted, bounds -9999..9999 and invalid values refused
- [ ] **P24a-06** `[App]` **chat and presence** — Room chat messages with seat/spectator identity, empty-text refusal, leave marks disconnected, reconnect preserves seat and life, presence action and presence log events
- [ ] **P24a-07** `[Web UI]` **share room link** — Share room path/URL and share endpoint; /r/{code} page serves shared room UI for existing rooms and 404 ROOM_NOT_FOUND for missing rooms
- [ ] **P24a-08** `[App]` **game log and history** — Monotonic per-room game log with seq, kind, payload, created_at; after-seq filtering; room history totals and chat/reset counts
- [ ] **P24a-09** `[CLI]` **runtime** — No PHP runtime; Rust single binary with embedded migration/assets/fixtures, SQLite under --data-dir, CLI+HTTP+WS, provenance; no composer/PHP invocation
- [ ] **P24a-11** `[App]` **shared room protocol** — Use the shared P24 JSON room protocol (HTTP /api/rooms and WebSocket /ws + /ws_server.php) for joins, life/counter/chat/draw/play/move/tap/attack/shuffle/load-deck actions and room updates
- [ ] **P24b-01** `[App]` **main lobby** — List hosted games in the lobby with roomId, name, kind, seatCount, maxSeats, userCount, spectatorCount, isPrivate, full, selfPlay and sharePath; /api/games and /api/game/get_and_clean aliases
- [ ] **P24b-02** `[Web UI]` **deck builder and user decks** — Deck builder card catalog search (name/type/color/set/cmc operators, quoted names, bad-query validation), deck list parse/save/list/detail/delete, per-user deck listing, embedded fixture catalog/sets/cards
- [ ] **P24b-03** `[Web UI]` **self-play/debug zone** — Self-play debug room creates mirrored second seat for the same user with independent zones/actions, listed with selfPlay=true, and pages at /playground/debug and /playground/{code}
- [ ] **P24b-04** `[App]` **create/join rooms** — Create/join game rooms by code, case-insensitive lookup, optional password verification, seat selection/conflict, full-room refusal, existing-user reconnect, spectator join and delete room
- [ ] **P24b-05** `[App]` **chat and presence** — Chat and user presence for seats and spectators, disconnect/reconnect presence, spectator identity in chat/logs
- [ ] **P24b-06** `[Web UI]` **card zones and drag/drop** — Card zones hand/battlefield/graveyard/exile/library with drag/drop MOVE_CARD actions, x/y coordinates, tap/attack cleanup on zone change and UI draggable zones
- [ ] **P24b-07** `[App]` **local card image sources** — Local-only card image import (svg/png/jpg/jpeg/webp/gif up to 4 MiB), SHA-256 provenance, /api/images listing and serving, card JSON image_url only when imported, remote image drivers disabled
- [ ] **P24b-08** `[App]` **event protocol** — Shared event protocol over WebSocket /ws with LIST_ROOMS_REQUEST->LIST_ROOMS_SUCCESS, JOIN_ROOM_REQUEST->JOIN_ROOM_SUCCESS + UPDATE_USERS, LEAVE_ROOM_REQUEST, action requests and WS_ERROR with upstream error codes/cause
- [ ] **P24b-09** `[App]` **accounts and sessions** — Local player registration/login/session: username validation, password hash+salt, deterministic session tokens, duplicate USER_EXISTS, wrong password INVALID_PASS, unknown user, /api/accounts/{register,login,me}, /user/create, /ajax/login/authenticate
- [ ] **P24b-10** `[Data]` **runtime** — No Node/Sails/socket.io runtime; Rust single binary with shared axum/tokio/rusqlite/rust-embed/port-core/port-ui and embedded admin UI
- [ ] **P24c-01** `[Web UI]` **life counter** — Life counter with +/- controls per seat: INCREMENT_LIFE/DECREMENT_LIFE with optional delta, SET_LIFE_REQUEST/SET_LIFE by user/seat, invalid/zero/negative-delta/i18n-string handling, values -9999..9999
- [ ] **P24c-02** `[Web UI]` **shared room code/URL** — Shared room code and URL: validate/normalize 2-24 char codes, reject empty with MISSING_ROOM_ID, deterministic generated 6-char codes, /r/{code} share path and endpoint
- [ ] **P24c-03** `[Web UI]` **multiplayer seats UI** — Up to 5 seats with per-seat user/name/colour/life/connected+zones, seat palette, distinct lives, sixth join ROOM_FULL, >5 max_seats refused, UI seat cards with accessible +/- controls
- [ ] **P24c-05** `[App]` **general table counters** — General table counters (COUNTER/SET_COUNTER/UPDATE_COUNTER) with delta/set value, per-seat map, name validation, range checks and counter_changed log events
- [ ] **P24c-06** `[App]` **turn/player customization** — Turn tracking (NEXT_TURN/SET_TURN with round increment), SEAT_UPDATE/UPDATE_SEAT name and colour (hex or named palette) validation and changes log
- [ ] **P24c-07** `[App]` **reset/restart** — RESET_GAME/RESET_LIFE/RESTART_GAME resets all seat lives to starting_life, clears counters/zones/turn/round and increments reset_count, logging game_reset
- [ ] **P24c-08** `[Web UI]` **spectator mode** — Spectator join/leave/reconnect with seat null, spectatorCount in lobby, no seat consumption, spectators listed with spectatorMode, read-only viewing via /spectate/{code} page, spectator chat allowed but seat actions refused
- [ ] **P24c-09** `[Web UI]` **mobile-friendly UI** — Responsive mobile-friendly embedded UI: viewport meta, 720px breakpoint, auto-fit seat/zone grids, 46px life buttons, labelled controls, aria-live, focus-visible, reduced-motion, no external URLs/CDNs
- [ ] **P24c-10** `[App]` **presence and reconnect** — Room presence and reconnect: leave keeps seat state connected=false, rejoin same user reconnects seat preserving life/counters/zones, PRESENCE action, player_reconnected log; browser remembers last room
- [ ] **P24c-11** `[Web UI]` **game history/log** — Per-room game history/log: monotonic seq entries with payload/created_at, after filter, history kind/round/reset_count/chats/resets/total/events, UI log list
- [ ] **P24c-12** `[Data]` **runtime** — No Socket.IO/React/Node runtime; Rust single binary with embedded migration/assets/fixtures, SQLite, axum/tokio/rusqlite/rust-embed, provenance
- [ ] **P24c-14** `[App]` **shared room protocol** — Use the shared P24 room protocol for JOIN_ROOM_REQUEST/JOIN_ROOM_SUCCESS/UPDATE_USERS/LEAVE_ROOM_REQUEST/LIST_ROOMS_REQUEST/SET_LIFE_REQUEST/WS_ERROR action vocabulary over WebSocket plus HTTP actions

**Out of scope — no action (4):**

- **P24a-10** **exact UI/route parity** — Exact mtgas DOM/CSS/page parity and byte-identical route/asset behavior _(Blocked on captured upstream mtgas page/DOM/CSS asset snapshot and a licence-compatible fixture for pixel/DOM comparison; upstream PHP templates/assets are not copied; route aliases (/index.php,/play.php,/deckbuilder.php,/ws_server.php) and shared UI are impl…)_
- **P24b-11** **exact protocol/UI parity** — Exact Socket.IO/engine.io wire framing and byte/pixel-identical mtgnode views _(Blocked on a captured upstream Socket.IO/engine.io protocol transcript and licensed DOM/asset snapshot; this port serves a documented JSON WebSocket protocol at /ws and its own embedded UI; no upstream Socket.IO client/server library or Sails assets are copie…)_
- **P24c-04** **commander damage** — Commander damage tracking per opponent/commander _(Upstream senseis-top README explicitly lists commander damage/poison/dice/coins/tokens as unsupported; inventory feature is not implemented upstream, so this port does not invent a UI/protocol for it; general table counters are provided in P24c-05 and documen…)_
- **P24c-13** **exact UI parity** — Exact senseis-top React DOM/CSS/screenshot parity _(Blocked on a captured upstream senseis-top DOM/CSS/screenshot snapshot and compatible fixture; upstream React components/assets are not copied; the port ships its own accessible embedded UI covering the behavior rows, exact pixel/DOM parity is not claimed)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P25 mtg-ryansaxe

**What it is:** Draft and deck-building experiments/tools (documented CLI/library).

**Program:** `port-p25-mtg-ryansaxe`

**Compare with:** Original is a GitHub repo (https://github.com/RyanSaxe/mtg) with no releases, no trained weights and no runnable web UI. Compare against the checklist and documented behaviour; the port's pages are a clean-room console.

**Start it:**

```sh
mkdir -p ~/mtg-test/p25
port-p25-mtg-ryansaxe --headless --data-dir ~/mtg-test/p25 serve --addr 127.0.0.1:18125
```

Open **http://127.0.0.1:18125/** . The terminal stays open while you test.

**Matrix:** 12 rows — 10 to test (pass), 0 blocked, 2 out of scope.

**5-minute smoke test (do these first):**

- **P25-07** — Deterministic simple-bot scoring from offline weights + color-overlap bonus - CMC penalty; rank offered pack and return recommendation; simulate 8-seat/3-pack/14-pick circular-rot…
- **P25-01** — Normalize expansion cards (basics first, canonical names, flip/basic-land-search/mana/type/keyword/rarity features) and emit deterministic named feature matrix with bias row; incl…
- **P25-02** — Expose upstream-shaped flags and defaults (expansion_fname, batch_size, train_p, emb_dim, heads, ffn width, layers, dropout, lr_warmup, margins/lambdas, epochs, verbose, model_nam…
**Reference screenshots:** 26 files starting `P25-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P25-after-local-charts-desktop.png, P25-after-local-charts-mobile.png, P25-after-local-data-desktop.png, P25-after-local-data-mobile.png` (and 22 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-21.md`.

**Complete checklist — tick every row you test (10 pass rows):**

- [ ] **P25-01** `[API]` **CLI features / HTTP /api/features (JSON+CSV)** — Normalize expansion cards (basics first, canonical names, flip/basic-land-search/mana/type/keyword/rarity features) and emit deterministic named feature matrix with bias row; include summary rating columns (gih_wr/alsa/iwd/game_count) and expansion-specific extra types; JSON + CSV serialization; never invents cards
- [ ] **P25-02** `[API]` **CLI train-drafter, train-builder, preprocess, eval; HTTP /api/train-drafter,/api/train-builder,/api/preprocess,/api/eval** — Expose upstream-shaped flags and defaults (expansion_fname, batch_size, train_p, emb_dim, heads, ffn width, layers, dropout, lr_warmup, margins/lambdas, epochs, verbose, model_name) with deterministic offline Rust training; emit JSON model/artifact summaries with metrics, weights, sha256; preprocess imports optional draft/game CSV and writes expansion artifact
- [ ] **P25-03** `[API]` **CLI build-deck; HTTP /api/build-deck; model list/eval** — Score supplied pool with offline builder weights, select up to 23 spells, allocate basics to reach 40 cards from pips/colors, emit DECK/SIDEBOARD text plus curve/pips/sideboard JSON; deterministic evaluation reports spells_off/basics_off against fixture decks; no sealeddeck.tech network submission
- [ ] **P25-04** `[API]` **CLI explore, viz; HTTP /api/explore, /api/viz** — Explore permitted ratings/draft corpus: sorted GIH WR ratings, per-color averages, mana-value curve, pick importance ranking/mean; render colors/cmc/picks charts as SVG, ASCII or JSON; embedded synthetic fixtures plus user-imported CSVs only
- [ ] **P25-06** `[API]` **CLI recommend/draft-sim/build-deck/eval --model; SQLite models; HTTP inference endpoints** — Provide deterministic offline weights derived from permitted ratings and stored in SQLite plus user-saved JSON model files; load/infer locally without network, Python or hidden service; unknown/missing model files fail cleanly; health/stats declare offline=true, python_runtime=false
- [ ] **P25-07** `[API]` **CLI recommend (alias infer), draft-sim; HTTP /api/recommend, /api/draft-sim** — Deterministic simple-bot scoring from offline weights + color-overlap bonus - CMC penalty; rank offered pack and return recommendation; simulate 8-seat/3-pack/14-pick circular-rotation drafts with seeded RNG and per-seat pools; validate unknown cards/empty offers
- [ ] **P25-08** `[API]` **CLI build-deck; HTTP /api/build-deck; builder eval** — Recommend a deck build from a supplied pool with rarity/rating-derived offline weights, CMC penalty, 40-card basic recalibration from colored pips, and sideboard leftovers; evaluate builder on stored fixture decks
- [ ] **P25-09** `[Data]` **Embedded synthetic fixtures, NOTICE, provenance.jsonl, import licensing** — Ship only self-authored synthetic expansion/ratings/draft/game fixtures clearly labelled NOT 17Lands data; include full NOTICE attribution to RyanSaxe/mtg (Apache-2.0, no code/weights data copied) and GPL-3.0-only port licence; record SHA-256 provenance for every embedded fixture, derived model and user import/export/artifact
- [ ] **P25-10** `[CLI]` **Single Rust binary + shared port-core/port-ui; no Python/TF runtime** — Implement all feature, training, inference, exploration and rendering logic in Rust (axum/tokio/rusqlite/rust-embed); no Python, TensorFlow, model downloads or external runtime; HTTP health/stats/sources expose runtime=rust-single-binary, python_runtime=false
- [ ] **P25-12** `[API]` **CLI import-data/--import/--export; HTTP /api/import,/api/sample/*; source permission registry** — Refuse URL sources and disabled 17lands_api/17lands_scrape modes without any network call; import user-supplied 17Lands-shaped draft/game/ratings CSV and expansion JSON with strict validation, auto-detection, SHA-256 provenance and imports log; export full SQLite snapshot

**Out of scope — no action (2):**

- **P25-05** **Local embedded web UI + out-of-scope live Arena integration** — Deliver local embedded HTML/CSS/JS UI for recommendations, simulation, deckbuilding, exploration and SVG charts with accessible labels/focus states; deliberately do not implement live MTG Arena client hook, overlay, 17L… _(Deliberately out of scope: live Arena application UI requires live Arena/17Lands interaction and network posting forbidden by the local clean-room single-binary port; gate smoke confirms embedded UI and assets serve offline with no external links/scripts)_
- **P25-11** **Evaluation outputs vs upstream weights** — Deterministic Rust evaluation/recommendation/deckbuild is implemented and tested; byte/score parity with upstream TensorFlow model weights is not claimed because upstream ships no pretrained weights and its 17Lands trai… _(Blocked for exact upstream-model parity: upstream repo contains no pretrained weights and 17Lands data is not redistributable offline; port provides deterministic offline Rust models/evaluation and explicit metadata runtime=rust-inference-only, metrics and mo…)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P26 landlord / mtgoncurve

**What it is:** Mana-base and land calculator for a decklist.

**Program:** `port-p26-landlord`

**Compare with:** Live https://mtgoncurve.com/ is now a parked domain. Use Wayback https://web.archive.org/web/20241106054515/http://mtgoncurve.com/ — its simulation worker does not run there, so compare the calculator shell/about and the port's own results with the checklist.

**Start it:**

```sh
mkdir -p ~/mtg-test/p26
port-p26-landlord --headless --data-dir ~/mtg-test/p26 serve --addr 127.0.0.1:18126
```

Open **http://127.0.0.1:18126/** . The terminal stays open while you test.

**Matrix:** 20 rows — 17 to test (pass), 0 blocked, 3 out of scope.

**5-minute smoke test (do these first):**

- **P26-13** — deck import/paste parity
- **P26-12** — web on-curve calculator UI
- **P26-05** — decklist input and Scryfall database update
**Reference screenshots:** 19 files starting `P26-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P26-after-local-about-desktop.png, P26-after-local-about-mobile.png, P26-after-local-home-desktop.png, P26-after-local-home-mobile.png` (and 15 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-13.md`.

**Complete checklist — tick every row you test (17 pass rows):**

- [ ] **P26-01** `[CLI]` **simulation** — on-the-play/on-the-draw simulation
- [ ] **P26-02** `[App]` **simulation** — London mulligan strategy simulation
- [ ] **P26-03** `[CLI]` **simulation** — draw/opening hand simulation
- [ ] **P26-04** `[Data]` **simulation** — castability by turn Monte Carlo
- [ ] **P26-05** `[CLI]` **cards** — decklist input and Scryfall database update
- [ ] **P26-06** `[Data]` **output** — simulation report/output
- [ ] **P26-08** `[CLI]` **cli** — land/card play line inspection
- [ ] **P26-10** `[CLI]` **database** — versioned Scryfall database snapshot update CLI
- [ ] **P26-11** `[Web UI]` **packaging** — npm package parity; Rust single binary
- [ ] **P26-12** `[Web UI]` **ui** — web on-curve calculator UI
- [ ] **P26-13** `[Web UI]` **ui** — deck import/paste parity
- [ ] **P26-14** `[Web UI]` **ui** — turn-by-turn probability tables
- [ ] **P26-15** `[App]` **simulation** — land-drop/ramp/spell assumptions parity
- [ ] **P26-16** `[CLI]` **ui** — shareable URL/permalink
- [ ] **P26-17** `[Web UI]` **ui** — explanations/charts
- [ ] **P26-18** `[Web UI]` **ui** — mobile layout
- [ ] **P26-19** `[Web UI]` **runtime** — JS front-end runtime (embedded static assets)

**Out of scope — no action (3):**

- **P26-07** **mulligan** — mulligan strategy variants parity _(Upstream landlord mulligan/vancouver.rs is unimplemented!() with no behavior to port; implemented variants (london/never/always) are covered by P26-02)_
- **P26-09** **cli** — exact CLI flags/output parity _(Upstream landlord has no CLI binary (library + wasm + scryfall2landlord); there are no upstream CLI flags to mirror, so the port exposes the skill's common Rust CLI instead)_
- **P26-20** **ui** — exact route/UI parity _(Original Vue/Webpack bundle assets are not supplied; original observed strictly as a black box through Wayback capture 20241106054515 (home and about rendered views, computed styles, DOM controls) since the live domain is parked; port reproduces / and /about…)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P27 Manabase

**What it is:** Interactive CLI that recommends land counts and mana bases.

**Program:** `port-p27-manabase`

**Compare with:** Original is a Python CLI: https://github.com/Chris-Cunningham/Manabase (no web UI). Compare CLI prompts/reports; the port also offers a web page with the same output.

**Start it:**

```sh
mkdir -p ~/mtg-test/p27
port-p27-manabase --headless --data-dir ~/mtg-test/p27 serve --addr 127.0.0.1:18127
```

Open **http://127.0.0.1:18127/** . The terminal stays open while you test.

**Matrix:** 16 rows — 15 to test (pass), 0 blocked, 1 out of scope.

**5-minute smoke test (do these first):**

- **P27-01** — decklist import and parse (M32)
- **P27-06** — lines-of-play exploration with print/silent modes
- **P27-12** — deck-specific mana abilities and special cards
**Reference screenshots:** 24 files starting `P27-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P27-after-local-about-desktop.png, P27-after-local-about-mobile.png, P27-after-local-benchmarks-desktop.png, P27-after-local-history-compare-desktop.png` (and 20 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-31.md`.

**Complete checklist — tick every row you test (15 pass rows):**

- [ ] **P27-01** `[CLI]` **parser** — decklist import and parse (M32)
- [ ] **P27-02** `[CLI]` **simulation** — mulligan strategy (M20)
- [ ] **P27-03** `[CLI]` **simulation** — shuffle/draw/simulation loop (M20)
- [ ] **P27-04** `[CLI]` **analysis** — mana source and colored-source counting (M11/M20)
- [ ] **P27-05** `[CLI]` **simulation** — castability probability per spell/turn (M20)
- [ ] **P27-06** `[CLI]` **cli** — lines-of-play exploration with print/silent modes
- [ ] **P27-07** `[CLI]` **lands** — fetchlands, scrylands and ETB-tapped handling
- [ ] **P27-08** `[CLI]` **lands** — Urborg, Chained to the Rocks and corner cases
- [ ] **P27-09** `[App]` **simulation** — mana dorks and mana rocks (M20)
- [ ] **P27-10** `[CLI]` **output** — printed report (text plus HTML/markdown tables) with confidence markers
- [ ] **P27-11** `[CLI]` **storage** — Monte Carlo trial aggregation parity
- [ ] **P27-12** `[CLI]` **cards** — deck-specific mana abilities and special cards
- [ ] **P27-13** `[CLI]` **packaging** — no Python runtime; Rust single binary
- [ ] **P27-15** `[CLI]` **analysis** — on-curve comparison of decks that share spells (Reddit Markdown)
- [ ] **P27-16** `[CLI]` **analysis** — benchmark table display (hypergeometric keep and on-time cast rates)

**Out of scope — no action (1):**

- **P27-14** **parity** — exact upstream input/output parity (stdout/RNG/menu) _(Upstream is an interactive Python prompt with Python RNG and free-form stdout; byte-exact random streams/menu output require copying upstream code/data and a Python runtime. Black-box CLI observation of upstream menu 0/3/4 confirms semantic parity targets; po…)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P28 MTG Recommender

**What it is:** Card/deck recommender experiments (clustering, similarity).

**Program:** `port-p28-mtgrecommender`

**Compare with:** Original is a notebook + deck files: https://github.com/StrikingLoo/MtGRecommender and the author write-up https://strikingloo.github.io/k-means-clustering-magic-the-gathering — no runnable app/CLI. Compare the port's tables/About page against the write-up and checklist.

**Start it:**

```sh
mkdir -p ~/mtg-test/p28
port-p28-mtgrecommender --headless --data-dir ~/mtg-test/p28 serve --addr 127.0.0.1:18128
```

Open **http://127.0.0.1:18128/** . The terminal stays open while you test.

**Matrix:** 10 rows — 10 to test (pass), 0 blocked, 0 out of scope.

**5-minute smoke test (do these first):**

- **P28-05** — Explainable recommendations (why each card/deck was recommended)
- **P28-01** — Card co-occurrence and deck/card feature pipeline
- **P28-02** — K-means clustering of decks and cards
**Reference screenshots:** 19 files starting `P28-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P28-after-local-about-desktop.png, P28-after-local-about-mobile.png, P28-after-local-card-results-desktop.png, P28-after-local-import-desktop.png` (and 15 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-39.md`.

**Complete checklist — tick every row you test (10 pass rows):**

- [ ] **P28-01** `[CLI]` **features** — Card co-occurrence and deck/card feature pipeline
- [ ] **P28-02** `[CLI]` **clustering** — K-means clustering of decks and cards
- [ ] **P28-03** `[CLI]` **recommendation** — Card recommendation from deck or commander
- [ ] **P28-04** `[CLI]` **recommendation** — Deck recommendation over the local corpus
- [ ] **P28-05** `[App]` **explainability** — Explainable recommendations (why each card/deck was recommended)
- [ ] **P28-06** `[CLI]` **corpus** — Local corpus input and card similarity (M33 partial surface)
- [ ] **P28-07** `[CLI]` **artefacts** — Offline weights/model artefacts
- [ ] **P28-08** `[CLI]` **evaluation** — Evaluation/benchmark harness
- [ ] **P28-09** `[CLI]` **runtime** — Rust single binary with no Python/numpy runtime
- [ ] **P28-10** `[CLI]` **data** — No invented corpus; permitted local data only

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P29 magic-search-engine

**What it is:** MTG card search site with query syntax and deck export.

**Program:** `port-p29-magic-search-engine`

**Compare with:** Live: https://mtg.wtf/ (source: https://github.com/taw/magic-search-engine). Compare the white minimal search page, result tables, card pages and export options. Local card set is a fixture.

**Start it:**

```sh
mkdir -p ~/mtg-test/p29
port-p29-magic-search-engine --headless --data-dir ~/mtg-test/p29 serve --addr 127.0.0.1:18129
```

Open **http://127.0.0.1:18129/** . The terminal stays open while you test.

**Matrix:** 17 rows — 15 to test (pass), 0 blocked, 2 out of scope.

**5-minute smoke test (do these first):**

- **P29-16** — settings page to choose default view and default deck export format
- **P29-17** — paste or upload decklist visualizer with type grouping, sideboard and deck exports
- **P29-06** — mtg.wtf-compatible URL structure and HTML pages
**Reference screenshots:** 44 files starting `P29-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P29-after-local-artist-desktop.png, P29-after-local-artists-desktop.png, P29-after-local-artists-mobile.png, P29-after-local-card-desktop.png` (and 40 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-14.md`.

**Complete checklist — tick every row you test (15 pass rows):**

- [ ] **P29-01** `[CLI]` **query** — card query grammar and search (name/type/oracle/mana/stats/colors/legality/boolean/sort/metadata)
- [ ] **P29-02** `[CLI]` **card page** — card detail with printings/legalities/rulings and per-printing prices
- [ ] **P29-03** `[CLI]` **set pages** — set index and per-set card pages with printings sorted by collector number
- [ ] **P29-04** `[CLI]` **format pages** — format/legality pages listing legal/banned/restricted cards
- [ ] **P29-05** `[Data]` **index** — local card index/database with embedded migrations, WAL and FTS5
- [ ] **P29-06** `[Web UI]` **urls** — mtg.wtf-compatible URL structure and HTML pages
- [ ] **P29-08** `[CLI]` **prices** — card price display per printing (USD/USD foil/EUR/TIX)
- [ ] **P29-09** `[CLI]` **help** — advanced query syntax/help parity
- [ ] **P29-10** `[CLI]` **autocomplete** — card name autocomplete
- [ ] **P29-11** `[CLI]` **random** — random card page
- [ ] **P29-12** `[CLI]` **import** — bulk data import/export pipeline with provenance hashing
- [ ] **P29-13** `[Web UI]` **runtime** — no Ruby/Rails runtime; Rust single binary
- [ ] **P29-15** `[Web UI]` **artists** — artist index and artist detail pages with card counts and printings grouped by set
- [ ] **P29-16** `[Web UI]` **settings** — settings page to choose default view and default deck export format
- [ ] **P29-17** `[App]` **deck visualizer** — paste or upload decklist visualizer with type grouping, sideboard and deck exports

**Out of scope — no action (2):**

- **P29-07** **ui** — Ruby on Rails UI/static pages _(Upstream Rails/Haml views, asset pipeline and Ruby controllers are not copied or run; clean-room vanilla HTML/CSS/JS embedded with rust-embed mirrors observed mtg.wtf shell (white page, black logo, outlined button, centered footer nav, Bootstrap-like tables)…)_
- **P29-14** **parity** — exact mtg.wtf route/HTML byte parity _(Exact Rails Haml/ERB markup, CSS and route quirks are not copied; clean-room HTML provides reachable equivalents and compatible JSON/status shapes, documented in NOTICE.md)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P30 MTG Hunter

**What it is:** Card search with filters and facets.

**Program:** `port-p30-mtg-hunter`

**Compare with:** Live https://mtg-hunter.com/ is a 'down for refurbishment' placeholder. Use Wayback https://web.archive.org/web/20171019042635/http://mtg-hunter.com/ (archived backend is dead, so results can't load there). Compare the shell/facets and use the checklist for behaviour.

**Start it:**

```sh
mkdir -p ~/mtg-test/p30
port-p30-mtg-hunter --headless --data-dir ~/mtg-test/p30 serve --addr 127.0.0.1:18330
```

Open **http://127.0.0.1:18330/** . The terminal stays open while you test.

**Matrix:** 11 rows — 9 to test (pass), 0 blocked, 2 out of scope.

**5-minute smoke test (do these first):**

- **P30-09** — Web UI parity: embedded browser for search/facets/results (grid/list/table), sort, pagination, card detail modal, deals, hunter alerts and batch import
- **P30-08** — API/route parity replacement: documented REST routes for search/facets/card/deals/alerts/import/export/provenance/status/healthz with 400/404 error envelope and named 404 fallback
- **P30-02** — M9 faceted search/filter UI and aggregations: colours, colour identity (only/and/or), power, toughness, rarities, sets, formats, banned/restricted, types, supertypes, subtypes, sy…
**Reference screenshots:** 23 files starting `P30-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P30-after-local-about-desktop.png, P30-after-local-about-mobile.png, P30-after-local-alerts-desktop.png, P30-after-local-carddetail-desktop.png` (and 19 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-27.md`.

**Complete checklist — tick every row you test (9 pass rows):**

- [ ] **P30-01** `[CLI]` **database** — M9 searchable card database: fixture-seeded local SQLite/FTS5 catalogue with search, status counts and deterministic lookup
- [ ] **P30-02** `[Web UI]` **facets** — M9 faceted search/filter UI and aggregations: colours, colour identity (only/and/or), power, toughness, rarities, sets, formats, banned/restricted, types, supertypes, subtypes, symbols, mana costs, artists, colour count, CMC/paper/MTGO ranges; plus deal and hunter-alert filters
- [ ] **P30-03** `[CLI]` **card detail** — M9/M10 card detail page with printings, legalities and rulings
- [ ] **P30-05** `[CLI]` **import** — M35 batch card data import pipeline: JSON array/object, ES-style hits export, JSONL; validation, upsert, export and hash provenance
- [ ] **P30-06** `[CLI]` **search** — M9 full-text/oracle search: name, rules/reminderless text, type-line and flavour inputs with AND/OR/NOT, parentheses, quotes, prefix wildcard and ~ card-name marker
- [ ] **P30-07** `[Data]` **index** — Elasticsearch indexes/aggregations replaced by embedded SQLite FTS5 plus local facet aggregation queries
- [ ] **P30-08** `[Web UI]` **api** — API/route parity replacement: documented REST routes for search/facets/card/deals/alerts/import/export/provenance/status/healthz with 400/404 error envelope and named 404 fallback
- [ ] **P30-09** `[Web UI]` **ui** — Web UI parity: embedded browser for search/facets/results (grid/list/table), sort, pagination, card detail modal, deals, hunter alerts and batch import
- [ ] **P30-10** `[CLI]` **packaging** — No Elasticsearch/Java/Node runtime; single Rust binary with shared port-core/port-ui, axum/tokio/rusqlite/rust-embed, embedded migrations/assets/fixtures, SQLite under --data-dir, --headless + serve + /healthz + provenance

**Out of scope — no action (2):**

- **P30-04** **images** — M22 card images/art: per-printing image references and artwork display _(Exact missing input: card artwork image files / licensed image snapshot are not supplied (Wizards artwork is copyrighted) and no live site fetch or scraping is permitted; image_uri fields remain null, UI shows an explicit placeholder, and no image assets are…)_
- **P30-11** **schema** — Exact upstream query/index schema parity (Elasticsearch testcards/card mapping, SearchKit query bodies and full mtg-json index snapshots) _(Exact missing input: upstream Elasticsearch 1.x index/mapping fixture and reference ES query/response snapshots (plus the full mtg-json card corpus) are not supplied, and Elasticsearch/Java is intentionally not a runtime; the port implements a documented SQLi…)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P31 MagicTCGPriceAPI

**What it is:** Simple JSON price API for Magic cards.

**Program:** `port-p31-magictcgpriceapi`

**Compare with:** Original http://magictcgprices.appspot.com/ returns HTTP 503. Use Wayback archived responses and the README https://github.com/bedoherty/MagicTCGPriceAPI; compare JSON shapes and cache headers, not live prices.

**Start it:**

```sh
mkdir -p ~/mtg-test/p31
port-p31-magictcgpriceapi --headless --data-dir ~/mtg-test/p31 serve --addr 127.0.0.1:18131
```

Open **http://127.0.0.1:18131/** . The terminal stays open while you test.

**Matrix:** 13 rows — 12 to test (pass), 0 blocked, 1 out of scope.

**5-minute smoke test (do these first):**

- **P31-01** — M17 price book import (TCGPlayer/eBay etc. shape)
- **P31-10** — No scraping by default; permitted price book imports only
- **P31-02** — Per-card price quote endpoint
**Reference screenshots:** 36 files starting `P31-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P31-after-local-cards-desktop.png, P31-after-local-history-desktop.png, P31-after-local-history-mobile.png, P31-after-local-home-desktop.png` (and 32 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-23.md`.

**Complete checklist — tick every row you test (12 pass rows):**

- [ ] **P31-01** `[CLI]` **import** — M17 price book import (TCGPlayer/eBay etc. shape)
- [ ] **P31-02** `[App]` **api** — Per-card price quote endpoint
- [ ] **P31-03** `[App]` **api** — Per-printing price quote endpoint
- [ ] **P31-04** `[App]` **api** — Card image URL endpoint
- [ ] **P31-05** `[CLI]` **history** — Price history/time series
- [ ] **P31-06** `[App]` **api** — JSON API response parity
- [ ] **P31-07** `[App]` **cache** — Caching/rate-limit behavior
- [ ] **P31-09** `[API]` **cli+http** — CLI/HTTP server parity
- [ ] **P31-10** `[CLI]` **policy** — No scraping by default; permitted price book imports only
- [ ] **P31-11** `[Web UI]` **packaging** — No PHP/Python runtime; Rust single binary
- [ ] **P31-12** `[App]` **api** — Exact legacy API route/field parity
- [ ] **P31-13** `[App]` **api** — Empty/missing cardname legacy compatibility

**Out of scope — no action (1):**

- **P31-08** **adapters** — Vendor feed adapters (terms/permission-gated) _(No live fetch or scraping is performed; upstream scrapers are replaced by user-supplied local price books. Exact missing input: written permission/terms clearance and licensed offline feed snapshots for the four legacy vendor sources)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P32 mtg-mazz3rr

**What it is:** Decklist parser/importer/exporter (Forge/XMage formats).

**Program:** `port-p32-mtg-mazz3rr`

**Compare with:** Original is https://github.com/mazz3rr/mtg with release .dck dumps and no hosted UI. Compare import/export file formats and documented behaviour; use the checklist and screenshots for look/feel.

**Start it:**

```sh
mkdir -p ~/mtg-test/p32
port-p32-mtg-mazz3rr --headless --data-dir ~/mtg-test/p32 serve --addr 127.0.0.1:18132
```

Open **http://127.0.0.1:18132/** . The terminal stays open while you test.

**Matrix:** 10 rows — 8 to test (pass), 0 blocked, 2 out of scope.

**5-minute smoke test (do these first):**

- **P32-04** — Parse Arena/MTGO/Forge/XMage text: About/Name, Deck/Main/Maindeck/Sideboard/Commander/Companion headers incl. multilingual aliases and count suffixes, regular/extended/inverted li…
- **P32-05** — Resolve cards, validate 4-of cap or commander singleton, basics unlimited, minimum 60 main+commander, sideboard max 15 cut, commander sideboard discard, companion validation/inser…
- **P32-08** — Normalised outputs: arena/regular and arena-extended decklists, JSON metadata+decklist, Forge [metadata]/[Commander]/[Main]/[Sideboard], XMage NAME/FORMAT/SOURCE lines with SB: si…
**Reference screenshots:** 38 files starting `P32-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P32-after-local-card-desktop.png, P32-after-local-card-mobile.png, P32-after-local-cards-desktop.png, P32-after-local-cards-mobile.png` (and 34 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-37.md`.

**Complete checklist — tick every row you test (8 pass rows):**

- [ ] **P32-03** `[CLI]` **cards/snapshots/import-cards/export-cards CLI+HTTP** — Import Scryfall-shaped bulk snapshots (array, data[], cards[]), skip tokens and cards legal nowhere, version+sha256 snapshots, active snapshot replacement, lookup by name/set+collector/oracle/scryfall id, split first-face fallback, byte-exact export; UI card bulk import form
- [ ] **P32-04** `[CLI]` **parse-decklist CLI+HTTP** — Parse Arena/MTGO/Forge/XMage text: About/Name, Deck/Main/Maindeck/Sideboard/Commander/Companion headers incl. multilingual aliases and count suffixes, regular/extended/inverted lines, 4x, SB:, comments, duplicate-line quantity merge, multiface separator normalization, multiple decklists, Forge [metadata]/[Commander]/[Main]/[Sideboard] + Name= and XMage NAME:/[SET:COLLECTOR]/SB: exports import back
- [ ] **P32-05** `[CLI]` **normalize CLI+HTTP; stored normalized decks** — Resolve cards, validate 4-of cap or commander singleton, basics unlimited, minimum 60 main+commander, sideboard max 15 cut, commander sideboard discard, companion validation/insertion, compute regular/extended decklists, color/identity/archetype/theme/avg_cmc/type/rarity/set stats and warnings
- [ ] **P32-06** `[CLI]` **decks/decklists/imports/provenance + state export/import** — SHA-256 content hashes for raw inputs and regular/extended decklists; UUID-form decklist IDs from hashes; shared decklist table dedupes by hash; deck and import dedupe; provenance.jsonl embedded/import entries; state export/import round-trip
- [ ] **P32-07** `[CLI]` **--import/--source global + import/import-cards/import-deck CLI+HTTP** — Explicit source required for imports (user-supplied, permitted-fixture, permitted-snapshot); auto-detect state JSON, Scryfall-shaped card JSON or decklist text; missing source -> source_required; unknown -> unknown_source; no default fetch
- [ ] **P32-08** `[CLI]` **export-deck CLI+HTTP export field** — Normalised outputs: arena/regular and arena-extended decklists, JSON metadata+decklist, Forge [metadata]/[Commander]/[Main]/[Sideboard], XMage NAME/FORMAT/SOURCE lines with SB: sideboard/commander; split cards use first face; unknown format -> bad_query; descriptive generated export filenames + --out-dir/attachment Content-Disposition download
- [ ] **P32-09** `[CLI]` **source policy + source registry** — No HTTP client or default fetch; sources table has 3 allowed modes and 44+ disabled names; disabled sources refused with source_disabled (HTTP 403 / CLI exit 1) before mutation; unknown/missing sources named errors
- [ ] **P32-10** `[CLI]` **port-p32-mtg-mazz3rr crate and release binary** — Single Rust binary with embedded SQLite/rusqlite (bundled), embedded migrations/fixtures/assets via include_str/rust-embed, shared port-core/port-ui, SQLite under --data-dir with 0700 dir and 0600 DB/provenance, --headless + serve + /healthz + responsive server-rendered UI (skip link, focus-visible, labelled forms, table scroll regions, export links) + provenance

**Out of scope — no action (2):**

- **P32-01** **youtube scraper** — Live YouTube decklist scraping is not ported; no HTTP client exists; source youtube is registered disabled and refused with source_disabled _(fixtures/sources.json disabled registry; CLI exit 1 source_disabled and HTTP 403 source_disabled; no network dependency in crate)_
- **P32-02** **site scraper registry** — All live deck-site scrapers are out of scope; 43+ site names (aetherhub, archidekt, 17lands, goldfish, moxfield, tappedout, edhrec, etc.) plus mtggoldfish alias are registered disabled and refused by name _(fixtures/sources.json disabled_count >= 44; CLI source_disabled before DB mutation; HTTP 403; no scraping code or network client)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P33 whatsinstandard

**What it is:** Standard format rotation tracker (which sets are legal when).

**Program:** `port-p33-whatsinstandard`

**Compare with:** Live: https://whatsinstandard.com/ (source: https://github.com/glacials/whatsinstandard). Compare the timeline/sets list and legal-set answers.

**Start it:**

```sh
mkdir -p ~/mtg-test/p33
port-p33-whatsinstandard --headless --data-dir ~/mtg-test/p33 serve --addr 127.0.0.1:18133
```

Open **http://127.0.0.1:18133/** . The terminal stays open while you test.

**Matrix:** 10 rows — 9 to test (pass), 0 blocked, 1 out of scope.

**5-minute smoke test (do these first):**

- **P33-04** — Set list exposes all sets with release/enter and exit exact+rough dates, codename, nullable 3-char [A-Z0-9]{3} code, and gatherer symbol URLs for C/U/R/M; embedded UI timeline fol…
- **P33-07** — Embedded rust-embed UI at / and /about: upstream-style header with logo/title/subtitle, Follow the bot dropdown (Mastodon/Twitter) and recently-dropped toggle (aria-controls/aria-…
- **P33-05** — Bans array is preserved oldest-to-newest; current bans filter by setCode membership in undropped sets (UI/`/api/bans`) and standard sets (`standardBans`); UI shows banned cards as…
**Reference screenshots:** 24 files starting `P33-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P33-after-local-about-desktop.png, P33-after-local-bans-desktop.png, P33-after-local-bans-mobile.png, P33-after-local-changelog-desktop.png` (and 20 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-15.md`.

**Complete checklist — tick every row you test (9 pass rows):**

- [ ] **P33-01** `[CLI]` **rotation calendar data** — M21 Standard set enter/exit dates: upstream internal.json sets carry enter_date/exit_date and rough dates; API v6 maps them to enterDate/exitDate with exact+rough, and set legality is inclusive enter <= now < exit (hasEntered/isDropped use exact <= now)
- [ ] **P33-02** `[App]` **legality windows / rotation schedule** — Rounds group sets by exitDate.rough preserving set order and sort chronologically by exact or rough date; relevant rounds exclude dropped rounds, keep fully released rounds and the first two unreleased rounds; the earliest undropped round inherits the next known exact set enter date as its exact rotation timestamp while retaining its rough quarter; dropped rounds and/or standard sets are exposed
- [ ] **P33-03** `[API]` **API v6 JSON endpoint** — GET /api/v6/standard.json returns root {$schema, deprecated:false, sets:[{name,codename,code,symbol{common,uncommon,rare,mythicRare},enterDate{exact,rough},exitDate{exact,rough}}], bans:[{cardName,cardImageUrl,setCode,reason,announcementUrl}]} in upstream camelCase field order; nullable name/code/codename and null-code symbol URLs match upstream template
- [ ] **P33-04** `[Web UI]` **set list with release dates/symbols** — Set list exposes all sets with release/enter and exit exact+rough dates, codename, nullable 3-char [A-Z0-9]{3} code, and gatherer symbol URLs for C/U/R/M; embedded UI timeline follows upstream layout with set name and right-aligned code badge (clean-room substitute for upstream symbol icon), muted relative entry label on unreleased sets, and expandable Scryfall/MTG Wiki link buttons
- [ ] **P33-05** `[CLI]` **ban list schedule** — Bans array is preserved oldest-to-newest; current bans filter by setCode membership in undropped sets (UI/`/api/bans`) and standard sets (`standardBans`); UI shows banned cards as two-column image cards with reason plus Scryfall/Announcement buttons and explicit empty state
- [ ] **P33-06** `[CLI]` **history / archive of past rotations** — Full superset snapshot retains historical and upcoming sets (58 sets: Kaladesh through 2027); dropped rounds/sets are filterable via /api/sets?status=dropped and /api/rounds dropped list; most recent dropped round is exposed as recentlyDropped and reachable through the UI toggle
- [ ] **P33-07** `[Web UI]` **web UI rotation timeline** — Embedded rust-embed UI at / and /about: upstream-style header with logo/title/subtitle, Follow the bot dropdown (Mastodon/Twitter) and recently-dropped toggle (aria-controls/aria-expanded), bracketed two-column round timeline with Legal until/Illegal since labels, code badges/relative entry labels and expandable set links, recently dropped section, two-column banned cards with images and outbound buttons, What is Standard sidebar with Related sets/formats, 2023-05-07 rules change log toggle and social links, loading/error/empty states
- [ ] **P33-09** `[CLI]` **offline snapshot refresh mode** — Single binary needs no network or external runtime; user-supplied internal.json or API v6 standard.json refreshes the local snapshot via `--import`, `--headless import`, or POST /api/import; snapshots are versioned with source+sha256 and recorded to provenance.jsonl; SQLite under --data-dir with 0700/0600 modes
- [ ] **P33-10** `[Data]` **exact route/JSON field parity** — Exact upstream route path /api/v6/standard.json and companion /api/v6/schema.json; generated JSON field names/order match upstream v6 schema and generate.js output; unknown routes return JSON 404 error envelope, invalid queries return 400 bad_query

**Out of scope — no action (1):**

- **P33-08** **client libraries** — Upstream repository ships no client library or SDK package; the documented API is plain HTTP curl-able JSON (web/api/README.md) _(No upstream client-library surface exists to port; upstream mobile app and Firebase functions are out of scope (social posting/network credentials). Port documents direct HTTP endpoints /api/v6/standard.json and /api/v6/schema.json)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P34 magic-preconstructed-decks

**What it is:** Browser for preconstructed decklists by set.

**Program:** `port-p34-magic-preconstructed-decks`

**Compare with:** Original is the dataset repo https://github.com/taw/magic-preconstructed-decks with a public viewer at https://mtg.wtf/deck (e.g. https://mtg.wtf/deck/blb/hare-raising). Compare browse-by-set, deck detail and export.

**Start it:**

```sh
mkdir -p ~/mtg-test/p34
port-p34-magic-preconstructed-decks --headless --data-dir ~/mtg-test/p34 serve --addr 127.0.0.1:18134
```

Open **http://127.0.0.1:18134/** . The terminal stays open while you test.

**Matrix:** 10 rows — 8 to test (pass), 0 blocked, 2 out of scope.

**5-minute smoke test (do these first):**

- **P34-05** — Browse/filter local precons by q (name/slug/set/type), type, set, format, category with limit/offset pagination and totals; HTML browse page with labeled form, table and deck link…
- **P34-06** — Export upstream plain-text decklist layout (NAME/SOURCE/DATE comments, COMMANDER prefix, annotations/flags, Sideboard section) byte-for-byte, plus canonical JSON deck/array export…
- **P34-02** — Parse plain-text decklist metadata and sections and JSON deck fields name,type,category,format,set_code,set_name,release_date,cards,sideboard,commander,source,display,languages; m…
**Reference screenshots:** 30 files starting `P34-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P34-after-local-deck-desktop.png, P34-after-local-deck-mobile.png, P34-after-local-deckcmd-desktop.png, P34-after-local-deckcmd-mobile.png` (and 26 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-40.md`.

**Complete checklist — tick every row you test (8 pass rows):**

- [ ] **P34-01** `[API]` **CLI --import/import/export + HTTP POST /api/import + GET /api/export + provenance.jsonl** — Embedded clean-room fixture dataset seeds SQLite only when empty; user-supplied JSON arrays or {decks:[...]} and upstream build_jsons section-map card shapes validate, upsert, hash and append provenance; malformed payloads return bad_request with per-deck errors
- [ ] **P34-02** `[API]` **SQLite deck metadata + deck_cards boards + CLI show/parse-decklist + HTTP /api/decks/{id} + /api/parse-decklist** — Parse plain-text decklist metadata and sections and JSON deck fields name,type,category,format,set_code,set_name,release_date,cards,sideboard,commander,source,display,languages; merge duplicates; expose exact card entries and counts
- [ ] **P34-03** `[API]` **CLI sets/set/annotations + HTTP /api/sets /api/sets/{code} /api/annotations + upstream [SET]/[SET:NUM]/[foil]/[etched]/[token] parsing** — Set code/name catalog from committed fixture; parse and index cross-set annotations with set/number/count/flags; expose per-set annotation counts and explicit symbol metadata (null asset because upstream provides no symbol artwork)
- [ ] **P34-04** `[API]` **CLI validate-card-names/validate-metadata/build-jsons + HTTP GET/POST /api/validate/card-names /api/validate/metadata /api/build-jsons** — Parse plain-text decklists; validate card names against embedded whitelist with duplicate warnings and did-you-mean Levenshtein suggestions; validate metadata source/title/filename/all-caps rules; build upstream-shape decks JSON sorted by set_code,name with deck-type section size/range validation
- [ ] **P34-05** `[API]` **CLI list/search/show + HTTP /api/decks /api/decks/{selector} + embedded UI / /decks /decks/{selector}** — Browse/filter local precons by q (name/slug/set/type), type, set, format, category with limit/offset pagination and totals; HTML browse page with labeled form, table and deck links; 400 bad_query / 404 not_found envelopes
- [ ] **P34-06** `[API]` **CLI export --format txt|json / export-all --format json|txt + HTTP /api/decks/{id}/txt /api/decks/{id}/json /api/export** — Export upstream plain-text decklist layout (NAME/SOURCE/DATE comments, COMMANDER prefix, annotations/flags, Sideboard section) byte-for-byte, plus canonical JSON deck/array exports and export-all trees; import-export round-trip
- [ ] **P34-07** `[API]` **CLI pool + HTTP /api/pool + UI /pool** — Precon-only card pool indexed from main/sideboard/commander entries of local decks with q substring, deck selector, board filter, limit/total counts and annotation metadata; no out-of-dataset cards
- [ ] **P34-09** `[CLI]` **cargo build --release -p port-p34-magic-preconstructed-decks + CLI --version/--data-dir/--headless + serve /healthz** — Single Rust binary with embedded migrations/assets/fixtures, bundled SQLite under --data-dir (WAL, 0600 db / 0700 dir), default ~/.local/share/mtg-ports/p34-magic-preconstructed-decks, --headless CLI, serve HTTP, /healthz; no Ruby/JVM/Node/Python runtime

**Out of scope — no action (2):**

- **P34-08** **Full dataset import/enrichment** — Ingest the 1,694-deck 8ullyMaguire deck_migration_tool/decks_v2.json precon dataset and/or full taw 3,173-deck plain-text corpus with provenance _(BLOCKED: exact missing inputs = 8ullyMaguire/mtg deck_migration_tool/decks_v2.json (1,694 decks, no LICENSE on repo/subproject) and full taw/magic-preconstructed-decks data/ tree (3,173 .txt decklists, ~17 MB, repo has no LICENSE file); neither is redistribut…)_
- **P34-10** **Byte-for-byte comparison of built decks.json against the full upstream dataset output** — Exact schema/byte parity of build_jsons output against the complete upstream data/ tree; clean-room fixture schema parity is pinned by committed fixtures _(BLOCKED: exact missing inputs = full upstream taw/magic-preconstructed-decks data/ dataset and generated decks.json reference (repo has no LICENSE, not committed); clean-room schema parity proven on committed fixtures (2 decklists build to upstream field shap…)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P35 MTG Printable Labels

**What it is:** Printable label sheets for set symbols (PDF).

**Program:** `port-p35-mtg-printable-labels`

**Compare with:** Original is a static GitHub repo with image-only PDFs (https://github.com/mariofmachado/MTG-Printable-Labels) — no runnable app. Compare sheet layout (4x15 grid, 60/page) against the reference PDFs or the port's golden fixture; don't expect copied art.

**Start it:**

```sh
mkdir -p ~/mtg-test/p35
port-p35-mtg-printable-labels --headless --data-dir ~/mtg-test/p35 serve --addr 127.0.0.1:18135
```

Open **http://127.0.0.1:18135/** . The terminal stays open while you test.

**Matrix:** 11 rows — 9 to test (pass), 0 blocked, 2 out of scope.

**5-minute smoke test (do these first):**

- **P35-03** — Derive uppercase set code, set name and group/release-date detail text from the local catalog and render readable text on each label in all output formats
- **P35-07** — Select one set, a comma-separated list or the full catalog; dedupe codes, sort by release date/name/code, paginate labels onto sheets and report totals/pages consistently
- **P35-08** — Headless generation to file or '-' stdout with JSON summary, catalog queries, set import/export, persistent sheet history and HTTP serve with upstream-shaped JSON error envelopes…
**Reference screenshots:** 26 files starting `P35-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P35-after-local-home-desktop.png, P35-after-local-home-mobile.png, P35-after-local-home-sheet-desktop.png, P35-after-local-home-sheet-mobile.png` (and 22 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-25.md`.

**Complete checklist — tick every row you test (9 pass rows):**

- [ ] **P35-01** `[API]` **CLI generate --format pdf + GET /api/sheet?format=pdf + POST /api/generate** — Generate clean-room multi-page label/sticker sheet PDFs (vector rects/lines/text, built-in Helvetica Type1 fonts) from the local set catalog for US Letter and other paper sizes; deterministic bytes, valid xref/startxref, page MediaBox and page count
- [ ] **P35-03** `[API]` **CLI sets/set/layout + HTTP /api/sets /api/sets/{code} /api/layout + SVG/PDF/PNG text** — Derive uppercase set code, set name and group/release-date detail text from the local catalog and render readable text on each label in all output formats
- [ ] **P35-04** `[API]` **CLI layout/generate --layout divider + HTTP /api/layout + UI preview** — Divider-tab grid layout: default 2x5 landscape letter grid with border, variant accent bar, reserved symbol slot, code/name/detail baselines and cut rule; card layout 2x3 with header band; both paginate by cols*rows; variant ink palette follows rendered upstream variants (default #111111, uncommon #707883, rare #a48f4c)
- [ ] **P35-05** `[CLI]` **CLI --page-size/--orientation/--margin/--gutter/--cols/--rows/--label-width/--label-height + HTTP query params + UI form** — Support letter/a4/legal paper, portrait/landscape, inch margins/gutters, grid overrides and explicit label dimensions with deterministic validation (bad_query on invalid or non-fitting grid); rows accepted up to 16 (compact sheet uses 15)
- [ ] **P35-06** `[CLI]` **CLI generate --layout card --format svg|pdf|png + GET/POST HTTP sheet/generate + PNG preview** — Produce deterministic SVG, PDF and raster RGB PNG sheet outputs from the same paint-operation list, including card layout, multi-page canvases and pixel-valid PNG encoding (pure-Rust fixed-Huffman zlib, 5x7 bitmap font)
- [ ] **P35-07** `[API]` **CLI --set/--sets/--all + HTTP /api/layout /api/sheet /api/generate** — Select one set, a comma-separated list or the full catalog; dedupe codes, sort by release date/name/code, paginate labels onto sheets and report totals/pages consistently
- [ ] **P35-08** `[API]` **CLI generate/layout/sets/set/status/sheets/sheet/import/serve + global --import/--export/--headless/--data-dir/--version; GET /sheets/{id}/download artifact endpoint** — Headless generation to file or '-' stdout with JSON summary, catalog queries, set import/export, persistent sheet history and HTTP serve with upstream-shaped JSON error envelopes and exit codes
- [ ] **P35-09** `[CLI]` **cargo build --release -p port-p35-mtg-printable-labels + embedded rust-embed assets/fixtures/migrations + PDF base-14 fonts + SVG generic font stack** — Ship one Rust binary that owns migrations/assets/fixtures, bundled SQLite under --data-dir (WAL, 0600 db / 0700 dir), no network/Adobe/CDN/font files at runtime, /healthz and persistence across restart
- [ ] **P35-11** `[API]` **CLI --layout sheet + HTTP /api/layout?layout=sheet + GET /api/sheet + UI layout select** — Compact Letter-landscape sheet layout: 4 columns x 15 rows (60 labels/page), borderless labels with set name over CODE • Month YYYY, text block left and reserved dashed symbol slot right, and short cut tick marks in page margins on row/column boundaries; variant ink palette default #111111, uncommon #707883, rare #a48f4c

**Out of scope — no action (2):**

- **P35-02** **Serialized symbol metadata + reserved dashed symbol slot on labels + GET /api/sets** — Render the upstream Keyrune set symbol glyph per set on every label _(BLOCKED: exact missing input = the per-set Keyrune SVG glyph set (third-party GPL-3.0 artwork under upstream _resources/keyrune-master/svg, credited to keyrune.andrewgioia.com) which is not copied into this clean-room port. symbol_source.available=false, asse…)_
- **P35-10** **Byte-for-byte comparison of generated sheets against upstream PSD/PDF template** — Match the exact upstream 4-page landscape label template positions, artwork, fonts and default/uncommon/rare PDF variants byte-for-byte _(BLOCKED: exact missing input = permitted upstream layout reference fixture. Upstream MTG-Set-Labels-2020.pdf / --uncommon.pdf / --rare.pdf are Adobe image-only PDFs (4 pages, 3301x2550 pt; sha256 b60eabe4c67925648e87e2c257e7b03f1b4e95d6dc18c519384b3a2e436ca6a…)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P36 CardConjurer

**What it is:** Custom Magic card image creator with frames, text and art.

**Program:** `port-p36-cardconjurer`

**Compare with:** Live: https://cardconjurer.com/ (source: https://github.com/shopglobal/cardconjurer). Compare landing/creator/templates layout and live preview behaviour; the local port uses clean-room frames/assets.

**Start it:**

```sh
mkdir -p ~/mtg-test/p36
port-p36-cardconjurer --headless --data-dir ~/mtg-test/p36 serve --addr 127.0.0.1:18136
```

Open **http://127.0.0.1:18136/** . The terminal stays open while you test.

**Matrix:** 15 rows — 14 to test (pass), 0 blocked, 1 out of scope.

**5-minute smoke test (do these first):**

- **P36-13** — Server-rendered embedded web UI with green brand header/active nav/footer, home hero on /, labeled editor form, checkerboard sticky preview with live updates and preview status, t…
- **P36-04** — Type line, multi-line rules text, power/toughness for creatures/tokens/DFC, loyalty for planeswalkers, defense for battles and saga chapter reminder text render into the card; fra…
- **P36-07** — Double-faced cards render front and split back panes from SideSpec fields (name/type/rules/P/T); token cards render a token header with token_of optional; validation requires a co…
**Reference screenshots:** 46 files starting `P36-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P36-after-local-about-desktop.png, P36-after-local-about-mobile.png, P36-after-local-cards-1-desktop.png, P36-after-local-cards-1-mobile.png` (and 42 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-4.md`.

**Complete checklist — tick every row you test (14 pass rows):**

- [ ] **P36-01** `[API]` **CLI status/cards/card/create/update/delete/render/sheet/import/export + HTTP /api/* + UI /** — Local custom card generator: 14 clean-room fixture cards and 6 template layouts seeded into SQLite under --data-dir; crud/search/render flows work headless and over HTTP with no external runtime; provenance records embedded fixture SHA-256s.
- [ ] **P36-02** `[CLI]` **CardSpec frame/frame_style/border/watermark + render::render_svg/render_png + CLI/HTTP/UI** — All 11 frames (creature, instant, sorcery, enchantment, artifact, planeswalker, land, battle, dfc, token, saga), both frame styles (classic, modern), five borders (black, white, silver, gold, borderless), text and uploaded-image watermarks, plus foil/nyx/miracle/rarity-stamp overlays; each frame/style/border renders deterministic 745x1040 SVG/PNG.
- [ ] **P36-03** `[API]` **parse_mana_cost + /api/mana/symbols /api/mana/symbol + /api/validate + CLI symbols/symbol-svg** — Brace mana-cost parser covers generic 0..99, W/U/B/R/G/C colours, X, energy E, two-colour hybrids {W/U}, 2/colour hybrids {2/R}, phyrexian {W/P}, 49-symbol catalog with deterministic 64x64 SVG per symbol, cmc and color computation; malformed costs return bad_mana_cost.
- [ ] **P36-04** `[API]` **CardSpec + validate + render text boxes + UI editor fields + /api/validate** — Type line, multi-line rules text, power/toughness for creatures/tokens/DFC, loyalty for planeswalkers, defense for battles and saga chapter reminder text render into the card; frame-specific stat requirements enforced with named error codes.
- [ ] **P36-05** `[API]` **CardSpec art_data_url/art_placement/watermark_data_url/watermark_placement + /api/render + UI upload controls + CLI render** — Artwork and watermark image uploads via validated data:image/png and data:image/svg+xml URLs with x/y/scale placement, clean-room compositing into both SVG and PNG (including compressed PNG decode); remote URLs and invalid data rejected; UI file inputs convert to data URLs and send hidden fields.
- [ ] **P36-06** `[API]` **CardSpec set_code/set_symbol/collector_number/artist/rarity + render footer/set badge/rarity + UI/API** — Set code, collector number, artist credit, set-symbol badge text and rarity (common/uncommon/rare/mythic) render in the bottom info band and rarity stamp; all fields round-trip through SQLite, CLI, HTTP and UI.
- [ ] **P36-07** `[API]` **CardSpec frame=dfc/token + SideSpec back fields + render DFC split/token header + UI back/tokenOf fields + import/export** — Double-faced cards render front and split back panes from SideSpec fields (name/type/rules/P/T); token cards render a token header with token_of optional; validation requires a complete back for dfc and P/T for token; UI exposes back fieldset and token copy-of input.
- [ ] **P36-08** `[API]` **render_png + /api/cards/{selector}/render?format=png + /api/render?format=png + UI preview/download + CLI render --format png** — Deterministic PNG export at 745x1040 through a hand-written PNG encoder (CRC32, zlib stored blocks, RGB scanlines) with X-Port-Sha256 header; clean-room renderer avoids any image crate; previews in UI use PNG blobs.
- [ ] **P36-09** `[API]` **pdf::single_card_pdf + /api/cards/{selector}/render?format=pdf + /api/render?format=pdf + CLI render --format pdf** — Single-card PDF export from the 745x1040 raster using a minimal deterministic PDF 1.4 writer (FlateDecode image XObject, 63x88 mm slot centered on A4, cut-outline note, Helvetica footer); valid PDF and stable bytes.
- [ ] **P36-10** `[API]` **pdf::sheet_pdf + /api/sheet GET/POST + CLI sheet --ids/--file + UI /sheet** — A4 sheet layout placing nine cards per page in a 3x3 grid of 63x88 mm slots with cut outlines and page-numbered footer, supporting card id selectors or raw specs via CLI/API and checkbox selection in the UI.
- [ ] **P36-11** `[API]` **Template struct + store template CRUD + /api/templates* + CLI templates/template/create-template/update-template/delete-template + UI /templates /templates/new /templates/{id}/edit** — Browse 6 built-in clean-room templates, create/edit/delete custom template layouts (slug id, frame style, border, frame override, title Y, art box, text box, accent colour, font, description) with previews; built-ins are read-only and reject update/delete with builtin_template_read_only; duplicate ids conflict.
- [ ] **P36-12** `[API]` **FontAsset fixture + resolve_font + render SVG data-font + /api/fonts* + UI /fonts + Template font/art_box/text_box** — Two embedded font assets (port-sans 8px advance, port-serif 9px advance; 95 glyphs ASCII 32..126 DejaVu-derived table) with standalone SVG previews; templates carry font plus live art/text boxes, title offset and accent so layout changes alter both SVG and PNG deterministically.
- [ ] **P36-13** `[Data]` **UI routes / /creator /cards /cards/new /cards/{id} /cards/{id}/edit /templates /template /templates/new /templates/{id}/edit /sheet /fonts /about + assets/app.js** — Server-rendered embedded web UI with green brand header/active nav/footer, home hero on /, labeled editor form, checkerboard sticky preview with live updates and preview status, template browser/editor with inline preview thumbnails, card list/search, card detail with PNG/SVG/PDF links, sheet selector and fonts/mana catalog with larger tiles; JavaScript controller saves (POST/PUT), previews via /api/render, converts uploads to data URLs, hides unsaved export links, deletes cards and saves templates and sheets with no external CDN.
- [ ] **P36-14** `[CLI]` **Rust single binary port-p36-cardconjurer + rust-embed OwnAssets + port-ui fallback + --headless/--data-dir/serve/--version + /healthz** — One cargo crate builds one release binary embedding migrations, fixtures, and static UI assets via rust-embed/port-ui; bundled rusqlite SQLite under --data-dir with 0700/0600 modes, provenance JSONL, headless CLI and axum serve with /healthz reporting ui_assets; zero Node/JS/Python/network runtime.

**Out of scope — no action (1):**

- **P36-15** **Byte-for-byte comparison with upstream CardConjurer templates, frames, mana symbol PNGs and sample card renders** — Exact upstream CardConjurer template/render parity requires redistributing upstream frames, template artwork, WotC mana symbol PNGs and third-party fonts/images that are unavailable under a redistributable licence; this… _(BLOCKED: exact missing inputs = upstream shopglobal/cardconjurer template/frame/set-symbol image tree and WotC mana symbol artwork (upstream data/manaSymbols/*.png, data/background*.png, Sample Cards/*.png) plus third-party font/frame assets shipped under CC…)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P37 mana suite

**What it is:** Mana symbol icons, fonts and CSS helpers.

**Program:** `port-p37-mana-suite`

**Compare with:** Live: https://mana.andrewgioia.com/ (redirects from https://andrewgioia.github.io/mana/); source https://github.com/andrewgioia/mana. Compare the icons/attributes/cheatsheet pages and copyable class names.

**Start it:**

```sh
mkdir -p ~/mtg-test/p37
port-p37-mana-suite --headless --data-dir ~/mtg-test/p37 serve --addr 127.0.0.1:18137
```

Open **http://127.0.0.1:18137/** . The terminal stays open while you test.

**Matrix:** 25 rows — 18 to test (pass), 0 blocked, 7 out of scope.

**5-minute smoke test (do these first):**

- **P37C-03** — render/parse accept and render single colour, two-colour, hybrid and phyrexian classes including wu/wb/ub/ur/br/bg/rg/rw/gw/gu, 2w..2g, cw..cg, wp..gp, wup..gup and loyalty symbols
- **P37C-01** — Server-rendered HTML matches react-mana Mana output: <i> element with title/alt labels for valid symbols, class list, aria-hidden, and props symbol/size/cost/shadow/half/fixed/loy…
- **P37C-06** — Valid symbols get title and alt equal to react icons[symbol]; unknown symbols omit title/alt; aria-hidden="true" is always present; custom className preserved and HTML-escaped; da…
**Reference screenshots:** 25 files starting `P37-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P37-after-local-attributes-desktop.png, P37-after-local-attributes-detail-desktop.png, P37-after-local-attributes-mobile.png, P37-after-local-cheatsheet-desktop.png` (and 21 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-8.md`.

**Complete checklist — tick every row you test (18 pass rows):**

- [ ] **P37A-02** `[CLI]` **CSS classes for all mana symbols** — Every upstream mana glyph class renders a ::before content rule with the exact upstream codepoint; generated CSS includes .ms base plus all 560 class rules
- [ ] **P37A-03** `[CLI]` **M22 symbol coverage** — Basic W/U/B/R/G, colourless C, snow S, X/Y/Z, generic 0-20/100/1000000, hybrid two-colour/2-colour, phyrexian single and hybrid, energy E, poison/toxic (ability-toxic), loyalty up/down/zero/start and tap/untap classes are present with SVG glyphs
- [ ] **P37A-04** `[App]` **M22 symbol classes subset** — All upstream .ms-* glyph classes are served, not just the M22 w/u/b/r/g subset; class inventory matches embedded fixture and CSS selectors
- [ ] **P37A-05** `[CLI]` **symbol JSON/metadata** — GET /api/symbols returns source/class/label/category/content/codepoint/css_class/svg_url entries queryable by source, category, search and limit; GET /api/symbols/{source}/{class} returns one symbol; GET /api/categories groups counts
- [ ] **P37A-06** `[API]` **static asset HTTP endpoints** — Static HTTP endpoints serve generated mana CSS and local SVG glyphs: /api/css/mana.css, /static/mana.css, /svg/{class}.svg, /svg/{source}/{class}.svg, /static/glyphs/... plus /api/symbols
- [ ] **P37B-02** `[App]` **M22 partial mana symbol font/classes** — All 50 mtg-font .mi-* classes preserve upstream content codepoints; .mi-mana, .mi-mana-{w,u,b,r,g}, .mi-mana-w/-u/-b/-r/-g backgrounds and .mi-p/.mi-phyrexian aliases included
- [ ] **P37B-03** `[App]` **card font glyphs** — All mtg-font card/type/resource glyph classes (artifact, creature, enchantment, instant, land, multiple, planeswalker, planeswalk, sorcery, chaos, tap, untap, tombstone, infinite, energy, 0-19, x/y/z...) have local clean-room SVG glyphs and CSS content rules
- [ ] **P37B-04** `[App]` **CSS helper classes** — Helper classes .mi base, .mi-lg, .mi-2x..5x, .mi-fw, rotate-90/180/270, flip-horizontal/vertical, .mi-mana background circle, .mi-shadow, .mi-split two-half composition and mana colour backgrounds are generated
- [ ] **P37B-07** `[API]` **static asset endpoints** — Static HTTP endpoints serve mtg-font generated CSS and clean-room SVG glyphs: /api/css/mtg-font.css, /static/mtg-font.css, /svg/mtg-font/{class}.svg, /api/symbols/mtg-font/{class}
- [ ] **P37C-01** `[API]` **React <Mana> component props/API** — Server-rendered HTML matches react-mana Mana output: <i> element with title/alt labels for valid symbols, class list, aria-hidden, and props symbol/size/cost/shadow/half/fixed/loyalty/className
- [ ] **P37C-02** `[CLI]` **symbol string parser ({W}{U} etc.)** — parse-cost parses braced mana cost strings into ordered tokens: basic W/U/B/R/G/C/S/P/X/Y/Z/E, generic 0-20/100/1000000, hybrid W/U and reverse, 2/W, W/U/P phyrexian hybrids, T/Q, 1/2, INFINITY, POISON/TOXIC; malformed/unknown braces refused bad_query
- [ ] **P37C-03** `[Web UI]` **single/two-colour/hybrid/phyrexian symbols** — render/parse accept and render single colour, two-colour, hybrid and phyrexian classes including wu/wb/ub/ur/br/bg/rg/rw/gw/gu, 2w..2g, cw..cg, wp..gp, wup..gup and loyalty symbols
- [ ] **P37C-04** `[CLI]` **size/colour/variant props parity** — size accepts only 2x..6x; cost/shadow/half/fixed flags map exactly to ms-cost/ms-shadow/ms-half/ms-fw (shadow and half imply cost); loyalty only for loyalty symbols 0..20; className prepends custom class; color/background styling provided by generated mana CSS
- [ ] **P37C-05** `[CLI]` **mana cost string rendering** — render-cost /api/cost renders a whole cost string as a sequence of ms ms-<class> ms-cost <i> elements with labels; CLI render-cost and HTTP /api/cost agree
- [ ] **P37C-06** `[Web UI]` **attributes/labels/title** — Valid symbols get title and alt equal to react icons[symbol]; unknown symbols omit title/alt; aria-hidden="true" is always present; custom className preserved and HTML-escaped; data served via /api/react icons/categories
- [ ] **P37C-07** `[Web UI]` **static web component/plain HTML replacement** — Plain HTML custom element <mana-symbol symbol=... size=... cost shadow half fixed loyalty class-name> is embedded at /static/mana-element.js and mirrors component props; /api/render returns server-rendered plain HTML; UI at / exercises both
- [ ] **P37C-08** `[Data]` **no React runtime; single binary serves assets/html** — Single Rust binary embeds all UI/CSS/SVG assets via rust-embed, serves HTML at / and /about and static assets locally; no Node/React/npm process or network request at runtime
- [ ] **P37C-09** `[CLI]` **exact component props parity** — All documented react-mana props (symbol,size,cost,shadow,half,fixed,loyalty,className) and upstream valid/invalid component tests are mirrored in render_mana; invalid symbol yields only ms class, invalid sizes ignored, loyalty outside 0..20 ignored

**Out of scope — no action (7):**

- **P37A-01** **font assets (SVG/woff/ttf)** — Upstream ships SVG icon sources plus mana.woff2/woff/ttf/eot and mana.svg font binaries; clean-room port ships original local SVG glyph assets only _(Binary font files (woff/woff2/ttf/eot) not produced: upstream fonts contain Wizards-of-the-Coast-owned symbol artwork (font under SIL OFL 1.1) and this port must not copy that art; no clean-room vector outline set or font compiler is supplied. Embedded origin…)_
- **P37A-07** **font installation/build pipeline** — Upstream build compiles Less/Sass and packages font assets via npm scripts (lessc/sass); this single Rust binary serves pre-generated CSS and SVG glyphs with no Node/Sass/font build step _(Font installation/build pipeline not ported: upstream requires npm + lessc/sass and a font compiler (IcoMoon/fontforge-class tooling) to emit binary font files from proprietary-outline glyphs; no such compiler or licensed clean-room outline source is availabl…)_
- **P37A-08** **exact font/CSS class parity** — CSS class names/codepoint rules and glyph metadata match upstream; exact binary font glyph outlines do not match because no upstream font/art is copied _(Exact glyph outline parity blocked: upstream mana.ttf/woff/svg glyph outlines are WotC-owned symbol artwork and are deliberately not copied. Class/codepoint parity is exact (560 classes) and all SVG glyphs are original clean-room geometric assets with data-or…)_
- **P37B-01** **set symbol fonts/icons** — Upstream repository has no set symbol fonts/icons; README wishlist lists set symbols as a future todo (monochrome only) _(No upstream set-symbol behavior exists to port: upstream README wishlist explicitly says set symbols are not implemented; port catalog mirrors only the 50 implemented .mi glyph classes.)_
- **P37B-05** **font-generation pipeline** — Upstream fonts were generated with the closed fontastic.me web tool and distributes eot/woff/ttf/svg font binaries; no open CLI pipeline exists upstream _(Font binary generation pipeline blocked: upstream README states fonts are produced with fontastic.me (no CLI pipeline) and ships Mplantin/Matrix-Bold/magic-font binaries; no font compiler or redistributable clean-room font design is available, so only generat…)_
- **P37B-06** **monochrome rare/mythic/set symbol limitation** — Upstream wishlist asks for set symbols available only as monochrome icons without mythic/rare gradients; no set symbol implementation exists _(No upstream behavior to port: mtg-font never implemented set symbols or rare/mythic variants; the limitation is documented as a future wishlist item only.)_
- **P37B-08** **exact glyph/codepoint parity** — All 50 content codepoints match upstream exactly; exact upstream glyph outlines/font binaries are not reproduced _(Codepoint/class parity is exact for all 50 classes, but exact glyph outline parity is blocked: upstream magic-font/Mplantin/Matrix-Bold binaries and SVG paths are third-party/proprietary artwork not permitted to be copied; port ships original geometric SVG gl…)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P38 WordPress MTG tooltips

**What it is:** Hover tooltips for Magic card names on WordPress/Deckbox-style pages.

**Program:** `port-p38-wordpress-mtg-tooltips`

**Compare with:** Live demonstration site: https://deckbox.org/ (compare tooltip behaviour); source https://github.com/deckbox/wordpress_mtg_tooltips. Hover card names and compare the popup/layout.

**Start it:**

```sh
mkdir -p ~/mtg-test/p38
port-p38-wordpress-mtg-tooltips --headless --data-dir ~/mtg-test/p38 serve --addr 127.0.0.1:18138
```

Open **http://127.0.0.1:18138/** . The terminal stays open while you test.

**Matrix:** 16 rows — 14 to test (pass), 0 blocked, 2 out of scope.

**5-minute smoke test (do these first):**

- **P38-02** — Parse [card]Name[/card] (and [mtg_card], [c]) and emit upstream HTML anchor class=deckbox_link target=_blank href=https://deckbox.org/mtg/Name with display text card name; leave s…
- **P38-04** — Support Name (SET) with no number: href ?set=SET, no nr parameter, display card name; case-insensitive set upper-cased; same in deck listings and embedded card shortcodes; parsed…
- **P38-15** — Mobile 390px layout without horizontal document scroll: embedded deck table keeps readable text columns (no mid-word crushing), card_box image scales to 104px, card table scrolls…
**Reference screenshots:** 37 files starting `P38-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P38-after-local-404-desktop.png, P38-after-local-card-embedded-desktop.png, P38-after-local-cards-desktop.png, P38-after-local-cards-mobile.png` (and 33 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-19.md`.

**Complete checklist — tick every row you test (14 pass rows):**

- [ ] **P38-01** `[API]` **assets/tooltip.js + assets/wp_deckbox_mtg.css + GET /tooltip.js /assets/tooltip.js /assets/wp_deckbox_mtg.css + GET /api/tooltip + CLI tooltip** — Serve an embedded local tooltip JS/CSS bundle and tooltip API: hover/focus/click on a.deckbox_link queries /api/tooltip (JSON or format=html) and renders card name, type_line, mana_cost, oracle_text and fixture image reference; click pins, second click follows link; embedded deck updates img.on_page; unknown cards show found=false with no invented fields; upstream external CDN script is replaced locally
- [ ] **P38-02** `[API]` **CLI render/render-card + POST/GET /api/render + POST /api/parse + UI playground** — Parse [card]Name[/card] (and [mtg_card], [c]) and emit upstream HTML anchor class=deckbox_link target=_blank href=https://deckbox.org/mtg/Name with display text card name; leave surrounding text and unknown/unterminated tags untouched; expose parsed structure via parse API/CLI
- [ ] **P38-03** `[API]` **CLI render/render-card + POST/GET /api/render + POST /api/parse + deckline parser** — Parse Arena printing suffix Name (SET) NUMBER with lazy-name semantics; upper-case set codes case-insensitively; display only card name while href carries ?set=SET&nr=NUM (HTML-escaped &amp;); same suffix parser used for deck card lines; embedded style mirrors upstream img src construction
- [ ] **P38-04** `[API]` **CLI render/render-card + POST/GET /api/render + POST /api/parse + deckline parser** — Support Name (SET) with no number: href ?set=SET, no nr parameter, display card name; case-insensitive set upper-cased; same in deck listings and embedded card shortcodes; parsed nr is null
- [ ] **P38-05** `[API]` **shortcode URL builder + DB card printing lookup (name,set,nr) + GET /api/cards/{name}?set=&nr= + GET /api/tooltip + CLI card/tooltip** — Generate printing-specific deckbox URLs (?set=SET&nr=NUM) for card and deck links; resolve exact printing in local fixture index by name+set+collector number, fall back to name match with printing_matched=false; expose set code/name/collector number/image for exact printing
- [ ] **P38-06** `[API]` **CLI render/render-card + POST/GET /api/render + shortcode parser** — Standard card names without set/number render exact https://deckbox.org/mtg/<name> link and display name unchanged; names with apostrophes/commas/spaces preserved; canonical fixture names Lightning Bolt/Mountain/Abrupt Decay resolve in local index
- [ ] **P38-07** `[API]` **embedded tooltip.js + GET /api/tooltip?name/href&format=json|html + GET /api/cards + UI hover/click demo and embedded card_box** — Tooltip data includes type_line, oracle_text, mana_cost, cmc and image reference from local fixtures; hover/focus/click behavior implemented in embedded JS; unknown cards report found=false without invented data; P27 cards have type/oracle and null image, P01 cards carry fixture image URL; embedded deck swaps .on_page image on hover when image exists
- [ ] **P38-09** `[API]` **SQLite settings option deckbox_tooltip_options + GET/POST /api/settings + GET/POST /settings /admin/settings HTML form + CLI settings/set-settings/reset-settings** — Persist and expose plugin settings: default style option 1 tooltip/2 embedded (default 0 -> effective tooltip), maximum deck width 510px, font size 100%, line height 140%; sanitize numbers like absint() and fall back on empty/zero sizing; POST admin form/API requires deckbox_settings_nonce and returns 403 Security check failed! on missing/invalid nonce; render decks using saved settings
- [ ] **P38-10** `[API]` **shortcode scanner + CLI render/parse + POST/GET /api/render + POST /api/parse + examples fixture** — Recognize all upstream shortcode tags: mtg_card/card/c for cards and mtg_deck/deck/d for decks; parse quoted/unquoted attributes (style,title); preserve aliases equivalently in mixed content; support card names with apostrophes, commas, multi-word names and Arena suffixes in all formats
- [ ] **P38-11** `[CLI]` **cargo build --release -p port-p38-wordpress-mtg-tooltips + CLI --version/--data-dir/--headless + serve /healthz + embedded migrations/assets/fixtures + provenance.jsonl** — Single Rust binary with embedded SQLite migrations, fixtures and rust-embed assets; SQLite under --data-dir (WAL/foreign keys/busy timeout, 0700 dir/0600 db) default ~/.local/share/mtg-ports/p38-wordpress-mtg-tooltips; headless CLI covers render/parse/cards/tooltip/settings/import/export; serve exposes API/UI; no PHP/WordPress/Python/Node runtime and no hidden telemetry
- [ ] **P38-13** `[Web UI]` **page_shell + / + /cards + /docs + /settings + /assets/app.css + /assets/index.html** — Light-theme app shell matching the observed deckbox.org light page/navy hero/orange accent: brand header with primary nav (aria-current on active page), skip link to #main, hero with live fixture stats (40 cards / 8 sets / 11 images / 9 examples), footer statement, styled panels/tables/forms and visible focus states
- [ ] **P38-14** `[API]` **assets/tooltip.js + assets/wp_deckbox_mtg.css + App::tooltip_html + GET /api/tooltip?format=html** — Tooltip presentation and lifecycle: image-first card preview on light #f7f7f7 panel with 1px #ccc border and 10px padding; aria-describedby set; viewport-aware placement re-run after async image load and on scroll/resize; open tooltip hides when playground re-renders and its anchor is removed; embedded/on_page fixture image swap retained; HTML partial matches image-first order and missing-card link
- [ ] **P38-15** `[Web UI]` **assets/wp_deckbox_mtg.css @media (max-width:720px) + playground preview + /cards** — Mobile 390px layout without horizontal document scroll: embedded deck table keeps readable text columns (no mid-word crushing), card_box image scales to 104px, card table scrolls inside a focusable .table-wrap region instead of widening the page; nav and settings stack cleanly
- [ ] **P38-16** `[API]` **GET/POST /admin/settings + render_settings_page + /cards + 404 + /docs** — Settings POST shows a styled success banner (settings saved) with persisted values and effective style; form table has scoped row headers/labels; cards results table has scope=col headers and focusable region; custom 404 page uses the shared shell with a back link

**Out of scope — no action (2):**

- **P38-08** **runtime HTTPS lookup/image sources: https://deckbox.org/javascripts/tooltip.js, https://deckbox.org/mtg/<card>[/tooltip], card image endpoints** — Match upstream runtime HTTPS card lookup and image source responses byte-for-byte against deckbox.org (and external image hosts) _(BLOCKED: exact missing inputs = licensed/authorized snapshot or permission for deckbox.org HTTPS tooltip.js/card lookup/card image endpoint (closed third-party service; scraping/redistribution not permitted) and a licensed card-image snapshot for non-fixture…)_
- **P38-12** **full WordPress plugin embedding parity: add_shortcode/do_shortcode/wp_enqueue_script/add_options_page/wp_nonce_field, bbPress loader, TinyMCE editor button, wptexturize post filtering** — Byte-for-byte parity as a real WordPress plugin inside WordPress (hook lifecycle, admin nonce HTML, bbPress shortcode pass-through, TinyMCE button, WordPress texturize apostrophe conversion) _(BLOCKED: exact missing inputs = WordPress 2.8.6+ PHP core runtime (add_shortcode, do_shortcode, wp_enqueue_script, wp_nonce_field, add_options_page), bbPress plugin runtime, TinyMCE editor environment; no PHP/WordPress runtime in this single-binary port by de…)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P39 Decker

**What it is:** Decklist to tabletop/TTS exporter (image sheet + JSON).

**Program:** `port-p39-decker`

**Compare with:** Original is Decker 0.9.6 (https://github.com/Splizard/decker; packaging at files.splizard.com, page http://splizard.com/magic/decker/) — a Go CLI/desktop tool, not a website. Compare export formats/CLI behaviour; use the checklist and screenshots.

**Start it:**

```sh
mkdir -p ~/mtg-test/p39
port-p39-decker --headless --data-dir ~/mtg-test/p39 serve --addr 127.0.0.1:18139
```

Open **http://127.0.0.1:18139/** . The terminal stays open while you test.

**Matrix:** 11 rows — 8 to test (pass), 2 blocked, 1 out of scope.

**5-minute smoke test (do these first):**

- **P39-08** — Match upstream CLI flags/identify map/positional deck parse and default <input>.json output path; local extension adds subcommands, REST API, SQLite editor, embedded accessible UI…
- **P39-01** — Parse .deck text (game header, `N Name`/`Nx Name`/`xN Name` lines, comments/blank ignored, duplicate names summed, names sorted ascending) and export classic Tabletop Simulator De…
- **P39-10** — Accept upstream-style classic saves with empty DeckCustom Nickname, ContainedObjects without CustomDeck and trailing commas before }/]; derive a deck name from the single deck-she…
**Reference screenshots:** 20 files starting `P39-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P39-after-local-deck-desktop.png, P39-after-local-deck-mobile.png, P39-after-local-home-desktop.png, P39-after-local-home-mobile.png` (and 16 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-32.md`.

**Complete checklist — tick every row you test (8 pass rows):**

- [ ] **P39-01** `[API]` **positional CLI `port-p39-decker <file.deck> [-o out]` + `export <sel> --format tts` + HTTP GET /api/decks/{sel}/tts + GET /api/export?format=tts** — Parse .deck text (game header, `N Name`/`Nx Name`/`xN Name` lines, comments/blank ignored, duplicate names summed, names sorted ascending) and export classic Tabletop Simulator DeckCustom save JSON observed black-box from packaged decker 0.9.6: SaveName/GameMode/Date/Table/Sky/Note/Rules/PlayerTurn/ObjectStates wrapper around DeckCustom {Name, Transform rotY/rotZ 180, empty Nickname, Description, ColorDiffuse 0.713239133, Grid true, Locked false, SidewaysCard false, DeckIDs, single CustomDeck key "1" {FaceURL deck-sheet, BackURL}, ContainedObjects one Card per physical copy}; --shape save|bare; deterministic strict JSON (upstream 0.9.6 writes trailing commas)
- [ ] **P39-02** `[CLI]` **CustomDeck key "1" FaceURL/BackURL + --face-base/--back-url + HTTP query face_base/back_url; no per-card CustomDeck** — Resolve path-escaped deck-sheet FaceURL from face base (default http://localhost:20002/) plus sheet filename: positional CLI uses input filename + .jpg (upstream `my deck.deck` -> `my%20deck.deck.jpg`), API/DB export uses deck name + .jpg; BackURL from --back-url else empty string; CustomDeck contains only key "1" with FaceURL/BackURL; ContainedObjects carry no CustomDeck and no BackIsHidden/UniqueBack/NumWidth/NumHeight/Type (absent in packaged 0.9.6 output); no network, card art or invented images
- [ ] **P39-04** `[API]` **`decker-deck-v1` deck JSON: CLI save <sel> --out, export --format deckjson, load <file>, --import/--export + HTTP GET /api/decks/{sel}/json, POST /api/import, GET /api/export?format=deckjson** — Round-trip deck name, game, header and cards/copies/image references through deterministic decker-deck-v1 JSON; accept single object, array or {decks:[...]} payloads; merge duplicate card names; validate format/name/cards and append SHA-256 provenance on every import
- [ ] **P39-05** `[App]` **DeckCustom DeckIDs array + ContainedObjects CardID + single CustomDeck key 1 in export and load** — Classic upstream IDs: one Card per physical copy in sorted stack order, DeckIDs [100 .. 100+total-1], ContainedObjects[i].CardID == DeckIDs[i], single CustomDeck key "1" references the deck sheet, contained Cards carry no CustomDeck; loader verifies DeckIDs length == ContainedObjects length, CardID/100 key exists in root CustomDeck, contained CustomDeck key (when present) matches CardID/100, root/inner FaceURL agree, DeckIDs[i]==CardID, and counted copies equals contained count
- [ ] **P39-06** `[API]` **CLI validate-tts/load + HTTP POST /api/tts/validate, POST /api/tts/load, auto-detect on import; error envelope {"error":"tts_mismatch","message":...} HTTP 400 / CLI exit 1** — Validate classic or modern TTS DeckCustom save wrapper or bare object: Name=DeckCustom; Nickname optional (upstream emits empty; loader derives deck name from sheet FaceURL); root CustomDeck required; ContainedObjects CustomDeck optional (sheet key implied by CardID/100); DeckIDs length == ContainedObjects length; CardID belongs to a root CustomDeck key; root/inner FaceURL must agree; DeckIDs[i] == ContainedObjects[i].CardID; duplicate Nicknames allowed across copies of the same face; counted copies == contained count; upstream 0.9.6 trailing commas tolerated; all violations return tts_mismatch
- [ ] **P39-07** `[API]` **CLI parse/show/stats/list + HTTP /api/decks, /api/decks/{sel}, /api/decks/{sel}/stats + SQLite decks table** — Parse card counts from `N Name`, `Nx Name` and `xN Name` lines, sum duplicate card names, sort names ascending, ignore comments/blank lines; expose total_cards, distinct_cards, stacks list, copies map, max_stack, average_stack, card_names in CLI/HTTP/UI and persist in SQLite
- [ ] **P39-08** `[CLI]` **positional CLI (-I identify, -g game, -o output, -d download) + subcommands (serve, status, identify, parse, export, save, load, validate-tts, list, show, stats, create, add-card, remove-card, delete, import, export-all) + --data-dir/--headless + GET /healthz + embedded UI / /decks/{id} /assets/*** — Match upstream CLI flags/identify map/positional deck parse and default <input>.json output path; local extension adds subcommands, REST API, SQLite editor, embedded accessible UI and serve on 127.0.0.1:18139 (upstream no-arg serves plain directory listing on :20002); recognized -d returns blocked offline error; -o writes local TTS JSON (upstream -o names rendered JPEG) because sheet rendering is blocked; no network
- [ ] **P39-10** `[API]` **loader/import tolerance + deck-name derivation for observed classic saves; CLI validate-tts/load, HTTP POST /api/tts/validate|load, POST /api/import auto-detect** — Accept upstream-style classic saves with empty DeckCustom Nickname, ContainedObjects without CustomDeck and trailing commas before }/]; derive a deck name from the single deck-sheet FaceURL filename (percent-decoded, .jpg stripped) with fallback for imports; keep modern per-card contained CustomDeck support and all tts_mismatch checks

**Blocked — do not fail the port for these (2):**

- **P39-03** **upstream ImageMagick montage 10x7 4096x4096 JPEG deck-sheet render (upstream has no PDF export)** — Deck-sheet/image/PDF rendering is not implemented in this local-first port; upstream shells out to external ImageMagick montage over downloaded card art, while this port bundles no licensed card art and uses no external runtime
  - *Why blocked:* Exact missing inputs: licensed card-art image fixtures (no card art bundled or invented; upstream downloads Scryfall/mtgimage/gatherer/custom images) and external ImageMagick montage runtime (disallowed by single-binary no-external-runtime policy); upstream has no PDF export; JSON TTS export/load is covered by P39-01/…
- **P39-11** **CLI `decker -d <card> [-g <game>]` individual card image download** — Upstream downloads one card image over the network into ~/.cache/decker/cards/<game>/<card>.jpg and prints the cache path; this local-first port recognises -d/--download and exits 1 with error: blocked (offline, no card art fixtures bundled or invented)
  - *Why blocked:* Observed packaged 0.9.6 `decker -d Hello` (default game none) printed mtgimage/gatherer fallback lines and cache path <HOME>/.cache/decker/cards/none/Hello.jpg, exit 0; local `port-p39-decker -d 'Lightning Bolt' --game magic` prints `error: blocked: -d download for card ... needs network card-art download; this clean-…

**Out of scope — no action (1):**

- **P39-09** **upstream background HTTP image host on port 20002, public IP/port-forward hint, TTS chest folder injection, Imgur/card upload** — External Tabletop Simulator runtime (third-party Unity desktop game), port-forwarded public image hosting, TTS chest folder copying and Imgur/card-image uploads are deliberately not ported; this port is local-first, emi… _(Deliberate scope: observed packaged 0.9.6 prints 'We are now hosting the decks...' / public IP / 'Port forwarding: Disabled', writes ~/.cache/decker/ip, binds :20002 directory listing, and fails with 'Tabletop Chest folder not found :S' when the game chest is…)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P40 MTG card detector

**What it is:** Detects Magic cards in a photo (OpenCV CLI).

**Program:** `port-p40-mtg-card-detector`

**Compare with:** Original is a Python/OpenCV CLI: https://github.com/hj3yoo/mtg_card_detector (no web UI). Compare the detection workflow/CLI output and documented behaviour; the port adds a web UI.

**Start it:**

```sh
mkdir -p ~/mtg-test/p40
port-p40-mtg-card-detector --headless --data-dir ~/mtg-test/p40 serve --addr 127.0.0.1:18140
```

Open **http://127.0.0.1:18140/** . The terminal stays open while you test.

**Matrix:** 10 rows — 9 to test (pass), 0 blocked, 1 out of scope.

**5-minute smoke test (do these first):**

- **P40-01** — Estimate background from image border, threshold foreground pixels, build connected components, filter card-like aspect ratio/fill, and emit axis-aligned bounding boxes with detec…
- **P40-04** — Deterministically compose 416x416 training/test card scenes from indexed card PNGs with seed-controlled offset, write PNG images, labels.json with bbox labels and card metadata, t…
- **P40-05** — Parse generic tiny-YOLO .cfg sections/params (net, convolutional, maxpool, region anchors) and expose weights availability; inference requires licensed model weights and fails exp…
**Reference screenshots:** 13 files starting `P40-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P40-after-local-detect-desktop.png, P40-after-local-home-desktop.png, P40-after-local-home-mobile.png, P40-after-local-identify-desktop.png` (and 9 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-22.md`.

**Complete checklist — tick every row you test (9 pass rows):**

- [ ] **P40-01** `[API]` **CLI detect --out + HTTP POST /api/annotate + pure-Rust classical-CV detector** — Estimate background from image border, threshold foreground pixels, build connected components, filter card-like aspect ratio/fill, and emit axis-aligned bounding boxes with detection confidence; card-proportioned full-frame images fall back to a whole-image box. Render an upstream-style annotated result PNG (3px green boxes, green label bands, white bitmap card-name/reason text) via CLI --out and HTTP /api/annotate, using only the pure-Rust encoder (no font/image libraries).
- [ ] **P40-02** `[API]` **Fingerprint index + CLI identify + HTTP POST /api/identify + refusal semantics** — Compute 64-bit dHash, 64-bit aHash and 4x4 RGB colour signature per detected crop; compare against SQLite card fingerprints with combined distance threshold 30 and ambiguity margin 2; return matched card/confidence or explicit not_card/unknown_card/ambiguous_match/empty_index refusals without fabricated fields.
- [ ] **P40-03** `[API]` **CLI import/export/dataset + HTTP POST /api/import + GET /api/export /api/dataset + provenance.jsonl** — Seed SQLite index from embedded clean-room synthetic fixtures only when empty; import user-supplied Scryfall-shaped manifests using image paths or base64 PNGs with validation, SHA-256 hashing, upsert and provenance; export manifest JSON (base64 images) or directory tree; perform no network fetch or scraping in the binary.
- [ ] **P40-04** `[API]` **CLI transform-data + HTTP POST /api/transform** — Deterministically compose 416x416 training/test card scenes from indexed card PNGs with seed-controlled offset, write PNG images, labels.json with bbox labels and card metadata, train.txt/test.txt path lists, and a file-hash manifest; no Python training scripts run at runtime.
- [ ] **P40-05** `[API]` **CLI yolo-config/yolo-infer + HTTP GET /api/yolo + POST /api/yolo/infer + generic .cfg parser** — Parse generic tiny-YOLO .cfg sections/params (net, convolutional, maxpool, region anchors) and expose weights availability; inference requires licensed model weights and fails explicitly with blocked_missing_weights instead of inventing output.
- [ ] **P40-06** `[API]` **CLI limitations + HTTP GET /api/limitations + embedded UI section + NOTICE.md#limitations** — Expose the upstream observed limitations (obscured cards fail, glare/lighting fragile, skewed/rotated cards not detected, overlapping cards not split, YOLO model blocked) as structured JSON, documentation and a reachable UI section.
- [ ] **P40-07** `[CLI]` **CLI --headless identify/detect/index/card-image/status/dataset/limitations + --version + --data-dir + --headless** — Headless identify accepts a local PNG path and prints deterministic JSON with boxes, fingerprints, matches/refusals and confidence; detect prints boxes only; status/dataset/limitations/index inspect local state; malformed images fail with bad_png exit 1 while refusal results remain structured JSON exit 0.
- [ ] **P40-08** `[API]` **serve + POST /api/identify /api/detect /api/annotate + GET /api/fixtures /api/fixtures/{*path} + /api/index /api/index/{id} /api/cards/{id} /api/cards/{id}/image /api/import /api/export /api/transform /api/yolo /api/limitations /healthz + UI / and /assets/*** — Serve embedded axum HTTP API and embedded UI; raw PNG upload identifies/detects; JSON error envelopes bad_png/bad_request/bad_query/not_found/blocked_missing_weights; UI offers labeled file upload, mode select, run button, index and limitations. UI adds embedded sample-scene buttons from /api/fixtures, instant SVG green-box/name overlay on the preview, per-detection result cards (thumbnail, distances, confidence meter), filterable index, Download annotated PNG, Clear result and raw JSON disclosure.
- [ ] **P40-09** `[CLI]` **cargo build --release -p port-p40-mtg-card-detector + port-core/port-ui + bundled SQLite/embedded migrations/assets/fixtures + /healthz** — Single Rust binary embeds migrations, assets and fixtures; uses port-core data-dir/SQLite/provenance/health and port-ui embedded assets; bundled SQLite under --data-dir with WAL/foreign keys, 0600 db file and 0700 data dir; no Python/OpenCV/TensorFlow/JVM/Node runtime or network dependency.

**Out of scope — no action (1):**

- **P40-10** **Exact trained-model/upstream corpus parity evaluation** — Evaluate exact upstream tiny-YOLO model outputs and perceptual-hash index against the upstream card corpus; without licensed weights/corpus this cannot be claimed and is marked blocked with the exact missing inputs. _(BLOCKED: exact missing inputs = upstream trained weights weights/second_general/tiny_yolo_final.weights, upstream card_pool.pck (78,557,128 bytes precomputed hash pickle) and upstream test_file/ image corpus; hj3yoo/mtg_card_detector has no LICENSE file and n…)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P41 MTG Card Reader

**What it is:** Reads card names from images (CLI + web).

**Program:** `port-p41-mtg-card-reader`

**Compare with:** Original site https://mtg-cr.tk is dead; use Wayback https://web.archive.org/web/20220225070056/https://www.mtg-cr.tk/ (static assets missing there). Compare the light layout and reader workflow with the checklist/screenshots.

**Start it:**

```sh
mkdir -p ~/mtg-test/p41
port-p41-mtg-card-reader --headless --data-dir ~/mtg-test/p41 serve --addr 127.0.0.1:18141
```

Open **http://127.0.0.1:18141/** . The terminal stays open while you test.

**Matrix:** 17 rows — 14 to test (pass), 0 blocked, 3 out of scope.

**5-minute smoke test (do these first):**

- **P41b-08** — Upstream route paths, methods, form field names (image, setcode), response content (sfid text) and error status/body parity plus embedded UI controls; observed archived UI also re…
- **P41a-06** — Batch scanning of a directory of supported images (png/pgm/bmp) or JSON/base64 image list, with per-item recognition results and persisted scan history
- **P41b-06** — REST identify API preserving upstream form fields image (base64 data URI) and setcode, plain sfid response and 400/404 error bodies; JSON API returns full recognition envelope
**Reference screenshots:** 30 files starting `P41-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P41-after-local-collection-desktop.png, P41-after-local-collection-mobile.png, P41-after-local-history-desktop.png, P41-after-local-history-mobile.png` (and 26 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-26.md`.

**Complete checklist — tick every row you test (14 pass rows):**

- [ ] **P41a-02** `[CLI]` **CLI `scan`/`ocr`; pure-Rust pHash + descriptors + fixture OCR-token recognition** — M18 partial pipeline: average perceptual hash (16x16=256 bits), clean-room keypoint descriptors, fixture OCR token matching for name/collector/set; real OCR model absent (blocked row P41a-09)
- [ ] **P41a-04** `[API]` **CLI status/sets/set/cards/card + HTTP /api/status /api/sets /api/sets/{code} /api/cards /api/cards/{selector} + import/export** — Local SQLite card/set database lookup by id, sfid, set:collector_number or name; q/set filters, limit/offset pagination and totals; user card import with validation and provenance
- [ ] **P41a-05** `[CLI]` **Pure-Rust keypoint + binary descriptor ratio matching (no OpenCV) in CLI/HTTP recognition** — ORB-like matching: gradient keypoint selection with spacing, 64-bit BRIEF-like descriptors, NORM_HAMMING brute-force nearest-two ratio test 0.75, best match count and confidence
- [ ] **P41a-06** `[API]` **CLI `batch <dir>` + HTTP POST /api/identify/batch; scans persisted** — Batch scanning of a directory of supported images (png/pgm/bmp) or JSON/base64 image list, with per-item recognition results and persisted scan history
- [ ] **P41a-07** `[CLI]` **CLI/HTTP recognition result confidence, match_count, thresholds, refusal reasons and 404 compat** — Confidence and refusal output with configurable min_matches/min_confidence thresholds, reasons no_keypoints/low_confidence/no_match, top candidate list and null card on refusal
- [ ] **P41a-08** `[CLI]` **Single release binary `cargo build --release -p port-p41-mtg-card-reader`; --data-dir/--headless/serve/--version/--import/--export** — Pure-Rust PNG/PGM/BMP decode (own zlib inflate/base64), pHash/descriptors, embedded migrations/fixtures/assets, bundled SQLite under --data-dir with WAL/foreign keys/0600 db/0700 dir, /healthz; no Python/OpenCV/Node runtime
- [ ] **P41b-01** `[CLI]` **Embedded UI GET / with getUserMedia camera select/reload/video, file upload input and Capture & Crop controls** — Browser upload and camera capture UI: enumerate video devices, start/reload stream, upload image file, client-side crop/capture, identify controls and set selector
- [ ] **P41b-02** `[API]` **HTTP POST /api/identify + GET /scan/{id} and /result/{id} result pages** — Recognition result page showing status, card name/set/collector/sfid, confidence, matches, keypoints, reason, candidates and API links for a saved scan
- [ ] **P41b-03** `[API]` **SQLite scans table + GET /history + GET /api/scans + GET /api/scans/{id} + CLI scans/scan-show** — Persisted scan history with id, timestamp, source, filename, mode, status, card fields, confidence, match_count, candidates, reason, image hash and pagination/status filter
- [ ] **P41b-04** `[API]` **GET /api/scans/{id}/image + scan result page preview img and card-overlay bbox div** — Uploaded image bytes stored in SQLite and served back for preview; result page renders preview image plus overlay positioned from detected card region bbox and dimensions
- [ ] **P41b-05** `[CLI]` **Embedded app.js canvas crop (cropX/Y/W/H, captureAndCropDataUrl, toDataURL image/png) and upload to POST /identify_card** — Client-side canvas capture/crop of camera frame or uploaded image, PNG data-URI form upload, server accepts cropped PNG data URI
- [ ] **P41b-06** `[API]` **POST /identify_card (form image/setcode) + POST /api/identify (JSON) + POST /api/identify/batch + collection/search APIs** — REST identify API preserving upstream form fields image (base64 data URI) and setcode, plain sfid response and 400/404 error bodies; JSON API returns full recognition envelope
- [ ] **P41b-07** `[Web UI]` **rust-embed assets (app.js/app.css/cardback.svg/index.html) served via /assets/* and /static/*; dynamic /static/sets.json and /static/cardData.json** — Embedded static UI with no Node/npm/React/Choices/Skeleton/FileSaver CDN or external JS build/runtime; upstream-compatible /static/sets.json map and cardData.json shape generated from local DB
- [ ] **P41b-08** `[Web UI]` **Route/method parity: GET /, GET /static/<filepath>, POST /identify_card; clean-room embedded UI** — Upstream route paths, methods, form field names (image, setcode), response content (sfid text) and error status/body parity plus embedded UI controls; observed archived UI also renders Information dialog (Instructions/Tools), Test Notification banner, Please Select a Set placeholder and Save/Clear emoji labels

**Out of scope — no action (3):**

- **P41a-01** **CLI `scan` image file + clean-room card region detection; browser getUserMedia camera UI** — Upstream opens a physical webcam and reads frames; port implements clean-room card region detection on image input and browser camera capture, but has no physical V4L2 device in headless CI _(BLOCKED: exact missing input = physical V4L2 webcam device and live camera frame fixture (headless environment has no camera device). Card region detection is implemented/tested on synthetic fixtures (uniform border cropped, region x=6 y=6, overlay bbox persi…)_
- **P41a-03** **Recognition against real upstream MTGJSON/Gatherer/Scryfall card image corpus** — Name, collector number and set recognition parity against the real upstream card image database (AllPrintings.json + downloaded set card images/descriptors) _(BLOCKED: exact missing inputs = MTGJSON AllPrintings.json (or user-supplied equivalent), upstream Gatherer/Scryfall set card image corpus and OpenCV descriptor fixtures; neither upstream repository includes a LICENSE or committed image/descriptor dataset, so…)_
- **P41a-09** **Exact upstream OpenCV ORB/OCR pipeline and full set-image corpus parity** — Bit-exact OpenCV ORB descriptor extraction, upstream crash/camera pipeline behavior, OCR model output and comparison against complete upstream MTGJSON/set-image corpus _(BLOCKED: exact missing inputs = upstream MTGJSON AllPrintings.json + downloaded Gatherer/Scryfall card image corpus, OpenCV ORB descriptor artifacts, and OCR model/traineddata fixtures; upstream repos carry no LICENSE and no committed model/descriptor/image d…)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P42 MTG Card Analyzer

**What it is:** Analyzes card scans and reports names, sets and card details.

**Program:** `port-p42-mtg-card-analyzer`

**Compare with:** Original is a Node CLI (npm 0.2.1) with docs at https://dills122.github.io/MTG-Card-Analyzer — no original web UI. Compare CLI log/scan outputs and docs; the port adds a web UI.

**Start it:**

```sh
mkdir -p ~/mtg-test/p42
port-p42-mtg-card-analyzer --headless --data-dir ~/mtg-test/p42 serve --addr 127.0.0.1:18142
```

Open **http://127.0.0.1:18142/** . The terminal stays open while you test.

**Matrix:** 25 rows — 20 to test (pass), 0 blocked, 5 out of scope.

**5-minute smoke test (do these first):**

- **P42-20** — Accessible responsive embedded UI with skip link, main landmark, scan file upload + scan option checkboxes, structured card analysis form, collection list/update/remove, scan log…
- **P42-14** — One operations-log entry per scan (including errors) with file path/name OCR/set/collector/matched name/percentage/verified/decision/duration/debug; log dump filters limit/since/f…
- **P42-16** — collection update <cardName> <cardSet> --quantity N overwrites quantity, rejects negative and rescales estimated value from existing unit value; collection remove deletes entry an…
**Reference screenshots:** 22 files starting `P42-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P42-after-local-analyze-desktop.png, P42-after-local-collection-log-desktop.png, P42-after-local-collection-log-mobile.png, P42-after-local-dark-desktop.png` (and 18 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-41.md`.

**Complete checklist — tick every row you test (20 pass rows):**

- [ ] **P42-01** `[Web UI]` **card image analysis pipeline** — Local-first image analysis pipeline: input validation by signature/dimensions, layout band detection, clean-room bitmap-glyph OCR, fuzzy name matching, exact printing selection and scan decision over the authored fixture corpus
- [ ] **P42-02** `[Web UI]` **card name/set/collector-number extraction** — Extract card title, type line, set code, collector number and rarity from image text bands, including title shorthand normalization and collector leading-zero normalization
- [ ] **P42-03** `[Data]` **report output** — Scan report output in upstream-shaped pretty text (Scan results / card name / Sets / Printings verified-unverified / Mana analysis), machine JSON p42-report-v1, Markdown report, and a structured browser summary over the same report (decision chip, sets/printings/mana lines, extraction/card/persistence grids, collapsed raw JSON)
- [ ] **P42-04** `[App]` **batch image processing** — Batch directory and multi-path image processing with per-image reports, matched/error counts, mana curve, color/type counts and pairwise synergy summary
- [ ] **P42-05** `[CLI]` **CLI/HTTP interface** — CLI verbs scan (plus bare image path shorthand), names seed/list/stats, log dump/stats, collection update/remove/list, batch, analyze, report, regression, serve, migrate, diagnostics, config list/get/set, provenance, import/export; HTTP /api/* mirror and embedded UI
- [ ] **P42-06** `[App]` **fixture corpus/evaluation** — Committed 10-image BMP regression manifest with expected extraction fields and a regression evaluator reporting total/passed/failed/passRate and per-case errors, plus SHA-256 fixture hashes
- [ ] **P42-07** `[Data]` **Python runtime; Rust single binary** — Rust single binary with embedded SQLite migrations, assets and fixtures; no Node, Python, Tesseract, JVM or database server at runtime; SQLite under --data-dir with WAL/foreign keys/busy timeout/restrictive modes
- [ ] **P42-09** `[CLI]` **scan options** — Scan options --query/-q, --no-query, --enable-collection, --pretty/-p, --no-pretty, --storage-adapter, --card-names-db, --card-hash-db, --no-local-cache, --debug, --config; bare image path shorthand; HTTP /api/scan accepts optional query/enable_collection/debug/no_local_cache JSON booleans mirroring the CLI overrides; browser UI exposes query/collection/debug checkboxes
- [ ] **P42-10** `[App]` **image input validation** — JPEG/PNG/GIF/BMP signature and dimension validation before decode: max 32 MiB, 12,000 pixels per axis, 40 megapixels; unsupported signatures rejected regardless of extension
- [ ] **P42-11** `[App]` **names seed** — Idempotent names seed from embedded clean-room fixture or user catalog JSON; reports totalRows/validRows/uniqueNames/invalidRows/duplicateRows; names list/stats
- [ ] **P42-13** `[Web UI]` **fuzzy matching policy** — Name normalization (punctuation/whitespace uppercase), canonical + unique double-faced aliases, Dice bigram similarity, score 0.6/0.3/0.1, policy 0.70 minimum/0.95 high/5 matches and ambiguity narrowing
- [ ] **P42-14** `[Web UI]` **scan operations log** — One operations-log entry per scan (including errors) with file path/name OCR/set/collector/matched name/percentage/verified/decision/duration/debug; log dump filters limit/since/format table|json with an ERROR column in the table view and empty message 'No operations logged yet.'; log stats totals/byDecision/errorCount/avgTopConfidence; browser UI renders log rows, decision chips and stats line
- [ ] **P42-15** `[CLI]` **collection opt-in persistence** — Collection/needs-attention writes only when queryingEnabled and collectionEnabled both resolve true (CLI, config, or per-scan HTTP/UI opt-ins); confirmed scans upsert quantity +1 with unit/estimated value; ambiguous scans write needs-attention labels; no-local-cache disables cache/log; default dry-run in browser
- [ ] **P42-16** `[Web UI]` **collection update/remove** — collection update <cardName> <cardSet> --quantity N overwrites quantity, rejects negative and rescales estimated value from existing unit value; collection remove deletes entry and exits non-zero when missing; browser UI validates name/set/qty and provides per-entry Remove buttons using DELETE /api/collection
- [ ] **P42-17** `[CLI]` **config list/get/set** — Config keys storageAdapter/cardNamesDbPath/cardHashDbPath/localCacheEnabled/collectionEnabled/queryingEnabled/prettyLogging/debugLogging; precedence CLI > env > file > defaults; MTG_CONFIG_PATH/./mtg.config.json/home discovery; strict false/true and enum validation; set preserves keys
- [ ] **P42-18** `[Data]` **diagnostics** — Diagnostics JSON with application/runtime/platform, environment checks, active config, database paths, recent operations, name-index total/valid/unique/invalid/duplicate counts, fixture hashes, optional mysql warning; empty name index exits non-zero; browser UI shows runtime/version/index/operations/storage/data-dir summary cards, environment check chips, collapsed fixture hash table and raw JSON
- [ ] **P42-19** `[Web UI]` **card text/mana/color/curve/synergy analysis** — Card analysis report over fixture metadata: text word/line/char counts, keyword/theme detection, mana cost parsing (generic/colored/hybrid/X/pips/mana value), color identity classification, curve bucket, batch curve/color/type counts and pairwise synergy ranking
- [ ] **P42-20** `[Web UI]` **embedded browser UI** — Accessible responsive embedded UI with skip link, main landmark, scan file upload + scan option checkboxes, structured card analysis form, collection list/update/remove, scan log + stats, diagnostics/provenance summary views; DOM-API rendering (no innerHTML), warm editorial/terminal-result visual system with light/dark palettes, 44px mobile targets; no external CDN/URLs
- [ ] **P42-21** `[Data]` **local storage and provenance** — SQLite under --data-dir with embedded idempotent migration, WAL/foreign keys/busy timeout, restrictive file modes, image-hash cache, provenance.jsonl SHA-256 records and fixture hashes; browser provenance view lists record count and collapsed embedded fixture hash table
- [ ] **P42-25** `[App]` **state import/export** — User-supplied catalog/state JSON import and state JSON export (names, printings, collection, needs-attention, scans) with SHA-256 provenance

**Out of scope — no action (5):**

- **P42-08** **exact report schema parity** — Exact upstream internal report JSON schema/field parity with captured upstream output _(Blocked on a captured upstream report JSON snapshot: upstream's report is an internal debug object (no documented schema snapshot in the MIT repo docs), and no upstream image/model/report fixture may be copied; the port ships documented p42-report-v1 fields i…)_
- **P42-12** **live Scryfall catalog seeding/printing search** — Live download of Scryfall card-name catalog and remote printing search during `names seed`/scan _(Blocked on network/permission: this ports program forbids runtime scraping/network calls, so live Scryfall seeding and print search are not performed; local fixture seed and user-supplied catalog import (names seed --file / import) are the documented substitu…)_
- **P42-22** **legacy MySQL/RDS adapter and migrate** — Upstream optional MySQL/RDS collection backend and `migrate --to rds` copy _(Documented out of scope: MySQL/RDS requires an external database server and credentials, contrary to the local-first single-binary contract; storageAdapter=rds is accepted as a named config value only and `migrate --to rds` refuses with unsupported_adapter)_
- **P42-23** **real-photo OCR/Tesseract model parity** — General real-card photo OCR accuracy using upstream Tesseract model and test photography _(Blocked on an openly licensed OCR model and permitted real-card image corpus: no upstream eng.traineddata, model weights or upstream test images are copied; the port's deterministic clean-room 5x7 bitmap-glyph recognizer is evaluated on its authored BMP corpu…)_
- **P42-24** **upstream PDQ/Blockhash set-symbol image hash parity** — Remote PDQ/Blockhash fingerprint comparison against cached Scryfall printing images and set-symbol crop matching _(Blocked on a permitted cached printing-image corpus and upstream PDQ comparison fixtures: no remote image search/scraping is allowed; the port stores a deterministic local 8x8 block-average dHash (p42-dhash-8x8-v1) in image_hashes for cache/diagnostics and ve…)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P43 MTG Scanner

**What it is:** Camera/conveyor card sorter (hardware project) with OCR/queue features.

**Program:** `port-p43-mtg-scanner`

**Compare with:** Original is hardware-bound (Raspberry Pi + Arduino + camera): https://github.com/Sigmur/MTG_Scanner — no releases or UI. You cannot run the original without the rig; compare the port against the checklist and README description.

**Start it:**

```sh
mkdir -p ~/mtg-test/p43
port-p43-mtg-scanner --headless --data-dir ~/mtg-test/p43 serve --addr 127.0.0.1:18143
```

Open **http://127.0.0.1:18143/** . The terminal stays open while you test.

**Matrix:** 25 rows — 23 to test (pass), 0 blocked, 2 out of scope.

**5-minute smoke test (do these first):**

- **P43-19** — p43-state-v1 document round-trips settings, filters and scan history across data dirs
- **P43-01** — Collector number NNN/NNN, set trigram validated against the local set catalog, EN/FR language and single-letter rarity/type token parsed into upstream CardData keys number/extenti…
- **P43-23** — queue rows move pending -> processing -> done/error with scan_id linkage and enqueued/processed timestamps
**Reference screenshots:** 21 files starting `P43-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P43-after-local-batches-desktop.png, P43-after-local-dark-desktop.png, P43-after-local-dark-mobile.png, P43-after-local-filters-desktop.png` (and 17 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-34.md`.

**Complete checklist — tick every row you test (23 pass rows):**

- [ ] **P43-01** `[App]` **OCR text parser** — Collector number NNN/NNN, set trigram validated against the local set catalog, EN/FR language and single-letter rarity/type token parsed into upstream CardData keys number/extention/lang/type
- [ ] **P43-02** `[App]` **scan workflow** — ROLL -> IMAGE_PROCESSING -> FILTER -> DROP states pegging the upstream ~2 s/card nominal (0.9 s camera settle) reported in every scan and /api/workflow
- [ ] **P43-03** `[App]` **filter configuration** — filters config maps bin index 3..=15 to {type,ext} rules chained in index order; null clears; angle setting validated -180..=180
- [ ] **P43-04** `[App]` **JSON results file** — upstream log_card_<ts>.json shape preserved: pretty JSON array of {number,extention,lang,type} in field insertion order written by scan/batch --out
- [ ] **P43-06** `[Data]` **batch scan queue** — directory of BMP scans queued in SQLite queue table (pending/processing/done/error), processed in sorted order with batch counts stored in batches table
- [ ] **P43-07** `[API]` **CLI/HTTP workflow** — headless CLI verbs (scan, parse, filters, config, batch/queue, scans, sets, workflow, regression, export/import, provenance) mirrored by axum HTTP routes and embedded UI
- [ ] **P43-08** `[App]` **pure-Rust OCR** — pure-Rust BMP decode and 5x7 bitmap-glyph OCR with an embedded authored font; no Tesseract, OpenCV, Python or network at runtime
- [ ] **P43-10** `[App]` **BMP image decode** — uncompressed 1/24/32-bit BMP decode to grayscale with size/axis/pixel/bit-depth/compression limits and named invalid-image errors
- [ ] **P43-11** `[App]` **CardData JSON shape** — exact upstream keys number, extention (upstream spelling), lang, type with uppercase values and leading collector zeros preserved
- [ ] **P43-12** `[App]` **reserved filter bins** — bin 0 Lands only, bin 1 Tokens only, bin 2 Unreadable - missing extention or totally empty
- [ ] **P43-13** `[App]` **end_of_line bin** — extension read but no custom filter matches or other data missing maps to end_of_line
- [ ] **P43-14** `[CLI]` **filter index validation** — indices 0-2 reserved, 3..=15 custom (upstream SERVO_TRANSMISSION_SIZE 16), empty rule and unknown set/type rejected by name
- [ ] **P43-15** `[CLI]` **angle setting** — angle config key with default -10.0 validated against -180..=180 in CLI config and HTTP /api/config
- [ ] **P43-16** `[CLI]` **scan history** — every scan persisted in SQLite scans table with source, OCR, parsed fields, bin, status, confidence, workflow and image sha256; list/get over CLI and HTTP
- [ ] **P43-17** `[App]` **regression fixtures** — six committed authored scan fixtures OCR exactly to their manifest text and map to their expected bins
- [ ] **P43-18** `[CLI]` **provenance** — embedded fixture and asset sha256 hashes reported by provenance CLI and /api/provenance; every scan and import recorded in provenance.jsonl
- [ ] **P43-19** `[App]` **state export/import** — p43-state-v1 document round-trips settings, filters and scan history across data dirs
- [ ] **P43-20** `[Web UI]` **embedded UI** — offline single-page UI served from rust-embed with no external URLs; structured result cards, collapsible raw JSON, accessible form controls, captions/scoped headers and aria-live regions
- [ ] **P43-21** `[Data]` **single binary** — one release binary with embedded migrations, fixtures and assets, --data-dir, --version, /healthz, SQLite WAL; no JVM/Node/Python/PHP/Ruby runtime
- [ ] **P43-22** `[App]` **bad image handling** — non-BMP, truncated, oversized or unsupported-bit-depth images fail with named errors (exit 1 / HTTP error) instead of a silent scan
- [ ] **P43-23** `[Web UI]` **batch queue states** — queue rows move pending -> processing -> done/error with scan_id linkage and enqueued/processed timestamps
- [ ] **P43-24** `[CLI]` **set catalog** — embedded authored set code/name/release/card_count fixture (150+ sets) drives extension validation and the sets CLI/HTTP listing
- [ ] **P43-25** `[App]` **batch results file** — batch --out writes the upstream results array for all scanned cards in queue order

**Out of scope — no action (2):**

- **P43-05** **hardware conveyor/camera control** — conveyor servo/camera hardware control is reference-only; the port is a software scanner with no hardware requirement _(hardware conveyor/camera not portable; no hardware requirement)_
- **P43-09** **exact hardware/machine parity** — exact physical machine wiring/photography parity is hardware-bound and not portable _(machine hardware out of scope)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P44 Mage/XMage

**What it is:** Reference-oracle harness for XMage rules/cards (desktop Java game originally).

**Program:** `port-p44-mage-xmage`

**Compare with:** Original is the XMage desktop client (https://github.com/magefree/mage; release zip mage-full 1.4.63) — a fixed-size Java desktop app. The port is a web/reference harness, so compare rules/data concepts and the checklists, not window layout.

**Start it:**

```sh
mkdir -p ~/mtg-test/p44
port-p44-mage-xmage --headless --data-dir ~/mtg-test/p44 serve --addr 127.0.0.1:18144
```

Open **http://127.0.0.1:18144/** . The terminal stays open while you test.

**Matrix:** 6 rows — 2 to test (pass), 0 blocked, 4 out of scope.

**5-minute smoke test (do these first):**

- **P44-04** — Local-first oracle-vs-engine snapshot harness: schema/duplicate/surface validation, SHA-256 provenance, SQLite storage, exact JSON/text comparison with path diffs, missing/extra c…
- **P44-06** — Single Rust binary with embedded migrations/assets/contracts fixture; no JVM/Java/Node/Python runtime dependency, no upstream Java code or card data copied, no network or scraping…
**Reference screenshots:** 14 files starting `P44-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P44-after-local-dashboard-desktop.png, P44-after-local-dashboard-mobile.png, P44-after-local-history-desktop.png, P44-after-local-history-mobile.png` (and 10 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-6.md`.

**Complete checklist — tick every row you test (2 pass rows):**

- [ ] **P44-04** `[CLI]` **engine parity test harness** — Local-first oracle-vs-engine snapshot harness: schema/duplicate/surface validation, SHA-256 provenance, SQLite storage, exact JSON/text comparison with path diffs, missing/extra case detection, parity/divergent verdict, headless CLI + HTTP API + embedded UI + state import/export
- [ ] **P44-06** `[Data]` **no Java runtime or copied code** — Single Rust binary with embedded migrations/assets/contracts fixture; no JVM/Java/Node/Python runtime dependency, no upstream Java code or card data copied, no network or scraping; every import is hashed into provenance.jsonl and attributed in NOTICE.md

**Out of scope — no action (4):**

- **P44-01** **user-facing client/server** — User-facing XMage client/server is reference/test oracle only: the roadmap defines no separate user-facing port and engine parity is owned by P07 (Forge) and P08 (phase); this binary does not emulate the XMage client/se… _(PORT-ROADMAP P44 row and P44 inventory row 1 both mark the user-facing XMage client/server out; no client/server routes are exposed, only the local reference-oracle harness)_
- **P44-02** **rules/card-corpus comparisons** — Rule/card-corpus behaviour comparisons for native scripts are delegated to the P07/P08 engine parity ports; P44 ships no rules engine and makes no corpus comparison claim _(P44 inventory row 2 is out; PORT-ROADMAP states engine parity rows are covered by P07/P08; the harness only compares user-supplied snapshots)_
- **P44-03** **card interaction oracle fixtures** — Import and validate card_interaction oracle snapshot documents when a fixture corpus is supplied; no upstream card interaction fixture corpus exists in this workspace _(Blocked on exact missing input: full XMage card-interaction oracle fixture corpus from magefree/mage; upstream reference clone/corpus is absent from the ports workspace and no licensed snapshot was supplied (recorded in fixtures/contracts.json and /api/status…)_
- **P44-05** **rules/card text oracle** — Import and compare rules_text and rules_behavior oracle snapshots when a rules/card text corpus is supplied; no upstream rules/card text corpus is bundled or fetched _(Blocked on exact missing input: full XMage rules/card text oracle corpus from magefree/mage; upstream reference clone/corpus is absent from the ports workspace and no licensed snapshot was supplied (recorded in fixtures/contracts.json and /api/status blocked_…)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P45 Ironsmith

**What it is:** Browser Magic tabletop/engine: hands, phases, stack, life totals.

**Program:** `port-p45-ironsmith`

**Compare with:** Live: https://chiplis.com/ironsmith/ (source: https://github.com/Chiplis/ironsmith). Compare the dark gold table, seats/hands, phase chips, menu dialog and END TURN workflow.

**Start it:**

```sh
mkdir -p ~/mtg-test/p45
port-p45-ironsmith --headless --data-dir ~/mtg-test/p45 serve --addr 127.0.0.1:18145
```

Open **http://127.0.0.1:18145/** . The terminal stays open while you test.

**Matrix:** 37 rows — 34 to test (pass), 2 blocked, 1 out of scope.

**5-minute smoke test (do these first):**

- **P45-05** — Embedded browser table UI (RustEmbed assets): full-screen dark table shell, seat HUDs, card faces, zone piles, menu dialog tabs, phase track, players, stack rail, inspector, game…
- **P45-24** — Up to 4 seats with ready check, host-only start, rematch, chat and seat limit enforcement
- **P45-29** — Auto-resync/recovery: resync_snapshot plus replay_and_verify replays the action log and compares state hashes
**Reference screenshots:** 23 files starting `P45-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P45-after-local-card-preview-desktop.png, P45-after-local-menu-developer-desktop.png, P45-after-local-menu-play-desktop.png, P45-after-local-menu-play-mobile.png` (and 19 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-36.md`.

**Complete checklist — tick every row you test (34 pass rows):**

- [ ] **P45-01** `[CLI]` **lib+cli+http+ui** — Oracle-text lexer/compiler turns authored Oracle text into runtime Ability/Effect/Keyword definitions; unsupported wording is rejected, never dropped
- [ ] **P45-02** `[CLI]` **lib+cli+http+ui** — Bundled authored card catalogue (36 cards, set P45, collector 001-036) compiled at load into runtime definitions with name index and search
- [ ] **P45-03** `[Web UI]` **engine** — Deterministic engine: stack/priority, combat, mana costs, triggers, replacement effects and CR 613 layers with a layer trace
- [ ] **P45-04** `[App]` **wasm** — Pure-Rust wasm32-unknown-unknown crate (rlib+cdylib) with p45_alloc/p45_free/p45_call/p45_last_len exports behind one JSON dispatch: compile, deck parse, legality, new game, legal actions, apply action, verify
- [ ] **P45-05** `[Web UI]` **ui** — Embedded browser table UI (RustEmbed assets): full-screen dark table shell, seat HUDs, card faces, zone piles, menu dialog tabs, phase track, players, stack rail, inspector, game log, panels, decks, puzzles, lobbies, settings
- [ ] **P45-06** `[CLI]` **cli+http+ui** — Local 1v1 random table with deterministic seeded board generation (seed 45 reproducible state hash)
- [ ] **P45-07** `[Web UI]` **ui+http** — Playing-as seat switching / hotseat / goldfish - hotseat actions carry player index, Playing-as selector switches the viewed seat via /api/games/{id}/legal?player=N, goldfish mode auto-passes the opponent and skips their turn
- [ ] **P45-08** `[CLI]` **engine+ui+http** — Turn controls, 12-phase track collapsed to 8 display groups with combat sub-steps, per-phase stop cycling and current-phase explanation; pass priority advances phases and pauses for triggers
- [ ] **P45-09** `[CLI]` **engine+ui** — Battlefield/hand/library/graveyard/exile/command piles (engine), opponent hidden hand backs, clickable zone piles, stack rail, layer inspector and game log
- [ ] **P45-10** `[Web UI]` **ui** — Main action and ? phase explanation - pass/advance, phase explanation, auto-pass scheduler and hold-priority toggle (settings keys auto_pass/hold_priority, POST /api/games/{id}/auto-pass)
- [ ] **P45-12** `[CLI]` **ui+engine** — Target selection via click + optional skip - click-to-target overlay with SVG target arrows, engine-provided per-slot target_options, multi-target picker, cancel/Escape
- [ ] **P45-13** `[CLI]` **engine+cli+http+ui** — Pay Mana plan panel: require/exclude/prefer colours, Phyrexian pays life first, shortfall + replan flag, execute and undo taps
- [ ] **P45-14** `[Web UI]` **engine+ui+http** — Combat attacker/blocker selection and declarations with legality checks (flying/reach/menace/summoning sickness/haste/vigilance/defender)
- [ ] **P45-15** `[Web UI]` **engine+ui** — Effect decision panels - Modes, Number, CardNames, Counters and Objects panels; Objects lists battlefield permanents and records the chosen id in chosen_objects
- [ ] **P45-16** `[Web UI]` **engine+http+ui** — Trigger ordering (Order In Stack) and replacement ordering (Apply First) via OrderTriggers and OrderReplacements
- [ ] **P45-17** `[CLI]` **lib+cli+http+ui** — MTGO/Arena deck parser with Deck, Commander, Sideboard, Companion, Maybeboard sections and error reporting
- [ ] **P45-18** `[CLI]` **lib+cli+http** — Set-code and collector-number printing selection on import; unknown printing rejected
- [ ] **P45-19** `[CLI]` **lib+cli+http+ui** — Deck catalogue/browser/search with format, colour, featured and text filters (6 authored decks)
- [ ] **P45-20** `[CLI]` **lib+cli+http+ui** — Deck legality check against the authored offline card snapshot for standard/pioneer/modern/legacy/vintage/pauper/commander
- [ ] **P45-21** `[CLI]` **lib+cli+http+ui** — Puzzle setup (2 authored puzzles), ironsmith://puzzle/ share links and random game seeding
- [ ] **P45-22** `[CLI]` **lib+cli+http+ui** — Custom card compilation (JSON spec) and custom board setup with custom_cards, counters, life, turn and phase
- [ ] **P45-23** `[Web UI]` **http+ui** — Lobby create/join code/invite link/public lobby/format filter (ironsmith://lobby/CODE?format=)
- [ ] **P45-24** `[Web UI]` **http+ui** — Up to 4 seats with ready check, host-only start, rematch, chat and seat limit enforcement
- [ ] **P45-26** `[Web UI]` **http+ui** — Hide-IP relay mode: relay payloads contain no socket addresses, only seq/from/at/payload
- [ ] **P45-27** `[Web UI]` **lib+http+ui** — Disconnect 60 s grace, forfeit on expiry, reconnect by identity, host-only pause/resume
- [ ] **P45-28** `[Web UI]` **lib+http+ui** — Chess clock, tournament round cap and sha256 timeout certificate
- [ ] **P45-29** `[Web UI]` **engine+http+ui** — Auto-resync/recovery: resync_snapshot plus replay_and_verify replays the action log and compares state hashes
- [ ] **P45-31** `[CLI]` **ui** — Keyboard reference/shortcuts (Space/A/B/U/Z/M/?/Esc/1-9), help pane, phase stop cycling and responsive mobile table layout
- [ ] **P45-32** `[Web UI]` **http+ui** — Settings menu with persisted key/value settings and live application (theme, animations, card scale, player name, preferred format, relay mode)
- [ ] **P45-33** `[Web UI]` **bin+wasm+ui** — No Java/JS/Node/Python/PHP/Ruby runtime: one Rust single binary with embedded assets and pure-Rust wasm32 build (no Node build step)
- [ ] **P45-34** `[Web UI]` **ui** — Menu dialog with Play/Table/Settings/Developer tabs, Lobby and Build entry buttons, and table shortcut/reference pane (observed upstream Menu tabs: Play/Table/Settings/Developer with Create Lobby/Random Game/Puzzle Setup/Reset Match)
- [ ] **P45-35** `[Web UI]` **ui** — Card faces in hand and battlefield with mana-cost pips, type line, P/T and oracle text; floating hover/focus preview; opponent hand rendered as hidden card backs
- [ ] **P45-36** `[CLI]` **ui+engine** — Per-phase stop cycling (No stop / Stop if I can act / Stop every time) on the phase track with combat sub-step rail, current-phase explanation and END TURN action
- [ ] **P45-37** `[CLI]` **ui** — Zone pile counters (Deck/Graveyard/Exile) per seat; clicking a pile shows hidden deck count or graveyard/exile contents in the inspector

**Blocked — do not fail the port for these (2):**

- **P45-25** **http** — Transport parity - blocked: no WebRTC P2P or LAN discovery; a local HTTP long-poll relay implements message ordering
  - *Why blocked:* grep -rcE 'webrtc|datachannel|mdns|lan_discovery' crates/port-p45-ironsmith/src == 0; relay_polls_messages_in_order_and_hides_ip passes
- **P45-30** **lib+http** — Verified mode mental-poker shuffle / ZKP / signed evidence / tournaments - blocked: not implemented; only sha256 timeout certificates exist
  - *Why blocked:* grep -rciE 'zkp|mental_poker|mental-poker|zero.knowledge' crates/port-p45-ironsmith/src == 0; timeout certificate is a plain sha256 digest, not a ZK proof

**Out of scope — no action (1):**

- **P45-11** **ui+engine** — Casting by click, modal modes via picker - partial: no drag-and-drop, no alternative-cost/adventure faces in authored set _(grep -rcE 'dragstart|adventure|alternative_cost' crates/port-p45-ironsmith/src crates/port-p45-ironsmith/assets == 0; decisions_modes_x_and_card_names covers click cast + mode picker)_

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

### P46 MTG-To-XMage

**What it is:** Converts decklists to XMage .dck files.

**Program:** `port-p46-mtg-to-xmage`

**Compare with:** Original is a Python CLI: https://github.com/thebear132/MTG-To-XMage (no releases or web UI). Compare CLI flags/help and output .dck; the port adds a web UI.

**Start it:**

```sh
mkdir -p ~/mtg-test/p46
port-p46-mtg-to-xmage --headless --data-dir ~/mtg-test/p46 serve --addr 127.0.0.1:18146
```

Open **http://127.0.0.1:18146/** . The terminal stays open while you test.

**Matrix:** 22 rows — 22 to test (pass), 0 blocked, 0 out of scope.

**5-minute smoke test (do these first):**

- **P46-03** — parse an Archidekt user deck-list JSON and deck JSON (categories, format) into Deck
- **P46-02** — parse a MTGGoldfish user deck-list HTML and deck HTML (quantity cells, data-card-id SET[, sideboard table]) into Deck
- **P46-04** — parse a TappedOut user deck-list HTML and deck HTML into Deck
**Reference screenshots:** 18 files starting `P46-` in `docs/visual-pass/parity-close-2026-12-23/`, e.g. `P46-after-local-deck-detail-desktop.png, P46-after-local-deck-detail-mobile.png, P46-after-local-deck-filter-desktop.png, P46-after-local-home-desktop.png` (and 14 more).

**Detailed work report:** `docs/parity-swarm/reports/agent-42.md`.

**Complete checklist — tick every row you test (22 pass rows):**

- [ ] **P46-01** `[App]` **moxfield fetch** — parse a Moxfield user deck-list JSON and each public deck JSON into Deck (mainboard/sideboard/commanders/companions), from the embedded fixture or a user-supplied payload
- [ ] **P46-02** `[App]` **mtggoldfish fetch** — parse a MTGGoldfish user deck-list HTML and deck HTML (quantity cells, data-card-id SET[, sideboard table]) into Deck
- [ ] **P46-03** `[Web UI]` **archidekt fetch** — parse an Archidekt user deck-list JSON and deck JSON (categories, format) into Deck
- [ ] **P46-04** `[App]` **tappedout fetch** — parse a TappedOut user deck-list HTML and deck HTML into Deck
- [ ] **P46-05** `[App]` **printing preservation** — Moxfield collector-number rules: trailing promo letter drops and set first character drops (M21 123p -> 21:123), PLST cn 'M21-456' -> set M21 collector 456
- [ ] **P46-06** `[Web UI]` **XMage .dck writer** — exact 'QTY [SET:NR] Name' lines; commander format writes commanders as SB: lines, other formats write sideboard; problematic '//' card names trimmed and reported
- [ ] **P46-07** `[Web UI]` **output layout** — per-source subfolder (MtgGoldfish, Archidekt, Tappedout; Moxfield at root) then <format>/<sanitized deck name>.dck
- [ ] **P46-08** `[Data]` **config.json** — folder + per-source username keys stored in SQLite and mirrored to <data-dir>/config.json with 4-space key-sorted JSON; file wins on open
- [ ] **P46-09** `[CLI]` **CLI flags** — legacy '-moxfield/-mtggoldfish/-archidekt/-tappedout user' flags accepted single-dash and routed to legacy run mode; 'Starting <Source> | user' lines; no-flag invocation or run reuses usernames saved in config.json (prints legacy help when none saved)
- [ ] **P46-10** `[CLI]` **-o output flag** — -o/--output directory overrides config folder and data-dir default for .dck output; modern fetch accepts -o/--out/--output
- [ ] **P46-11** `[App]` **verbosity + help** — -v/-vv verbosity flags and legacy argparse help: help-legacy, -h and --help print upstream help text incl. all four source options, -o, -v, -vv; subcommand --help stays clap
- [ ] **P46-12** `[App]` **shortcut wrappers** — install-wrappers writes .bat and .desktop launchers referencing the binary
- [ ] **P46-13** `[App]` **public-only notes** — per-source public-only note strings surfaced in fetch output and used in not_found errors for unknown usernames; no invented decks
- [ ] **P46-14** `[CLI]` **no scraping** — no network fetch at runtime: sources are embedded clean-room fixtures or user-supplied payloads (import-deck), no HTTP client dependency
- [ ] **P46-15** `[Data]` **no Python runtime** — single Rust release binary embedding migrations, fixtures and assets; serves /healthz; no Python/Node/JVM at runtime
- [ ] **P46-16** `[Web UI]` **HTTP API + UI** — 18 routes: /healthz, /, /app.js, /style.css, /assets/*, /api/status|sources|fetch|import-deck|decks|decks/{id}|config|config/set|provenance|imports|export|import|help; embedded offline UI with skip link, deck filter, deck detail (.dck view/copy/download), import history, scoped table headers and inline error status
- [ ] **P46-17** `[App]` **state export/import** — p46-state-v1 export carries config + decks and imports into a fresh data dir
- [ ] **P46-18** `[Data]` **provenance** — fixture sha256 table (9 embedded fixtures) and provenance.jsonl entries recorded for every fetch/import
- [ ] **P46-19** `[Data]` **deck history** — decks upserted by (source, username, deck_id) with .dck content, sha, card count, origin; list filterable by source/username in API and UI; get by id shown in deck detail; 404 for missing
- [ ] **P46-20** `[CLI]` **payload validation** — bad sources, bad_plst, missing quantity, empty mainboard and malformed payloads named and rejected (CLI exit 1, HTTP 400)
- [ ] **P46-21** `[App]` **config validation** — unknown config keys and multi-line values rejected with bad_config by name
- [ ] **P46-22** `[Web UI]` **problematic card reporting** — adventure/split names containing '//' cleaned to the short name and counted in problematic; upstream warning message string printed by legacy/fetch output and surfaced in deck detail

**My sign-off:**

- Original checked: [ ] yes  [ ] no (no runnable original)
- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a
- Functional match: [ ] pass  [ ] fail
- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED
- Notes / failed row IDs / screenshot folder:

---

## 5. Master worksheet (one line per port)

Fill this in as you go, or copy it into a spreadsheet. Put screenshot filenames in the last column.

| Port | Date | Tester | Original checked | Rows passed / tested | Visual | Functional | Verdict | Notes / screenshots |
|---|---|---|---|---|---|---|---|---|
| P01 Scryfall |  |  |  |  / 20 |  |  |  |  |
| P02 Archidekt |  |  |  |  / 22 |  |  |  |  |
| P03 CubeCobra |  |  |  |  / 21 |  |  |  |  |
| P04 Draftmancer |  |  |  |  / 33 |  |  |  |  |
| P05 EDHREC |  |  |  |  / 18 |  |  |  |  |
| P06 Cockatrice + Servatrice |  |  |  |  / 27 |  |  |  |  |
| P07 Forge |  |  |  |  / 16 |  |  |  |  |
| P08 phase |  |  |  |  / 10 |  |  |  |  |
| P09 Penny Dreadful Tools |  |  |  |  / 20 |  |  |  |  |
| P10 Gatherling |  |  |  |  / 24 |  |  |  |  |
| P11 legality_checker |  |  |  |  / 17 |  |  |  |  |
| P12 Heirloom |  |  |  |  / 24 |  |  |  |  |
| P13 Best-MTG-Deck |  |  |  |  / 10 |  |  |  |  |
| P14 Deck Migration Tool |  |  |  |  / 10 |  |  |  |  |
| P15 GoldfishScrape |  |  |  |  / 7 |  |  |  |  |
| P16 validator-badaro |  |  |  |  / 9 |  |  |  |  |
| P17 mtg-mcp-server |  |  |  |  / 17 |  |  |  |  |
| P18 deckscraper |  |  |  |  / 17 |  |  |  |  |
| P19 MTG Desktop Companion |  |  |  |  / 16 |  |  |  |  |
| P20 mtgap (MTG Arena Tool) |  |  |  |  / 8 |  |  |  |  |
| P21 mtgtools |  |  |  |  / 6 |  |  |  |  |
| P22 mtg-ssm |  |  |  |  / 12 |  |  |  |  |
| P23 macaco |  |  |  |  / 11 |  |  |  |  |
| P24 mtgas / mtgnode / senseis-top suite |  |  |  |  / 32 |  |  |  |  |
| P25 mtg-ryansaxe |  |  |  |  / 10 |  |  |  |  |
| P26 landlord / mtgoncurve |  |  |  |  / 17 |  |  |  |  |
| P27 Manabase |  |  |  |  / 15 |  |  |  |  |
| P28 MTG Recommender |  |  |  |  / 10 |  |  |  |  |
| P29 magic-search-engine |  |  |  |  / 15 |  |  |  |  |
| P30 MTG Hunter |  |  |  |  / 9 |  |  |  |  |
| P31 MagicTCGPriceAPI |  |  |  |  / 12 |  |  |  |  |
| P32 mtg-mazz3rr |  |  |  |  / 8 |  |  |  |  |
| P33 whatsinstandard |  |  |  |  / 9 |  |  |  |  |
| P34 magic-preconstructed-decks |  |  |  |  / 8 |  |  |  |  |
| P35 MTG Printable Labels |  |  |  |  / 9 |  |  |  |  |
| P36 CardConjurer |  |  |  |  / 14 |  |  |  |  |
| P37 mana suite |  |  |  |  / 18 |  |  |  |  |
| P38 WordPress MTG tooltips |  |  |  |  / 14 |  |  |  |  |
| P39 Decker |  |  |  |  / 8 |  |  |  |  |
| P40 MTG card detector |  |  |  |  / 9 |  |  |  |  |
| P41 MTG Card Reader |  |  |  |  / 14 |  |  |  |  |
| P42 MTG Card Analyzer |  |  |  |  / 20 |  |  |  |  |
| P43 MTG Scanner |  |  |  |  / 23 |  |  |  |  |
| P44 Mage/XMage |  |  |  |  / 2 |  |  |  |  |
| P45 Ironsmith |  |  |  |  / 34 |  |  |  |  |
| P46 MTG-To-XMage |  |  |  |  / 22 |  |  |  |  |

### Failed-row report template

Copy this for every problem you find:

```text
Port: P__ — name
Row ID: P__-__ (or 'not in checklist')
What I did (steps):
1.
2.
What I expected (quote the row if possible):
What happened instead:
Browser + window size (desktop 1280×900 / mobile 390×844):
Original also fails? (yes / no / original not checked)
Screenshot file(s):
```

## 6. Things already checked automatically (so you know what not to worry about)

- Every port has a gate script (`scripts/gate-port-*.sh`) that builds the release binary, runs unit tests, walks CLI/HTTP/UI routes, checks `/healthz`, and runs a mutation battery.
- Accessibility and visual checks at 1280×900 and 390×844 are in `scripts/visual-audit/` with results in `docs/visual-pass/`.
- Parity rows come from `parity/PXX-*.csv`; the count check is `bash scripts/check-parity.sh` (currently 845 rows: 707 pass, 5 blocked, 133 out-of-scope).
- Reports from the 2026-12-23 parity-close pass are in `docs/parity-swarm/reports/`; the state table is `docs/parity-swarm/LEDGER.md`.

## 7. Common problems

- **`command not found`** — run `export PATH="$HOME/.local/bin:$PATH"`, or use the full path `/home/alvaro/code-local/rust/mtg-ports/target/release/port-pXX-...`.
- **`Address already in use`** — another port is using that address. Change the `--addr` number (for example `127.0.0.1:19101`) and open that address instead.
- **Page is blank / old** — hard-refresh (`Ctrl+Shift+R`). Make sure you are using the newly built binary, not an older release copy in `PATH`.
- **I want a clean slate** — stop the port (`Ctrl+C`), delete `~/mtg-test/pXX`, start again.
- **The original site is down/blocked** — that is normal for several old projects. Use the Wayback/GitHub link in the port chapter or the committed screenshots; mark the original check as 'not available' and judge the port against the checklist.
- **The original has a different language/term** — the port may use English labels for an original that used another language. Judge the function and layout, not the exact string.

---

Generated by `scripts/generate-testing-guide.py` from `parity/P*.csv`.
