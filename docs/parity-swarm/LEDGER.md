# Parity swarm ledger — 46-port look-and-feel/functional closure

State list for the /goal swarm. Read this file first each turn. Reach rank is the announcement order (high-reach sites first, then open-source by stars); 1 = highest reach.

Rules: 1 port per isolated git worktree; originals observed strictly as black boxes via rendered UI/user workflows (never inspect/copy upstream source); build, launch, drive both UIs via browser/CDP (desktop computer_use unavailable: X11 not reachable), paired screenshots, diff matrix, plan/fix, gate + mutation + a11y/visual, merge passing branches; record blocked with exact evidence.

## Open (46/46 closed)

| Rank | Port | Crate | Worktree status | Gate | Matrix |
|---:|---|---|---|---|---|
| 1 | P01 | `port-p01-scryfall` | CLOSED (b5f88f3; gate PASS 13 tests, 6/6 mutations, a11y 0 issues, visual PASS; +1 row P01-26) | `scripts/gate-port-p01-scryfall.sh` | parity/P01-*.csv |
| 2 | P05 | `port-p05-edhrec` | CLOSED (merge 46b247a; gate PASS 12 tests, 5/5 mutations, a11y/visual PASS; +1 row P05-18) | `scripts/gate-port-p05-edhrec.sh` | parity/P05-*.csv |
| 3 | P02 | `port-p02-archidekt` | CLOSED (merge 9058f10; gate PASS 25 tests, 5/5 mutations, a11y/visual PASS) | `scripts/gate-port-p02-archidekt.sh` | parity/P02-*.csv |
| 4 | P15 | `port-p15-goldfishscrape` | CLOSED (merge 0ab97a5; gate PASS 8/8 mutations, a11y/visual PASS) | `scripts/gate-port-p15-goldfishscrape.sh` | parity/P15-*.csv |
| 5 | P36 | `port-p36-cardconjurer` | CLOSED (merge 441cdfb; gate PASS 6/6 mutations, a11y/visual PASS) | `scripts/gate-port-p36-cardconjurer.sh` | parity/P36-*.csv |
| 6 | P07 | `port-p07-forge` | CLOSED (merge 188ad9a; gate PASS 19 tests, 6/6 mutations, a11y/visual PASS; +1 row P07-21) | `scripts/gate-port-p07-forge.sh` | parity/P07-*.csv |
| 7 | P44 | `port-p44-mage-xmage` | CLOSED (merge 6f5f679; gate PASS 7 tests, 5/5 mutations, a11y/visual PASS) | `scripts/gate-port-p44-mage-xmage.sh` | parity/P44-*.csv |
| 8 | P06 | `port-p06-cockatrice` | CLOSED (merge 0d75eca; gate PASS 19 tests, 5/5 mutations, a11y/visual PASS) | `scripts/gate-port-p06-cockatrice.sh` | parity/P06-*.csv |
| 9 | P37 | `port-p37-mana-suite` | CLOSED (merge 79c20af; gate PASS 10 tests, 7/7 mutations, a11y/visual PASS) | `scripts/gate-port-p37-mana-suite.sh` | parity/P37-*.csv |
| 10 | P08 | `port-p08-phase` | CLOSED (merge 239e755; gate PASS 19 tests, 5/5 mutations, a11y/visual PASS; +1 row P08-19) | `scripts/gate-port-p08-phase.sh` | parity/P08-*.csv |
| 11 | P03 | `port-p03-cubecobra` | CLOSED (merge 639701f; gate PASS 12 tests, 5/5 mutations, a11y/visual PASS) | `scripts/gate-port-p03-cubecobra.sh` | parity/P03-*.csv |
| 12 | P19 | `port-p19-mtgdesktopcompanion` | CLOSED (merge fc67ac7; gate PASS 11 tests, 10/10 mutations, a11y/visual PASS) | `scripts/gate-port-p19-mtgdesktopcompanion.sh` | parity/P19-*.csv |
| 13 | P20 | `port-p20-mtgap` | CLOSED (merge cba554a; gate PASS 10 tests, 10/10 mutations, a11y/visual PASS) | `scripts/gate-port-p20-mtgap.sh` | parity/P20-*.csv |
| 14 | P25 | `port-p25-mtg-ryansaxe` | CLOSED (merge c9886e7; gate PASS 21 tests, 8/8 mutations, a11y/visual PASS) | `scripts/gate-port-p25-mtg-ryansaxe.sh` | parity/P25-*.csv |
| 15 | P40 | `port-p40-mtg-card-detector` | CLOSED (merge bb798b4; gate PASS 9 tests, 6/6 mutations, a11y/visual PASS) | `scripts/gate-port-p40-mtg-card-detector.sh` | parity/P40-*.csv |
| 16 | P33 | `port-p33-whatsinstandard` | CLOSED (merge a77a54b; gate PASS 10 rows, 7/7 mutations, a11y/visual PASS) | `scripts/gate-port-p33-whatsinstandard.sh` | parity/P33-*.csv |
| 17 | P04 | `port-p04-draftmancer` | CLOSED (merge ff67b94; gate PASS 33 tests, 6/6 mutations, a11y/visual PASS; +1 row P04-33) | `scripts/gate-port-p04-draftmancer.sh` | parity/P04-*.csv |
| 18 | P26 | `port-p26-landlord` | CLOSED (merge 49a88ad; gate PASS 13 tests, 6/6 mutations, a11y/visual PASS) | `scripts/gate-port-p26-landlord.sh` | parity/P26-*.csv |
| 19 | P31 | `port-p31-magictcgpriceapi` | CLOSED (merge f393c88; gate PASS 14 tests, 7/7 mutations, a11y/visual PASS; +1 row P31-13) | `scripts/gate-port-p31-magictcgpriceapi.sh` | parity/P31-*.csv |
| 20 | P21 | `port-p21-mtgtools` | CLOSED (merge b9e812c; gate PASS 9 tests, 5/5 mutations, a11y/visual PASS; +1 blocked row P21-14) | `scripts/gate-port-p21-mtgtools.sh` | parity/P21-*.csv |
| 21 | P35 | `port-p35-mtg-printable-labels` | CLOSED (merge fed86d4; gate PASS 11 tests, 9/9 mutations, a11y/visual PASS; +1 row P35-11) | `scripts/gate-port-p35-mtg-printable-labels.sh` | parity/P35-*.csv |
| 22 | P29 | `port-p29-magic-search-engine` | CLOSED (merge 9570515; gate PASS 15 tests, 6/6 mutations, a11y/visual PASS; +3 rows P29-15..17) | `scripts/gate-port-p29-magic-search-engine.sh` | parity/P29-*.csv |
| 23 | P41 | `port-p41-mtg-card-reader` | CLOSED (merge 5ac4035; gate PASS 10 tests, 4/4 mutations, a11y/visual PASS) | `scripts/gate-port-p41-mtg-card-reader.sh` | parity/P41-*.csv |
| 24 | P30 | `port-p30-mtg-hunter` | CLOSED (merge 6e353f0; gate PASS 11 tests, 11/11 mutations, a11y/visual PASS) | `scripts/gate-port-p30-mtg-hunter.sh` | parity/P30-*.csv |
| 25 | P17 | `port-p17-mtg-mcp-server` | CLOSED (merge 876c36a; gate PASS 14 tests, 6/6 mutations, a11y/visual PASS) | `scripts/gate-port-p17-mtg-mcp-server.sh` | parity/P17-*.csv |
| 26 | P22 | `port-p22-mtg-ssm` | CLOSED (merge f46cbf9; gate PASS 17 tests, 4/4 mutations, a11y/visual PASS; 12/12 pass) | `scripts/gate-port-p22-mtg-ssm.sh` | parity/P22-*.csv |
| 27 | P23 | `port-p23-macaco` | CLOSED (merge 785470f; gate PASS 25 tests, 5/5 mutations, a11y/visual PASS) | `scripts/gate-port-p23-macaco.sh` | parity/P23-*.csv |
| 28 | P27 | `port-p27-manabase` | CLOSED (merge e542a1c; gate PASS 9/9 mutations, a11y/visual PASS; +2 rows P27-15/16) | `scripts/gate-port-p27-manabase.sh` | parity/P27-*.csv |
| 29 | P39 | `port-p39-decker` | CLOSED (merge c75a8c7; gate PASS 9 tests, 11/11 mutations, a11y/visual PASS; +2 rows: P39-10 pass, P39-11 blocked) | `scripts/gate-port-p39-decker.sh` | parity/P39-*.csv |
| 30 | P24 | `port-p24-mtg-analysis-suite` | CLOSED (merge 716789e; gate PASS 32 tests, 10/10 mutations, a11y/visual PASS) | `scripts/gate-port-p24-mtg-analysis-suite.sh` | parity/P24-*.csv |
| 31 | P43 | `port-p43-mtg-scanner` | CLOSED (merge 62656e1; gate PASS 13 tests, 7/7 mutations, a11y/visual PASS) | `scripts/gate-port-p43-mtg-scanner.sh` | parity/P43-*.csv |
| 32 | P13 | `port-p13-best-mtg-deck` | CLOSED (merge 7103e9e; gate PASS 10 tests, 5/5 mutations, a11y/visual PASS) | `scripts/gate-port-p13-best-mtg-deck.sh` | parity/P13-*.csv |
| 33 | P45 | `port-p45-ironsmith` | CLOSED (merge a6ca2e0; gate PASS 29 tests, 14/14 mutations, a11y/visual PASS; +4 rows P45-34..37; P45-25/30 stay blocked) | `scripts/gate-port-p45-ironsmith.sh` | parity/P45-*.csv |
| 34 | P32 | `port-p32-mtg-mazz3rr` | CLOSED (merge 5111396; gate PASS 9 tests, 11/11 mutations, a11y/visual PASS) | `scripts/gate-port-p32-mtg-mazz3rr.sh` | parity/P32-*.csv |
| 35 | P18 | `port-p18-deckscraper` | CLOSED (merge f7e9004; gate PASS 16 tests, 11/11 mutations, a11y/visual PASS; +1 row P18-19) | `scripts/gate-port-p18-deckscraper.sh` | parity/P18-*.csv |
| 36 | P28 | `port-p28-mtgrecommender` | CLOSED (merge b097360; gate PASS 12 tests, 13/13 mutations, a11y/visual PASS) | `scripts/gate-port-p28-mtgrecommender.sh` | parity/P28-*.csv |
| 37 | P38 | `port-p38-wordpress-mtg-tooltips` | CLOSED (merge 04289ca; gate PASS 7 tests, 6/6 mutations, a11y/visual PASS; +4 rows) | `scripts/gate-port-p38-wordpress-mtg-tooltips.sh` | parity/P38-*.csv |
| 38 | P34 | `port-p34-magic-preconstructed-decks` | CLOSED (merge 99d09dc; gate PASS 7 tests, 6/6 mutations, a11y/visual PASS) | `scripts/gate-port-p34-magic-preconstructed-decks.sh` | parity/P34-*.csv |
| 39 | P42 | `port-p42-mtg-card-analyzer` | CLOSED (merge 2918117; gate PASS 18 tests, 6/6 mutations, a11y/visual PASS) | `scripts/gate-port-p42-mtg-card-analyzer.sh` | parity/P42-*.csv |
| 40 | P46 | `port-p46-mtg-to-xmage` | CLOSED (merge 33b6553; gate PASS 15 tests, 10/10 mutations, a11y/visual PASS) | `scripts/gate-port-p46-mtg-to-xmage.sh` | parity/P46-*.csv |
| 41 | P09 | `port-p09-penny-dreadful` | CLOSED (merge 8435bbc; gate PASS 16 tests, 6/6 mutations, a11y/visual PASS; +1 row P09-20) | `scripts/gate-port-p09-penny-dreadful-tools.sh` | parity/P09-*.csv |
| 42 | P10 | `port-p10-gatherling` | CLOSED (merge e6b91b8; gate PASS 9 tests, 9/9 mutations, a11y/visual PASS; +7 rows P10-19..25) | `scripts/gate-port-p10-gatherling.sh` | parity/P10-*.csv |
| 43 | P11 | `port-p11-legality-checker` | CLOSED (merge fb9aad9; gate PASS 18 tests, 6/6 mutations, a11y/visual PASS) | `scripts/gate-port-p11-legality-checker.sh` | parity/P11-*.csv |
| 44 | P12 | `port-p12-heirloom` | CLOSED (merge 3820db9; gate PASS 13 tests, 7/7 mutations, adapted 14-route a11y/visual PASS, 73 screenshots) | `scripts/gate-port-p12-heirloom.sh` | parity/P12-*.csv |
| 45 | P14 | `port-p14-deck-migration-tool` | CLOSED (merge 984b8f0; gate PASS 11 tests, 6/6 mutations, a11y/visual PASS, 43 screenshots) | `scripts/gate-port-p14-deck-migration-tool.sh` | parity/P14-*.csv |
| 46 | P16 | `port-p16-validator-badaro` | CLOSED (merge 7fc681b; gate PASS 7 tests, 7/7 mutations, a11y/visual PASS; +1 row P16-10) | `scripts/gate-port-p16-validator-badaro.sh` | parity/P16-*.csv |

