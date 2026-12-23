# Upstream licences and per-port licence files

Every crate in this repository is distributed under the workspace licence
**GPL-3.0-only** (root `LICENSE`). Each port crate carries its own `LICENSE` file
with the SPDX identifier, its upstream behaviour reference and its upstream licence
note. This is a clean-room repository: upstream code, assets and data are not copied
unless a crate `NOTICE.md` records a permitted fixture with provenance. Upstream
projects remain under their own licences; this file does not relicense upstream work.

Asset/font/art licence decisions for the 18 formerly blocked rows (all reclassified
`out-of-scope`, no upstream art redistributed) are recorded in `docs/LICENCE-DECISIONS.md`.

| Port | Crate | Upstream reference | Upstream licence |
|---|---|---|---|
| P01 | `port-p01-scryfall` | Scryfall site/API | closed site/API (no open-source licence) |
| P02 | `port-p02-archidekt` | Archidekt site | closed-source site (no upstream code/data copied) |
| P03 | `port-p03-cubecobra` | CubeCobra site | not stated in NOTICE; clean-room port under GPL-3.0-only |
| P04 | `port-p04-draftmancer` | Senryoku/Draftmancer | MIT |
| P05 | `port-p05-edhrec` | EDHREC site | closed site (no official API; no code/data copied) |
| P06 | `port-p06-cockatrice` | Cockatrice + Servatrice | upstream licence not copied; behaviour reference only |
| P07 | `port-p07-forge` | Forge | see NOTICE.md (clean-room port under GPL-3.0-only) |
| P08 | `port-p08-phase` | phase-rs/phase | MIT OR Apache-2.0 |
| P09 | `port-p09-penny-dreadful` | PennyDreadfulMTG/Penny-Dreadful-Tools | MIT |
| P10 | `port-p10-gatherling` | Gatherling | MIT |
| P11 | `port-p11-legality-checker` | legality_checker | no upstream licence file |
| P12 | `port-p12-heirloom` | Heirloom subprojects | no top-level licence file |
| P13 | `port-p13-best-mtg-deck` | Best-MTG-Deck | Apache-2.0 notice recorded in NOTICE.md |
| P14 | `port-p14-deck-migration-tool` | deck migration tool | no top-level LICENSE; subproject has no licence file |
| P15 | `port-p15-goldfishscrape` | 8ullyMaguire/mtg scraper (GoldfishScrape) | MIT |
| P16 | `port-p16-validator-badaro` | Badaro/validator | upstream metadata lists MIT (behaviour reference only) |
| P17 | `port-p17-mtg-mcp-server` | j4th/mtg-mcp-server | MIT |
| P18 | `port-p18-deckscraper` | ynvaser/deckscraper | see NOTICE.md (clean-room port under GPL-3.0-only) |
| P19 | `port-p19-mtgdesktopcompanion` | MTG Desktop Companion | see NOTICE.md (clean-room port under GPL-3.0-only) |
| P20 | `port-p20-mtgap` | Razviar/mtgap | MIT |
| P21 | `port-p21-mtgtools` | mtgtools | MIT |
| P22 | `port-p22-mtg-ssm` | gwax/mtg_ssm | MIT |
| P23 | `port-p23-macaco` | macaco | MIT |
| P24 | `port-p24-mtg-analysis-suite` | mtg analysis suite | see NOTICE.md (clean-room port under GPL-3.0-only) |
| P25 | `port-p25-mtg-ryansaxe` | mtg-ryansaxe | Apache-2.0 |
| P26 | `port-p26-landlord` | mtgoncurve/landlord | MIT |
| P27 | `port-p27-manabase` | Chris-Cunningham/Manabase | GPL-2.0 |
| P28 | `port-p28-mtgrecommender` | MTG Recommender | no LICENSE file in upstream repository |
| P29 | `port-p29-magic-search-engine` | taw/magic-search-engine | MIT |
| P30 | `port-p30-mtg-hunter` | PAK90/mtg-hunter | MIT |
| P31 | `port-p31-magictcgpriceapi` | bedoherty/MagicTCGPriceAPI | MIT |
| P32 | `port-p32-mtg-mazz3rr` | mtg-mazz3rr | MIT |
| P33 | `port-p33-whatsinstandard` | whatsinstandard | MIT |
| P34 | `port-p34-magic-preconstructed-decks` | magic-preconstructed-decks | no LICENSE file in upstream repository |
| P35 | `port-p35-mtg-printable-labels` | mariofmachado/MTG-Printable-Labels | GPL-3.0 |
| P36 | `port-p36-cardconjurer` | shopglobal/cardconjurer | GNU GPL-3.0 |
| P37 | `port-p37-mana-suite` | mana/mtg-font/react-mana suite | MIT |
| P38 | `port-p38-wordpress-mtg-tooltips` | WordPress MTG tooltips plugin | MIT |
| P39 | `port-p39-decker` | Decker | GPL-2.0 |
| P40 | `port-p40-mtg-card-detector` | MTG card detector | no LICENSE file in upstream repository |
| P41 | `port-p41-mtg-card-reader` | card reader CLI + web | no LICENSE file in either upstream repository |
| P42 | `port-p42-mtg-card-analyzer` | dills122/MTG-Card-Analyzer | MIT |
| P43 | `port-p43-mtg-scanner` | MTG Scanner | see NOTICE.md (clean-room port under GPL-3.0-only) |
| P44 | `port-p44-mage-xmage` | Mage/XMage | MIT |
| P45 | `port-p45-ironsmith` | Chiplis/ironsmith | Other (see upstream) |
| P46 | `port-p46-mtg-to-xmage` | thebear132/MTG-To-XMage | no upstream licence file |
