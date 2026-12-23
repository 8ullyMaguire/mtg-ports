#!/usr/bin/env python3
"""Generate TESTING.md: a plain-English manual test guide for all 46 ports.

Reads parity/P*-*.csv and emits one chapter per port with every pass row as a
checkbox, plus blocked/out-of-scope rows and a plain-language original reference.
Run from the repo root: python3 scripts/generate-testing-guide.py > TESTING.md
"""
import csv
import glob
import os
import re

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(REPO, "TESTING.md")

# Plain-language description of each port and how to see/compare the original.
META = {
    "P01": ("Scryfall", "Card search and card-data API (the API many deck tools use).",
            "Live: https://scryfall.com/ — open it in a browser tab next to the port. The local port has a small fixture card set, so compare search behaviour, filters, card pages and labels, not whether a specific live card exists."),
    "P02": ("Archidekt", "Deck builder with folders, categories, stats and playtesting.",
            "Live: https://archidekt.com/ — open the home page and a public deck (for example https://archidekt.com/decks/29560738/xtra_pain). You do not need to log in; the local port uses its own fixture account/data."),
    "P03": ("CubeCobra", "Cube building and cube-drafting community site.",
            "Live: https://cubecobra.com/ — home, search and a public cube/list. The port contains a small fixture cube, not the live cube catalogue."),
    "P04": ("Draftmancer", "Browser draft simulator (create a room, draft packs with bots or friends).",
            "Live: https://draftmancer.com/ — start a room and try a draft. The local port uses fixture cards and offline bots."),
    "P05": ("EDHREC", "Commander deck recommendations (commander pages, synergies, themes).",
            "Live: https://edhrec.com/ — open the home page and any commander page. Local fixture data is smaller; compare layout, sections and interactions."),
    "P06": ("Cockatrice + Servatrice", "Desktop Magic table client plus the server that hosts rooms, chat and games.",
            "Original is a desktop app (Cockatrice 3.1.2, Flatpak) from https://cockatrice.com/ — not a website. If running it is impractical, compare the port with the checklist and the reference screenshots under docs/visual-pass/parity-close-2026-12-23/ (files starting P06-)."),
    "P07": ("Forge", "Single-player Magic game engine and deck editor (desktop Java app).",
            "Original is the Forge desktop app (release forge-2.0.16, https://github.com/Card-Forge/forge/releases) — a Java Swing window, not a website. Compare workflows/layout if you can run it; otherwise use the checklist and committed screenshots."),
    "P08": ("phase", "Browser Magic rules engine, deck builder and draft client.",
            "Live: https://phase-rs.dev/ (source: https://github.com/phase-rs/phase). Compare the dark starfield shell, navigation, and the deck/draft/play views by eye."),
    "P09": ("Penny Dreadful Tools", "Penny Dreadful league site: tournaments, decks, metagame and standings.",
            "Live: https://pennydreadfulmagic.com/ — compare the home sections, deck/tournament pages and navigation. The local port has a small fixture league."),
    "P10": ("Gatherling", "Tournament and league management site (events, players, decks, ratings).",
            "Live: https://gatherling.com/ — compare banner/nav, home cards, event/deck/player pages. The local port uses fixture tournament data."),
    "P11": ("legality_checker", "Deck legality checker and card search.",
            "No public live site (the original repo is private/404; the original was run privately). Compare with the checklist and docs/visual-pass/parity-close-2026-12-23/P11-*; the port deliberately looks plain/browser-default."),
    "P12": ("Heirloom", "Budget-price card legality (Heirloom v1/v2 price caps, legal lists, price trends).",
            "No public live site (http://heirloom.heliohost.org/ does not resolve and the author's GitHub is 404; a local copy of the v2 Flask app was run black-box). Compare with the checklist, crates/port-p12-heirloom/NOTICE.md, and reference screenshots starting P12- in docs/visual-pass/parity-close-2026-12-23/."),
    "P13": ("Best-MTG-Deck", "Deck finder: search decks by format/card/budget, see card prices and format decklists.",
            "Live: https://bestdeckforyou.pythonanywhere.com/ (source: https://github.com/ElLorans/Best-MTG-Deck). It can be slow; reload once. The local port uses fixture cards."),
    "P14": ("Deck Migration Tool", "Converts preconstructed decks to .dck (Forge/Cockatrice) and JSON exports.",
            "No public live site (the author's GitHub is 404). The original is a CLI-only tool; a packaged CLI run on clean-room fixtures produced byte-identical .dck outputs. Compare with the checklist, crates/port-p14-deck-migration-tool/NOTICE.md and reference screenshots starting P14-."),
    "P15": ("GoldfishScrape", "Metagame and price pages from MTGGoldfish.",
            "Live: https://www.mtggoldfish.com/ (metagame and prices pages). Cloudflare may ask you to verify you are human; if blocked, use the checklist and screenshots. The local port is offline with fixture data."),
    "P16": ("validator-badaro", "Deck validator and card list checker (light, simple page).",
            "Live: https://badaro.github.io/validator/ — compare the light theme, title/instructions and validation result messages."),
    "P17": ("mtg-mcp-server", "MCP server for AI assistants: tools, prompts and resources for Magic data.",
            "Hosted original endpoint: https://mtg-mcp-server.fastmcp.app/mcp; docs: https://github.com/j4th/mtg-mcp-server. The original has no web UI; compare the tool/prompt/resource lists and JSON-RPC responses, or use the port's demo page and checklist."),
    "P18": ("deckscraper", "Command-line tool that scrapes deck lists and writes JSON/CSV files.",
            "Original is a Java CLI: https://github.com/ynvaser/deckscraper (release zip) — no original web UI. Compare CLI options, folder layout and outputs; if you don't want to run Java, use the checklist and screenshots."),
    "P19": ("MTG Desktop Companion", "Collection and deck manager with a bundled web UI.",
            "Original is the MtgDesktopCompanion desktop app (https://github.com/nicho92/MtgDesktopCompanion); its own Web UI Server ran on port 18080. Compare the dark-sidebar dashboard pages and collection/deck workflows; otherwise use the checklist/screenshots."),
    "P20": ("mtgap (MTG Arena Tool)", "MTG Arena collection, deck, match history and draft tracker.",
            "Original web app: https://app.mtgatool.com/ (login / continue offline) and the packaged desktop app mtgatool-desktop 7.2.4. Compare the dark shell and Home/Decks/History/Collection/Settings tabs; local port uses fixture data."),
    "P21": ("mtgtools", "Magic analysis library/tools for prices, decks and images.",
            "Original is a Python package (PyPI mtgtools 0.9.72); it has no web UI and no command-line entry point. Compare documented behaviours against the checklist; the port adds a web page for the same functions."),
    "P22": ("mtg-ssm", "Collection spreadsheet manager: creates/updates Excel collection sheets.",
            "Original is a Python CLI (mtg-ssm 2.8.2, https://github.com/gwax/mtg_ssm) — no web UI. Compare CLI output tables and generated XLSX files; otherwise use the checklist and screenshots."),
    "P23": ("macaco", "Desktop Magic collection/deck browser with an update checker.",
            "Original is the Macaco v1.0.7 Linux AppImage desktop app (https://github.com/shagu/macaco) — no live website. Compare desktop shell/layout if you run it; otherwise use the checklist and screenshots."),
    "P24": ("mtgas / mtgnode / senseis-top suite", "Unified analysis suite: life totals, deck analytics and a web lobby (three original projects).",
            "Originals: live https://senseis.top (life totals), mtgas at http://mogg.fr (seen through Wayback: https://web.archive.org/web/20260814183418/http://mogg.fr/), and https://github.com/Yomguithereal/mtgnode (not hosted). Compare each section with the matching original surface; the port merges them into one purple-shell app."),
    "P25": ("mtg-ryansaxe", "Draft and deck-building experiments/tools (documented CLI/library).",
            "Original is a GitHub repo (https://github.com/RyanSaxe/mtg) with no releases, no trained weights and no runnable web UI. Compare against the checklist and documented behaviour; the port's pages are a clean-room console."),
    "P26": ("landlord / mtgoncurve", "Mana-base and land calculator for a decklist.",
            "Live https://mtgoncurve.com/ is now a parked domain. Use Wayback https://web.archive.org/web/20241106054515/http://mtgoncurve.com/ — its simulation worker does not run there, so compare the calculator shell/about and the port's own results with the checklist."),
    "P27": ("Manabase", "Interactive CLI that recommends land counts and mana bases.",
            "Original is a Python CLI: https://github.com/Chris-Cunningham/Manabase (no web UI). Compare CLI prompts/reports; the port also offers a web page with the same output."),
    "P28": ("MTG Recommender", "Card/deck recommender experiments (clustering, similarity).",
            "Original is a notebook + deck files: https://github.com/StrikingLoo/MtGRecommender and the author write-up https://strikingloo.github.io/k-means-clustering-magic-the-gathering — no runnable app/CLI. Compare the port's tables/About page against the write-up and checklist."),
    "P29": ("magic-search-engine", "MTG card search site with query syntax and deck export.",
            "Live: https://mtg.wtf/ (source: https://github.com/taw/magic-search-engine). Compare the white minimal search page, result tables, card pages and export options. Local card set is a fixture."),
    "P30": ("MTG Hunter", "Card search with filters and facets.",
            "Live https://mtg-hunter.com/ is a 'down for refurbishment' placeholder. Use Wayback https://web.archive.org/web/20171019042635/http://mtg-hunter.com/ (archived backend is dead, so results can't load there). Compare the shell/facets and use the checklist for behaviour."),
    "P31": ("MagicTCGPriceAPI", "Simple JSON price API for Magic cards.",
            "Original http://magictcgprices.appspot.com/ returns HTTP 503. Use Wayback archived responses and the README https://github.com/bedoherty/MagicTCGPriceAPI; compare JSON shapes and cache headers, not live prices."),
    "P32": ("mtg-mazz3rr", "Decklist parser/importer/exporter (Forge/XMage formats).",
            "Original is https://github.com/mazz3rr/mtg with release .dck dumps and no hosted UI. Compare import/export file formats and documented behaviour; use the checklist and screenshots for look/feel."),
    "P33": ("whatsinstandard", "Standard format rotation tracker (which sets are legal when).",
            "Live: https://whatsinstandard.com/ (source: https://github.com/glacials/whatsinstandard). Compare the timeline/sets list and legal-set answers."),
    "P34": ("magic-preconstructed-decks", "Browser for preconstructed decklists by set.",
            "Original is the dataset repo https://github.com/taw/magic-preconstructed-decks with a public viewer at https://mtg.wtf/deck (e.g. https://mtg.wtf/deck/blb/hare-raising). Compare browse-by-set, deck detail and export."),
    "P35": ("MTG Printable Labels", "Printable label sheets for set symbols (PDF).",
            "Original is a static GitHub repo with image-only PDFs (https://github.com/mariofmachado/MTG-Printable-Labels) — no runnable app. Compare sheet layout (4x15 grid, 60/page) against the reference PDFs or the port's golden fixture; don't expect copied art."),
    "P36": ("CardConjurer", "Custom Magic card image creator with frames, text and art.",
            "Live: https://cardconjurer.com/ (source: https://github.com/shopglobal/cardconjurer). Compare landing/creator/templates layout and live preview behaviour; the local port uses clean-room frames/assets."),
    "P37": ("mana suite", "Mana symbol icons, fonts and CSS helpers.",
            "Live: https://mana.andrewgioia.com/ (redirects from https://andrewgioia.github.io/mana/); source https://github.com/andrewgioia/mana. Compare the icons/attributes/cheatsheet pages and copyable class names."),
    "P38": ("WordPress MTG tooltips", "Hover tooltips for Magic card names on WordPress/Deckbox-style pages.",
            "Live demonstration site: https://deckbox.org/ (compare tooltip behaviour); source https://github.com/deckbox/wordpress_mtg_tooltips. Hover card names and compare the popup/layout."),
    "P39": ("Decker", "Decklist to tabletop/TTS exporter (image sheet + JSON).",
            "Original is Decker 0.9.6 (https://github.com/Splizard/decker; packaging at files.splizard.com, page http://splizard.com/magic/decker/) — a Go CLI/desktop tool, not a website. Compare export formats/CLI behaviour; use the checklist and screenshots."),
    "P40": ("MTG card detector", "Detects Magic cards in a photo (OpenCV CLI).",
            "Original is a Python/OpenCV CLI: https://github.com/hj3yoo/mtg_card_detector (no web UI). Compare the detection workflow/CLI output and documented behaviour; the port adds a web UI."),
    "P41": ("MTG Card Reader", "Reads card names from images (CLI + web).",
            "Original site https://mtg-cr.tk is dead; use Wayback https://web.archive.org/web/20220225070056/https://www.mtg-cr.tk/ (static assets missing there). Compare the light layout and reader workflow with the checklist/screenshots."),
    "P42": ("MTG Card Analyzer", "Analyzes card scans and reports names, sets and card details.",
            "Original is a Node CLI (npm 0.2.1) with docs at https://dills122.github.io/MTG-Card-Analyzer — no original web UI. Compare CLI log/scan outputs and docs; the port adds a web UI."),
    "P43": ("MTG Scanner", "Camera/conveyor card sorter (hardware project) with OCR/queue features.",
            "Original is hardware-bound (Raspberry Pi + Arduino + camera): https://github.com/Sigmur/MTG_Scanner — no releases or UI. You cannot run the original without the rig; compare the port against the checklist and README description."),
    "P44": ("Mage/XMage", "Reference-oracle harness for XMage rules/cards (desktop Java game originally).",
            "Original is the XMage desktop client (https://github.com/magefree/mage; release zip mage-full 1.4.63) — a fixed-size Java desktop app. The port is a web/reference harness, so compare rules/data concepts and the checklists, not window layout."),
    "P45": ("Ironsmith", "Browser Magic tabletop/engine: hands, phases, stack, life totals.",
            "Live: https://chiplis.com/ironsmith/ (source: https://github.com/Chiplis/ironsmith). Compare the dark gold table, seats/hands, phase chips, menu dialog and END TURN workflow."),
    "P46": ("MTG-To-XMage", "Converts decklists to XMage .dck files.",
            "Original is a Python CLI: https://github.com/thebear132/MTG-To-XMage (no releases or web UI). Compare CLI flags/help and output .dck; the port adds a web UI."),
}

