//! Embedded single-page HTML UI for P07 (served from the single binary).
//!
//! Clean-room layout modelled on the Forge desktop lobby: a dark shard-pattern
//! canvas, cyan accent, grouped mode sidebar, title banners, card/list panels
//! and a prominent primary action. No upstream art, fonts, markup or code is
//! copied; the mark is a CSS-only geometric shape.

pub const INDEX_HTML: &str = r##"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Forge port (P07)</title>
<style>
:root{
  --bg:#0b0e14;--bg2:#101722;--panel:#151c28;--panel2:#1b2433;--line:#2a3547;
  --fg:#eef3fb;--muted:#b6c2d6;--accent:#38c6ea;--accent-soft:#9fe8ff;
  --accent-bg:#0e5c72;--accent-ink:#03161d;--good:#63e6a0;--warn:#ffd166;--bad:#ff9b9b;
}
*{box-sizing:border-box}
html{color-scheme:dark}
body{
  margin:0;font-family:system-ui,-apple-system,"Segoe UI",Roboto,sans-serif;
  background:
    linear-gradient(135deg,rgba(56,198,234,.06) 0 1px,transparent 1px 22px),
    linear-gradient(45deg,rgba(255,255,255,.025) 0 1px,transparent 1px 26px),
    radial-gradient(900px 520px at 78% -10%,rgba(56,198,234,.14),transparent 60%),
    var(--bg);
  color:var(--fg);min-height:100vh;line-height:1.45;
}
.skip{position:absolute;left:-9999px;top:0;background:var(--accent);color:var(--accent-ink);padding:.55rem .8rem;border-radius:0 0 .4rem 0;font-weight:700;z-index:10}
.skip:focus{left:0}
.topbar{display:flex;flex-wrap:wrap;align-items:center;gap:.6rem .9rem;padding:.55rem .9rem;border-bottom:1px solid var(--line);background:linear-gradient(180deg,#141c29,#0c1119)}
.brand{display:flex;align-items:center;gap:.65rem;min-width:0}
.brand-mark{width:2rem;height:2rem;flex:0 0 auto;background:linear-gradient(150deg,var(--accent-soft),var(--accent-bg));clip-path:polygon(50% 0,100% 28%,100% 72%,50% 100%,0 72%,0 28%);box-shadow:inset 0 0 0 3px rgba(3,22,29,.35)}
h1{font-size:1.2rem;margin:0;letter-spacing:.01em}
.subtitle{color:var(--muted);font-size:.8rem;margin:.1rem 0 0}
.top-tabs{display:flex;gap:.3rem;margin-left:auto;flex-wrap:wrap}
.top-tab{background:transparent;color:var(--fg);border:1px solid var(--line);border-radius:.45rem;padding:.4rem .7rem;font-weight:600;cursor:pointer}
.top-tab:hover{border-color:var(--accent);color:var(--accent-soft)}
.layout{display:grid;grid-template-columns:236px minmax(0,1fr);min-height:calc(100vh - 140px)}
nav#nav{display:flex;flex-direction:column;gap:.12rem;padding:.8rem .55rem;background:linear-gradient(180deg,#101722,#0b1018);border-right:1px solid var(--line)}
.navhead{font-size:.68rem;letter-spacing:.09em;text-transform:uppercase;color:var(--accent-soft);padding:.65rem .5rem .25rem;font-weight:700}
.navhead:first-child{padding-top:.15rem}
#nav button[role=tab]{width:100%;text-align:left;background:transparent;color:var(--fg);border:1px solid transparent;border-left:3px solid transparent;border-radius:.4rem;padding:.42rem .55rem;font-size:.9rem;cursor:pointer}
#nav button[role=tab]:hover{background:rgba(56,198,234,.08);border-color:rgba(56,198,234,.3)}
#nav button[role=tab][aria-selected=true]{background:linear-gradient(90deg,rgba(56,198,234,.2),rgba(56,198,234,.04));border-left-color:var(--accent);color:#f2fdff;font-weight:700}
main{padding:1.1rem 1.4rem 1.5rem;min-width:0;max-width:1240px;width:100%}
main:focus{outline:none}
.panel{display:none;min-width:0}
.panel.active{display:block}
.banner{border:1px solid var(--line);border-radius:.6rem;background:linear-gradient(90deg,rgba(56,198,234,.12),rgba(21,28,40,.9) 45%);padding:.7rem 1rem;margin:0 0 1rem;display:flex;flex-wrap:wrap;align-items:baseline;gap:.4rem 1rem}
.banner h2{font-size:1.05rem;margin:0;letter-spacing:.01em}
.lede{color:var(--muted);font-size:.85rem;margin:.1rem 0 0}
.card{background:var(--panel);border:1px solid var(--line);border-radius:.65rem;padding:.9rem 1rem;margin:0 0 1rem;min-width:0;box-shadow:0 1px 0 rgba(255,255,255,.02) inset}
.card h3{font-size:.9rem;margin:0 0 .55rem;color:var(--accent-soft);text-transform:uppercase;letter-spacing:.05em}
.hint,.muted{color:var(--muted);font-size:.83rem}
.row,.fields{display:flex;gap:.55rem .7rem;flex-wrap:wrap;align-items:flex-end;margin:.45rem 0}
.field{display:flex;flex-direction:column;gap:.18rem;min-width:0}
label{font-size:.76rem;color:var(--muted);font-weight:600}
input,select,textarea{background:#0e141d;color:var(--fg);border:1px solid #37465e;border-radius:.4rem;padding:.42rem .5rem;font:inherit;font-size:.88rem;max-width:100%}
input{min-width:8.5rem}
input[type=number]{min-width:5rem;width:5.5rem}
textarea{width:100%;min-height:5rem;font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-size:.82rem}
input::placeholder,textarea::placeholder{color:#a9b6ca;opacity:1}
button,.btn{background:var(--panel2);color:var(--fg);border:1px solid #3a4a63;border-radius:.45rem;padding:.46rem .72rem;font:inherit;font-size:.86rem;font-weight:600;cursor:pointer}
button:hover,.btn:hover{border-color:var(--accent);color:var(--accent-soft)}
button.primary,.btn.primary{background:linear-gradient(180deg,#39c8ea,#1b96b5);border-color:#6ad9f3;color:var(--accent-ink)}
button.primary:hover,.btn.primary:hover{background:linear-gradient(180deg,#5ad4f0,#1c93b1);color:#021116}
:focus-visible{outline:2px solid var(--accent-soft);outline-offset:2px}
pre{background:#080b11;border:1px solid var(--line);border-radius:.5rem;padding:.7rem .8rem;overflow:auto;max-height:24rem;white-space:pre-wrap;overflow-wrap:anywhere;font-size:.8rem;margin:.55rem 0 0;color:#dbe6f5}
pre:focus-visible{outline:2px solid var(--accent-soft)}
.grid2{display:grid;grid-template-columns:minmax(0,1fr) minmax(0,1fr);gap:.9rem}
footer{padding:.85rem 1.4rem;color:var(--muted);font-size:.78rem;border-top:1px solid var(--line);background:#0a0e15}
@media(max-width:820px){
  .layout{grid-template-columns:minmax(0,1fr)}
  nav#nav{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:.2rem;border-right:0;border-bottom:1px solid var(--line);padding:.55rem}
  .navhead{grid-column:1/-1;padding:.45rem .25rem .1rem}
  #nav button[role=tab]{padding:.45rem .5rem}
  main{padding:.85rem .75rem 1.1rem}
  .grid2{grid-template-columns:minmax(0,1fr)}
  .banner{padding:.6rem .7rem}
  .card{padding:.75rem}
  input,select{min-width:0;width:100%}
  .field{flex:1 1 8rem}
  .row,.fields{align-items:stretch}
  .row>button,.row>.btn{flex:1 1 auto}
  footer{padding:.8rem .9rem}
}
@media(prefers-reduced-motion:reduce){*{transition:none!important;animation:none!important}}
</style></head><body>
<a class="skip" href="#main">Skip to main content</a>
<header class="topbar">
  <button class="brand" id="topForge" type="button" style="background:transparent;border:0;padding:0;text-align:left;cursor:pointer">
    <span class="brand-mark" aria-hidden="true"></span>
    <span><h1>Forge port (P07)</h1><p class="subtitle">Rust rules core · game-mode surfaces · clean-room fixtures · no JVM</p></span>
  </button>
  <div class="top-tabs" role="group" aria-label="Quick navigation">
    <button class="top-tab" id="topHome" type="button">Home</button>
    <button class="top-tab" id="topDecks" type="button">Deck Editor</button>
  </div>
</header>
<div class="layout">
<nav id="nav" aria-label="Forge modes" role="tablist" aria-orientation="vertical">
  <div class="navhead">Play Mode</div>
  <button role="tab" id="tab-constructed" data-tab="constructed" aria-controls="panel-constructed" aria-selected="true" tabindex="0">Constructed</button>
  <button role="tab" id="tab-limited" data-tab="limited" aria-controls="panel-limited" aria-selected="false" tabindex="-1">Limited</button>
  <button role="tab" id="tab-variants" data-tab="variants" aria-controls="panel-variants" aria-selected="false" tabindex="-1">Variants</button>
  <button role="tab" id="tab-planar" data-tab="planar" aria-controls="panel-planar" aria-selected="false" tabindex="-1">Planar Conquest</button>
  <div class="navhead">Quests &amp; Profile</div>
  <button role="tab" id="tab-quest" data-tab="quest" aria-controls="panel-quest" aria-selected="false" tabindex="-1">Quests</button>
  <button role="tab" id="tab-shop" data-tab="shop" aria-controls="panel-shop" aria-selected="false" tabindex="-1">Shop</button>
  <button role="tab" id="tab-tutorial" data-tab="tutorial" aria-controls="panel-tutorial" aria-selected="false" tabindex="-1">Tutorials</button>
  <button role="tab" id="tab-profile" data-tab="profile" aria-controls="panel-profile" aria-selected="false" tabindex="-1">Profile</button>
  <div class="navhead">Puzzles &amp; Gauntlets</div>
  <button role="tab" id="tab-puzzle" data-tab="puzzle" aria-controls="panel-puzzle" aria-selected="false" tabindex="-1">Puzzles</button>
  <button role="tab" id="tab-gauntlet" data-tab="gauntlet" aria-controls="panel-gauntlet" aria-selected="false" tabindex="-1">Gauntlets</button>
  <div class="navhead">Deck Editor &amp; Replay</div>
  <button role="tab" id="tab-decks" data-tab="decks" aria-controls="panel-decks" aria-selected="false" tabindex="-1">AI &amp; Decks</button>
  <button role="tab" id="tab-replay" data-tab="replay" aria-controls="panel-replay" aria-selected="false" tabindex="-1">Replay</button>
  <div class="navhead">Online Multiplayer</div>
  <button role="tab" id="tab-net" data-tab="net" aria-controls="panel-net" aria-selected="false" tabindex="-1">Net Rooms</button>
</nav>
<main id="main" tabindex="-1">
<section class="panel active" id="panel-constructed" role="tabpanel" aria-labelledby="tab-constructed">
  <div class="banner"><h2>Play Mode: Constructed</h2><p class="lede">Run a deterministic fixture duel through the embedded Rust rules core.</p></div>
  <div class="card"><h3>Duel scenarios</h3>
    <div class="fields">
      <div class="field"><label for="duelScenario">Scenario</label><select id="duelScenario"><option value="starter_duel">Starter Duel</option><option value="bolt_kill">Bolt Kill</option><option value="deck_duel">Deterministic Shuffle Duel</option></select></div>
      <div class="field"><label for="duelSeed">Seed</label><input id="duelSeed" type="number" value="1" min="0"></div>
      <button class="btn primary" id="duelRun" type="button">Run duel</button>
      <button class="btn" id="duelList" type="button">Refresh scenarios</button>
    </div>
    <p class="hint">Bolt Kill casts Lightning Bolt at Bob; Starter Duel plays a land, casts Grizzly Bears and attacks. Results are deterministic per seed.</p>
    <pre id="duelOut" role="status" aria-live="polite" tabindex="0" aria-label="Duel result">Choose a scenario and run a duel.</pre>
  </div>
</section>

<section class="panel" id="panel-profile" role="tabpanel" aria-labelledby="tab-profile">
  <div class="banner"><h2>Profile / Save</h2><p class="lede">Gold, achievements, collection and progression stored in SQLite under --data-dir.</p></div>
  <div class="card"><h3>Player profile</h3>
    <div class="row"><button class="btn primary" id="profileShow" type="button">Refresh profile</button><span class="muted">Exports/imports use the CLI or API paths.</span></div>
    <pre id="profileOut" role="status" aria-live="polite" tabindex="0" aria-label="Profile JSON">Loading…</pre>
  </div>
</section>

<section class="panel" id="panel-shop" role="tabpanel" aria-labelledby="tab-shop">
  <div class="banner"><h2>Shop: Gold &amp; Boosters</h2><p class="lede">Spend profile gold on starter, expert and premium boosters; unlocked packs award fixture cards.</p></div>
  <div class="card"><h3>Boosters</h3>
    <div class="fields">
      <div class="field"><label for="shopKind">Booster type</label><select id="shopKind"><option value="starter">Starter Booster</option><option value="expert">Expert Booster</option><option value="premium">Premium Booster</option></select></div>
      <button class="btn" id="shopShow" type="button">Refresh shop</button>
      <button class="btn primary" id="shopBuy" type="button">Buy booster</button>
      <button class="btn" id="shopOpen" type="button">Open booster</button>
    </div>
    <pre id="shopOut" role="status" aria-live="polite" tabindex="0" aria-label="Shop result">Buy and open a booster to inspect card unlocks.</pre>
  </div>
</section>

<section class="panel" id="panel-quest" role="tabpanel" aria-labelledby="tab-quest">
  <div class="banner"><h2>Quests: Chapters / Map / Events</h2><p class="lede">Event nodes unlock only when their prerequisite events are completed.</p></div>
  <div class="card"><h3>Quest map</h3>
    <div class="fields">
      <div class="field"><label for="questEvent">Event</label><select id="questEvent"><option value="event-1-1">event-1-1</option><option value="event-1-2">event-1-2</option><option value="event-2-1">event-2-1</option><option value="event-2-2">event-2-2</option></select></div>
      <button class="btn" id="questShow" type="button">Refresh quest map</button>
      <button class="btn primary" id="questWin" type="button">Complete event (win)</button>
      <button class="btn" id="questLoss" type="button">Complete event (loss)</button>
    </div>
    <pre id="questOut" role="status" aria-live="polite" tabindex="0" aria-label="Quest result">Complete events to unlock chapters and booster rewards.</pre>
  </div>
</section>

<section class="panel" id="panel-puzzle" role="tabpanel" aria-labelledby="tab-puzzle">
  <div class="banner"><h2>Puzzle Mode: Solve</h2><p class="lede">Preconstructed puzzles checked by the deterministic Rust rules core.</p></div>
  <div class="card"><h3>Puzzle solutions</h3>
    <div class="fields">
      <div class="field"><label for="puzzleId">Puzzle</label><select id="puzzleId"><option value="pz-bolt">pz-bolt</option><option value="pz-combat">pz-combat</option><option value="pz-growth">pz-growth</option></select></div>
      <button class="btn" id="puzzleShow" type="button">Refresh puzzles</button>
      <button class="btn" id="puzzleGet" type="button">Show puzzle</button>
      <button class="btn primary" id="puzzleCheck" type="button">Check solution</button>
    </div>
    <div class="field" style="margin-top:.55rem"><label for="puzzleActions">Actions JSON (fixture cards)</label>
    <textarea id="puzzleActions">[{"op":"cast","card":"Lightning Bolt","target":{"kind":"player","index":1}}]</textarea></div>
    <p class="hint">Solution check runs the rules core against the preconstructed puzzle and returns reward/achievement state.</p>
    <pre id="puzzleOut" role="status" aria-live="polite" tabindex="0" aria-label="Puzzle result">Submit a solution action sequence.</pre>
  </div>
</section>

<section class="panel" id="panel-tutorial" role="tabpanel" aria-labelledby="tab-tutorial">
  <div class="banner"><h2>Tutorial Campaigns / Scripted Lessons</h2><p class="lede">Each lesson validates the next scripted action and persists completion rewards.</p></div>
  <div class="card"><h3>Lessons</h3>
    <div class="fields">
      <div class="field"><label for="tutId">Lesson</label><select id="tutId"><option value="tut-1">tut-1</option><option value="tut-2">tut-2</option></select></div>
      <button class="btn" id="tutShow" type="button">Refresh lessons</button>
      <button class="btn primary" id="tutStart" type="button">Start lesson</button>
    </div>
    <div class="fields">
      <div class="field" style="flex:1 1 18rem"><label for="tutAction">Step action JSON</label><input id="tutAction" value='{"op":"play_land","card":"Forest"}' style="width:100%"></div>
      <button class="btn" id="tutStep" type="button">Send step action</button>
    </div>
    <pre id="tutOut" role="status" aria-live="polite" tabindex="0" aria-label="Tutorial result">Steps are validated against the scripted lesson definition.</pre>
  </div>
</section>

<section class="panel" id="panel-gauntlet" role="tabpanel" aria-labelledby="tab-gauntlet">
  <div class="banner"><h2>Gauntlets &amp; Tournaments</h2><p class="lede">Win every round for a trophy; a loss eliminates the run.</p></div>
  <div class="card"><h3>Gauntlet run</h3>
    <div class="fields">
      <div class="field"><label for="gauntletId">Gauntlet</label><select id="gauntletId"><option value="gauntlet-core">gauntlet-core</option><option value="gauntlet-limited">gauntlet-limited</option></select></div>
      <button class="btn" id="gauntletShow" type="button">Refresh gauntlets</button>
      <button class="btn primary" id="gauntletStart" type="button">Start run</button>
      <button class="btn" id="gauntletTrophies" type="button">Trophies</button>
    </div>
    <div class="fields">
      <div class="field"><label for="gauntletRun">Run id</label><input id="gauntletRun" placeholder="gr-1"></div>
      <button class="btn" id="gauntletWin" type="button">Play round (win)</button>
      <button class="btn" id="gauntletLoss" type="button">Play round (loss)</button>
    </div>
    <pre id="gauntletOut" role="status" aria-live="polite" tabindex="0" aria-label="Gauntlet result">Start a run to receive a run id.</pre>
  </div>
</section>

<section class="panel" id="panel-planar" role="tabpanel" aria-labelledby="tab-planar">
  <div class="banner"><h2>Planar Conquest Campaign</h2><p class="lede">Conquer a plane, move along adjacent edges, and take the final plane for the Planar Crown.</p></div>
  <div class="card"><h3>Campaign run</h3>
    <div class="fields">
      <div class="field"><label for="planarCampaign">Campaign</label><select id="planarCampaign"><option value="conquest-core">conquest-core</option></select></div>
      <button class="btn" id="planarShow" type="button">Refresh campaigns</button>
      <button class="btn primary" id="planarStart" type="button">Start campaign</button>
    </div>
    <div class="fields">
      <div class="field"><label for="planarRun">Run id</label><input id="planarRun" placeholder="pr-1"></div>
      <button class="btn" id="planarWin" type="button">Conquer plane (win)</button>
      <button class="btn" id="planarLoss" type="button">Attempt (loss)</button>
    </div>
    <div class="fields">
      <div class="field"><label for="planarTo">Adjacent plane</label><input id="planarTo" placeholder="plane-mountain"></div>
      <button class="btn" id="planarMove" type="button">Move to plane</button>
    </div>
    <pre id="planarOut" role="status" aria-live="polite" tabindex="0" aria-label="Planar conquest result">Start a campaign to see adjacent planes.</pre>
  </div>
</section>

<section class="panel" id="panel-variants" role="tabpanel" aria-labelledby="tab-variants">
  <div class="banner"><h2>Variants: Planechase / Archenemy / Vanguard / Commander</h2><p class="lede">Variant setup comes from embedded fixtures with deterministic seeds and roles.</p></div>
  <div class="card"><h3>Variant setup</h3>
    <div class="fields">
      <div class="field"><label for="variantId">Variant</label><select id="variantId"><option value="planechase">planechase</option><option value="archenemy">archenemy</option><option value="vanguard">vanguard</option><option value="commander">commander</option></select></div>
      <button class="btn" id="variantShow" type="button">Refresh variants</button>
      <button class="btn primary" id="variantStart" type="button">Start variant setup</button>
    </div>
    <div class="fields">
      <div class="field"><label for="variantPlayers">Players (comma-separated)</label><input id="variantPlayers" value="Alice,Bob"></div>
      <div class="field"><label for="variantAvatar">Vanguard avatar</label><input id="variantAvatar" value="av-sorin"></div>
      <div class="field"><label for="variantCommander">Commander</label><input id="variantCommander" value="cmd-kaalia"></div>
    </div>
    <pre id="variantOut" role="status" aria-live="polite" tabindex="0" aria-label="Variant setup result">Choose a variant and start setup.</pre>
  </div>
</section>

<section class="panel" id="panel-decks" role="tabpanel" aria-labelledby="tab-decks">
  <div class="banner"><h2>Deck Editor, Card Browser &amp; AI Deckbuilding</h2><p class="lede">Search fixture cards, generate a legal AI deck and inspect mana-curve/type stats.</p></div>
  <div class="card"><h3>Card catalog</h3>
    <div class="fields">
      <div class="field" style="flex:1 1 14rem"><label for="deckQ">Card search</label><input id="deckQ" placeholder="search cards" style="width:100%"></div>
      <button class="btn" id="cardsSearch" type="button">Search cards</button>
      <button class="btn" id="aiDifficulties" type="button">AI difficulty tiers</button>
    </div>
  </div>
  <div class="card"><h3>AI deck generation</h3>
    <div class="fields">
      <div class="field"><label for="deckColors">Colors</label><input id="deckColors" value="R,G"></div>
      <div class="field"><label for="deckFormat">Format</label><select id="deckFormat"><option value="constructed">constructed</option><option value="limited">limited</option></select></div>
      <div class="field"><label for="deckSeed">Seed</label><input id="deckSeed" type="number" value="7"></div>
      <button class="btn primary" id="deckGenerate" type="button">Generate deck</button>
    </div>
  </div>
  <div class="card"><h3>Saved decks</h3>
    <div class="fields">
      <div class="field"><label for="deckId">Deck id</label><input id="deckId" placeholder="dk-1"></div>
      <button class="btn" id="deckList" type="button">List decks</button>
      <button class="btn" id="deckStats" type="button">Deck stats</button>
    </div>
    <pre id="deckOut" role="status" aria-live="polite" tabindex="0" aria-label="Deck result">Search fixture cards or generate a deck.</pre>
  </div>
</section>

<section class="panel" id="panel-limited" role="tabpanel" aria-labelledby="tab-limited">
  <div class="banner"><h2>Limited: Booster Draft &amp; Sealed Deck</h2><p class="lede">Sealed pools and multi-seat drafts are deterministic from the seed.</p></div>
  <div class="grid2">
    <div class="card"><h3>Sealed Deck</h3>
      <div class="fields">
        <div class="field"><label for="sealedSeed">Seed</label><input id="sealedSeed" type="number" value="7"></div>
        <div class="field"><label for="sealedPacks">Packs</label><input id="sealedPacks" type="number" value="6" min="1" max="10"></div>
        <button class="btn primary" id="sealedRun" type="button">Open sealed pool</button>
      </div>
    </div>
    <div class="card"><h3>Booster Draft</h3>
      <div class="fields">
        <div class="field"><label for="draftSeed">Seed</label><input id="draftSeed" type="number" value="7"></div>
        <div class="field"><label for="draftSeats">Seats</label><input id="draftSeats" type="number" value="2" min="2"></div>
        <div class="field"><label for="draftPacks">Packs</label><input id="draftPacks" type="number" value="2" min="1"></div>
        <button class="btn primary" id="draftCreate" type="button">Create draft</button>
      </div>
      <div class="fields">
        <div class="field"><label for="draftId">Draft id</label><input id="draftId" placeholder="dr-1"></div>
        <div class="field"><label for="draftCard">Pick card</label><input id="draftCard" value="auto"></div>
        <button class="btn" id="draftPick" type="button">Pick</button>
        <button class="btn" id="draftStatus" type="button">Status</button>
      </div>
    </div>
  </div>
  <div class="card"><h3>Limited result</h3>
    <pre id="limitedOut" role="status" aria-live="polite" tabindex="0" aria-label="Limited result">Open a sealed pool or create a draft.</pre>
  </div>
</section>

<section class="panel" id="panel-replay" role="tabpanel" aria-labelledby="tab-replay">
  <div class="banner"><h2>Replay Viewer &amp; Game Log</h2><p class="lede">Replays are built from recorded game log events and export as JSON or JSONL.</p></div>
  <div class="card"><h3>Replays</h3>
    <div class="fields">
      <div class="field"><label for="replayId">Replay id</label><input id="replayId" placeholder="rp-1"></div>
      <button class="btn" id="replayList" type="button">List replays</button>
      <button class="btn primary" id="replayShow" type="button">Show replay</button>
    </div>
    <div class="fields">
      <div class="field"><label for="replaySession">Session id</label><input id="replaySession" placeholder="duel-1"></div>
      <div class="field"><label for="replayKind">Kind</label><input id="replayKind" value="duel"></div>
      <div class="field"><label for="replayTitle">Title</label><input id="replayTitle" value="Smoke replay"></div>
      <button class="btn" id="replayCreate" type="button">Create replay from log</button>
    </div>
    <pre id="replayOut" role="status" aria-live="polite" tabindex="0" aria-label="Replay result">List replays or build one from a recorded session.</pre>
  </div>
</section>

<section class="panel" id="panel-net" role="tabpanel" aria-labelledby="tab-net">
  <div class="banner"><h2>Multiplayer Net Rooms</h2><p class="lede">HTTP + WebSocket rooms share the same SQLite game state and chat log.</p></div>
  <div class="card"><h3>Rooms</h3>
    <div class="fields">
      <div class="field"><label for="netName">Room name</label><input id="netName" value="Smoke Room"></div>
      <div class="field"><label for="netHost">Host</label><input id="netHost" value="alice"></div>
      <button class="btn" id="netShow" type="button">List rooms</button>
      <button class="btn primary" id="netCreate" type="button">Create room</button>
    </div>
    <div class="fields">
      <div class="field"><label for="netRoom">Room id</label><input id="netRoom" placeholder="nr-1"></div>
      <div class="field"><label for="netUser">User</label><input id="netUser" value="bob"></div>
      <button class="btn" id="netJoin" type="button">Join room</button>
    </div>
    <div class="fields">
      <div class="field" style="flex:1 1 14rem"><label for="netMessage">Chat message</label><input id="netMessage" value="hello table" style="width:100%"></div>
      <button class="btn" id="netSend" type="button">Send chat</button>
    </div>
    <pre id="netOut" role="status" aria-live="polite" tabindex="0" aria-label="Net rooms result">Create a room to receive a room id.</pre>
  </div>
</section>
</main>
</div>
<footer>Provenance: embedded clean-room fixtures; Card-Forge/forge is a behavior reference only (GPL-3.0, no copied code/data, no Java runtime).<span id="bootStatus"></span></footer>
<script>
const $ = id => document.getElementById(id);
const out = (id, data) => { $(id).textContent = typeof data === 'string' ? data : JSON.stringify(data, null, 2); };
async function api(method, path, body){
  const opts = {method, headers:{}};
  if (body !== undefined){ opts.headers['Content-Type']='application/json'; opts.body=JSON.stringify(body); }
  const res = await fetch(path, opts);
  const text = await res.text();
  let data; try { data = JSON.parse(text); } catch(e){ data = text; }
  if (!res.ok) return {status: res.status, ...data};
  return data;
}
const tabs = Array.from(document.querySelectorAll('#nav [role="tab"]'));
const panels = Array.from(document.querySelectorAll('.panel'));
function selectTab(name, focus){
  tabs.forEach(btn => {
    const on = btn.dataset.tab === name;
    btn.classList.toggle('primary', on);
    btn.setAttribute('aria-selected', on ? 'true' : 'false');
    btn.tabIndex = on ? 0 : -1;
    if (on && focus) btn.focus();
  });
  panels.forEach(p => p.classList.toggle('active', p.id === 'panel-' + name));
}
tabs.forEach((btn, i) => {
  btn.addEventListener('click', () => selectTab(btn.dataset.tab));
  btn.addEventListener('keydown', e => {
    if (!['ArrowDown','ArrowRight','ArrowUp','ArrowLeft','Home','End'].includes(e.key)) return;
    e.preventDefault();
    let n = i;
    if (e.key === 'ArrowDown' || e.key === 'ArrowRight') n = (i + 1) % tabs.length;
    else if (e.key === 'ArrowUp' || e.key === 'ArrowLeft') n = (i - 1 + tabs.length) % tabs.length;
    else if (e.key === 'Home') n = 0;
    else n = tabs.length - 1;
    selectTab(tabs[n].dataset.tab, true);
  });
});
$('topForge').onclick = () => selectTab('constructed', true);
$('topHome').onclick = () => selectTab('profile', true);
$('topDecks').onclick = () => selectTab('decks', true);
$('duelList').onclick = async () => out('duelOut', await api('GET','/api/duels'));
$('duelRun').onclick = async () => out('duelOut', await api('POST','/api/duels/run',{scenario:$('duelScenario').value,seed:Number($('duelSeed').value)}));
$('profileShow').onclick = async () => out('profileOut', await api('GET','/api/profile'));
$('shopShow').onclick = async () => out('shopOut', await api('GET','/api/shop'));
$('shopBuy').onclick = async () => out('shopOut', await api('POST','/api/shop/buy',{kind:$('shopKind').value}));
$('shopOpen').onclick = async () => out('shopOut', await api('POST','/api/shop/open',{kind:$('shopKind').value}));
$('questShow').onclick = async () => out('questOut', await api('GET','/api/quest'));
$('questWin').onclick = async () => out('questOut', await api('POST',`/api/quest/events/${$('questEvent').value}/complete`,{result:'win'}));
$('questLoss').onclick = async () => out('questOut', await api('POST',`/api/quest/events/${$('questEvent').value}/complete`,{result:'loss'}));
$('puzzleShow').onclick = async () => out('puzzleOut', await api('GET','/api/puzzles'));
$('puzzleGet').onclick = async () => out('puzzleOut', await api('GET',`/api/puzzles/${$('puzzleId').value}`));
$('puzzleCheck').onclick = async () => { let actions; try { actions = JSON.parse($('puzzleActions').value); } catch(e){ return out('puzzleOut','invalid JSON: '+e); } out('puzzleOut', await api('POST',`/api/puzzles/${$('puzzleId').value}/check`,{actions})); };
$('tutShow').onclick = async () => out('tutOut', await api('GET','/api/tutorials'));
$('tutStart').onclick = async () => out('tutOut', await api('POST',`/api/tutorials/${$('tutId').value}/start`,{}));
$('tutStep').onclick = async () => { let action; try { action = JSON.parse($('tutAction').value); } catch(e){ return out('tutOut','invalid JSON: '+e); } out('tutOut', await api('POST',`/api/tutorials/${$('tutId').value}/step`,{action})); };
$('gauntletShow').onclick = async () => out('gauntletOut', await api('GET','/api/gauntlets'));
$('gauntletStart').onclick = async () => { const data = await api('POST',`/api/gauntlets/${$('gauntletId').value}/start`,{seed:1}); if (data && data.run_id) $('gauntletRun').value = data.run_id; out('gauntletOut', data); };
$('gauntletWin').onclick = async () => out('gauntletOut', await api('POST',`/api/gauntlet-runs/${$('gauntletRun').value}/play`,{result:'win'}));
$('gauntletLoss').onclick = async () => out('gauntletOut', await api('POST',`/api/gauntlet-runs/${$('gauntletRun').value}/play`,{result:'loss'}));
$('gauntletTrophies').onclick = async () => out('gauntletOut', await api('GET','/api/trophies'));
$('planarShow').onclick = async () => out('planarOut', await api('GET','/api/planar/campaigns'));
$('planarStart').onclick = async () => { const data = await api('POST',`/api/planar/campaigns/${$('planarCampaign').value}/start`,{seed:1}); if (data && data.run_id) $('planarRun').value = data.run_id; if (data && data.adjacent && data.adjacent.length) $('planarTo').value = data.adjacent[0]; out('planarOut', data); };
$('planarWin').onclick = async () => out('planarOut', await api('POST',`/api/planar-runs/${$('planarRun').value}/conquer`,{result:'win'}));
$('planarLoss').onclick = async () => out('planarOut', await api('POST',`/api/planar-runs/${$('planarRun').value}/conquer`,{result:'loss'}));
$('planarMove').onclick = async () => { const data = await api('POST',`/api/planar-runs/${$('planarRun').value}/move`,{to:$('planarTo').value}); if (data && data.adjacent && data.adjacent.length) $('planarTo').value = data.adjacent[0]; out('planarOut', data); };
$('variantShow').onclick = async () => out('variantOut', await api('GET','/api/variants'));
$('variantStart').onclick = async () => out('variantOut', await api('POST',`/api/variants/${$('variantId').value}/start`,{players:$('variantPlayers').value,avatar:$('variantAvatar').value,commander:$('variantCommander').value,seed:1}));
$('cardsSearch').onclick = async () => out('deckOut', await api('GET',`/api/cards?q=${encodeURIComponent($('deckQ').value)}`));
$('aiDifficulties').onclick = async () => out('deckOut', await api('GET','/api/ai/difficulties'));
$('deckGenerate').onclick = async () => { const data = await api('POST','/api/decks/generate',{name:'UI Deck',colors:$('deckColors').value,format:$('deckFormat').value,seed:Number($('deckSeed').value)}); if (data && data.id) $('deckId').value = data.id; out('deckOut', data); };
$('deckList').onclick = async () => out('deckOut', await api('GET','/api/decks'));
$('deckStats').onclick = async () => out('deckOut', await api('GET',`/api/decks/${$('deckId').value}/stats`));
$('sealedRun').onclick = async () => out('limitedOut', await api('POST','/api/limited/sealed',{seed:Number($('sealedSeed').value),packs:Number($('sealedPacks').value),pack_kind:'starter'}));
$('draftCreate').onclick = async () => { const data = await api('POST','/api/drafts',{seed:Number($('draftSeed').value),seats:Number($('draftSeats').value),packs:Number($('draftPacks').value)}); if (data && data.draft_id) $('draftId').value = data.draft_id; out('limitedOut', data); };
$('draftPick').onclick = async () => out('limitedOut', await api('POST',`/api/drafts/${$('draftId').value}/pick`,{seat:0,card:$('draftCard').value}));
$('draftStatus').onclick = async () => out('limitedOut', await api('GET',`/api/drafts/${$('draftId').value}`));
$('replayList').onclick = async () => out('replayOut', await api('GET','/api/replays'));
$('replayShow').onclick = async () => out('replayOut', await api('GET',`/api/replays/${$('replayId').value}`));
$('replayCreate').onclick = async () => { const data = await api('POST','/api/replays',{kind:$('replayKind').value,title:$('replayTitle').value,session:$('replaySession').value}); if (data && data.id) $('replayId').value = data.id; out('replayOut', data); };
$('netShow').onclick = async () => out('netOut', await api('GET','/api/net/rooms'));
$('netCreate').onclick = async () => { const data = await api('POST','/api/net/rooms',{name:$('netName').value,host:$('netHost').value}); if (data && data.id) $('netRoom').value = data.id; out('netOut', data); };
$('netJoin').onclick = async () => out('netOut', await api('POST',`/api/net/rooms/${$('netRoom').value}/join`,{user:$('netUser').value}));
$('netSend').onclick = async () => out('netOut', await api('POST',`/api/net/rooms/${$('netRoom').value}/messages`,{user:$('netUser').value,message:$('netMessage').value}));
selectTab('constructed');
$('profileShow').click();
$('bootStatus').textContent = ' · UI ready';
</script></body></html>"##;
