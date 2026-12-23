# Agent 7 — P06 Cockatrice parity close

- **Port/crate/branch:** P06 / `port-p06-cockatrice` / `parity/p06-cockatrice`
- **Commit:** `fc60e2df06d04fa57dba6e4fb92d51bd5806bd83` (not merged or pushed)
- **Original method:** packaged Flatpak desktop app `io.github.Cockatrice.cockatrice` 2026-10-25-Release-3.1.2 (commit `f9031a2a`) run as a black box under Xvfb `:97`, driven/captured with `xdotool` + `import`; screenshots read with `vision_analyze`. X11 `computer_use` unavailable, so the local port was driven with `browser_exec` headless Chromium session `swarm-p06`. No upstream source was read/grepped/copied.
- **Local launch:** `./target/release/port-p06-cockatrice --data-dir /tmp/p06-data --headless serve --addr 127.0.0.1:18106`; `/healthz` returned `status: ok`, `cards: 11`, `ui_assets: 1`.

## What the original showed (black box)

- Light desktop menu bar: **Cockatrice | Card Database | Tabs | Help**; light tab strip: **Home | Visual Deck Storage | Deck Storage | Game Replays**; gear settings icon at top-right.
- Dark textured Home with a green rounded emblem and a vertical stack of 8 wide green gradient buttons (Connect, Create New Deck, Browse Decks, Browse Card Database, Browse EDHRec, Browse Archidekt, View Replays, Quit).
- Cockatrice menu: Connect... Ctrl+L, Disconnect (disabled), Register to server..., Restore password..., Start local game Ctrl+Shift+L, Watch replay..., Full screen Ctrl+F, Settings Ctrl+Shift+P, Exit.
- Card Database menu: Manage sets..., Edit custom tokens..., Open custom image folder, Open custom sets folder, Add custom sets/cards, Reload card database.
- Connect to Server dialog (Server Hosts, Rooster Ranges, server.cockatrice.us:443; Server Contact; Login fields; Connect/Cancel), Settings dialog with categories and General startup/language/card-database fields, Tips of the Day modal, Deck Storage and Game Replays panes, Visual Deck editor (placeholder state).
- Mobile 390x844 original: content clipped/truncated tabs (observed as reference; local avoids horizontal overflow instead of reproducing clipping).

## Gaps and fixes

| ID | Severity | Type | Evidence | Fix | Status |
|---|---|---|---|---|---|
| P06-G1 | P2 | visual | Before local Home was a flat dark form document with blue `#3157a6` buttons, no menu/tab chrome/brand; original has light chrome + dark/green branded Home + green action stack. | Added clean-room `crates/port-p06-cockatrice/assets/index.html` with light menu bar and tab strip, dark textured Home, CSS green emblem with knight glyph, green gradient action stack, connected chip and settings gear; served via `include_str!` at `/`. | fixed |
| P06-G2 | P2 | functional/UX | Before local exposed only 8 forms/18 inputs with raw JSON `<pre>`; no navigation and no controls for seats/life/counters, permanents/tokens, sideboard, admin, buddies, card search. | Added tabbed workspace and wired existing endpoints: register/login/logout; rooms create/list/join/leave/spectator allow; seats life/color/assign; permanent/token create/update/counter/attach/detach; dice/coin/chat; sideboard add/remove; replay share/view/room log + JSONL download; MOTD/roles/bans/audit/buddies/ignores/notifications/card search/import. | fixed |
| P06-G3 | P3 | visual/UX | Before had no session UI, connect/settings/about modals, health display or persisted prefs; original has Connect/Settings/Tips dialogs and visible connection state. | Added Connect modal (register, first-admin hint, login, disconnect, role), Settings modal (localStorage defaults/startup tab/tip), About modal with `/healthz`, Home status cards and live session chip. | fixed |
| P06-G4 | P2 | a11y/visual | Baseline focus outline was browser `auto/1px`; no tab roles/mobile seat grid rules; draft inline input lacked a visible label. | Added `:focus` 2px solid ring, explicit labels/aria-labels, single h1 with h2/h3 hierarchy, tablist/tab/tabpanel arrow-key nav, `.table-wrap` scrolling, 2/1-column mobile seat grid, 390px no-overflow CSS; added Rust contract test `p06_embedded_ui_shell_contract` (no remote assets/https URLs). | fixed |
| P06-G5 | P3 | functional | Original desktop has Visual Deck Storage/Deck Storage/Visual Deck editor, Browse Decks/Card Database/EDHRec/Archidekt; these are tracked out-of-scope parity rows; original flatpak's card DB did not load so editor visuals were only placeholder. | Not attempted; local keeps single-binary embedded SQLite, 11 synthetic fixture cards, and maps available P06 server workflows clean-room. | left-out-of-scope |

## Re-drive evidence