# Default serve ports (most are 18100 + port number; these three differ).
PORT_OVERRIDES = {"P08": 18008, "P22": 18022, "P30": 18330}

AGENT_BY_PORT = {
    "P01": "P01", "P05": "agent-1", "P02": "agent-2", "P15": "agent-3", "P36": "agent-4",
    "P07": "agent-5", "P44": "agent-6", "P06": "agent-7", "P37": "agent-8", "P08": "agent-9",
    "P03": "agent-10", "P19": "agent-11", "P04": "agent-12", "P26": "agent-13", "P29": "agent-14",
    "P33": "agent-15", "P09": "agent-16", "P10": "agent-17", "P16": "agent-18", "P38": "agent-19",
    "P20": "agent-20", "P25": "agent-21", "P40": "agent-22", "P31": "agent-23", "P21": "agent-24",
    "P35": "agent-25", "P41": "agent-26", "P30": "agent-27", "P17": "agent-28", "P22": "agent-29",
    "P23": "agent-30", "P27": "agent-31", "P39": "agent-32", "P24": "agent-33", "P43": "agent-34",
    "P13": "agent-35", "P45": "agent-36", "P32": "agent-37", "P18": "agent-38", "P28": "agent-39",
    "P34": "agent-40", "P42": "agent-41", "P46": "agent-42", "P11": "agent-43", "P12": "agent-44",
    "P14": "agent-45",
}


