# Agent 28 — P17 MTG MCP Server parity close

- **Port:** P17 MTG MCP Server (`port-p17-mtg-mcp-server`)
- **Branch/worktree:** `parity/p17-mtg-mcp-server` in `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p17-mtg-mcp-server`
- **Commit:** `27a7e516a23995c716fc796756ec9a09cf4a70c0` (not merged, not pushed)
- **Original method:** strict black-box. Live hosted FastMCP endpoint `https://mtg-mcp-server.fastmcp.app/mcp` probed with JSON-RPC over streamable HTTP (SSE replies), plus its `initialize` capabilities/tools/prompts/resources/templates/read/error envelopes and public GitHub README `https://github.com/j4th/mtg-mcp-server` for the rendered docs surface. No upstream source file was read, grepped, diffed or copied.
- **Local build/launch:** `CARGO_TARGET_DIR=$PWD/target cargo build --release -p port-p17-mtg-mcp-server`; server `target/release/port-p17-mtg-mcp-server --headless --data-dir <scratch>/p17-local[-after] serve --addr 127.0.0.1:18217`; `/healthz` polled.

## Surfaces walked
- Local: `/` embedded UI at 1280x900 and 390x844 (headings, labels, datalist, resource table, tool call via `/mcp`), `/healthz`, `/provenance`, `/config`, `/stats`, `/api/tools`, `/api/prompts`, `/api/resources`, `/mcp` JSON-RPC (initialize/tools/prompts/resources/read/errors, batch), stdio transport and CLI `--headless` tools/prompts/resources/resource/call.
- Original: `POST /mcp` `initialize`, `tools/list`, `prompts/list`, `resources/list`, `resources/templates/list`, `resources/read` (valid + bad URIs), `tools/call` (ping, rules_lookup, unknown tool, bad args), unknown method; HTTP paths `/`, `/healthz`, `/health`, `/docs`, `/redoc`, `/openapi.json`, `/mcp` GET, `/.well-known/oauth-protected-resource`; GitHub README desktop+mobile.

## Gaps found, fixes, status