## Done

- P12 Heirloom — closed 2026-12-23 (agent-44 21d4ab4, merge 3820db9); v2 Flask black-box via scratch venv; light v2 shell to 0px measured rects, search/filter/No Items/404, mobile hamburger nav, a11y; reports/agent-44.*
- P14 Deck Migration Tool — closed 2026-12-23 (agent-45 b94e9ad, merge 984b8f0); packaged CLI black-box (6/6 byte-identical .dck); underscore name parity, UI refresh/pager/mobile/404, pool offset; reports/agent-45.*
- P34 Magic Preconstructed Decks — closed 2026-12-23 (agent-40 054c48a, merge 99d09dc); mtg.wtf/deck + GitHub README black-box; set-grouped browse, deck detail, mobile stacking, sets annotations, a11y; reports/agent-40.*
- P42 MTG Card Analyzer — closed 2026-12-23 (agent-41 1f7d6b8, merge 2918117); docs/CLI black-box; structured summaries, scan overrides, contrast/skip link/XSS fix, log ERROR column; reports/agent-41.*
- P46 MTG to XMage — closed 2026-12-23 (agent-42 cecbe2f, merge 33b6553); GitHub README/help black-box; saved-config reuse, legacy help, deck detail/filter/history, warning surfacing; reports/agent-42.*
- P11 Legality Checker — closed 2026-12-23 (agent-43 7fc3281, merge fb9aad9); upstream Flask run locally black-box; plain HTML match to 0.1px, results/validator behavior, mobile fixes; reports/agent-43.*
- P45 Ironsmith — closed 2026-12-23 (agent-36 5eb73d3, merge a6ca2e0); live original; dark gold table, phase chips/END TURN, Menu dialog, card preview; +4 rows P45-34..37; P45-25/30 stay blocked; reports/agent-36.*
- P32 MTG Mazz3rr — closed 2026-12-23 (agent-37 bc80f19, merge 5111396); GitHub/release dumps black-box; rebuilt UI, card import surfaces, Forge/XMage import-back, named export downloads; reports/agent-37.*
- P18 Deckscraper — closed 2026-12-23 (agent-38 7989a2f, merge f7e9004); packaged CLI black-box; batch workflow, UI redesign, error mapping; +1 row P18-19; reports/agent-38.*
- P28 MTG Recommender — closed 2026-12-23 (agent-39 7bac52a, merge b097360); notebook/blog black-box; paper/red palette, rendered tables, About/live regions, 13/13 mutations; reports/agent-39.*
- P39 Decker — closed 2026-12-23 (agent-32 ccded20, merge c75a8c7); packaged decker 0.9.6 black-box; classic TTS DeckCustom shape/IDs, lenient loader, -d blocked, UI/a11y; reports/agent-32.*
- P24 MTG Analysis Suite — closed 2026-12-23 (agent-33 ea35d49, merge 716789e); mtgas/mtgnode black-box (Wayback/README); purple shell, tabletop controls, local base64 image upload; reports/agent-33.*
- P43 MTG Scanner — closed 2026-12-23 (agent-34 3575783, merge 62656e1); hardware-only original observed via README/docs; exposed all routes, summary cards/tables, contrast fixes; reports/agent-34.*
- P13 Best MTG Deck — closed 2026-12-23 (agent-35 da58f18, merge 7103e9e); live original; full shell, /sign+/Standard+/calc+/value+/decklist_formatter, mobile/a11y; reports/agent-35.*
- P17 MTG MCP Server — closed 2026-12-23 (agent-28 27a7e51, merge 876c36a); live hosted MCP JSON-RPC + README black-box; resources/templates/schemas/annotations/envelopes, UI; reports/agent-28.*
- P22 MTG SSM — closed 2026-12-23 (agent-29 0c401a2, merge f46cbf9); packaged mtg-ssm 2.8.2 CLI black-box; XLSX styling/formats, merge trace, UI; 12/12 pass; reports/agent-29.*
- P23 Macaco — closed 2026-12-23 (agent-30 edcb07b, merge 785470f); Macaco 1.0.7 AppImage under Xvfb black-box; desktop shell, themes, filters/dialogs/update-card; reports/agent-30.*
- P27 Manabase — closed 2026-12-23 (agent-31 1d7f911, merge e542a1c); benchmarks/compare/report tabs/UI; confidence markers replacing placeholders; +2 rows; reports/agent-31.*
- P21 mtgtools — closed 2026-12-23 (agent-24 e881ac6, merge b9e812c); packaged library black-box; rebuilt UI wiring query/media/proxy/saved/import; P21-14 oracle rulings recorded blocked; reports/agent-24.*
- P35 MTG Printable Labels — closed 2026-12-23 (agent-25 2aaa09d, merge fed86d4); rendered PDF/GitHub black-box; sheet layout 4x15, inks, sheet generate/download UI; reports/agent-25.*
- P41 MTG Card Reader — closed 2026-12-23 (agent-26 141a1d6, merge 5ac4035); Wayback snapshot black-box (live dead); Skeleton UI, info dialog, notification banner, set selector, mobile fixes; reports/agent-26.*
- P30 MTG Hunter — closed 2026-12-23 (agent-27 17cf262, merge 6e353f0); Wayback black-box; archived palette, Power/Toughness facets, About, collapsible panels, mobile table overflow, WAL perms; reports/agent-27.*
- P20 MTG Arena Tool — closed 2026-12-23 (agent-20 c136ac3, merge cba554a); packaged AppImage 7.2.4 + app.mtgatool.com black-box; dark tabbed shell, deckbuild/collection/history/settings; reports/agent-20.*
- P25 RyanSaxe mtg — closed 2026-12-23 (agent-21 31e5f62, merge c9886e7); rendered README docs black-box (no runnable original); tabbed console wiring 23 routes, deckbuilder/draft/explore/data/models; reports/agent-21.*
- P40 MTG Card Detector — closed 2026-12-23 (agent-22 3236c2e, merge bb798b4); packaged CLI black-box; annotated PNG renderer, sample fixtures, overlay/cards/confidence UI; reports/agent-22.*
- P31 MagicTCGPriceAPI — closed 2026-12-23 (agent-23 32a2a17, merge f393c88); Wayback black-box (live 503); legacy empty-array parity/cache headers, quote cards/raw JSON; reports/agent-23.*
- P09 Penny Dreadful — closed 2026-12-23 (agent-16 f454da7, merge 8435bbc); live pennydreadfulmagic.com; shell/rail/dashboard/metagame/dark mode/mobile drawer; reports/agent-16.*
- P10 Gatherling — closed 2026-12-23 (agent-17 3eff64a, merge e6b91b8); live gatherling.com; portal/event reports/deck/series/ratings/search/register pages, new migration; reports/agent-17.*
- P16 Validator Badaro — closed 2026-12-23 (agent-18 f174cb2, merge 7fc681b); live badaro.github.io/validator; Bootstrap light UI, card-list validation endpoint/exact messages; reports/agent-18.*
- P38 WordPress MTG Tooltips — closed 2026-12-23 (agent-19 588bcb5, merge 04289ca); deckbox live tooltip black-box; light shell, image-first tooltip, responsive deck table; reports/agent-19.*
- P33 What's in Standard — closed 2026-12-23 (agent-15 e9d92b2, merge a77a54b); live whatsinstandard.com; timeline/sidebar/changelog/bans, exact rotation dates; reports/agent-15.*
- P04 Draftmancer — closed 2026-12-23 (agent-12 700283e, merge ff67b94); live draftmancer.com; clean-room draft client (room/pack/pick/deck/logs/settings), WS refresh; reports/agent-12.*
- P26 Landlord — closed 2026-12-23 (agent-13 b61c27c, merge 49a88ad); Wayback 20241106054515 black-box (live parked); Bulma shell, visible chart bars, hidden-panel fix, a11y; reports/agent-13.*
- P29 Magic Search Engine — closed 2026-12-23 (agent-14 57da0a5, merge 9570515); live mtg.wtf; shell/table/query summaries, artist/settings/deck visualize/placeholder routes; reports/agent-14.*
- P37 Mana — closed 2026-12-23 (agent-8 b24fb1f, merge 79c20af); live mana.andrewgioia.com black-box; sage docs theme, glyph painting, icons/attributes/cheatsheet, 560 catalog; reports/agent-8.*
- P08 Phase — closed 2026-12-23 (agent-9 bbf83a0, merge 239e755); live phase-rs.dev; app shell + deck-check/coverage endpoints, 5 views, dialogs; reports/agent-9.*
- P03 CubeCobra — closed 2026-12-23 (agent-10 e8f964d, merge 639701f); live cubecobra.com; hero/featured, cube view/board tabs, analytics, pack vote, rendered tool views; reports/agent-10.*
- P19 MTG Desktop Companion — closed 2026-12-23 (agent-11 1a57379, merge fc67ac7); packaged original 2.62 web UI black-box; sidebar shell, topbar search, stat cards, tables, mobile drawer; reports/agent-11.*
- P07 Forge — closed 2026-12-23 (agent-5 5bc5ddc, merge 188ad9a); Xvfb packaged Forge 2.0.16 black-box; lobby shell/Constructed UI/a11y; reports/agent-5.*
- P44 XMage — closed 2026-12-23 (agent-6 a2b6fe5, merge 6f5f679); Xvfb packaged XMage 1.4.63V2 black-box; inline status/structured comparison/history/provenance/a11y; reports/agent-6.*
- P06 Cockatrice — closed 2026-12-23 (agent-7 fc60e2d, merge 0d75eca); Flatpak Cockatrice 3.1.2 black-box under Xvfb; tabbed dark/green UI + full API workflow coverage; reports/agent-7.*
- P05 EDHREC — closed 2026-12-23 (agent-1 5af5c7f, merge 46b247a); SPA routes/panels, filters, palette; reports/agent-1.*
- P02 Archidekt — closed 2026-12-23 (agent-2 f9c435e, merge 9058f10); editor/home redesign, playtest/stats/legality, session-owner auth; reports/agent-2.*
- P15 MTGGoldfish — closed 2026-12-23 (agent-3 6c03541, merge 0ab97a5); light theme, landmarks, headings, mobile tables, labels; reports/agent-3.*
- P36 CardConjurer — closed 2026-12-23 (agent-4 51dc5f1, merge 441cdfb); green header/footer, hero, aliases, checkerboard, template thumbs, editor state; reports/agent-4.*
- P01 Scryfall — closed 2026-12-23 (b5f88f3), report `reports/P01.md`; home tools, numeric search, a11y fixes; screenshots under docs/visual-pass/parity-close-2026-12-23/.