def where_tag(surface, behavior, test):
    s = f"{surface} {behavior} {test}".lower()
    surf = surface.strip().lower()
    if re.match(r"^(get|post|put|delete|patch)\b", surf) or "/api" in surf or "/mcp" in surf \
            or "json-rpc" in s or "http route" in s or "endpoint" in surf or "status code" in s \
            or "response" in surf or "header" in surf:
        return "API"
    if "cli" in s or "--" in surface or "stdin" in s or "stdout" in s or "exit code" in s \
            or "flag" in surf or "command" in surf:
        return "CLI"
    if "sqlite" in s or "migration" in s or "schema" in s or "provenance.jsonl" in s \
            or "data-dir" in s or "persistence" in s:
        return "Data"
    if re.search(r"ui|page|screen|layout|button|keyboard|modal|nav|mobile|focus|contrast|heading|link|form|control|dark|theme|responsive|overflow|screenshot|render|home|search|detail|editor", s):
        return "Web UI"
    return "App"


def short(text, limit=260):
    text = " ".join(text.split())
    return text if len(text) <= limit else text[: limit - 1].rstrip() + "…"


def screenshots_for(pid, num):
    d = os.path.join(REPO, "docs/visual-pass/parity-close-2026-12-23")
    prefix = f"P{num}"
    files = []
    if os.path.isdir(d):
        for f in sorted(os.listdir(d)):
            if f.startswith(prefix + "-") and f.endswith(".png"):
                files.append(f)
    return files


