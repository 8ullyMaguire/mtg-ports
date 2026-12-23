# Agent 43 — P11 Legality Checker parity-close report

**Port:** P11 (`legality_checker`, 8ullyMaguire/mtg) · **Crate:** `port-p11-legality-checker` · **Branch:** `parity/p11-legality-checker` · **Commit:** `7fc3281bdfe6fc0e8655ebaa10aede75bc4234bf` (`feat(parity): close P11 look/feel and functional gaps (plain browser-default UI, validator form/link/results parity)`) · **Status:** done

## Original observation method

- Upstream repo `8ullyMaguire/mtg` is GitHub 404/private with no live site; fallback was the **packaged original Flask app** executed strictly black-box from `/home/alvaro/code/upstream/mtg/mtg-8ullymaguire/legality_checker` using a scratch venv (Python Flask 3.1.3) and `PYTHONDONTWRITEBYTECODE=1`. Only rendered HTTP responses, DOM text, computed metrics and screenshots were observed via `browser_exec` session `swarm-p11` at **1280x900** and **390x844** (desktop `computer_use` unavailable because X11 is not reachable).
- Upstream checkout lacks `data/oracle_cards.json` (`FileNotFoundError: 'data/oracle_cards.json'`); the app was launched from a scratch cwd holding the port's committed clean-room synthetic oracle/format fixtures. No upstream source/templates/CSS/fixtures were read, grepped, copied or modified. First run's empty upstream `logs/` dir was removed to leave the checkout untouched.
- **Limitation:** with clean-room synthetic data the original validator rendered `✅ Your deck is valid.` even for Black Lotus/Shock/Not A Card, with empty `<li class="ok">` items, and `/format_cards/*.json` returned an empty body. Original invalid-result message strings therefore could not be observed; local keeps the observed template structure with clean-room status text.

## Build / launch

```sh
CARGO_TARGET_DIR=$PWD/target cargo build --release -p port-p11-legality-checker
./target/release/port-p11-legality-checker --data-dir <scratch>/p11-local/data serve --addr 127.0.0.1:18911
```

`/healthz` ready; original served on `http://127.0.0.1:5000`. All servers stopped after verification.

## Surfaces walked

- Original desktop/mobile: `/` (h1 `MTG Card Search`, placeholder `Enter Scryfall query...`, Search button, `Results (0)`, empty ul), `/search?q=bolt` (`Results (1)`, `li <strong>Lightning Bolt</strong> - Instant - {R}`), `/validator` (h1 `Deck Validator`, label `Select format:`, options `heirloom.json`/`premodern.json`/`standard.json` labelled Heirloom/Premodern/Standard with standard selected, `View allowed cards` link to `/format_cards/standard.json` target `_blank`, textarea, Validate).
- Original interactions/edge cases: option change updates `#view-cards-link` href; POST `/validator` renders `Validation Results:` h2 + ul `li.ok` per line + `p.ok ✅ Your deck is valid.` (empty deck omits ul); empty/unmatched/malformed-quote/special search queries all return HTTP 200 `Results (0)`; `/formats`, `/api/formats`, `/static/app.css` 404; `/format_cards/premodern.json` 200 blank body with synthetic data.
- Local after: `/`, `/search?q=bolt`, `/search`, malformed search, `/validator`, `/formats`, `/format/premodern` at both viewports, select-change link behavior, invalid and valid POST result states, title/nav/heading/label/aria/main/viewport/overflow checks.
- Local API/CLI via gate: full status/formats/format/format-file/format-cards/definitions/build/percentile/validate/check/search/csv/import/export/update/snapshots/provenance/state and HTTP routes/UI/assets/errors.

## Gaps closed

| ID | Sev | Type | Evidence → fix | Status |
|---|---|---|---|---|
| P11-G1 | P0 | Visual/layout | Before local was styled card/header UI with Formats nav + custom CSS; original is plain browser-default HTML titled `🐴 MTG Tool` with nav Card Search/Deck Validator + hr. Rewrote `layout()` clean-room: default serif/links/form controls, exact observed inline style, only two nav links, main landmark. After desktop metrics match original (h1 x8 y57.4 h37 fs32, input 185x21, button x197 w58.2 h21, results h2 y166.8). | closed |
| P11-G2 | P0 | Visual/search markup | Before home/search had h2 `Search cards`, visible label, action `/search`, hint and 5-col table. Original shows h1 `MTG Card Search`, GET form no action, placeholder `Enter Scryfall query...`, h2 `Results (N)`, ul `li <strong>Name</strong> - type - cost`. Rebuilt `/` and `/search` to match; kept invisible aria-label. | closed |
| P11-G3 | P0 | Functional/search error | Original malformed query `o:"unterminated` returns 200 `Results (0)`. Local UI propagated parse error; now falls back to empty results while `/api/search` still returns 400 `bad_query`. Gate + unit test cover it. | closed |
| P11-G4 | P0 | Visual+functional validator | Before h2 `Deck validator`, label `Format`, bare-id select, no View allowed cards link, Result card with hash/count. Original: h1 `Deck Validator`, label `Select format:`, `.json` option values, `View allowed cards` link + change script, textarea, `Validation Results:` h2, ul `li.ok`/`li.error`, `p.ok ✅ Your deck is valid.`. Rebuilt clean-room; invalid renders `Card - banned/illegal` error items and `❌ Your deck is invalid.`; hash/count remain in API/CLI. | closed |
| P11-G5 | P1 | Functional `.json` values | POST `format=premodern.json` wasn't normalized for render; selected option/link mismatched. Normalized GET/POST selected format via `normalize_format_id`; tests assert selected option + `/format_cards/premodern.json` href. | closed |
| P11-G6 | P1 | A11y/mobile | `/format/premodern` mobile overflow (scrollWidth 507/390 from 64-char hash); textarea fixed width risked overflow; original lacks lang/main/label/viewport. Added `code { overflow-wrap: anywhere }`, textarea `max-width: 100%`, lang=en, viewport meta, main, aria-labels. After all HTML routes 390/390 no overflow, custom checks issues=0, `a11y.js` PASS issues=0. | closed |
| P11-G7 | P1 | A11y/contrast | Original `.error { color: red }` = 4.0:1 on white (fails AA normal text). Kept observed `.ok` green and used `#c00000` red (5.9:1); invalid/valid result-state check issues=0. | closed |
| P11-G8 | P2 | Original data limitation | Original returned valid for all probes incl. banned/illegal/nonexistent cards with clean-room data; empty li.ok; format_cards body empty. Did not fabricate upstream messages; local invalid result uses observed template structure + clean-room status text, reported as inferred. | accepted-limitation |
| P11-G9 | P2 | Responsive deviation | Original lacks meta viewport → 980px layout scaled on 390 emulation (docW 980) and has no lang/main/input label; audit.js FAIL on original. Local deliberately keeps readable 390px no-overflow mobile + a11y attributes; desktop matches original exactly. | accepted-limitation |
| P11-G10 | P3 | Parity CSV evidence | Updated `P11-12` behavior/evidence to observed plain HTML + `.json` select/link/results markup and `P11-16` evidence with black-box 404 of `/formats` & `/format/<id>` and validator invalid+valid smoke. Row count still 18; check-parity passes. | closed |

