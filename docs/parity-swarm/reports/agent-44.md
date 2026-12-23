# Agent 44 — P12 Heirloom parity-close report

- **Port / crate / branch:** P12 / `port-p12-heirloom` / `parity/p12-heirloom`
- **Commit:** `21d4ab4eba85e9cee4ebb63996098df6723e2686` (committed on branch; not merged or pushed)
- **Worktree:** `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p12-heirloom`
- **Status:** done, with blocked original-v1/public-deployment limitations documented below.

## Original observation (black box only)

Public original candidates were unavailable: `http://heirloom.heliohost.org/` DNS failure, `https://github.com/8ullyMaguire/mtg` 404, Wayback CDX timeout. The upstream Flask `heirloom_v2` package was launched strictly as a black box from a scratch cwd with an isolated Python 3.11.16 scratch venv (`Flask 2.2.5`, `Werkzeug 2.2.3` and companions) and `PYTHONDONTWRITEBYTECODE=1`: `venv311/bin/python -m flask --app website.main run --host 127.0.0.1 --port 18113`. Its DB had no `card` table, so a synthetic scratch SQLite `card` table (5 synthetic rows) was created only inside scratch `orig-v2-run` to render the original UI; it was not shipped and no original data was copied. No upstream source was read/grepped/diffed/copied. Desktop `computer_use`/X11 was unavailable; observation used curl plus headless Chromium session `swarm-p12` at 1280x900 and 390x844.

Observed original routes/states:

