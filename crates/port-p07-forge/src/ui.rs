//! Embedded single-page HTML UI for P07 (served from the single binary).

pub const INDEX_HTML: &str = r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Forge port (P07)</title>
<style>
:root{--bg:#11131a;--panel:#1b1f2a;--line:#2d3344;--fg:#e8eaf2;--muted:#9aa3b8;--accent:#7c9cff}
*{box-sizing:border-box}body{margin:0;font-family:system-ui,sans-serif;background:var(--bg);color:var(--fg)}
header{padding:1rem 1.25rem;border-bottom:1px solid var(--line);display:flex;gap:1rem;align-items:baseline;flex-wrap:wrap}
h1{font-size:1.25rem;margin:0}h2{font-size:1rem;margin:0 0 .6rem}small,.muted{color:var(--muted)}
nav{display:flex;gap:.4rem;flex-wrap:wrap;padding:.75rem 1.25rem;border-bottom:1px solid var(--line)}
nav button,.btn{background:var(--panel);color:var(--fg);border:1px solid var(--line);border-radius:6px;padding:.45rem .7rem;cursor:pointer}
nav button:hover,.btn:hover{border-color:var(--accent)}button.primary{background:#2d3a66;border-color:var(--accent)}
main{padding:1rem 1.25rem;display:grid;gap:1rem;max-width:1100px}
.panel{display:none;background:var(--panel);border:1px solid var(--line);border-radius:8px;padding:1rem}
.panel.active{display:block}.row{display:flex;gap:.5rem;flex-wrap:wrap;align-items:center;margin:.45rem 0}
input,select,textarea{background:#12151e;color:var(--fg);border:1px solid var(--line);border-radius:6px;padding:.4rem .5rem}
input{min-width:9rem}textarea{width:100%;min-height:5rem}
pre{background:#0c0e14;border:1px solid var(--line);border-radius:6px;padding:.75rem;overflow:auto;max-height:22rem;white-space:pre-wrap}
label{font-size:.85rem;color:var(--muted)}.grid2{display:grid;grid-template-columns:1fr 1fr;gap:1rem}@media(max-width:800px){.grid2{grid-template-columns:1fr}}
</style></head><body>
<header><h1>Forge port (P07)</h1><small>Rust rules core · game-mode surfaces · clean-room fixtures · no JVM</small></header>
<nav id="nav">
<button data-tab="shop">Shop</button><button data-tab="quest">Quest</button><button data-tab="puzzle">Puzzle</button>
<button data-tab="tutorial">Tutorial</button><button data-tab="gauntlet">Gauntlet</button><button data-tab="planar">Planar Conquest</button>
<button data-tab="variants">Variants</button><button data-tab="decks">AI &amp; Decks</button><button data-tab="limited">Limited</button>
<button data-tab="replay">Replay</button><button data-tab="net">Net</button><button data-tab="profile">Profile</button>
</nav>
<main>
<section class="panel active" id="panel-profile"><h2>Profile / Save</h2>
<div class="row"><button class="btn primary" id="profileShow">Refresh profile</button><span class="muted">SQLite under --data-dir; exports/imports use the CLI or API paths.</span></div>
<pre id="profileOut">Loading…</pre></section>

<section class="panel" id="panel-shop"><h2>Gold &amp; Shop / Boosters</h2>
<div class="row"><button class="btn" id="shopShow">Refresh shop</button>
<select id="shopKind"><option value="starter">Starter Booster</option><option value="expert">Expert Booster</option><option value="premium">Premium Booster</option></select>
<button class="btn primary" id="shopBuy">Buy booster</button><button class="btn" id="shopOpen">Open booster</button></div>
<pre id="shopOut">Buy and open a booster to inspect card unlocks.</pre></section>

<section class="panel" id="panel-quest"><h2>Quest Chapters / Map / Events</h2>
<div class="row"><button class="btn" id="questShow">Refresh quest map</button>
<select id="questEvent"><option value="event-1-1">event-1-1</option><option value="event-1-2">event-1-2</option><option value="event-2-1">event-2-1</option><option value="event-2-2">event-2-2</option></select>
<button class="btn primary" id="questWin">Complete event (win)</button><button class="btn" id="questLoss">Complete event (loss)</button></div>
<pre id="questOut">Quest nodes unlock only when their prerequisite events are completed.</pre></section>

<section class="panel" id="panel-puzzle"><h2>Puzzle Mode</h2>
<div class="row"><button class="btn" id="puzzleShow">Refresh puzzles</button>
<select id="puzzleId"><option value="pz-bolt">pz-bolt</option><option value="pz-combat">pz-combat</option><option value="pz-growth">pz-growth</option></select></div>
<label for="puzzleActions">Actions JSON (fixture cards)</label>
<textarea id="puzzleActions">[{"op":"cast","card":"Lightning Bolt","target":{"kind":"player","index":1}}]</textarea>
<div class="row"><button class="btn primary" id="puzzleCheck">Check solution</button><button class="btn" id="puzzleGet">Show puzzle</button></div>
<pre id="puzzleOut">Solution check runs the deterministic Rust rules core against the preconstructed puzzle.</pre></section>

<section class="panel" id="panel-tutorial"><h2>Tutorial Campaigns / Scripted Lessons</h2>
<div class="row"><button class="btn" id="tutShow">Refresh lessons</button>
<select id="tutId"><option value="tut-1">tut-1</option><option value="tut-2">tut-2</option></select>
<button class="btn" id="tutStart">Start lesson</button></div>
<div class="row"><input id="tutAction" value='{"op":"play_land","card":"Forest"}'><button class="btn primary" id="tutStep">Send step action</button></div>
<pre id="tutOut">Steps are validated against the scripted lesson definition.</pre></section>

<section class="panel" id="panel-gauntlet"><h2>Gauntlet &amp; Tournaments</h2>
<div class="row"><button class="btn" id="gauntletShow">Refresh gauntlets</button>
<select id="gauntletId"><option value="gauntlet-core">gauntlet-core</option><option value="gauntlet-limited">gauntlet-limited</option></select>
<button class="btn primary" id="gauntletStart">Start run</button></div>
<div class="row"><input id="gauntletRun" placeholder="run id (gr-1)"><button class="btn" id="gauntletWin">Play round (win)</button><button class="btn" id="gauntletLoss">Play round (loss)</button><button class="btn" id="gauntletTrophies">Trophies</button></div>
<pre id="gauntletOut">Win every round for a trophy; a loss eliminates the run.</pre></section>

<section class="panel" id="panel-planar"><h2>Planar Conquest Campaign</h2>
<div class="row"><button class="btn" id="planarShow">Refresh campaigns</button>
<select id="planarCampaign"><option value="conquest-core">conquest-core</option></select>
<button class="btn primary" id="planarStart">Start campaign</button></div>
<div class="row"><input id="planarRun" placeholder="run id (pr-1)"><button class="btn" id="planarWin">Conquer current plane (win)</button><button class="btn" id="planarLoss">Attempt (loss)</button></div>
<div class="row"><input id="planarTo" placeholder="plane-mountain"><button class="btn" id="planarMove">Move to adjacent plane</button></div>
<pre id="planarOut">Conquer a plane, move along adjacent edges, and take the final plane.</pre></section>

<section class="panel" id="panel-variants"><h2>Game Variants</h2>
<div class="row"><button class="btn" id="variantShow">Refresh variants</button>
<select id="variantId"><option value="planechase">planechase</option><option value="archenemy">archenemy</option><option value="vanguard">vanguard</option><option value="commander">commander</option></select>
<button class="btn primary" id="variantStart">Start variant setup</button></div>
<div class="row"><input id="variantPlayers" value="Alice,Bob"><input id="variantAvatar" value="av-sorin"><input id="variantCommander" value="cmd-kaalia"></div>
<pre id="variantOut">Planechase, Archenemy, Vanguard and Commander setup comes from embedded fixtures.</pre></section>

<section class="panel" id="panel-decks"><h2>Deck Editor, Card Browser &amp; AI Deckbuilding</h2>
<div class="row"><input id="deckQ" placeholder="search cards"><button class="btn" id="cardsSearch">Search cards</button>
<button class="btn" id="aiDifficulties">AI difficulty tiers</button></div>
<div class="row"><input id="deckColors" value="R,G"><select id="deckFormat"><option value="constructed">constructed</option><option value="limited">limited</option></select>
<input id="deckSeed" value="7"><button class="btn primary" id="deckGenerate">Generate deck</button></div>
<div class="row"><input id="deckId" placeholder="deck id (dk-1)"><button class="btn" id="deckList">List decks</button><button class="btn" id="deckStats">Deck stats</button></div>
<pre id="deckOut">Search fixture cards, generate a legal AI deck and inspect mana-curve/type stats.</pre></section>

<section class="panel" id="panel-limited"><h2>Limited: Sealed &amp; Draft</h2>
<div class="grid2"><div><h2>Sealed</h2>
<div class="row"><input id="sealedSeed" value="7"><input id="sealedPacks" value="6" style="min-width:5rem"><button class="btn primary" id="sealedRun">Open sealed pool</button></div></div>
<div><h2>Draft</h2><div class="row"><input id="draftSeed" value="7"><input id="draftSeats" value="2" style="min-width:5rem"><input id="draftPacks" value="2" style="min-width:5rem"><button class="btn primary" id="draftCreate">Create draft</button></div>
<div class="row"><input id="draftId" placeholder="draft id (dr-1)"><input id="draftCard" value="auto" style="min-width:7rem"><button class="btn" id="draftPick">Pick</button><button class="btn" id="draftStatus">Status</button></div></div></div>
<pre id="limitedOut">Sealed and draft pool generation are deterministic from the seed.</pre></section>

<section class="panel" id="panel-replay"><h2>Replay Viewer &amp; Game Log</h2>
<div class="row"><button class="btn" id="replayList">List replays</button><input id="replayId" placeholder="rp-1"><button class="btn primary" id="replayShow">Show replay</button></div>
<div class="row"><input id="replaySession" placeholder="session id (duel-1)"><input id="replayKind" value="duel"><input id="replayTitle" value="Smoke replay"><button class="btn" id="replayCreate">Create replay from log</button></div>
<pre id="replayOut">Replays are built from recorded game log events and can also be exported via CLI/API.</pre></section>

<section class="panel" id="panel-net"><h2>Multiplayer Net Rooms</h2>
<div class="row"><button class="btn" id="netShow">List rooms</button><input id="netName" value="Smoke Room"><input id="netHost" value="alice"><button class="btn primary" id="netCreate">Create room</button></div>
<div class="row"><input id="netRoom" placeholder="room id (nr-1)"><input id="netUser" value="bob"><button class="btn" id="netJoin">Join room</button><input id="netMessage" value="hello table"><button class="btn" id="netSend">Send chat</button></div>
<pre id="netOut">HTTP + WebSocket rooms share the same SQLite game state and chat log.</pre></section>
</main>
<footer style="padding:1rem 1.25rem;color:var(--muted);font-size:.8rem">Provenance: embedded clean-room fixtures; Card-Forge/forge is a behavior reference only (GPL-3.0, no copied code/data, no Java runtime).<span id="bootStatus"></span></footer>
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
document.querySelectorAll('#nav button').forEach(btn => btn.addEventListener('click', () => {
  document.querySelectorAll('.panel').forEach(p => p.classList.remove('active'));
  document.querySelectorAll('#nav button').forEach(b => b.classList.remove('primary'));
  btn.classList.add('primary');
  $('panel-' + btn.dataset.tab).classList.add('active');
}));
$('nav').firstElementChild.classList.add('primary');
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
$('gauntletStart').onclick = async () => out('gauntletOut', await api('POST',`/api/gauntlets/${$('gauntletId').value}/start`,{seed:1}));
$('gauntletWin').onclick = async () => out('gauntletOut', await api('POST',`/api/gauntlet-runs/${$('gauntletRun').value}/play`,{result:'win'}));
$('gauntletLoss').onclick = async () => out('gauntletOut', await api('POST',`/api/gauntlet-runs/${$('gauntletRun').value}/play`,{result:'loss'}));
$('gauntletTrophies').onclick = async () => out('gauntletOut', await api('GET','/api/trophies'));
$('planarShow').onclick = async () => out('planarOut', await api('GET','/api/planar/campaigns'));
$('planarStart').onclick = async () => out('planarOut', await api('POST',`/api/planar/campaigns/${$('planarCampaign').value}/start`,{seed:1}));
$('planarWin').onclick = async () => out('planarOut', await api('POST',`/api/planar-runs/${$('planarRun').value}/conquer`,{result:'win'}));
$('planarLoss').onclick = async () => out('planarOut', await api('POST',`/api/planar-runs/${$('planarRun').value}/conquer`,{result:'loss'}));
$('planarMove').onclick = async () => out('planarOut', await api('POST',`/api/planar-runs/${$('planarRun').value}/move`,{to:$('planarTo').value}));
$('variantShow').onclick = async () => out('variantOut', await api('GET','/api/variants'));
$('variantStart').onclick = async () => out('variantOut', await api('POST',`/api/variants/${$('variantId').value}/start`,{players:$('variantPlayers').value,avatar:$('variantAvatar').value,commander:$('variantCommander').value,seed:1}));
$('cardsSearch').onclick = async () => out('deckOut', await api('GET',`/api/cards?q=${encodeURIComponent($('deckQ').value)}`));
$('aiDifficulties').onclick = async () => out('deckOut', await api('GET','/api/ai/difficulties'));
$('deckGenerate').onclick = async () => out('deckOut', await api('POST','/api/decks/generate',{name:'UI Deck',colors:$('deckColors').value,format:$('deckFormat').value,seed:Number($('deckSeed').value)}));
$('deckList').onclick = async () => out('deckOut', await api('GET','/api/decks'));
$('deckStats').onclick = async () => out('deckOut', await api('GET',`/api/decks/${$('deckId').value}/stats`));
$('sealedRun').onclick = async () => out('limitedOut', await api('POST','/api/limited/sealed',{seed:Number($('sealedSeed').value),packs:Number($('sealedPacks').value),pack_kind:'starter'}));
$('draftCreate').onclick = async () => out('limitedOut', await api('POST','/api/drafts',{seed:Number($('draftSeed').value),seats:Number($('draftSeats').value),packs:Number($('draftPacks').value)}));
$('draftPick').onclick = async () => out('limitedOut', await api('POST',`/api/drafts/${$('draftId').value}/pick`,{seat:0,card:$('draftCard').value}));
$('draftStatus').onclick = async () => out('limitedOut', await api('GET',`/api/drafts/${$('draftId').value}`));
$('replayList').onclick = async () => out('replayOut', await api('GET','/api/replays'));
$('replayShow').onclick = async () => out('replayOut', await api('GET',`/api/replays/${$('replayId').value}`));
$('replayCreate').onclick = async () => out('replayOut', await api('POST','/api/replays',{kind:$('replayKind').value,title:$('replayTitle').value,session:$('replaySession').value}));
$('netShow').onclick = async () => out('netOut', await api('GET','/api/net/rooms'));
$('netCreate').onclick = async () => out('netOut', await api('POST','/api/net/rooms',{name:$('netName').value,host:$('netHost').value}));
$('netJoin').onclick = async () => out('netOut', await api('POST',`/api/net/rooms/${$('netRoom').value}/join`,{user:$('netUser').value}));
$('netSend').onclick = async () => out('netOut', await api('POST',`/api/net/rooms/${$('netRoom').value}/messages`,{user:$('netUser').value,message:$('netMessage').value}));
$('profileShow').click();
$('bootStatus').textContent = ' · UI ready';
</script></body></html>"#;
