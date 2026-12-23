//! Clean-room embedded draft client UI for P04 Draftmancer.
//!
//! Authored from black-box observation of the public Draftmancer draft workflow
//! (lobby controls, player bar, booster pick grid, deck/sideboard panels, session
//! settings and game-log dialogs). No upstream markup, CSS, fonts, art or card
//! fixtures were copied; all data comes from this port's local HTTP API.

pub const UI_HTML: &str = r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Draftmancer port (P04)</title>
<style>
:root {
  color-scheme: dark;
  --bg: #202020;
  --bar: #333333;
  --panel: #282828;
  --panel-2: #242424;
  --input: #555555;
  --ink: #dddddd;
  --muted: #b5b5b5;
  --line: #888888;
  --line-soft: #4a4a4a;
  --accent: #6aa9ff;
  --blue: #003e91;
  --blue-hi: #0052bf;
  --red: #8a2626;
  --red-hi: #a83232;
  --ok: #6fcf97;
  --radius: 4px;
  --card-radius: 10px;
  font-family: "Helvetica Neue", Helvetica, Arial, sans-serif;
}
* { box-sizing: border-box; }
html, body { margin: 0; min-height: 100%; }
body { background: var(--bg); color: var(--ink); font-size: 15px; line-height: 1.45; }
button, input, select, textarea { font: inherit; color: var(--ink); }
button { cursor: pointer; }
a { color: var(--accent); }
[hidden] { display: none !important; }
.skip { position: absolute; left: -999px; top: 0; background: var(--blue); color: #fff; padding: .5rem .75rem; z-index: 50; }
.skip:focus { left: .5rem; top: .5rem; }
:focus-visible { outline: 3px solid #ffd166; outline-offset: 2px; }

/* Header: two dark toolbars like the observed original lobby/draft client */
.view-controls { background: var(--bar); border-bottom: 1px solid #3f3f3f; }
.row { display: flex; flex-wrap: wrap; align-items: center; gap: .45rem .6rem; padding: .45rem .8rem; }
.row + .row { border-top: 1px solid #3f3f3f; }
.row label { font-size: .82rem; color: var(--muted); }
.ctl { display: inline-flex; align-items: center; gap: .3rem; flex-wrap: nowrap; max-width: 100%; }
.row input[type=text], .row input[type=number], .row select,
.dialog input[type=text], .dialog input[type=number], .dialog select, .dialog textarea {
  background: var(--input); border: 1px solid var(--line); border-radius: var(--radius); padding: .28rem .4rem;
}
#user-name, #session-id { width: 9.5rem; }
.small-number-input { width: 4rem; }
.spacer { flex: 1 1 auto; }
.brand { font-weight: 800; letter-spacing: .08em; font-size: .92rem; color: #fff; }
.port-tag { background: var(--blue); border-radius: 999px; padding: .05rem .45rem; margin-left: .35rem; font-size: .68rem; letter-spacing: .04em; }
.pill { display: inline-block; background: #2a2a2a; border: 1px solid var(--line-soft); border-radius: 999px; padding: .12rem .55rem; font-size: .74rem; color: var(--muted); }
.btn {
  background: #383838; color: var(--ink); border: 1px solid var(--line); border-radius: var(--radius);
  padding: .42rem .8rem; font-size: .74rem; font-weight: 600; letter-spacing: .03em; text-transform: uppercase;
}
.btn:hover { background: #444; }
.btn.blue { background: var(--blue); border-color: var(--line); }
.btn.blue:hover { background: var(--blue-hi); }
.btn.stop { background: var(--red); }
.btn.stop:hover { background: var(--red-hi); }
.btn.flat { background: transparent; border-color: transparent; }
.btn.flat:hover { background: #444; }
.btn:disabled { opacity: .5; cursor: not-allowed; }

/* Player bar */
.players-bar { display: flex; flex-wrap: wrap; align-items: center; gap: .5rem .8rem; padding: .35rem .8rem; background: var(--bar); border-bottom: 1px solid #3f3f3f; }
.players-bar .players-title { margin: 0; font-size: .82rem; font-weight: 600; color: var(--muted); letter-spacing: .04em; text-transform: uppercase; }
.player-list { display: flex; flex-wrap: wrap; gap: .3rem .45rem; list-style: none; margin: 0; padding: 0; }
.player-list li {
  display: inline-flex; align-items: center; gap: .35rem; background: #2b2b2b; border: 1px solid var(--line-soft);
  border-radius: 999px; padding: .15rem .55rem; font-size: .82rem; max-width: 100%;
}
.player-list li.self { border-color: var(--accent); }
.player-list li .badge { font-size: .66rem; text-transform: uppercase; letter-spacing: .04em; border-radius: 3px; padding: 0 .3rem; background: #444; color: #ddd; }
.player-list li .badge.bot { background: #35324f; color: #ded8ff; }
.player-list li .badge.host { background: #4a3b12; color: #ffe08a; }
.muted { color: var(--muted); }
.small { font-size: .78rem; }

main { max-width: 1220px; margin: 0 auto; padding: .8rem; display: grid; gap: 1rem; }
@media (max-width: 720px) {
  .row, .players-bar { padding-left: .55rem; padding-right: .55rem; }
  main { padding: .55rem; }
  #user-name, #session-id { width: 7rem; }
  .pill { display: none; }
  .btn, .row input, .row select, .dialog input, .dialog select { min-height: 2.2rem; }
  .card .text { font-size: .78rem; }
  .card .meta { font-size: .72rem; }
}

.hero { background: radial-gradient(700px 240px at 18% 0%, #31405c 0%, var(--panel) 62%); border: 1px solid var(--line-soft); border-radius: 8px; padding: 1.1rem 1.1rem 1rem; }
.hero h1 { margin: 0 0 .35rem; font-size: 1.75rem; line-height: 1.2; }
.hero p { margin: 0; color: var(--muted); max-width: 76ch; }
.panel { background: var(--panel); border: 1px solid var(--line-soft); border-radius: 8px; padding: .85rem .95rem; min-width: 0; }
.panel h2, .panel h3 { margin: 0 0 .5rem; }
.panel h2 { font-size: 1.08rem; }
.panel h3 { font-size: .92rem; color: var(--muted); font-weight: 600; }
.grid-2 { display: grid; grid-template-columns: minmax(0, 1.15fr) minmax(0, 1fr); gap: .9rem; }
@media (max-width: 820px) { .grid-2 { grid-template-columns: minmax(0, 1fr); } }
.stack { display: grid; gap: .6rem; }
.mode-buttons { display: flex; flex-wrap: wrap; gap: .4rem; }
.mode-buttons .btn.active { background: var(--blue); border-color: #8fb9ff; }
.status-line { display: flex; flex-wrap: wrap; align-items: center; gap: .5rem; }
.status-line .dot { width: .55rem; height: .55rem; border-radius: 50%; background: var(--ok); display: inline-block; }
.quick-actions { display: flex; flex-wrap: wrap; gap: .45rem; align-items: flex-end; }
.field { display: grid; gap: .2rem; font-size: .82rem; color: var(--muted); }
.field input, .field select, .field textarea { color: var(--ink); }
.help-list { margin: .25rem 0 0; padding-left: 1.15rem; color: var(--muted); font-size: .86rem; }
code { background: #171717; border: 1px solid var(--line-soft); border-radius: 4px; padding: .05rem .3rem; overflow-wrap: anywhere; }

/* Draft workspace */
.draft-head { display: flex; flex-wrap: wrap; align-items: baseline; gap: .5rem 1rem; }
.draft-head h2 { margin: 0; font-size: 1.45rem; }
.pack-sub { color: var(--muted); font-size: .92rem; }
.timer { display: inline-flex; align-items: center; gap: .3rem; background: #2b2b2b; border: 1px solid var(--line-soft); border-radius: 999px; padding: .1rem .55rem; font-variant-numeric: tabular-nums; }
.timer.low { border-color: #d9a441; color: #ffd98a; }
.controls { display: flex; flex-wrap: wrap; gap: .45rem; align-items: center; margin: .65rem 0; }
.prompt { font-size: 1rem; font-weight: 600; }
.card-grid { display: grid; grid-template-columns: repeat(5, minmax(0, 1fr)); gap: .65rem; margin-top: .55rem; }
@media (max-width: 1000px) { .card-grid { grid-template-columns: repeat(3, minmax(0, 1fr)); } }
@media (max-width: 620px) { .card-grid { grid-template-columns: repeat(2, minmax(0, 1fr)); gap: .5rem; } }

.card {
  position: relative; display: flex; flex-direction: column; gap: .25rem; text-align: left; width: 100%;
  background: var(--panel-2); border: 1px solid #505050; border-left: 5px solid #777; border-radius: var(--card-radius);
  padding: .55rem .6rem .6rem; min-height: 10.5rem; color: var(--ink);
}
.card:hover { border-color: #b9b9b9; }
.card.selected { border-color: #ffd166; box-shadow: 0 0 0 2px rgba(255,209,102,.35); }
.card.picked { border-color: var(--accent); }
.card .name { font-weight: 700; font-size: .93rem; line-height: 1.25; padding-right: 2.4rem; }
.card .mana { position: absolute; top: .45rem; right: .5rem; font-size: .74rem; color: #e8e8e8; font-family: ui-monospace, SFMono-Regular, Menlo, monospace; }
.card .type { font-size: .74rem; color: var(--muted); }
.card .text { font-size: .74rem; color: #cfcfcf; line-height: 1.35; overflow-wrap: anywhere; }
.card .meta { margin-top: auto; display: flex; justify-content: space-between; gap: .3rem; font-size: .68rem; color: var(--muted); }
.card .score { color: #ffe08a; font-weight: 700; }
.card.w { border-left-color: #e8e0b0; } .card.u { border-left-color: #6aa9ff; } .card.b { border-left-color: #9d82c9; }
.card.r { border-left-color: #e06c5b; } .card.g { border-left-color: #6fbf7b; } .card.multi { border-left-color: #e2b64d; }
.card.art { border-left-color: #9a9a9a; }
.card-picked-row { display: flex; flex-wrap: wrap; gap: .4rem; margin-top: .4rem; }
.chip { background: #2b2b2b; border: 1px solid var(--line-soft); border-radius: 999px; padding: .12rem .5rem; font-size: .78rem; }

.deck-and-sideboard-container { display: grid; grid-template-columns: minmax(0, 1.4fr) minmax(0, 1fr); gap: .9rem; }
@media (max-width: 820px) { .deck-and-sideboard-container { grid-template-columns: minmax(0, 1fr); } }
.deck-panel { background: var(--panel); border: 1px solid var(--line-soft); border-radius: 8px; padding: .85rem .95rem; min-width: 0; }
.deck-panel h2 { margin: 0 0 .4rem; font-size: 1.15rem; display: flex; flex-wrap: wrap; gap: .5rem; align-items: baseline; }
.deck-panel .export { display: flex; flex-wrap: wrap; gap: .35rem; margin: .35rem 0 .5rem; }
.empty-warning { color: var(--muted); font-style: italic; margin: .4rem 0; }
.pool-list { list-style: none; margin: .3rem 0 0; padding: 0; display: grid; gap: .25rem; }
.pool-list li { display: flex; flex-wrap: wrap; justify-content: space-between; gap: .4rem; background: #262626; border: 1px solid var(--line-soft); border-radius: 4px; padding: .22rem .45rem; font-size: .84rem; }
.pool-list .mana { font-family: ui-monospace, SFMono-Regular, Menlo, monospace; color: var(--muted); font-size: .76rem; }
.export-box { width: 100%; min-height: 8rem; background: #171717; border: 1px solid var(--line-soft); border-radius: 4px; padding: .5rem; font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: .78rem; white-space: pre-wrap; overflow-wrap: anywhere; }
footer { max-width: 1220px; margin: 0 auto; padding: .4rem .9rem 2rem; color: var(--muted); font-size: .78rem; }

/* Dialogs */
dialog.dialog {
  width: min(920px, 94vw); max-height: 88vh; overflow: auto; background: var(--panel); color: var(--ink);
  border: 1px solid var(--line); border-radius: 8px; padding: 1rem 1.1rem;
}
dialog.dialog::backdrop { background: rgba(0,0,0,.65); }
.dialog-head { display: flex; justify-content: space-between; align-items: center; gap: .6rem; margin-bottom: .6rem; }
.dialog-head h2 { margin: 0; font-size: 1.15rem; }
.dialog-grid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: .75rem 1.1rem; }
@media (max-width: 720px) { .dialog-grid { grid-template-columns: minmax(0, 1fr); } }
fieldset { border: 1px solid var(--line-soft); border-radius: 6px; padding: .55rem .7rem .7rem; margin: 0; min-width: 0; }
legend { padding: 0 .3rem; font-size: .78rem; text-transform: uppercase; letter-spacing: .05em; color: var(--muted); }
.check { display: flex; align-items: center; gap: .4rem; font-size: .85rem; margin: .22rem 0; }
.form-row { display: flex; flex-wrap: wrap; align-items: center; gap: .4rem; font-size: .85rem; margin: .25rem 0; }
.form-row input[type=number] { width: 4.6rem; }
.log-list { list-style: none; margin: .4rem 0 0; padding: 0; display: grid; gap: .35rem; }
.log-list li { display: flex; flex-wrap: wrap; justify-content: space-between; gap: .4rem; align-items: center; background: #262626; border: 1px solid var(--line-soft); border-radius: 4px; padding: .35rem .5rem; }
#toast { position: fixed; right: .8rem; bottom: .8rem; max-width: min(420px, 90vw); background: #3a1f1f; border: 1px solid #a35b5b; border-radius: 6px; padding: .5rem .7rem; font-size: .84rem; z-index: 60; box-shadow: 0 4px 18px rgba(0,0,0,.45); }
#toast.ok { background: #1f3528; border-color: #5c9c74; }
@media (prefers-reduced-motion: reduce) { * { scroll-behavior: auto !important; transition: none !important; animation: none !important; } }
</style>
</head>
<body>
<a class="skip" href="#main">Skip to draft</a>
<div id="app">
  <header class="view-controls" role="banner">
    <div class="row">
      <span class="ctl"><label for="user-name">User Name</label>
      <input id="user-name" type="text" maxlength="50" autocomplete="off" value="Player"></span>
      <span class="ctl"><label for="select-language">Card Language</label>
      <select id="select-language" aria-label="Card Language">
        <option value="en" selected>English</option>
        <option value="de">Deutsch</option>
        <option value="es">Espa&ntilde;ol</option>
        <option value="fr">Fran&ccedil;ais</option>
        <option value="it">Italiano</option>
        <option value="pt">Portugu&ecirc;s</option>
        <option value="ja">&#26085;&#26412;&#35486;</option>
      </select></span>
      <span class="spacer"></span>
      <button id="logs-btn" class="btn flat" type="button">Game Logs</button>
      <span class="pill" title="Single binary, embedded SQLite and fixtures">Rust · SQLite · no Node runtime</span>
    </div>
    <div class="row" id="limited-controls">
      <span class="brand">DRAFTMANCER<span class="port-tag">P04</span></span>
      <span class="ctl"><label for="session-id">Session</label>
      <input id="session-id" type="text" maxlength="50" autocomplete="off" aria-label="Session id"></span>
      <button id="join-btn" class="btn" type="button">Load Session</button>
      <span class="ctl"><label for="set-select">Set</label>
      <select id="set-select">
        <option value="m21">Core Set 2021 (M21)</option>
        <option value="dom">Dominaria (DOM)</option>
      </select></span>
      <span class="ctl"><label for="bots">Draft</label>
      <input id="bots" class="small-number-input" type="number" min="0" max="7" step="1" value="3" aria-label="Number of draft bots"></span>
      <span class="ctl"><label for="timer">Timer</label>
      <input id="timer" class="small-number-input" type="number" min="0" step="5" value="75" aria-label="Pick timer seconds"></span>
      <button id="start-btn" class="btn blue" type="button">Start</button>
      <span class="ctl"><label for="mode-select">Mode</label>
      <select id="mode-select">
        <option value="booster">Draft (Booster)</option>
        <option value="sealed">Sealed</option>
        <option value="winston">Winston</option>
        <option value="winchester">Winchester</option>
        <option value="housman">Housman</option>
        <option value="solomon">Solomon (2p.)</option>
        <option value="grid">Grid (2-4p.)</option>
        <option value="rochester">Rochester</option>
        <option value="rotisserie">Rotisserie</option>
        <option value="minesweeper">Minesweeper</option>
        <option value="silent_auction">Silent Auction</option>
        <option value="team_sealed">Team Sealed</option>
        <option value="team_draft">Team Draft</option>
        <option value="jumpstart">Jumpstart</option>
      </select></span>
      <button id="settings-btn" class="btn setting-button" type="button">Settings</button>
    </div>
  </header>

  <section class="players-bar" aria-label="Players and lobby presence">
    <span id="players-label" class="players-title" aria-live="polite">Players (0/8)</span>
    <ul id="player-list" class="player-list" aria-label="Seats"></ul>
    <span class="spacer"></span>
    <button id="ready-btn" class="btn" type="button" disabled>Ready</button>
    <span id="ws-note" class="muted small">WS /ws?room=...&amp;user=...</span>
  </section>

  <main id="main" tabindex="-1">
    <section id="home-view">
      <div class="hero">
        <h1>Welcome to Draftmancer.com!</h1>
        <p>Draft with other players and export your resulting deck to Magic: The Gathering Arena to play with them, in pod! This clean-room Rust port serves rooms, picks, local bot suggestions and logs from one binary backed by SQLite — no Node runtime.</p>
      </div>
      <div class="grid-2" style="margin-top:.9rem">
        <section class="panel" aria-labelledby="session-h">
          <h2 id="session-h">Local draft server</h2>
          <p>Rooms, draft logs, picks and WebSocket updates are served from this binary. Fill in a <strong>User Name</strong> above, pick a set or game mode, then press <strong>START</strong> to create a room and draft against local bots, or load an existing session id.</p>
          <div class="quick-actions" style="margin-top:.6rem">
            <button id="new-room-btn" class="btn blue" type="button">New Draft Room</button>
            <button id="join-room-btn" class="btn" type="button">Join Loaded Session</button>
            <button id="ready-check-btn" class="btn" type="button">Owner Ready Check</button>
            <button id="randomize-btn" class="btn" type="button">Randomize Seating</button>
          </div>
          <div id="room-summary" class="stack small muted" style="margin-top:.6rem" aria-live="polite"></div>
          <h3 style="margin-top:.8rem">Quick start</h3>
          <ul class="help-list">
            <li>Press <code>START</code>: creates the session, adds local bots, and begins the selected mode.</li>
            <li>Click a card once to select it, then click it again (or double-click) to pick it.</li>
            <li>Open <code>SETTINGS</code> for room options and <code>GAME LOGS</code> for stored Draftmancer v2.1 logs.</li>
            <li>API: <code>GET /healthz</code>, <code>POST /api/rooms</code>, <code>GET /api/rooms/{room}</code>, <code>GET /api/rooms/{room}/state</code>, <code>GET /api/rooms/{room}/log</code>, <code>WS /ws?room=...&amp;user=...</code>.</li>
          </ul>
        </section>
        <section class="panel" aria-labelledby="modes-h">
          <h2 id="modes-h">Other Game Modes</h2>
          <p class="small muted">Choose a mode, then press START. Booster/Sealed use the pick grid; other modes expose their round state and deck/sideboard below.</p>
          <div id="mode-buttons" class="mode-buttons" role="group" aria-label="Game modes">
            <button class="btn" type="button" data-mode="booster">Draft</button>
            <button class="btn" type="button" data-mode="sealed">Sealed</button>
            <button class="btn" type="button" data-mode="winston">Winston</button>
            <button class="btn" type="button" data-mode="winchester">Winchester</button>
            <button class="btn" type="button" data-mode="housman">Housman</button>
            <button class="btn" type="button" data-mode="solomon">Solomon (2p.)</button>
            <button class="btn" type="button" data-mode="grid">Grid (2-4p.)</button>
            <button class="btn" type="button" data-mode="rochester">Rochester</button>
            <button class="btn" type="button" data-mode="rotisserie">Rotisserie</button>
            <button class="btn" type="button" data-mode="minesweeper">Minesweeper</button>
            <button class="btn" type="button" data-mode="silent_auction">Silent Auction</button>
            <button class="btn" type="button" data-mode="team_sealed">Team Sealed</button>
            <button class="btn" type="button" data-mode="team_draft">Team Draft</button>
            <button class="btn" type="button" data-mode="jumpstart">Jumpstart</button>
          </div>
          <h3 style="margin-top:.8rem">Session status</h3>
          <div id="session-status" class="status-line small muted" aria-live="polite"><span class="dot"></span><span>Not connected to a room yet.</span></div>
        </section>
      </div>
    </section>

    <section id="draft-view" class="panel" aria-labelledby="pack-heading" hidden>
      <div class="draft-head">
        <h2 id="pack-heading">Your Pack</h2>
        <span id="pack-sub" class="pack-sub"></span>
        <span class="spacer"></span>
        <span id="pick-timer" class="timer" aria-live="off">Pick timer &mdash;</span>
      </div>
      <div class="controls">
        <span id="pick-prompt" class="prompt">Pick a card</span>
        <span class="spacer"></span>
        <button id="suggest-btn" class="btn" type="button">Bot Suggestions</button>
        <button id="pause-btn" class="btn stop" type="button">Pause</button>
        <button id="resume-btn" class="btn stop" type="button" hidden>Resume</button>
        <button id="refresh-btn" class="btn" type="button">Refresh</button>
      </div>
      <div id="pack-grid" class="card-grid" role="group" aria-label="Cards in your current pack"></div>
      <p id="draft-note" class="small muted" aria-live="polite"></p>
    </section>

    <section class="deck-and-sideboard-container" id="deck-area" aria-label="Deck and sideboard">
      <section class="deck-panel" aria-labelledby="deck-heading">
        <h2 id="deck-heading">Deck (0 + 0)</h2>
        <div class="export" id="deck-export-buttons">
          <button class="btn" type="button" data-export="mtga">MTGA</button>
          <button class="btn" type="button" data-export="mtgo">MTGO .DEK</button>
          <button class="btn" type="button" data-export="log-draftmancer">Draft Log</button>
          <button class="btn" type="button" data-export="log-csv">CSV</button>
        </div>
        <p id="deck-empty" class="empty-warning">Your deck is currently empty! Click on cards in your sideboard to move them here.</p>
        <ul id="deck-list" class="pool-list"></ul>
        <h3 id="export-h" style="margin-top:.6rem">Export</h3>
        <pre id="export-box" class="export-box" aria-labelledby="export-h" tabindex="0">Press MTGA, MTGO .DEK, Draft Log or CSV to export your pool.</pre>
      </section>
      <section class="deck-panel" aria-labelledby="sideboard-heading">
        <h2 id="sideboard-heading">Sideboard (0)</h2>
        <p class="empty-warning" id="side-empty">Your sideboard is currently empty! Click on cards in your deck to move them here.</p>
        <ul id="side-list" class="pool-list"></ul>
        <h3 style="margin-top:.6rem">Detected mana symbols</h3>
        <div id="mana-summary" class="status-line small muted" aria-label="Mana symbols in pool"></div>
      </section>
    </section>
  </main>
  <footer>
    About &middot; Draftmancer port (P04) clean-room client. Embedded assets only; local simple bot, no external bot API, no telemetry.
  </footer>
</div>

<dialog id="settings-dialog" class="dialog" aria-labelledby="settings-title">
  <div class="dialog-head">
    <h2 id="settings-title">Additional Session Settings</h2>
    <button id="settings-close" class="btn" type="button">Close</button>
  </div>
  <form id="settings-form" class="stack" method="dialog">
    <div class="dialog-grid">
      <fieldset>
        <legend>Session</legend>
        <div class="check"><input id="opt-public" type="checkbox"><label for="opt-public">Public session</label></div>
        <div class="form-row"><label for="opt-description">Description</label><input id="opt-description" type="text" placeholder="Session public description" style="flex:1 1 10rem"></div>
        <div class="check"><input id="opt-spectators" type="checkbox"><label for="opt-spectators">Allow spectators</label></div>
        <div class="form-row"><label for="opt-maxplayers">Maximum players</label><input id="opt-maxplayers" type="number" min="1" value="8"></div>
        <div class="check"><input id="opt-hidepicks" type="checkbox"><label for="opt-hidepicks">Hide picks while drafting</label></div>
      </fieldset>
      <fieldset>
        <legend>Booster generation &amp; draft</legend>
        <div class="form-row"><label for="opt-boosters">Boosters per player</label><input id="opt-boosters" type="number" min="1" value="3"></div>
        <div class="form-row"><label for="opt-cards">Cards per booster</label><input id="opt-cards" type="number" min="1" value="15"></div>
        <div class="form-row"><label for="opt-maxtimer">Pick timer (s)</label><input id="opt-maxtimer" type="number" min="0" value="75"></div>
        <div class="form-row"><label for="opt-review">Review timer (s)</label><input id="opt-review" type="number" min="0" value="0"></div>
        <div class="check"><input id="opt-tournament" type="checkbox"><label for="opt-tournament">Tournament timer</label></div>
        <div class="check"><input id="opt-disable-suggest" type="checkbox"><label for="opt-disable-suggest">Disable bot suggestions</label></div>
        <div class="form-row"><label for="opt-distribution">Distribution mode</label>
          <select id="opt-distribution">
            <option value="regular">Regular</option>
            <option value="shufflePlayerBoosters">Shuffle player boosters</option>
            <option value="shuffleBoosterPool">Shuffle booster pool</option>
            <option value="staggered">Staggered</option>
          </select>
        </div>
      </fieldset>
      <fieldset>
        <legend>Game logs</legend>
        <div class="check"><input id="opt-personal" type="checkbox" checked><label for="opt-personal">Personal logs</label></div>
        <div class="form-row"><label for="opt-recipients">Send full game logs to</label>
          <select id="opt-recipients">
            <option value="everyone">Everyone</option>
            <option value="owner">Owner</option>
            <option value="delayed">Delayed</option>
            <option value="none">None</option>
          </select>
        </div>
        <div class="check"><input id="opt-team" type="checkbox"><label for="opt-team">Team draft</label></div>
      </fieldset>
      <fieldset>
        <legend>Local server facts</legend>
        <p class="small muted" style="margin:.2rem 0">Draft log version: 2.1. Embedded fixture cards: 32. Storage: SQLite. Network calls: none. Bot source: <code>local_simple_bot</code>.</p>
        <p class="small muted" style="margin:.2rem 0">Health: <code>GET /healthz</code> &middot; WebSocket: <code>WS /ws?room=...&amp;user=...</code></p>
      </fieldset>
    </div>
    <div class="status-line">
      <button id="settings-save" class="btn blue" type="button">Save Settings</button>
      <span id="settings-note" class="small muted" aria-live="polite"></span>
    </div>
  </form>
</dialog>

<dialog id="logs-dialog" class="dialog" aria-labelledby="logs-title">
  <div class="dialog-head">
    <h2 id="logs-title">Game Logs</h2>
    <button id="logs-close" class="btn" type="button">Close</button>
  </div>
  <p class="small muted">Stored Draftmancer log v2.1 sessions from this local binary.</p>
  <div class="status-line"><button id="logs-refresh" class="btn" type="button">Refresh Logs</button></div>
  <ul id="log-list" class="log-list"></ul>
  <h3 style="margin:.7rem 0 .3rem" id="log-view-h">Log preview</h3>
  <pre id="log-view" class="export-box" aria-labelledby="log-view-h" tabindex="0">Select a log to preview it.</pre>
</dialog>

<div id="toast" role="status" aria-live="polite" hidden></div>
<script>
(function () {
  "use strict";
  var S = {
    user: "Player", room: "", info: null, cards: {}, cardList: [],
    selected: null, suggestions: null, mode: "booster",
    pending: {}, ws: null, poll: null, busy: false, lastPick: null
  };

  function $(id) { return document.getElementById(id); }
  function esc(v) {
    return String(v === null || v === undefined ? "" : v)
      .replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;").replace(/'/g, "&#39;");
  }
  function toast(msg, ok) {
    var t = $("toast");
    t.textContent = msg;
    t.className = ok ? "ok" : "";
    t.hidden = false;
    clearTimeout(toast._t);
    toast._t = setTimeout(function () { t.hidden = true; }, 4200);
  }
  function randomHex(n) {
    var out = "";
    var buf = new Uint8Array(n);
    (window.crypto || window.msCrypto).getRandomValues(buf);
    for (var i = 0; i < n; i++) out += buf[i].toString(16).padStart(2, "0");
    return out;
  }
  function remember() {
    try {
      localStorage.setItem("p04-user", S.user);
      localStorage.setItem("p04-room", S.room || "");
    } catch (e) {}
  }
  async function api(method, path, body) {
    var opt = { method: method, headers: {} };
    if (body !== undefined) {
      opt.headers["Content-Type"] = "application/json";
      opt.body = JSON.stringify(body);
    }
    var res;
    try { res = await fetch(path, opt); }
    catch (e) { throw new Error("Network error: " + e.message); }
    var text = await res.text();
    var data = null;
    try { data = text ? JSON.parse(text) : null; } catch (e) { data = text; }
    if (!res.ok) {
      var msg = data && data.message ? data.message : ("HTTP " + res.status + " for " + path);
      var err = new Error(msg);
      err.code = data && data.code ? data.code : String(res.status);
      throw err;
    }
    return data;
  }

  function cardById(id) {
    return S.cards[id] || { id: id, name: id, mana_cost: "", type: "", oracle_text: "", rarity: "", set: "", rating: 0, colors: [] };
  }
  function colorClass(card) {
    var colors = card.colors || [];
    if (colors.length > 1) return "multi";
    if (colors.length === 1) return ({ W: "w", U: "u", B: "b", R: "r", G: "g" })[colors[0]] || "art";
    var t = (card.type || "").toLowerCase();
    if (t.indexOf("land") >= 0) return "art";
    return "art";
  }
  function manaText(cost) {
    if (!cost) return "";
    return String(cost).replace(/\{([^}]*)\}/g, "$1").replace(/\s+/g, "");
  }

  function renderHeader() {
    if (document.activeElement !== $("user-name")) $("user-name").value = S.user;
    if (S.info && S.info.options) {
      if (document.activeElement !== $("bots")) $("bots").value = String(S.info.options.bots !== undefined ? S.info.options.bots : 3);
      if (document.activeElement !== $("timer")) $("timer").value = String(S.info.options.maxTimer !== undefined ? S.info.options.maxTimer : 75);
      if (document.activeElement !== $("set-select")) {
        var sr = S.info.options.setRestriction || [];
        if (sr.length === 1) $("set-select").value = sr[0];
      }
    }
    if (document.activeElement !== $("mode-select")) $("mode-select").value = S.mode;
    var buttons = document.querySelectorAll("#mode-buttons [data-mode]");
    for (var i = 0; i < buttons.length; i++) {
      var active = buttons[i].getAttribute("data-mode") === S.mode;
      buttons[i].classList.toggle("active", active);
      buttons[i].setAttribute("aria-pressed", active ? "true" : "false");
    }
  }

  function renderPlayers() {
    var info = S.info;
    var list = $("player-list");
    list.innerHTML = "";
    if (!info) {
      $("players-label").textContent = "Players (0/8)";
      return;
    }
    var seats = info.seats || [];
    var maxPlayers = (info.options && info.options.maxPlayers) || 8;
    $("players-label").textContent = "Players (" + seats.filter(function (s) { return !s.isBot; }).length + "/" + maxPlayers + ")";
    var order = info.userOrder && info.userOrder.length ? info.userOrder : seats.map(function (s) { return s.userID; });
    var byId = {};
    seats.forEach(function (s) { byId[s.userID] = s; });
    order.forEach(function (uid) {
      var s = byId[uid];
      if (!s) return;
      var li = document.createElement("li");
      if (uid === S.user) li.className = "self";
      var badges = "";
      if (s.isBot) badges += '<span class="badge bot">bot</span>';
      if (uid === info.owner) badges += '<span class="badge host">host</span>';
      if (s.readyState && s.readyState !== "Unknown") badges += '<span class="badge">' + esc(s.readyState) + "</span>";
      if (s.isDisconnected) badges += '<span class="badge">away</span>';
      var packInfo = info.drafting ? " &middot; " + ((info.virtualPlayersData && info.virtualPlayersData[uid] && info.virtualPlayersData[uid].boosterCount) || 0) + " cards" : "";
      li.innerHTML = '<span class="player-name">' + esc(s.userName) + badges + '</span><span class="muted small">' + packInfo + "</span>";
      list.appendChild(li);
    });
  }

  function renderRoomSummary() {
    var info = S.info;
    var box = $("room-summary");
    var status = $("session-status");
    $("ready-btn").disabled = !info;
    if (!info) {
      box.innerHTML = "";
      status.innerHTML = '<span class="dot" style="background:#777"></span><span>Not connected to a room yet. Press START to create one.</span>';
      return;
    }
    var o = info.options || {};
    box.innerHTML =
      "<div>Room <code>" + esc(info.id) + "</code> &middot; owner <strong>" + esc(info.owner) + "</strong> &middot; " +
      (info.drafting ? (info.paused ? "paused" : "drafting") : "lobby") + "</div>" +
      "<div>Set restriction: <code>" + esc((o.setRestriction || []).join(", ")) + "</code> &middot; bots " + esc(o.bots) +
      " &middot; boosters " + esc(o.boostersPerPlayer) + " &times; " + esc(o.cardsPerBooster) + " &middot; timer " + esc(o.maxTimer) + "s</div>";
    var live = info.drafting ? "Draft in progress" : "Lobby";
    status.innerHTML = '<span class="dot"></span><span>' + esc(live) + " &middot; <code>" + esc(info.id) + "</code> &middot; " + (info.seats || []).length + " seats</span>";
  }

  function renderDeck() {
    var info = S.info;
    var user = S.user;
    var pool = [];
    var side = [];
    var draftState = info && info.draftState;
    if (draftState && draftState.players && draftState.players[user]) {
      pool = draftState.players[user].pool || [];
      if (draftState.players[user].sideboard) side = draftState.players[user].sideboard;
    }
    var counts = {};
    var mana = { W: 0, U: 0, B: 0, R: 0, G: 0 };
    pool.forEach(function (id) {
      counts[id] = (counts[id] || 0) + 1;
      var c = cardById(id);
      (c.colors || []).forEach(function (col) { if (mana[col] !== undefined) mana[col] += 1; });
    });
    var mainCount = pool.length;
    $("deck-heading").textContent = "Deck (" + mainCount + " + " + Math.max(0, 0) + ")";
    $("sideboard-heading").textContent = "Sideboard (" + side.length + ")";
    var list = $("deck-list");
    list.innerHTML = "";
    var ids = Object.keys(counts).sort(function (a, b) { return cardById(a).name.localeCompare(cardById(b).name); });
    ids.forEach(function (id) {
      var c = cardById(id);
      var li = document.createElement("li");
      li.innerHTML = '<span>' + esc(counts[id]) + "&times; " + esc(c.name) + "</span><span class=\"mana\">" + esc(manaText(c.mana_cost)) + " &middot; " + esc(c.type || "") + "</span>";
      list.appendChild(li);
    });
    $("deck-empty").hidden = ids.length > 0;
    var sideList = $("side-list");
    sideList.innerHTML = "";
    side.forEach(function (id) {
      var c = cardById(id);
      var li = document.createElement("li");
      li.innerHTML = "<span>1&times; " + esc(c.name) + "</span><span class=\"mana\">" + esc(c.type || "") + "</span>";
      sideList.appendChild(li);
    });
    $("side-empty").hidden = side.length > 0;
    $("mana-summary").innerHTML = Object.keys(mana).map(function (k) {
      return '<span class="chip">' + esc(k) + " " + mana[k] + "</span>";
    }).join("");
    var hasRoom = !!(info && info.id);
    var exportBtns = document.querySelectorAll("#deck-export-buttons [data-export]");
    for (var i = 0; i < exportBtns.length; i++) exportBtns[i].disabled = !hasRoom || S.busy;
  }

  function renderDraft() {
    var info = S.info;
    var draftState = info && info.draftState;
    var home = $("home-view");
    var draftView = $("draft-view");
    if (!info || !draftState) {
      home.hidden = false;
      draftView.hidden = true;
      return;
    }
    home.hidden = true;
    draftView.hidden = false;
    var me = (draftState.players || {})[S.user];
    var packIds = (me && me.pack) || [];
    var packCount = me ? (me.packCount !== undefined ? me.packCount : packIds.length) : 0;
    var pickNum = me ? (me.pickNumber || 0) + (me.pack ? 1 : 0) : 0;
    var round = (draftState.round || 0) + 1;
    $("pack-heading").textContent = "Your Pack (" + (me && me.pack ? packIds.length : packCount) + ")";
    $("pack-sub").textContent = "Pack #" + round + ", Pick #" + Math.max(1, pickNum) + " · " + (draftState.type || draftState.mode || "");
    var active = info.timers && info.timers.active;
    var timerEl = $("pick-timer");
    if (active !== null && active !== undefined && active !== 0) {
      timerEl.textContent = "Pick timer " + active + " s";
      timerEl.classList.toggle("low", active <= 10);
    } else {
      timerEl.textContent = "No pick timer";
      timerEl.classList.remove("low");
    }
    $("pause-btn").hidden = !!(info.paused);
    $("resume-btn").hidden = !(info.paused);
    var grid = $("pack-grid");
    grid.innerHTML = "";
    var scoreMap = {};
    if (S.suggestions && S.suggestions.cards && S.suggestions.scores) {
      S.suggestions.cards.forEach(function (id, idx) { scoreMap[id] = S.suggestions.scores[idx]; });
    }
    if (!packIds.length) {
      $("pick-prompt").textContent = info.paused ? "Draft is paused" : (draftState.finished ? "Draft finished — export your deck below." : (draftState.spectator ? "Spectating live draft" : "Waiting for the next pack…"));
      $("draft-note").textContent = draftState.finished
        ? "Draft complete. Use the deck export buttons below to copy MTGA, MTGO or Draftmancer log output."
        : "Your pack is currently empty. Bot picks and pack passing are processed by the local server.";
    } else if (draftState.spectator) {
      $("pick-prompt").textContent = "Spectator view";
      $("draft-note").textContent = "Live draft state is redacted for spectators by the server.";
    } else {
      $("pick-prompt").textContent = info.paused ? "Draft is paused" : "Pick a card";
      $("draft-note").textContent = "Click a card to select it, then click it again or press Enter to pick. " + (info.options && info.options.disableBotSuggestions ? "Bot suggestions are disabled." : "Bot Suggestions highlights the local SimpleBot scoring.");
    }
    packIds.forEach(function (id, index) {
      var c = cardById(id);
      var btn = document.createElement("button");
      btn.type = "button";
      btn.className = "card " + colorClass(c);
      if (S.selected === index) btn.classList.add("selected");
      var score = scoreMap[id];
      btn.setAttribute("aria-label", c.name + ", " + (c.mana_cost || "no mana cost") + ", " + (c.type || "card") + (score !== undefined ? ", bot score " + Number(score).toFixed(2) : ""));
      btn.setAttribute("aria-pressed", S.selected === index ? "true" : "false");
      btn.dataset.index = String(index);
      btn.innerHTML =
        '<span class="mana">' + esc(manaText(c.mana_cost)) + "</span>" +
        '<span class="name">' + esc(c.name) + "</span>" +
        '<span class="type">' + esc(c.type || "") + (c.power ? " · " + esc(c.power) + "/" + esc(c.toughness || "?") : "") + "</span>" +
        '<span class="text">' + esc(c.oracle_text || "") + "</span>" +
        '<span class="meta"><span>' + esc((c.set || "").toUpperCase()) + " · " + esc(c.rarity || "") + "</span>" +
        (score !== undefined ? '<span class="score">' + Number(score).toFixed(2) + "</span>" : "") + "</span>";
      btn.addEventListener("click", function () { onCardClick(index); });
      btn.addEventListener("dblclick", function (ev) { ev.preventDefault(); doPick(index); });
      grid.appendChild(btn);
    });
  }

  function renderAll() {
    renderHeader();
    renderPlayers();
    renderRoomSummary();
    renderDeck();
    renderDraft();
  }

  async function refresh() {
    if (!S.room) { renderAll(); return; }
    var info = await api("GET", "/api/rooms/" + encodeURIComponent(S.room) + "?viewer=" + encodeURIComponent(S.user));
    S.info = info;
    renderAll();
  }

  async function ensureCards() {
    if (S.cardList.length) return;
    var data = await api("GET", "/api/cards");
    S.cardList = data.data || [];
    S.cards = {};
    S.cardList.forEach(function (c) { S.cards[c.id] = c; });
  }

  async function loadRoom(room, user, silent) {
    S.room = room;
    S.user = user;
    $("session-id").value = room;
    $("user-name").value = user;
    try {
      await ensureCards();
      await refresh();
      connectWs();
      remember();
      if (!silent) toast("Loaded session " + room, true);
      return true;
    } catch (e) {
      S.info = null;
      renderAll();
      if (!silent) toast(e.message, false);
      return false;
    }
  }

  function connectWs() {
    if (S.ws) { try { S.ws.close(); } catch (e) {} S.ws = null; }
    if (!S.room || !S.user) return;
    try {
      var proto = location.protocol === "https:" ? "wss:" : "ws:";
      var ws = new WebSocket(proto + "//" + location.host + "/ws?room=" + encodeURIComponent(S.room) + "&user=" + encodeURIComponent(S.user));
      S.ws = ws;
      var alive = true;
      ws.onmessage = function (ev) {
        try {
          var m = JSON.parse(ev.data);
          if (m && m.type === "hello") {
            $("ws-note").textContent = "WS /ws connected · " + m.protocol + (m.spectator ? " · spectator" : "");
          } else if (m && (m.type === "event" || m.type === "pong")) {
            if (m.type === "event") refresh().catch(function () {});
          }
        } catch (e) {}
      };
      ws.onclose = function () {
        if (S.ws === ws) { S.ws = null; $("ws-note").textContent = "WS /ws disconnected · polling"; }
      };
      ws.onerror = function () { alive = false; };
    } catch (e) {}
  }

  async function createOrJoin() {
    if (S.busy) return;
    S.busy = true;
    try {
      var user = ($("user-name").value || "").trim() || "Player";
      var session = ($("session-id").value || "").trim() || randomHex(6);
      var bots = Math.max(0, Math.min(7, parseInt($("bots").value || "0", 10) || 0));
      var timer = Math.max(0, parseInt($("timer").value || "0", 10) || 0);
      var set = $("set-select").value || "m21";
      S.user = user;
      S.mode = $("mode-select").value || "booster";
      $("session-id").value = session;
      var info = null;
      try {
        info = await api("GET", "/api/rooms/" + encodeURIComponent(session) + "?viewer=" + encodeURIComponent(user));
      } catch (e) {
        info = null;
      }
      if (!info) {
        var body = Object.assign({
          id: session, name: "Draft " + session, owner: user, bots: bots,
          maxTimer: timer, setRestriction: [set], allowSpectators: true
        }, S.pending);
        info = await api("POST", "/api/rooms", body);
      } else {
        var patch = Object.assign({ actor: user, bots: bots, maxTimer: timer, setRestriction: [set] }, S.pending);
        try { info = await api("POST", "/api/rooms/" + encodeURIComponent(session) + "/options", patch); } catch (e) {}
      }
      await ensureCards();
      try { await api("POST", "/api/rooms/" + encodeURIComponent(session) + "/join", { user: user }); } catch (e) {}
      if (!info.drafting) {
        try {
          info = await api("POST", "/api/rooms/" + encodeURIComponent(session) + "/start", { actor: user, mode: S.mode });
        } catch (e) {
          // If the room already started, just refresh; otherwise surface named error.
          if (e.code !== "already_drafting") throw e;
        }
      }
      S.room = session;
      S.info = info && info.draftState ? (await api("GET", "/api/rooms/" + encodeURIComponent(session) + "?viewer=" + encodeURIComponent(user))) : (await api("GET", "/api/rooms/" + encodeURIComponent(session) + "?viewer=" + encodeURIComponent(user)));
      S.selected = null;
      S.suggestions = null;
      connectWs();
      remember();
      renderAll();
      toast("Draft started in " + session, true);
    } catch (e) {
      toast(e.message, false);
    } finally {
      S.busy = false;
      renderAll();
    }
  }

  function onCardClick(index) {
    if (S.selected === index) { doPick(index); return; }
    S.selected = index;
    renderDraft();
    var btn = document.querySelector('#pack-grid [data-index="' + index + '"]');
    if (btn) btn.focus();
  }

  function selectedPack() {
    var me = S.info && S.info.draftState && S.info.draftState.players && S.info.draftState.players[S.user];
    return (me && me.pack) || [];
  }

  async function doPick(index) {
    if (S.busy || !S.room) return;
    var pack = selectedPack();
    if (index < 0 || index >= pack.length) return;
    S.busy = true;
    try {
      var info = await api("POST", "/api/rooms/" + encodeURIComponent(S.room) + "/pick", { user: S.user, index: index, burn: [] });
      S.info = info;
      S.selected = null;
      S.suggestions = null;
      S.lastPick = pack[index];
      renderAll();
      if (S.lastPick) toast("Picked " + cardById(S.lastPick).name, true);
    } catch (e) {
      toast(e.message, false);
      try { await refresh(); } catch (e2) {}
    } finally {
      S.busy = false;
      renderAll();
    }
  }

  async function fetchSuggestions() {
    if (!S.room) return;
    try {
      var data = await api("GET", "/api/rooms/" + encodeURIComponent(S.room) + "/suggest?user=" + encodeURIComponent(S.user));
      S.suggestions = data;
      renderDraft();
      if (data.externalServices) toast("Unexpected external service flag", false);
      else toast("Local bot suggestion ready (" + data.botSource + ")", true);
    } catch (e) { toast(e.message, false); }
  }

  async function togglePause(resume) {
    if (!S.room) return;
    try {
      await api("POST", "/api/rooms/" + encodeURIComponent(S.room) + (resume ? "/resume" : "/pause"), { actor: S.user });
      await refresh();
      toast(resume ? "Draft resumed" : "Draft paused", true);
    } catch (e) { toast(e.message, false); }
  }

  async function markReady() {
    if (!S.room) { toast("Start a session first", false); return; }
    try {
      await api("POST", "/api/rooms/" + encodeURIComponent(S.room) + "/ready", { user: S.user, state: "Ready" });
      await refresh();
      toast("Marked ready", true);
    } catch (e) { toast(e.message, false); }
  }

  function populateSettings() {
    var info = S.info;
    var o = (info && info.options) || S.pending || {};
    $("opt-public").checked = !!o.isPublic;
    $("opt-description").value = o.description || "";
    $("opt-spectators").checked = o.allowSpectators !== undefined ? !!o.allowSpectators : true;
    $("opt-maxplayers").value = String(o.maxPlayers || 8);
    $("opt-hidepicks").checked = !!o.hidePicks;
    $("opt-boosters").value = String(o.boostersPerPlayer || 3);
    $("opt-cards").value = String(o.cardsPerBooster || 15);
    $("opt-maxtimer").value = String(o.maxTimer !== undefined ? o.maxTimer : 75);
    $("opt-review").value = String(o.reviewTimer || 0);
    $("opt-tournament").checked = !!o.tournamentTimer;
    $("opt-disable-suggest").checked = !!o.disableBotSuggestions;
    $("opt-distribution").value = o.distributionMode || "regular";
    $("opt-personal").checked = o.personalLogs !== undefined ? !!o.personalLogs : true;
    $("opt-recipients").value = o.draftLogRecipients || "everyone";
    $("opt-team").checked = !!o.teamDraft;
    $("settings-note").textContent = info && info.id ? "Editing room " + info.id : "Applies when the next room is created.";
  }

  async function saveSettings() {
    var patch = {
      isPublic: $("opt-public").checked,
      description: $("opt-description").value || "",
      allowSpectators: $("opt-spectators").checked,
      maxPlayers: parseInt($("opt-maxplayers").value || "8", 10) || 8,
      hidePicks: $("opt-hidepicks").checked,
      boostersPerPlayer: parseInt($("opt-boosters").value || "3", 10) || 3,
      cardsPerBooster: parseInt($("opt-cards").value || "15", 10) || 15,
      maxTimer: parseInt($("opt-maxtimer").value || "0", 10) || 0,
      reviewTimer: parseInt($("opt-review").value || "0", 10) || 0,
      tournamentTimer: $("opt-tournament").checked,
      disableBotSuggestions: $("opt-disable-suggest").checked,
      distributionMode: $("opt-distribution").value || "regular",
      personalLogs: $("opt-personal").checked,
      draftLogRecipients: $("opt-recipients").value || "everyone",
      teamDraft: $("opt-team").checked
    };
    if (!S.room || !S.info) {
      S.pending = patch;
      $("settings-note").textContent = "Saved for the next room you start.";
      toast("Settings saved locally for the next room", true);
      return;
    }
    try {
      var info = await api("POST", "/api/rooms/" + encodeURIComponent(S.room) + "/options", { actor: S.user, options: patch });
      S.info = info;
      renderAll();
      $("settings-note").textContent = "Saved to room " + S.room + ".";
      toast("Settings saved", true);
    } catch (e) {
      $("settings-note").textContent = e.message;
      toast(e.message, false);
    }
  }

  async function exportDeck(kind) {
    if (!S.room) { toast("Start or load a session first", false); return; }
    try {
      var box = $("export-box");
      if (kind === "log-draftmancer" || kind === "log-csv") {
        var fmt = kind === "log-csv" ? "csv" : "draftmancer";
        var log = await api("GET", "/api/rooms/" + encodeURIComponent(S.room) + "/log?user=" + encodeURIComponent(S.user) + "&format=" + fmt);
        box.textContent = log.content || "";
      } else {
        var deck = await api("GET", "/api/rooms/" + encodeURIComponent(S.room) + "/deck?user=" + encodeURIComponent(S.user) + "&format=" + kind);
        box.textContent = deck.content || "";
      }
      toast("Export ready below your deck", true);
    } catch (e) { toast(e.message, false); }
  }

  async function openLogs() {
    var dlg = $("logs-dialog");
    if (!dlg.open) dlg.showModal();
    await loadLogs();
  }

  async function loadLogs() {
    var list = $("log-list");
    list.innerHTML = "<li><span class=\"muted\">Loading…</span></li>";
    try {
      var data = await api("GET", "/api/logs");
      var logs = (data && data.logs) || [];
      list.innerHTML = "";
      if (!logs.length) {
        list.innerHTML = "<li><span class=\"muted\">No saved logs yet. Start a draft and pick cards first.</span></li>";
        return;
      }
      logs.slice().reverse().forEach(function (log) {
        var li = document.createElement("li");
        var sid = log.sessionID || "(no session)";
        var users = log.users ? Object.keys(log.users).length : 0;
        li.innerHTML = "<span><strong>" + esc(sid) + "</strong> &middot; " + esc(log.type || "Draft") + " &middot; " + users + " users</span>";
        var view = document.createElement("button");
        view.type = "button";
        view.className = "btn";
        view.textContent = "Preview";
        view.setAttribute("aria-label", "Preview log " + sid);
        view.addEventListener("click", async function () {
          try {
            var raw = await api("GET", "/api/logs/" + encodeURIComponent(sid));
            $("log-view").textContent = typeof raw === "string" ? raw : JSON.stringify(raw, null, 2);
          } catch (e) { $("log-view").textContent = e.message; }
        });
        li.appendChild(view);
        list.appendChild(li);
      });
    } catch (e) {
      list.innerHTML = "<li><span class=\"muted\">" + esc(e.message) + "</span></li>";
    }
  }

  function wire() {
    $("user-name").addEventListener("change", function () {
      S.user = ($("user-name").value || "").trim() || "Player";
      if (S.room) loadRoom(S.room, S.user, true);
      else renderAll();
    });
    $("session-id").addEventListener("change", function () {
      var v = ($("session-id").value || "").trim();
      if (v) S.room = v;
    });
    $("join-btn").addEventListener("click", function () {
      var room = ($("session-id").value || "").trim() || S.room;
      var user = ($("user-name").value || "").trim() || S.user;
      if (!room) { toast("Enter a session id to load", false); return; }
      loadRoom(room, user, false).then(function (ok) { if (ok) { S.mode = (S.info && S.info.mode) || S.mode; renderAll(); } });
    });
    $("join-room-btn").addEventListener("click", async function () {
      var room = ($("session-id").value || "").trim();
      var user = ($("user-name").value || "").trim() || "Player";
      if (!room) { toast("Enter a session id to join", false); return; }
      try {
        await ensureCards();
        await api("POST", "/api/rooms/" + encodeURIComponent(room) + "/join", { user: user });
        await loadRoom(room, user, false);
      } catch (e) { toast(e.message, false); }
    });
    $("start-btn").addEventListener("click", createOrJoin);
    $("new-room-btn").addEventListener("click", createOrJoin);
    $("mode-select").addEventListener("change", function () { S.mode = this.value; renderAll(); });
    var modeBtns = document.querySelectorAll("#mode-buttons [data-mode]");
    for (var i = 0; i < modeBtns.length; i++) {
      modeBtns[i].addEventListener("click", function () {
        S.mode = this.getAttribute("data-mode");
        renderAll();
      });
    }
    $("ready-btn").addEventListener("click", markReady);
    $("ready-check-btn").addEventListener("click", async function () {
      if (!S.room) { toast("Start a session first", false); return; }
      try {
        var rc = await api("POST", "/api/rooms/" + encodeURIComponent(S.room) + "/ready-check", { actor: S.user });
        toast("Ready check: " + JSON.stringify(rc.ready_states || {}), true);
      } catch (e) { toast(e.message, false); }
    });
    $("randomize-btn").addEventListener("click", async function () {
      if (!S.room) { toast("Start a session first", false); return; }
      try {
        await api("POST", "/api/rooms/" + encodeURIComponent(S.room) + "/randomize", { actor: S.user });
        await refresh();
        toast("Seating randomized", true);
      } catch (e) { toast(e.message, false); }
    });
    $("settings-btn").addEventListener("click", function () {
      populateSettings();
      $("settings-dialog").showModal();
    });
    $("settings-close").addEventListener("click", function () { $("settings-dialog").close(); });
    $("settings-save").addEventListener("click", saveSettings);
    $("logs-btn").addEventListener("click", openLogs);
    $("logs-close").addEventListener("click", function () { $("logs-dialog").close(); });
    $("logs-refresh").addEventListener("click", loadLogs);
    var exp = document.querySelectorAll("#deck-export-buttons [data-export]");
    for (var j = 0; j < exp.length; j++) {
      exp[j].addEventListener("click", function () { exportDeck(this.getAttribute("data-export")); });
    }
    $("suggest-btn").addEventListener("click", fetchSuggestions);
    $("pause-btn").addEventListener("click", function () { togglePause(false); });
    $("resume-btn").addEventListener("click", function () { togglePause(true); });
    $("refresh-btn").addEventListener("click", function () { refresh().then(function () { toast("Refreshed", true); }).catch(function (e) { toast(e.message, false); }); });
    document.addEventListener("keydown", function (ev) {
      if (ev.key === "Escape") {
        ["settings-dialog", "logs-dialog"].forEach(function (id) { var d = $(id); if (d.open) d.close(); });
      }
    });
  }

  async function boot() {
    var params = new URLSearchParams(location.search);
    var storedUser = "";
    var storedRoom = "";
    try {
      storedUser = localStorage.getItem("p04-user") || "";
      storedRoom = localStorage.getItem("p04-room") || "";
    } catch (e) {}
    S.user = params.get("user") || storedUser || "Player_" + String(Math.floor(1000 + Math.random() * 9000));
    S.room = params.get("room") || params.get("session") || storedRoom || "";
    if (!S.room) S.room = randomHex(6);
    $("session-id").value = S.room;
    $("user-name").value = S.user;
    wire();
    await ensureCards();
    if (storedRoom || params.get("room") || params.get("session")) {
      var ok = await loadRoom(S.room, S.user, true);
      if (ok && S.info && S.info.mode) S.mode = S.info.mode;
    }
    renderAll();
    setInterval(function () {
      if (S.room && S.info && S.info.drafting && !S.busy && !document.hidden) {
        refresh().catch(function () {});
      }
    }, 4000);
  }
  boot();
})();
</script>
</body>
</html>"##;