| ID | Severity | Type | Gap / observed evidence | Fix | Status |
|---|---|---|---|---|---|
| P17-G1 | P1 | functional | Local `resources/list` returned 21 URI **templates** as resources and `resources/templates/list` returned 21 old unprefixed templates (`mtg://card/{name}` …), `application/json` mime. Original `resources/list` returns exactly 2 static resources (`mtg://rules/keywords`, `mtg://rules/sections`) and `resources/templates/list` returns 19 provider-prefixed templates (`mtg://scryfall/set/{code}`, `mtg://scryfall/card/{name}`, `mtg://scryfall/card/{name}/rulings`, `mtg://spellbook/combo/{combo_id}`, `mtg://draft/draft/{set_code}/ratings`, `mtg://edhrec/commander/{name}/staples`, `mtg://moxfield/moxfield/{deck_id}`, `mtg://bulk/format/{format}/legal-cards`, `mtg://bulk/format/{format}/banned`, `mtg://bulk/card/{name}/formats`, `mtg://bulk/card/{name}/similar`, `mtg://bulk/card-data/{name}`, `mtg://spicerack/tournament/{event_format}/recent`, `mtg://goldfish/metagame/{format}`, `mtg://rules/{number}`, `mtg://rules/glossary/{term}`, `mtg://theme/{theme}`, `mtg://tribe/{tribe}/staples`, `mtg://draft/{set_code}/signals`), mimeType `text/plain`, `_meta.fastmcp.tags=[]`; observed `resources/read` of `mtg://scryfall/card/The%20Darkhold` returns `contents[0].mimeType=text/plain` JSON text. | `defs.rs`: added `static_resources()` and replaced `resource_defs()` with the 19 canonical templates. `tools.rs`: `resources_list()` emits 2 static resources, `resource_templates_list()` 19 with `text/plain` + `_meta`; `read_resource` normalizes canonical + legacy short URI aliases; `catalog_counts` remains 21 total entries (2+19). Tests/gate updated to exact sorted template list and reads of all 21 entries. | fixed |
| P17-G2 | P1 | functional | 16 measured input-schema differences: `bulk_format_legality` local took `card_name` string (orig `cards` array, required `cards`+`format`); `rules_lookup` local `number` (orig `query` required + optional `section`); missing filters `color_identity`/`rarity`/`max_price` on bulk search/random/similar, `format` on similar/whats_new/tournament_results, `set_code`/`limit` on whats_new, `limit` on tribal/color-identity staples, `num_days` on tournament_results; local extras `response_format` on draft_archetype_stats, moxfield_decklist, spellbook_combo_details, spellbook_find_combos, spellbook_find_decklist_combos; missing defaults (`PremierDraft`, `gih_wr`, `Updated`, `50.0`, null defaults) and enums where original had none (`draft_card_ratings.sort_by`, `moxfield_search_decks.sort`). | `defs.rs`: helpers now emit null defaults and omit empty `required`; schemas updated to measured upstream. `providers.rs`/`workflows.rs`: batch legality returns `results[]` per card; filters implemented in search/random/similar/whats_new/tournament; staples honour `limit`; `rules_lookup` uses `query`/`section` with legacy `number` fallback and section-filtered fallback search; invalid sort values fall back to defaults instead of erroring. Unit test `p17_input_schemas_and_annotations_match_observed_upstream` + handler assertions; gate CLI/stdio/HTTP assert batch legality, filters, query/section. | fixed |
| P17-G3 | P2 | functional | Local `tools/list` annotations included `title` and `destructiveHint:false`; original annotations only `readOnlyHint`, `idempotentHint`, `openWorldHint` (`ping` false, others true). Original `_meta` is `{"fastmcp":{"tags":[...]}}`; local had only `provider`/`tags`. | `tools.rs`: annotations reduced to upstream keys; `_meta` retains provider/tags and adds `fastmcp.tags` mirrored from tags. Test asserts absence of title/destructiveHint and tag mirroring. | fixed |
| P17-G4 | P1 | functional/protocol | Original `initialize` advertises `experimental:{}`, tools/prompts/resources `listChanged:true`, resources `subscribe:false`; local had `listChanged:false` and no experimental. Original unknown tool returned a **result** `isError:true` `content:[{text:"Unknown tool: 'name'"}]`; local returned JSON-RPC error -32602. Original unknown method returned `{code:-32602,message:"Invalid request parameters",data:""}`; local returned -32601 "Method not found". | `main.rs`: capabilities matched; unknown tool returns isError result; unknown method returns -32602 Invalid request parameters and `rpc_error` includes `data:""` for that shape. Tests/gate updated for stdio and HTTP. | fixed |
| P17-G5 | P2 | visual/UX/a11y | Local UI was a basic 71-line page: bold `<strong>` pseudo-headings, no ARIA live regions/focus styles beyond defaults, argument input was single-line `<input>`, no tool autocomplete and no resource listing. Original is API-only (no human UI); public docs surface is the GitHub README. | `assets/index.html`: real `<h2>`/sections with `aria-labelledby`, `role=status`/`aria-live` on changing outputs, focus-visible outlines, `<textarea>` for arguments JSON, datalist populated from `/api/tools` (69 entries), resource/static-template table rendered from `/api/resources` (21 rows), unchanged single-binary/no-network constraints. Verified desktop 1280x900 (`scrollW=1265/clientW=1265`, overflow `[]`) and mobile 390x844 (`scrollW=390/clientW=390`, overflow `[]`), labels for tool/args, tool call executed from page. | fixed |
| P17-G6 | P3 | visual/content | Observed upstream API metadata is much more verbose (long multi-paragraph tool descriptions, prompt argument descriptions ending in "Provide as a JSON string matching the following schema…", `outputSchema` fields and tools/call `_meta.fastmcp.wrap_result`/compact structuredContent). Local keeps clean-room concise descriptions and its richer local structuredContent; prompts names/args/required match, descriptions differ by design. | Intentionally not copied (clean-room/no upstream prose copying); names/arguments/required and protocol shapes aligned where measured. Residual non-breaking textual/metadata differences documented. | open (accepted residual) |

## Blocked / tooling constraints
- Original has **no rendered HTML UI**: `GET https://mtg-mcp-server.fastmcp.app/` → `404 Not Found`; `/docs` and `/redoc` are the hosting "Horizon Gateway" proxy Swagger/ReDoc (not the app); `/healthz` 404, `/health` `{"status":"ok"}`, `/mcp` GET 405. UI parity was therefore assessed via the MCP endpoint payloads and the public GitHub README docs surface; no `P17-before-orig-<app-ui>` screenshot exists because there is no original app page.
- Desktop `computer_use` unavailable (X11 not reachable); all rendering used `browser_exec` headless Chromium at 1280x900 and 390x844 via `Emulation.setDeviceMetricsOverride`.
- Local fixtures are synthetic/clean-room; live original tool outputs contain real provider data (rows P17-11..17, P17-23, P17-24 remain out-of-scope per existing CSV, unchanged).

