# Agent 23 — P31 MagicTCGPriceAPI parity-close report

- **Port / crate / branch:** P31 · `port-p31-magictcgpriceapi` · `parity/p31-magictcgpriceapi`
- **Worktree:** `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p31-magictcgpriceapi`
- **Commit:** `32a2a172af3d649795235642316c648721f15a5a` — `feat(parity): close P31 look/feel and functional gaps (legacy empty-cardname arrays, no-cache header, structured UI)` (not merged/pushed)
- **Original:** `http://magictcgprices.appspot.com/` (bedoherty/MagicTCGPriceAPI), observed strictly as a black box. **Status:** live URL and all `/api` routes returned **HTTP 503 Google Frontend** on 2026-12-23; observed archived original responses via Wayback (`web.archive.org/web/<ts>id_/…`) and rendered README API docs. The Wayback web UI itself rendered “Internet Archive: Temporarily Offline” in headless Chromium, so the exact archived response bytes were fetched with curl and rendered in headless Chromium (session `swarm-p31`) for screenshots. No upstream source/checkout was read, grepped, cat’d or copied. Desktop `computer_use` unavailable (X11 unreachable); headless Chromium at 1280x900 and 390x844 used.
- **Local launch:** `CARGO_TARGET_DIR=$PWD/target cargo build --release -p port-p31-magictcgpriceapi`; `./target/release/port-p31-magictcgpriceapi --data-dir …/p31-final/data --headless serve --addr 127.0.0.1:18931`; `/healthz` 200 (`status=ok`, `port=p31-magictcgpriceapi`, `version=0.1.0`, `routes=21`, `ui_assets=3`, `shared_ui_assets>=1`, `cards=5`, `printings=6`, `observations=19`, `price_books=1`).

## Black-box original observations

| Surface | Wayback capture | Observed result |
|---|---|---|
| `/` | 20160109165523 / 20180109223841 | `Hello world` — 11 bytes, `text/plain; charset=utf-8` |
| `/api/tcgplayer/price.json` (no cardname) | 20140722124802 / 20190107024809 | `["", "", ""]` — 12 bytes, `application/json`, `Cache-Control: no-cache` |
| `/api/ebay/price.json?` | 20160106020431 | `[""]` — 4 bytes, `application/json` |
| `/api/cfb/price.json?` | 20150126013836 | `[""]` — 4 bytes, `application/json` |
| `/api/images/imageurl.json?` | 20150320191209 | `[""]` — 4 bytes, `application/json` |
| `/api/images/imageurl.xml?` | 20150320233205 | 404, `text/plain; charset=UTF-8`, `404 Not Found\n\nThe resource could not be found.\n\n   ` (52 bytes) |
| README docs | rendered GitHub page | Documented examples: Tarmogoyf/Modern Masters → `["$97.25", "$115.20", "$149.98"]`; Restoration Angel/promo → `["$11.99"]`; Dark Confidant/`setname=ravnica` → `["$59.99"]`; card images cardname/cardset parameters |

Original is an API-only service: no rendered UI, no responsive page.

## Gaps and fixes

| ID | Sev | Type | Gap (with evidence) | Fix | Status |
|---|---|---|---|---|---|
| P31-G1 | P1 | functional/API | Before: missing/blank `cardname` on legacy routes returned `400 {"code":400,"detail":"cardname is required","error":"bad_query"}`. Original returned `200 application/json` empty arrays (`["", "", ""]` tcgplayer; `[""]` ebay/cfb/images) — Wayback bytes above. | Added `legacy_empty_payload()` in `lib.rs`; `legacy_http` now routes absent/blank cardname through the cache to that exact legacy body; CLI retains `bad_query`; test `empty_cardname_matches_original_empty_arrays`; gate byte assertions; parity row P31-13; mutation case killed. After local bytes equal original bytes exactly for all four endpoints and `cardname=%20%20`. | fixed |
| P31-G2 | P2 | functional/headers | Before: legacy responses lacked `Cache-Control: no-cache`; archived original 200s carried `x-archive-orig-cache-control: no-cache`. | Added `(header::CACHE_CONTROL, "no-cache")` to `legacy_body_response`; asserted in gate. | fixed |
| P31-G3 | P2 | docs/parity contract | P31-06/P31-12 claimed root body `Hello world` preserved; local `/` serves the embedded HTML app (required by `audit.js` CSS/viewport check). | Corrected CSV evidence: original root is 11-byte text/plain `Hello world`; local root serves the UI extension (also `/ui`); legacy JSON parity documented truthfully. Updated gate row expectation 12→13. | fixed |
| P31-G4 | P2 | visual/UX | Before quote result printed raw JSON + `Cache: HIT` (`P31-before-local-quote-desktop.png`); tables had bare headers with no empty states. | `renderQuote()` renders provider-labelled price cards (LOW/MID/HIGH etc.), cache chip and collapsible Raw JSON; `emptyRow()` adds empty-state rows for history/cards/snapshots; table captions + `scope="col"`. | fixed |
| P31-G5 | P2 | a11y/responsive | Before: no skip link/explicit focus-visible; `--muted #5b6474` was 5.28:1 on page and 4.69:1 on chip. | Added skip link (`top:12px` on focus, solid 2px outline), `main#main`, `:focus-visible` outlines, `aria-describedby` on price-book textarea, darker `--muted #4a5363` (7.18:1 on result bg, 6.09:1 on chip). a11y.js issues=0; audit.js PASS desktop/mobile no overflow. | fixed |
| P31-G6 | P3 | scope/clean-room | Original is API-only: no UI, plain-text root/404; local keeps embedded UI at `/`+`/ui` and JSON 404 envelopes as documented extensions. P31-08 vendor feed adapters remain out-of-scope (missing vendor permission/licensed snapshots). | Left documented; not byte-cloning plain-text 404/root because local UI + audit requirements keep them. | left-accepted (documented) |