- `/` and `/index` (title `Index`, dark 52px #222 navbar with `Heirloom`/`Home`, format select `Heirloom/Standard/Modern/Legacy`, required `q` text input, `Search` submit); `/search` without `q` stays on the same form-only home page. Original `/v2` returned 404; the local port exposes it as its v2 home route.
- `/search?q=Ember&select=Heirloom`: title `Index`, h1 `Search results for "Ember":`, table `NAME|COST|USD|TIX`, row `Hollow Ember | {R} | 0.04 | 0.02`.
- `/search?q=zzzz&select=Heirloom`: h1 `Search results for "zzzz":` followed by `<p>No Items</p>`.
- `/search?q=Sunlit&select=Heirloom`: `No Items` (heirloom_legal=0); `/search?q=Sunlit` with no select returned the row for all formats. Original only filtered `heirloom_legal` when `select=Heirloom`.
- `/user/Guest`: title `Heirloom`, h1 `Hello, None!` (observed Flask missing-user artifact; local intentionally keeps `User: Guest`).
- `/nope`: 404, title `Flasky - Page Not Found`, h1 `Not Found`. `/check`, `/v1`, `/v2`, `/heirloom`, `/prices`, `/admin`, `/sets` returned 404 in original v2 app.
- Measured original at 1280x900: navbar 1280x52; brand x55 y1 102x50; Home x157 67x50; container x55 y72 1170; page-header x70 y112 1140x166; form y117 336x16; select 79x20; q input 189x26 at x153; submit 60x26 at x346; h1 y158 36px/500; table x70 y208 231x60; cells padding 5px 6px; borderless. At 390x844: navbar 390x52, Home collapsed, table x15 y247 231x60, no horizontal overflow (sw=cw=390).

## Changes and gaps

| ID | Severity | Type | Status | Summary |
|---|---|---|---|---|
| P12-G1 | P1 | visual/UX | fixed | Replaced shared dark v2/user/404 presentation with clean-room light v2 shell (`ui_v2_header/footer/form/home/search/user/404`, `.v2-page` CSS). Local after matches every measured original rect to 0px at desktop and mobile. |
| P12-G2 | P1 | functional | fixed | Matched missing-q home behavior, format filter rule, `No Items`, compact USD/TIX values, `Index`/`Heirloom`/`Flasky - Page Not Found` titles and `Not Found` 404. Added unit test `v2_light_shell_and_search_states_match_observed_original`. |
| P12-G3 | P2 | a11y | fixed | Fixed baseline missing `lang`, nav landmark, skip link, labels, table scopes/captions and table scroll regions; 14/14 routes pass desktop and mobile a11y checks. |
| P12-G4 | P2 | a11y/contrast | fixed | Fixed skip-link contrast (ratio 2.63 -> AA) after v2 restyle (`a.skip-link` color `#07110f`); rerun 14/14 both viewports. |
| P12-G5 | P2 | visual/mobile | fixed | Fixed baseline mobile table overflow (`over=4`); all 14 routes pass visual audit at 1280 and 390 with sw=cw. |
| P12-G6 | P2 | functional/mobile | fixed | Added and verified accessible v2 mobile hamburger/nav collapse: aria-expanded toggles, Home hidden -> visible -> hidden, Home link navigates to `/v2`. |
| P12-G7 | P3 | functional/deviation | open | Original `/user/Guest` showed `Hello, None!`; local keeps `User: Guest` as required by gate/tests. Intentional clean-room deviation; not copying original bug. |
| P12-G8 | P1 | scope/blocked | blocked | Public original and original v1 PHP/MySQL unavailable; v2 observed only via scratch Flask + synthetic scratch card table. No production v2/v1 look/feel could be independently verified. |

## Evidence and screenshots

- Worktree screenshots: `docs/visual-pass/parity-close-2026-12-23/P12-before-local-*`, `P12-after-local-*`, `P12-before-orig-*`, `P12-after-orig-*`, plus `P12-after-local-v2-menu-mobile.png`.
- Counts: 28 before-local, 29 after-local, 8 before-orig, 8 after-orig PNGs; all 14 local surfaces at both viewports.
- Metrics/audit JSON committed in `docs/visual-pass/parity-close-2026-12-23/`: `P12-v2-local-metrics.json`, `P12-v2-orig-capture.json`, `P12-after-local-metrics.json`, `P12-a11y-desktop-pages.json`, `P12-a11y-mobile-pages.json`, `P12-a11y-official-hub.json`, `P12-visual-official-hub.json`, `P12-gate-output.txt`.
- Workspace copies: `/home/alvaro/.hermes/profiles/coding/cache/scratch/parity-close-2026-12-23/shots/` (P12 artifacts plus JSON evidence).

## Gates and verification

- `cargo test -p port-p12-heirloom`: **13 passed, 0 failed**.
- `bash scripts/gate-port-p12-heirloom.sh`: **P12 gate: PASS**; parity rows 26 (24 pass, 2 out-of-scope); CLI version `port-p12-heirloom 0.1.0`; CLI smoke PASS; HTTP smoke PASS; mutation kills **7/7**.
- `bash scripts/check-parity.sh`: exit 0 — `parity ok: 46 files, 845 rows, pass=707 blocked=5 out-of-scope=133` (concurrent shared parity tree; P12 rows unchanged at 26).
- Official hub audit: `PASS P12-after-local-hub` / `AUDITED 1 passed=1 failed=0` (visual and a11y).
- Adapted multi-route audit: **14/14 passed** at 1280x900 and **14/14 passed** at 390x844 for visual and a11y; a11y `issues=0` on every route.
- Parity CSV evidence expanded for `P12b-10` and `P12b-13`; no rows added or removed (26 total).

## Blocked / escalation

- `http://heirloom.heliohost.org/` DNS failure, `https://github.com/8ullyMaguire/mtg` 404, Wayback CDX timeout.
- Original v1 PHP/MySQL could not be run; original v2 Flask needed a synthetic scratch DB table.
- X11 `computer_use` unavailable; headless Chromium used for all visual evidence.
- To verify strict v1 parity or production v2 data, provide a reachable original deployment or packaged original data. Do not infer production data from the synthetic scratch probe fixture.
- All local/original servers were stopped; ports 18112/18113/18114 closed. No merge, push, sign-in, payment or upstream source access occurred.