def main():
    csv_files = sorted(glob.glob(os.path.join(REPO, "parity", "P*.csv")))
    ports = []
    totals = {"pass": 0, "blocked": 0, "out-of-scope": 0}
    for f in csv_files:
        base = os.path.basename(f)
        mm = re.match(r"(P\d{2})-", base)
        if not mm:
            continue
        pid = mm.group(1)
        num = int(pid[1:])
        with open(f, newline="") as fh:
            rows = list(csv.DictReader(fh))
        counts = {"pass": 0, "blocked": 0, "out-of-scope": 0}
        for r in rows:
            counts[r["status"]] = counts.get(r["status"], 0) + 1
        for k in totals:
            totals[k] += counts.get(k, 0)
        crate = f"port-{pid.lower()}-" + base[len(pid) + 1:-4]
        # Crate slugs sometimes differ from the CSV slug; find the real directory.
        for d in glob.glob(os.path.join(REPO, "crates", f"port-{pid.lower()}-*")):
            crate = os.path.basename(d)
            break
        port = PORT_OVERRIDES.get(pid, 18100 + num)
        ports.append(dict(pid=pid, num=num, rows=rows, counts=counts,
                          crate=crate, port=port, csv=base))
    ports.sort(key=lambda x: x["num"])

    out = []
    a = out.append
    a("# How to test every MTG port (plain-English manual)")
    a("")
    a("This file is for **you** — the human tester. It lists, for every one of the 46 ports, "
      "what the port is, how to open it, what to compare it with, and every behaviour you should "
      "try. You do **not** need to know Rust, HTTP or how the automated tests work.")
    a("")
    a(f"**Snapshot:** {sum(totals.values())} parity rows — {totals['pass']} to test by hand "
      f"(pass), {totals['blocked']} genuinely blocked, {totals['out-of-scope']} out of scope.")
    a("")
    a("> **Important about the download:** the public `v0.1.0` release is older than the "
      "look-and-feel/functional fixes from 2026-12-23. To test what is in the repository now, "
      "use the freshly built binaries on this machine (`target/release/`) or rebuild from "
      "source. See ‘1. Get the programs’ below.")
    a("")
    a("---")
    a("")
    a("## 0. The 10-minute version")
    a("")
    a("1. Install the 46 binaries (section 1).")
    a("2. Pick a port from the table in section 4 and run the one command in its chapter.")
    a("3. Open the address it prints (usually `http://127.0.0.1:181XX/`) in Firefox or Chrome.")
    a("4. Open the original beside it (each chapter tells you the URL, or says there is no "
      "public original and what to use instead).")
    a("5. Do the same 2–3 main tasks in both. Then check each box in the chapter checklist.")
    a("6. Write PASS or FAIL in the sign-off line, or fill the worksheet at the end of this file.")
    a("7. If something fails: take a screenshot, write the row ID (for example `P12a-03`) "
      "and what you saw. That is all that is needed to file a report.")
    a("")
    a("---")
    a("")
    a("## 1. Get the programs")
    a("")
    a("### On this machine (easiest — current code)")
    a("")
    a("The current binaries are already built in the repository. Open a terminal and run:")
    a("")
    a("```sh")
    a("cd /home/alvaro/code-local/rust/mtg-ports")
    a("mkdir -p ~/.local/bin")
    a("for b in target/release/port-p*; do")
    a('  [ -f "$b" ] && [ -x "$b" ] && install -m 755 "$b" ~/.local/bin/')
    a("done")
    a("port-p01-scryfall --version")
    a("```")
    a("")
    a("If `port-p01-scryfall --version` prints a version, you are ready. If the command is not "
      "found, close and reopen the terminal (or run `export PATH=\"$HOME/.local/bin:$PATH\"`).")
    a("")
    a("### Rebuild from source (if `target/release` is missing)")
    a("")
    a("```sh")
    a("cd /home/alvaro/code-local/rust/mtg-ports")
    a("CARGO_TARGET_DIR=\"$PWD/target\" cargo build --release --workspace --bins --locked")
    a("```")
    a("This takes several minutes; then repeat the install loop above.")
    a("")
    a("### The public release (for other computers, but currently older)")
    a("")
    a("Download from https://github.com/8ullyMaguire/mtg-ports/releases/tag/v0.1.0: "
      "`mtg-ports-linux-x86_64-binaries.tar.gz`, `ARCHIVE-SHA256SUMS`, `SHA256SUMS` and "
      "`install-port.sh` into one folder, then in a terminal in that folder:")
    a("")
    a("```sh")
    a("sha256sum -c ARCHIVE-SHA256SUMS")
    a("mkdir -p bin")
    a("tar xzf mtg-ports-linux-x86_64-binaries.tar.gz -C bin")
    a("for b in bin/port-p*; do")
    a('  bash install-port.sh "$(basename "$b")" --source bin --checksums SHA256SUMS --prefix "$HOME/.local/bin"')
    a("done")
    a("```")
    a("")
    a("Remember: this published archive predates today's parity work, so some look/feel fixes "
      "will be missing there. Prefer the local build for testing the current claims.")
    a("")
    a("### Starting and stopping any port")
    a("")
    a("Every port has the same shape. Example for P01:")
    a("")
    a("```sh")
    a("mkdir -p ~/mtg-test/p01")
    a("port-p01-scryfall --headless --data-dir ~/mtg-test/p01 serve --addr 127.0.0.1:18101")
    a("```")
    a("")
    a("- Leave that terminal open while you test. Open `http://127.0.0.1:18101/` in your browser.")
    a("- Stop it with `Ctrl+C` in the terminal. Starting it again keeps your data in `~/mtg-test/p01`.")
    a("- To start fresh, stop it, delete `~/mtg-test/p01`, and start it again.")
    a("- If the address is already in use, change the last number of `--addr` (for example `:19101`).")
    a("- Each port chapter below gives the exact command with the right binary and default port.")
    a("- Nothing here contacts the internet or needs an account. Data comes from fixtures inside "
      "the binary or files you import yourself.")
    a("")
    a("### If you want to see the automated proof")
    a("")
    a("You do not need to run these, but every port has an automated gate and a mutation battery. "
      "The close-out notes are in `docs/parity-swarm/reports/` and `docs/parity-swarm/LEDGER.md`. "
      "A gate can be run from the repo with `bash scripts/gate-port-p01-scryfall.sh` (it rebuilds "
      "Rust code, so it is slow). Our manual pass is about judging the experience, not re-running CI.")
    a("")
    a("---")
    a("")
    a("## 2. How to check parity (the method)")
    a("")
    a("**Parity means:** the port lets you do the same things, gives you the same kind of result, "
      "and looks/feels close enough that someone who knows the original feels at home. "
      "It does **not** mean pixel-identical, and it does not mean the same live data.")
    a("")
    a("### Before you judge a port, know these differences (they are expected)")
    a("")
    a("- **Small fixture data:** the port ships a small offline sample of cards/decks/sets. "
      "The original has live or huge data. Compare *behaviour* (search works, filters apply, "
      "pages render, errors make sense), not whether every live card or deck is present.")
    a("- **No copied art, fonts or logos:** the port was built clean-room. Colours, layout and "
      "structure should be similar; artwork and exact typefaces will differ.")
    a("- **No live network:** the original may show live prices/news/community data; the port "
      "shows its embedded fixtures or your imported files. The port should never need the "
      "internet at runtime.")
    a("- **Different packaging for desktop/CLI originals:** many originals are desktop apps or "
      "command-line tools. The port is usually a single binary with a web page. Compare the "
      "workflow and the result, not the window frame.")
    a("- **Out-of-scope rows** are things we deliberately did not copy (for example scraping a "
      "live site, using a licensed dataset, hardware). Do not test those; they are listed per port.")
    a("")
    a("### The four checks")
    a("")
    a("1. **Look** — open both side by side at normal desktop size (about 1280×900). "
      "Are the same major regions there (header/nav, main area, side panels, footer)? "
      "Do the main colours and typography style feel similar (not exact)? Are buttons and "
      "labels readable and in sensible places?")
    a("2. **Feel / behave** — do the same action in both: hover a card, open a menu, submit a "
      "form, pick a filter, click a button, use Tab/Enter on the keyboard. Controls should react, "
      "focus should be visible, loading/empty/error states should make sense. Nothing should be "
      "stuck, dead, or unclickable.")
    a("3. **Workflows** — do 2–3 complete jobs from start to finish using the chapter checklist. "
      "Example: search for a card → open its page; or import a file → see the result → export it. "
      "The result should mean the same thing in both.")
    a("4. **Narrow screen (mobile)** — make the browser window about 390 px wide (or use the "
      "browser's mobile device view). The page should stack vertically, nothing should run off "
      "the right edge, and buttons/links should still be clickable. Every port was checked at "
      "390 px; a sideways scrollbar or clipped text is a bug.")
    a("")
    a("### Checklist symbols")
    a("")
    a("- `[ ]` = you have not tested this row yet; tick it when you have.")
    a("- `[Web UI]` = do it in the port's browser page.")
    a("- `[App]` = a behaviour/rule; test it through the page or CLI feature that uses it.")
    a("- `[API]` = route/response check. You can open GET routes in the browser; POST/PUT "
      "routes need a tool like curl or the page's own form. If you are not comfortable with "
      "that, skip — the automated gate covers these.")
    a("- `[CLI]` = terminal command check; run `port-pXX-... --help` to see the commands. "
      "Skip if you only want to test the web page.")
    a("- `[Data]` = storage/persistence/export detail; tested automatically and by reload/restart.")
    a("")
    a("### What counts as PASS / FAIL / BLOCKED")
    a("")
    a("- **PASS** — every pass row you tested behaves as written, the main workflow completes, "
      "and desktop + narrow screen look recognisably like the original.")
    a("- **FAIL** — a row is missing or does the wrong thing; a button does nothing; the page "
      "overflows sideways; text is unreadable; a workflow cannot finish. Write the row ID, "
      "what you did, what you expected, what happened, and a screenshot.")
    a("- **BLOCKED** — you could not test because the original is offline/private, needs "
      "licensed data, needs hardware, or needs a desktop app you cannot run. This is not a "
      "port failure; write why.")
    a("- **OUT OF SCOPE** — the row is marked out-of-scope in the port's list; no action.")
    a("")
    a("### A quick side-by-side routine for every port")
    a("")
    a("1. Start the port; open the URL.")
    a("2. Open the original (or reference screenshot) in a second window.")
    a("3. Take a desktop screenshot of each (`PXX-orig-desktop.png`, `PXX-port-desktop.png`).")
    a("4. Do the first three checklist rows in both.")
    a("5. Resize both to ~390 px wide; check the same pages.")
    a("6. Tick rows, write the verdict, save your screenshots in a folder.")
    a("")
    a("---")
    a("")
    a("## 3. Port index")
    a("")
    a("| Port | What it is | Program | Open in browser | Rows (test / blocked / out) |")
    a("|---|---|---|---|---|")
    for p in ports:
        name = META[p["pid"]][0]
        c = p["counts"]
        a(f"| [{p['pid']}](#{p['pid'].lower()}-{slug(META[p['pid']][0])}) | {name} — "
          f"{short(META[p['pid']][1], 70)} | `{p['crate']}` | http://127.0.0.1:{p['port']}/ | "
          f"{c['pass']} / {c['blocked']} / {c['out-of-scope']} |")
    a("")
    a("*(Click a port in a Markdown viewer; in a plain terminal just search for its heading.*)")
    a("")
    a("---")
    a("")
    a("## 4. Port-by-port checklists")
    a("")
    for p in ports:
        pid = p["pid"]
        name, what, original = META[pid]
        c = p["counts"]
        a(f"### {pid} {name}")
        a("")
        a(f"**What it is:** {what}")
        a("")
        a(f"**Program:** `{p['crate']}`")
        a("")
        a(f"**Compare with:** {original}")
        a("")
        a("**Start it:**")
        a("")
        a("```sh")
        a(f"mkdir -p ~/mtg-test/{pid.lower()}")
        a(f"{p['crate']} --headless --data-dir ~/mtg-test/{pid.lower()} serve --addr 127.0.0.1:{p['port']}")
        a("```")
        a("")
        a(f"Open **http://127.0.0.1:{p['port']}/** . The terminal stays open while you test.")
        a("")
        a(f"**Matrix:** {len(p['rows'])} rows — {c['pass']} to test (pass), "
          f"{c['blocked']} blocked, {c['out-of-scope']} out of scope.")
        # Pick three quick smoke checks (prefer browser/app rows) for a short first pass.
        quick = []
        for r in p["rows"]:
            if r["status"] != "pass":
                continue
            tag = where_tag(r["surface"], r["behavior"], r["test"])
            s = f"{r['surface']} {r['behavior']}".lower()
            score = 3 if tag == "Web UI" else (1 if tag == "App" else 0)
            for kw in ("home", "search", "browse", "deck", "import", "export", "check",
                       "validate", "editor", "create", "scan", "read", "calculat", "draft",
                       "play", "collection", "tooltip", "label", "parse", "render",
                       "timeline", "compare", "list"):
                if kw in s:
                    score += 2
            if "fixture" in s or "gate" in s:
                score -= 3
            for bad in ("wasm", "crate", "rlib", "cdylib", "sqlite", "schema", "provenance",
                        "sha256", "migration", "json-rpc", "rust single binary", "embedded"):
                if bad in s:
                    score -= 2
            quick.append((score, r))
        quick.sort(key=lambda x: (-x[0], p["rows"].index(x[1])))
        if quick:
            a("")
            a("**5-minute smoke test (do these first):**")
            a("")
            for _, r in quick[:3]:
                a(f"- **{r['id']}** — {short(r['behavior'], 180)}")
        shots = screenshots_for(pid, p["num"])
        if shots:
            sample = ", ".join(shots[:4])
            more = f" (and {len(shots) - 4} more)" if len(shots) > 4 else ""
            a(f"**Reference screenshots:** {len(shots)} files starting `{pid}-` in "
              f"`docs/visual-pass/parity-close-2026-12-23/`, e.g. `{sample}`{more}.")
            a("")
        else:
            a("**Reference screenshots:** see `docs/visual-pass/audit-2026-12-23/` and "
              "`docs/visual-pass/audit-2026-12-22/`.")
            a("")
        agent = AGENT_BY_PORT.get(pid, "")
        if agent:
            rp = os.path.join(REPO, "docs/parity-swarm/reports", agent + ".md")
            if os.path.exists(rp):
                a(f"**Detailed work report:** `docs/parity-swarm/reports/{agent}.md`.")
                a("")
        a(f"**Complete checklist — tick every row you test ({c['pass']} pass rows):**")
        a("")
        for r in p["rows"]:
            if r["status"] != "pass":
                continue
            tag = where_tag(r["surface"], r["behavior"], r["test"])
            a(f"- [ ] **{r['id']}** `[{tag}]` **{r['surface']}** — {r['behavior']}")
        blocked = [r for r in p["rows"] if r["status"] == "blocked"]
        oos = [r for r in p["rows"] if r["status"] == "out-of-scope"]
        if blocked:
            a("")
            a(f"**Blocked — do not fail the port for these ({len(blocked)}):**")
            a("")
            for r in blocked:
                why = short(r["evidence"], 320)
                a(f"- **{r['id']}** **{r['surface']}** — {short(r['behavior'], 320)}")
                if why:
                    a(f"  - *Why blocked:* {why}")
        if oos:
            a("")
            a(f"**Out of scope — no action ({len(oos)}):**")
            a("")
            for r in oos:
                why = short(r["evidence"], 260)
                a(f"- **{r['id']}** **{r['surface']}** — {short(r['behavior'], 220)}"
                  + (f" _({why})_" if why else ""))
        a("")
        a("**My sign-off:**")
        a("")
        a("- Original checked: [ ] yes  [ ] no (no runnable original)")
        a("- Visual match (desktop + narrow): [ ] pass  [ ] fail  [ ] n/a")
        a("- Functional match: [ ] pass  [ ] fail")
        a("- **Verdict:** [ ] PASS  [ ] FAIL  [ ] BLOCKED")
        a("- Notes / failed row IDs / screenshot folder:")
        a("")
        a("---")
        a("")
    # Global appendices
    a("## 5. Master worksheet (one line per port)")
    a("")
    a("Fill this in as you go, or copy it into a spreadsheet. Put screenshot filenames in the "
      "last column.")
    a("")
    a("| Port | Date | Tester | Original checked | Rows passed / tested | Visual | Functional | Verdict | Notes / screenshots |")
    a("|---|---|---|---|---|---|---|---|---|")
    for p in ports:
        a(f"| {p['pid']} {META[p['pid']][0]} |  |  |  |  / {p['counts']['pass']} |  |  |  |  |")
    a("")
    a("### Failed-row report template")
    a("")
    a("Copy this for every problem you find:")
    a("")
    a("```text")
    a("Port: P__ — name")
    a("Row ID: P__-__ (or 'not in checklist')")
    a("What I did (steps):")
    a("1.")
    a("2.")
    a("What I expected (quote the row if possible):")
    a("What happened instead:")
    a("Browser + window size (desktop 1280×900 / mobile 390×844):")
    a("Original also fails? (yes / no / original not checked)")
    a("Screenshot file(s):")
    a("```")
    a("")
    a("## 6. Things already checked automatically (so you know what not to worry about)")
    a("")
    a("- Every port has a gate script (`scripts/gate-port-*.sh`) that builds the release binary, "
      "runs unit tests, walks CLI/HTTP/UI routes, checks `/healthz`, and runs a mutation battery.")
    a("- Accessibility and visual checks at 1280×900 and 390×844 are in `scripts/visual-audit/` "
      "with results in `docs/visual-pass/`.")
    a("- Parity rows come from `parity/PXX-*.csv`; the count check is `bash scripts/check-parity.sh` "
      f"(currently {sum(totals.values())} rows: {totals['pass']} pass, "
      f"{totals['blocked']} blocked, {totals['out-of-scope']} out-of-scope).")
    a("- Reports from the 2026-12-23 parity-close pass are in `docs/parity-swarm/reports/`; "
      "the state table is `docs/parity-swarm/LEDGER.md`.")
    a("")
    a("## 7. Common problems")
    a("")
    a("- **`command not found`** — run `export PATH=\"$HOME/.local/bin:$PATH\"`, or use the full "
      "path `/home/alvaro/code-local/rust/mtg-ports/target/release/port-pXX-...`.")
    a("- **`Address already in use`** — another port is using that address. Change the "
      "`--addr` number (for example `127.0.0.1:19101`) and open that address instead.")
    a("- **Page is blank / old** — hard-refresh (`Ctrl+Shift+R`). Make sure you are using the "
      "newly built binary, not an older release copy in `PATH`.")
    a("- **I want a clean slate** — stop the port (`Ctrl+C`), delete `~/mtg-test/pXX`, start again.")
    a("- **The original site is down/blocked** — that is normal for several old projects. Use "
      "the Wayback/GitHub link in the port chapter or the committed screenshots; mark the "
      "original check as 'not available' and judge the port against the checklist.")
    a("- **The original has a different language/term** — the port may use English labels for "
      "an original that used another language. Judge the function and layout, not the exact string.")
    a("")
    a("---")
    a("")
    a("Generated by `scripts/generate-testing-guide.py` from `parity/P*.csv`.")
    a("")
    text = "\n".join(out)
    with open(OUT, "w") as fh:
        fh.write(text)
    print(f"wrote {OUT}: {len(text)} chars, {len(text.splitlines())} lines, {len(ports)} ports, "
          f"{sum(totals.values())} rows")


def slug(s):
    s = s.lower()
    s = re.sub(r"[^a-z0-9]+", "-", s).strip("-")
    return s


if __name__ == "__main__":
    main()