## Verification / evidence

- Exact byte comparison after fix (local vs archived original captures):
  - `/api/tcgplayer/price.json` → `["", "", ""]` bytes_equal=True
  - `/api/ebay/price.json`, `/api/cfb/price.json`, `/api/images/imageurl.json` → `[""]` bytes_equal=True
  - all: `Content-Type: application/json`, `Cache-Control: no-cache`, `X-Cache: MISS` (then HIT)
  - `cardname=%20%20` → `["", "", ""]`; known card still `["$97.25", "$115.20", "$149.98"]`; unknown non-empty card still 404 `price_not_found`.
- Browser after-drive: structured quote items `LOW: $97.25`, `MID: $115.20`, `HIGH: $149.98`; cache chip; raw JSON `details` toggles; history row count 4; empty cards filter shows “No printings match that filter.”; sample import snapshot #2; skip-link focus top 12px, solid 2px outline; desktop/mobile `scrollWidth == innerWidth` (1280/1280, 390/390).
- Screenshots: 36 `P31-*.png` under `docs/visual-pass/parity-close-2026-12-23/` (before/after local + before/after orig reference), also copied to workspace `shots/`.
- Artifacts: `P31-a11y/latest.json`, `P31-audit/metrics.json`, `P31-gate-final.log`.

## Gate output (exact)

`CARGO_TARGET_DIR=$PWD/target bash scripts/gate-port-p31-magictcgpriceapi.sh`:

```
== parity matrix ==
parity rows: 13; pass=12 blocked=0 out=1
  out-of-scope: P31-08 -> No live fetch or scraping is performed; upstream scrapers are replaced by user-supplied local price books. Exact missing input: written permission/ter
== unit tests ==
running 14 tests
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
== release build ==
Finished `release` profile [optimized]
== CLI smoke (actual release binary) ==
CLI smoke PASS (status, legacy quotes, history, cards, import/export, state round-trip, provenance, exit codes)
== HTTP smoke (actual release binary) ==
HTTP smoke PASS (UI, legacy byte parity, cache MISS/HIT, history, import/export, state, errors, provenance)
HTTP restart persistence PASS
== mutation battery ==
mutation killed: dollar formatting adds a whole dollar
mutation killed: legacy JSON array loses python separator space
mutation killed: set code matching disabled
mutation killed: latest quote picks oldest observation
mutation killed: history sorted newest first
mutation killed: cache entries never expire
mutation killed: empty cardname legacy array loses original slot count
restored source sha256: 322554d1b96778485f7a01f0452a326d07139b30fe51270fc8def09ddd91a3da
mutation battery: 7/7 killed
P31 gate: PASS
```

Targeted audits:

```
a11y.js:  PASS port-p31-magictcgpriceapi issues=0
          AUDITED 1 passed=1 failed=0
          counts: headings 7, focusables 20; first 8 tab stops outline solid 2px

audit.js: PASS port-p31-magictcgpriceapi
          AUDITED 1 passed=1 failed=0
          desktop sw=1280 cw=1280 bad=[], mobile sw=390 cw=390 bad=[]

check-parity.sh: parity ok: 46 files, 821 rows, pass=683 blocked=2 out-of-scope=136
```

## Files changed

- `crates/port-p31-magictcgpriceapi/src/lib.rs` — `legacy_empty_payload()`.
- `crates/port-p31-magictcgpriceapi/src/main.rs` — blank-cardname legacy HTTP behavior; `Cache-Control: no-cache`.
- `crates/port-p31-magictcgpriceapi/src/tests.rs` — `empty_cardname_matches_original_empty_arrays`.
- `crates/port-p31-magictcgpriceapi/assets/{index.html,app.js,style.css}` — skip link/main, focus-visible, captions/scope, empty states, structured quote cards, collapsible raw JSON, darker muted token.
- `parity/P31-magictcgpriceapi.csv` — corrected evidence; added P31-13.
- `scripts/gate-port-p31-magictcgpriceapi.sh` — 13-row contract, empty-cardname/no-cache/UI token assertions.
- `scripts/mutate-p31-magictcgpriceapi.sh` — added empty-cardname slot-count mutation (7/7 kills).
- `docs/visual-pass/parity-close-2026-12-23/P31-*` — paired screenshots + a11y/audit/gate artifacts.

## Remaining / blocked

- Live original returned 503; Wayback raw captures used as the black-box fallback (documented above). Wayback web UI rendered temporarily offline in Chromium; exact archived bytes rendered locally in the same browser for screenshots.
- Original root plain-text `Hello world`, plain-text 404 envelope, and absence of UI are left as documented local extensions (root `/` serves the audited embedded UI; unknown routes return named 404 JSON).
- P31-08 vendor feed adapters remain out-of-scope (missing written vendor permission/licensed offline snapshots), unchanged.
- No task escalation. All local servers stopped. Do not merge/push — commit is on branch `parity/p31-magictcgpriceapi`.