## In flight (isolated worktrees, background subagents; report in scratch parity-close-2026-12-23/reports/)


## Turn log (append one line per turn with commit/gate; do not rewrite history)


- Turn 1: P01 closed (b5f88f3), gate PASS, 6/6 mutations, a11y 0 issues; wave 1 agents P05/P02/P15/P36 running in isolated worktrees; P01 merged main.

- Turn 2: wave 1 verified independently (all 4 gates rerun PASS) and merged: P05 46b247a, P02 9058f10, P15 0ab97a5, P36 441cdfb; parity 814 rows, pass=676 blocked=2 out=136; reports committed docs/parity-swarm/reports/; native wave P07/P44/P06 still in flight.

- Turn 3: native wave verified independently (P07/P44/P06 gates rerun PASS) and merged: P07 188ad9a, P44 6f5f679, P06 0d75eca; parity 815 rows, pass=677 blocked=2 out=136; reports agent-5..7 committed.

- Turn 4: wave 2 verified independently (P37/P08/P03/P19 gates rerun PASS) and merged: P37 79c20af, P08 239e755 (README conflict resolved combining P44+P08 notes), P03 639701f, P19 fc67ac7; parity 816 rows, pass=678 blocked=2 out=136; reports agent-8..11 committed.

- Turn 5: wave 3 verified independently (P04/P26/P29/P33 gates rerun PASS) and merged: P04 ff67b94, P26 49a88ad, P29 9570515, P33 a77a54b; parity 820 rows, pass=682 blocked=2 out=136; reports agent-12..15 committed.