## Screenshots
Worktree `docs/visual-pass/parity-close-2026-12-23/` and copied to workspace `shots/`:
- Before: `P17-before-local-ui-desktop.png`, `P17-before-local-ui-mobile.png`, `P17-before-orig-docs-desktop.png`, `P17-before-orig-docs-mobile.png`
- After: `P17-after-local-ui-desktop.png`, `P17-after-local-ui-mobile.png`, `P17-after-local-ui-toolcall-desktop.png`

## Scores
- Visual: before 7/10 (basic console, pseudo-headings, no catalogue table/autocomplete) → after 9/10 (clear sections, responsive table, 0 overflow desktop/mobile; original has no UI to match pixel-for-pixel).
- Functional: before 6/10 (mismatched resource catalogue/schemas/envelopes) → after 9/10 (69 tools/19 prompts/2 static resources/19 templates, schemas/filters/envelopes aligned; residual verbose description/outputSchema differences).
- A11y: 10/10 (`a11y.js` PASS issues=0 before and after; audit.js PASS; focus-visible/aria-live/labels/headings added).
- Notes: login/payment not required; original is unauthenticated hosted MCP; no upstream source inspected.

## Parity CSV
Rows changed (no rows added; 26 total): `P17-01`, `P17-05`, `P17-08`, `P17-09`, `P17-18`, `P17-26`. Statuses unchanged: pass=17, out-of-scope=9.

## Gates (exact outputs)
`CARGO_TARGET_DIR=$PWD/target bash scripts/gate-port-p17-mtg-mcp-server.sh`:
```
parity rows: 26; pass=17 blocked=0 out=9
cards fixture sha256: 6dd378540dacb92f95b7bc1fac74589a2ac3c7a05f1a5d9df075a99ccd0c5fcf
notice sha256: 483a0c2e952b4d4d67113b5f4b59f623d55fd3310676fc25dc2801b619680769

running 14 tests
..............
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.48s

   Compiling port-p17-mtg-mcp-server v0.1.0 (/home/alvaro/code-local/rust/mtg-ports-parity-wt/p17-mtg-mcp-server/crates/port-p17-mtg-mcp-server)
    Finished `release` profile [optimized] target(s) in 7.49s
CLI smoke: p17 release binary 21 headless commands + export + provenance PASS
--import smoke: user-supplied permitted card lookup + provenance PASS
stdio smoke: p17 release binary initialize/tools/prompts/resources/read/errors + disabled-provider flag PASS
HTTP smoke: p17 release binary /healthz /provenance /config /stats /api/* /mcp JSON-RPC /errors UI PASS
mutation killed: commander land count formula zeroed
mutation killed: combo bracket escalation disabled
mutation killed: combo card matching broken
mutation killed: synergy per dollar multiply instead of divide
mutation killed: deck copy limit disabled
mutation killed: metagame tier threshold broken
mutation kills: 6/6
P17 gate: PASS
```

`CARGO_TARGET_DIR=$PWD/target bash scripts/mutate-p17-mtg-mcp-server.sh`:
```
mutation killed: commander land count formula zeroed
mutation killed: combo bracket escalation disabled
mutation killed: combo card matching broken
mutation killed: synergy per dollar multiply instead of divide
mutation killed: deck copy limit disabled
mutation killed: metagame tier threshold broken
mutation kills: 6/6
```

`scripts/visual-audit/a11y.js` (after): `PASS port-p17-mtg-mcp-server issues=0` / `AUDITED 1 passed=1 failed=0` (baseline before also PASS issues=0).

`scripts/visual-audit/audit.js` (after): `PASS port-p17-mtg-mcp-server` / `AUDITED 1 passed=1 failed=0`.

`bash scripts/check-parity.sh`:
```
parity ok: 46 files, 834 rows, pass=696 blocked=2 out-of-scope=136
```

Commit: `27a7e516a23995c716fc796756ec9a09cf4a70c0` on `parity/p17-mtg-mcp-server`.