- Local browser workflow executed end-to-end through the embedded UI:
  - registered `alice` and `bob` via Connect modal; logged in as `alice` → `Connected: alice`, `Signed in as alice (user). Default room room-1.`
  - created `room-1` "Friday Night Table" (public, spectators all, MOTD set); room list showed `1/8 lobby`.
  - joined `bob` as player seat 1 → seat 1 life 20; adjusted life to **18**, added **poison 1**.
  - created permanent `perm-1` "Grizzly Bears" 2/2 and token `perm-2` "Golem Token" 3/3; updated `perm-1` to 4/4 with annotation; attached `perm-2` → `perm-1`; added +1/+1 counter to `perm-1`; tapped `perm-1`; flipped 3 coins; rolled 2d6 `[3,3]`; sent chat "Ready when you are".
  - sideboard: The Darkhold ×2 for bob → table row shown; replay share token `replay-e84d76f74808ca392213cd70`, 14 events, open replay rendered event rows; room log loaded and JSONL download button enabled.
  - registered first admin `root` via Connect modal; set MOTD; added IP ban 10.0.0.9 (active in bans table); added buddy bob for alice; audit table loaded; card search "Darkhold" returned The Darkhold.
- Mobile: Home and Table at 390x844 returned `scrollWidth 390 == clientWidth 390`; desktop 1280x900 `sw=1265/cw=1265` (audit `bad: []` for both).
- Visual review via `vision_analyze`: after Home reads as polished light-chrome + dark/green Cockatrice-style surface; after Table seat cards, life/poison chips, permanents table and forms legible; mobile Home no horizontal overflow/clipping.

## Screenshots

All in `docs/visual-pass/parity-close-2026-12-23/` and copied to workspace `shots/P06-*.png` (27 files):

**Before orig:** `P06-before-orig-home-{desktop,mobile}.png`, `P06-before-orig-connect-desktop.png`, `P06-before-orig-settings-desktop.png`, `P06-before-orig-visualdeck-desktop.png`, `P06-before-orig-deckstorage-desktop.png`, `P06-before-orig-replays-desktop.png`, `P06-before-orig-deckeditor-desktop.png`, `P06-before-orig-menu-{cockatrice,carddb,tabs,help}-desktop.png`.

**Before local:** `P06-before-local-home-{desktop,mobile}.png`.

**After orig:** `P06-after-orig-home-{desktop,mobile}.png`.

**After local:** `P06-after-local-home-{desktop,mobile}.png`, `P06-after-local-lobby-desktop.png`, `P06-after-local-table-{desktop,lower-desktop,mobile}.png`, `P06-after-local-sideboard-desktop.png`, `P06-after-local-replays-desktop.png`, `P06-after-local-admin-desktop.png`, `P06-after-local-connect-desktop.png`, `P06-after-local-settings-desktop.png`.

## Gate output (exact)

```
$ bash scripts/gate-port-p06-cockatrice.sh
parity rows: 39; pass=27 blocked=0 out=12

running 19 tests
...................
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.15s

   Compiling port-core v0.1.0 (...)
   Compiling port-ui v0.1.0 (...)
   Compiling port-p06-cockatrice v0.1.0 (...)
    Finished `release` profile [optimized] target(s) in 7.89s
smoke walk: p06-cockatrice CLI + HTTP + WebSocket + /healthz + UI + restart restore PASS
mutation killed: dice range off-by-one
mutation killed: life delta sign flip
mutation killed: ignore filter inversion
mutation killed: ban expiry comparison flip
mutation killed: allow self-attach
mutation kills: 5/5
P06 gate: PASS
```

Mutation battery rerun separately:

```
$ bash scripts/mutate-p06-cockatrice.sh
mutation killed: dice range off-by-one
mutation killed: life delta sign flip
mutation killed: ignore filter inversion
mutation killed: ban expiry comparison flip
mutation killed: allow self-attach
mutation kills: 5/5
```

A11y/visual/parity checks:

```
$ node scripts/visual-audit/a11y.js   (SERVERS=/tmp/p06-servers.json, OUT_DIR=.../gate-a11y)
PASS port-p06-cockatrice issues=0
AUDITED 1 passed=1 failed=0

$ node scripts/visual-audit/audit.js  (SERVERS=/tmp/p06-servers.json, OUT_DIR=.../gate-audit)
PASS port-p06-cockatrice
AUDITED 1 passed=1 failed=0

$ bash scripts/check-parity.sh
parity ok: 46 files, 812 rows, pass=674 blocked=2 out-of-scope=136
```

## Blocked / limitations

- **Original card database under Flatpak:** running `DISPLAY=:97 XDG_RUNTIME_DIR=/tmp/p06-runtime97 flatpak run io.github.Cockatrice.cockatrice` logged `Card Database Loading Failed` and `cards.xml ... Status = 4 Cards = 0 Sets = 0`; Visual Deck Storage showed `Loading database ...` and Visual Deck editor showed only placeholder art/empty tables. No card data was downloaded or copied.
- **X11 desktop `computer_use`:** unavailable; original used Xvfb + xdotool + `import`; local used `browser_exec` Chromium `swarm-p06`.
- `flatpak install --user` failed (`No remote refs found for 'flathub'`); system install succeeded and was used.

No parity CSV rows were added or changed; all 39 existing P06 rows remain as recorded. No merge or push performed.