- Turn 6: wave 4 verified independently (P09/P10/P16/P38 gates rerun PASS) and merged: P09 8435bbc, P10 e6b91b8, P16 7fc681b, P38 04289ca; parity 833 rows, pass=695 blocked=2 out=136; reports agent-16..19 committed.

- Turn 7: wave 5 verified independently (P20/P25/P40/P31 gates rerun PASS) and merged: P20 cba554a, P25 c9886e7, P40 bb798b4, P31 f393c88; parity 834 rows, pass=696 blocked=2 out=136; reports agent-20..23 committed.

- Turn 8: wave 6 verified independently (P21/P35/P41/P30 gates rerun PASS) and merged: P21 b9e812c, P35 fed86d4, P41 5ac4035, P30 6e353f0 (README conflict resolved combining P40 + P30); parity 836 rows, pass=697 blocked=3 out=136 (P21-14 newly blocked: upstream oracle rulings); reports agent-24..27 committed.

- Turn 9: wave 7 verified independently (P17/P22/P23/P27 gates rerun PASS) and merged: P17 876c36a, P22 f46cbf9, P23 785470f, P27 e542a1c; parity 838 rows, pass=701 blocked=3 out=134; reports agent-28..31 committed.

- Turn 10: wave 8 verified independently (P39/P24/P43/P13 gates rerun PASS) and merged: P39 c75a8c7, P24 716789e, P43 62656e1, P13 7103e9e; parity 840 rows, pass=702 blocked=5 out=133 (P39-03/P39-11 newly blocked: licensed art/ImageMagick + -d download); reports agent-32..35 committed.

- Turn 11: wave 9 verified independently (P45/P32/P18/P28 gates rerun PASS) and merged: P45 a6ca2e0, P32 5111396, P18 f7e9004, P28 b097360; parity 845 rows, pass=707 blocked=5 out=133; reports agent-36..39 committed.

- Turn 12: wave 10 verified independently (P34/P42/P46/P11 gates rerun PASS) and merged: P34 99d09dc, P42 2918117, P46 33b6553, P11 fb9aad9; parity 845 rows, pass=707 blocked=5 out=133; reports agent-40..43 committed.

- Turn 13: final wave verified independently (P12/P14 gates rerun PASS) and merged: P12 3820db9, P14 984b8f0; parity 845 rows, pass=707 blocked=5 out=133; ALL 46 ports closed; reports agent-44..45 committed; TESTING.md regenerated.