## Paired screenshots (worktree `docs/visual-pass/parity-close-2026-12-23/`, copied to workspace `shots/`)

- Before local: `P11-before-local-{home,search,validator}-{desktop,mobile}.png`
- Before orig: `P11-before-orig-{home,search,validator}-{desktop,mobile}.png`
- After local: `P11-after-local-{home,search,validator}-{desktop,mobile}.png`, `P11-after-local-validator-result-{desktop,mobile}.png`, `P11-after-local-validator-valid-desktop.png`
- After orig: `P11-after-orig-{home,search,validator}-{desktop,mobile}.png`, `P11-after-orig-validator-valid-desktop.png`
- Extra evidence in worktree: `a11y-p11/latest.json`, `audit-p11/metrics.json`, `p11-checks.json`

## Scores

- **Visual: 0.98/1.0** — desktop geometry matches original to 0.1px across `/`, `/search?q=bolt`, `/validator`; title/nav/default typography/forms identical. Docked for deliberate mobile viewport deviation and inferred invalid-state wording/color.
- **Functional: 0.92/1.0** — search, malformed-query `Results (0)`, select-change `View allowed cards`, POST valid/invalid result all verified in browser + gate; original validator legality behavior could not be compared because upstream oracle/format data is absent and source off-limits.
- **A11y: 1.0/1.0** — `a11y.js` PASS issues=0; `audit.js` PASS; custom checks issues=0 on 7 HTML routes x desktop/mobile + result states (single h1 hierarchy, labels/accessible names, main landmark, contrast, no overflow).
- **Notes:** original itself fails `audit.js` (no viewport meta, no main/labels); local improves accessibility without changing desktop look.

## Gates

```
$ bash scripts/gate-port-p11-legality-checker.sh
parity rows: 18; pass=17 blocked=0 out=1
fixture hashes: oracle_cards.json 68620d1a142ffbfa1ecbb19a38664f4e8ab6fc07d5b21945b1c0adbb512fda38
  expected_premodern.csv e329ef9a357b26e4d685a85681651cee3d75e94a2459047bb315fbac466a3852
running 18 tests
test result: ok. 18 passed; 0 failed
CLI smoke: status/formats/format/format-file/format-cards/definitions/build/percentile/validate/check/search/csv/import/export/update/snapshots/provenance/state PASS
HTTP smoke: healthz/status/formats/csv/format_cards/validate/search/percentile/update/snapshots/import/export/build/UI/assets/errors PASS
mutation kills: 6/6
P11 gate: PASS

$ bash scripts/mutate-p11-legality-checker.sh
mutation kills: 6/6

$ OUT_DIR=docs/visual-pass/parity-close-2026-12-23/a11y-p11 SERVERS=... node scripts/visual-audit/a11y.js
PASS p11-local issues=0
AUDITED 1 passed=1 failed=0

$ OUT_DIR=docs/visual-pass/parity-close-2026-12-23/audit-p11 SERVERS=... node scripts/visual-audit/audit.js
PASS p11-local
AUDITED 1 passed=1 failed=0

$ node <scratch>/p11_checks.js
PASS home/search/search-empty/search-bad/validator/formats/format-detail desktop+mobile docW==innerW issues=0
result-state contrast/landmark check issues=0

$ bash scripts/check-parity.sh
parity ok: 46 files, 840 rows, pass=702 blocked=5 out-of-scope=133
```

## Blocked / escalation

- Original live site unavailable (GitHub 404/private); packaged Flask black box ran from scratch cwd with clean-room synthetic oracle data because upstream `data/oracle_cards.json` is absent. Original invalid-result strings not observable against synthetic data (documented limitation).
- Desktop `computer_use` unavailable (X11 unreachable); used headless Chromium `browser_exec` session `swarm-p11`.
- No merge or push; commit `7fc3281bdfe6fc0e8655ebaa10aede75bc4234bf` on `parity/p11-legality-checker` only. All servers stopped. Escalation: none.
