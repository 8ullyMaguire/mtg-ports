//! P01 — clean-room Scryfall-compatible API port.
//!
//! All card/set/catalog data comes from the user's supplied import or the
//! embedded fixture snapshot; this binary never fetches or scrapes Scryfall.

use anyhow::{Context, Result};
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Parser as ClapParser, Subcommand};
use port_core::{health_payload, open_db, record_provenance, resolve_data_dir, sha256_hex};
use rusqlite::{params, Connection};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const PORT_ID: &str = "p01-scryfall";
const MIGRATION: (&str, &str) = ("0001_init", include_str!("../migrations/0001_init.sql"));
const FIXTURE_CARDS: &str = include_str!("../fixtures/cards.jsonl");
const FIXTURE_SETS: &str = include_str!("../fixtures/sets.json");
const FIXTURE_CATALOGS: &str = include_str!("../fixtures/catalogs.json");
const FIXTURE_SYMBOLOGY: &str = include_str!("../fixtures/symbology.json");
const FIXTURE_RULINGS: &str = include_str!("../fixtures/rulings.json");
const FIXTURE_BULK: &str = include_str!("../fixtures/bulk-data.json");

const UI_HTML: &str = r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Scryfall port (local)</title>
<style>
:root{color-scheme:dark;--bg:#15111f;--bg2:#2b2540;--panel:#221b33;--ink:#f4f0ff;--muted:#b7b0d0;--gold:#e8d27a;--accent:#7cc4ff;--border:#443b64}*{box-sizing:border-box}
html{scroll-padding-top:1rem}body{margin:0;min-height:100vh;font-family:system-ui,-apple-system,"Segoe UI",sans-serif;color:var(--ink);background:radial-gradient(1000px 560px at 50% -5%,#302650 0%,var(--bg) 58%,#0e0b16 100%)}
a{color:var(--accent)}button,input,select{font:inherit}button{cursor:pointer}:focus-visible{outline:2px solid var(--accent);outline-offset:2px}
.skip{position:absolute;left:-9999px;top:.5rem;background:var(--gold);color:#171121;padding:.5rem .8rem;border-radius:6px;z-index:10}.skip:focus{left:1rem}
header{display:flex;align-items:center;justify-content:space-between;gap:1rem;padding:.9rem 1.5rem;border-bottom:1px solid rgba(255,255,255,.08)}
.brand{display:flex;align-items:center;gap:.6rem;font-weight:700;letter-spacing:.02em;white-space:nowrap}.mark{display:inline-grid;place-items:center;width:2rem;height:2rem;border-radius:50%;background:conic-gradient(from 40deg,#e8d27a,#b98cff,#7cc4ff,#e8d27a);color:#1b1628;font-weight:800}.pill{font-size:.72rem;padding:.15rem .5rem;border-radius:999px;background:rgba(124,196,255,.16);color:var(--accent);border:1px solid rgba(124,196,255,.35)}
.nav{display:flex;align-items:center;gap:.35rem}.navlink{border:0;background:transparent;color:var(--muted);padding:.35rem .55rem;border-radius:6px;font-size:.85rem}.navlink:hover{color:var(--ink);background:rgba(255,255,255,.07)}
main{max-width:1000px;margin:0 auto;padding:2.2rem 1.25rem 3.5rem;text-align:center}
.seal{width:112px;height:112px;margin:0 auto 1rem;border-radius:50%;display:grid;place-items:center;background:conic-gradient(from 220deg,#e8d27a,#b98cff,#7cc4ff,#e8d27a);box-shadow:0 0 0 5px #1a1428,0 0 0 8px rgba(232,210,122,.55),0 12px 35px rgba(0,0,0,.35)}.seal span{width:88px;height:88px;border-radius:50%;display:grid;place-items:center;background:radial-gradient(circle at 35% 30%,#302650,#171121 70%);color:var(--gold);font-size:2.4rem;font-weight:900;letter-spacing:-.04em}
h1{font-size:clamp(1.8rem,4vw,2.65rem);margin:0 0 .55rem;font-weight:800}.lead{color:var(--muted);max-width:37rem;margin:0 auto 1.7rem;line-height:1.5}
#s{display:flex;gap:.5rem;max-width:720px;margin:0 auto .9rem;background:#100d1a;border:1px solid rgba(232,210,122,.58);border-radius:10px;padding:.4rem;box-shadow:0 12px 35px rgba(0,0,0,.35)}#s input{flex:1;min-width:0;background:transparent;border:0;color:var(--ink);font-size:1rem;padding:.65rem .8rem;outline:none}#s input:focus-visible{outline:2px solid var(--accent);outline-offset:1px}#s input::placeholder{color:#8d86a6}#s button{font-weight:700;border:0;border-radius:7px;padding:.65rem 1.1rem;background:var(--gold);color:#1b1628}
.actions{display:flex;flex-wrap:wrap;justify-content:center;gap:.55rem;margin:0 auto .95rem;max-width:760px}.action-btn{border:1px solid #5c5574;background:#29233a;color:var(--ink);border-radius:8px;padding:.52rem .85rem;font-size:.86rem}.action-btn:hover{border-color:var(--gold);background:#342c49}
.examples{display:flex;flex-wrap:wrap;justify-content:center;gap:.5rem;margin:0 0 1.5rem}.examples button{font-size:.82rem;padding:.32rem .7rem;border-radius:8px;background:var(--bg2);color:var(--ink);border:1px solid var(--border)}.examples button:hover{border-color:var(--accent)}
.panel{max-width:820px;margin:0 auto 1.5rem;padding:1.1rem;border:1px solid var(--border);border-radius:12px;background:rgba(20,16,30,.85);text-align:left}.panel[hidden]{display:none}.panel-head{display:flex;justify-content:space-between;align-items:center;gap:1rem}.panel h2{margin:0;font-size:1.05rem}.close{border:1px solid var(--border);background:transparent;color:var(--muted);border-radius:6px;padding:.2rem .5rem;font-size:.78rem}
.adv{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:.7rem .9rem;margin-top:.9rem}.field{display:flex;flex-direction:column;gap:.28rem;font-size:.78rem;color:var(--muted)}.field input,.field select{border:1px solid var(--border);border-radius:6px;background:#100d1a;color:var(--ink);padding:.45rem .55rem;min-width:0}.adv-actions{grid-column:1/-1;display:flex;gap:.5rem;flex-wrap:wrap}.btn-gold{border:0;border-radius:6px;padding:.48rem .85rem;background:var(--gold);color:#1b1628;font-weight:700}.btn-line{border:1px solid var(--border);border-radius:6px;padding:.48rem .85rem;background:transparent;color:var(--ink)}
.guide{margin:.85rem 0 0;padding-left:1.1rem;line-height:1.6;color:var(--muted);font-size:.84rem}.guide code,code{color:var(--gold);font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-size:.82em}
.sets-list{list-style:none;margin:.8rem 0 0;padding:0;display:grid;gap:.42rem}.set-row{display:flex;justify-content:space-between;gap:1rem;align-items:center;border-bottom:1px solid rgba(255,255,255,.07);padding:.35rem 0}.set-link{border:1px solid transparent;background:transparent;color:var(--ink);padding:.2rem .3rem;text-align:left;border-radius:5px}.set-link:hover{border-color:var(--border);background:rgba(255,255,255,.05)}.set-code{color:var(--gold);font-family:ui-monospace,monospace;margin-right:.35rem}.set-meta{color:var(--muted);font-size:.75rem;white-space:nowrap}.random-wrap{margin-top:.8rem}
.status{color:var(--muted);font-size:.85rem;min-height:1.2em;margin:0 0 1rem}.grid{display:grid;grid-template-columns:repeat(auto-fill,minmax(230px,1fr));gap:1rem;text-align:left}.card{background:linear-gradient(180deg,var(--panel),#1c162d);border:1px solid var(--border);border-radius:12px;padding:1rem;box-shadow:0 8px 20px rgba(0,0,0,.22)}.card h2{margin:0 0 .25rem;font-size:1rem}.mana{float:right;color:var(--gold);font-weight:700;font-size:.85rem}.type{color:var(--muted);font-size:.8rem;margin:.15rem 0 .5rem}.oracle{font-size:.84rem;line-height:1.45;white-space:pre-wrap}.meta{margin-top:.7rem;font-size:.72rem;color:var(--muted);display:flex;justify-content:space-between;gap:.4rem}.set{border-top:1px solid rgba(255,255,255,.08);margin-top:.7rem;padding-top:.55rem;font-size:.72rem;color:var(--muted)}
details{max-width:760px;margin:2rem auto 0;text-align:left;color:var(--muted)}pre{background:#0d0a15;border:1px solid var(--border);border-radius:8px;padding:.8rem;overflow:auto;max-height:18rem;color:#d9d2ee;font-size:.75rem}
.site-foot{margin-top:3rem;padding-top:1.5rem;border-top:1px solid rgba(255,255,255,.08);color:#c7c0da;font-size:.75rem;text-align:left}.foot-grid{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:1.2rem}.foot-col h2{font-size:.7rem;letter-spacing:.1em;text-transform:uppercase;color:var(--gold);margin:0 0 .45rem}.foot-col ul{list-style:none;margin:0;padding:0;display:grid;gap:.3rem}.foot-col a,.foot-col button{color:#c7c0da;text-decoration:none;background:transparent;border:0;padding:0;text-align:left;font-size:.75rem}.foot-col a:hover,.foot-col button:hover{color:var(--ink);text-decoration:underline}.legal{margin-top:1.2rem;line-height:1.5;color:#a49db8}
@media(max-width:680px){header{padding:.75rem 1rem}.nav{display:none}.seal{width:92px;height:92px}.seal span{width:70px;height:70px;font-size:1.9rem}main{padding:1.5rem 1rem 2.5rem}#s{flex-direction:column}#s button{width:100%}.adv{grid-template-columns:1fr}.foot-grid{grid-template-columns:1fr}.set-row{align-items:flex-start;flex-direction:column;gap:.1rem}.set-meta{white-space:normal}}
</style>
</head>
<body>
<a class="skip" href="#main">Skip to main content</a>
<header>
  <div class="brand"><span class="mark" aria-hidden="true">S</span>Scryfall <span class="pill">local port</span></div>
  <nav class="nav" aria-label="Primary">
    <button type="button" class="navlink" data-action="search">Search</button>
    <button type="button" class="navlink" data-action="sets" aria-controls="sets-panel" aria-expanded="false">Cards</button>
    <button type="button" class="navlink" data-action="sets" aria-controls="sets-panel" aria-expanded="false">Sets</button>
    <button type="button" class="navlink" data-action="syntax" aria-controls="syntax-panel" aria-expanded="false">Syntax</button>
    <button type="button" class="navlink" data-action="random" aria-controls="random-panel" aria-expanded="false">Random</button>
  </nav>
</header>
<main id="main">
  <div class="seal" aria-hidden="true"><span>S</span></div>
  <h1>Search Magic cards, locally</h1>
  <p class="lead">Clean-room Scryfall API port. Search the committed card fixture with Scryfall query syntax; nothing is fetched from the network.</p>
  <form id="s" role="search">
    <input name="q" aria-label="Card search query" placeholder="name:darkhold or set:mdd">
    <button type="submit">Find cards</button>
  </form>
  <div class="actions" role="group" aria-label="Card tools">
    <button type="button" class="action-btn" data-action="advanced" aria-controls="advanced-panel" aria-expanded="false">Advanced Search</button>
    <button type="button" class="action-btn" data-action="syntax" aria-controls="syntax-panel" aria-expanded="false">Syntax Guide</button>
    <button type="button" class="action-btn" data-action="sets" aria-controls="sets-panel" aria-expanded="false">All Sets</button>
    <button type="button" class="action-btn" data-action="random" aria-controls="random-panel" aria-expanded="false">Random Card</button>
  </div>
  <div class="examples" aria-label="Example searches">
    <button type="button" data-q="set:mdd">set:mdd</button>
    <button type="button" data-q="name:darkhold">name:darkhold</button>
    <button type="button" data-q="Abrupt Decay">Abrupt Decay</button>
  </div>
  <section id="advanced-panel" class="panel" hidden aria-labelledby="advanced-title">
    <div class="panel-head"><h2 id="advanced-title">Advanced Search</h2><button type="button" class="close" data-close>Close</button></div>
    <form id="adv" class="adv">
      <label class="field">Card name<input id="adv-name" name="name" placeholder="Darkhold"></label>
      <label class="field">Type line<input id="adv-type" name="type" placeholder="Artifact"></label>
      <label class="field">Rules text<input id="adv-oracle" name="oracle" placeholder="draw a card"></label>
      <label class="field">Colour identity<input id="adv-color" name="color" placeholder="wb"></label>
      <label class="field">Set code<input id="adv-set" name="set" placeholder="mdd"></label>
      <label class="field">Legal format
        <select id="adv-legal" name="legal">
          <option value="">Any format</option>
          <option value="standard">Standard</option>
          <option value="modern">Modern</option>
          <option value="legacy">Legacy</option>
          <option value="vintage">Vintage</option>
          <option value="commander">Commander</option>
          <option value="pioneer">Pioneer</option>
          <option value="pauper">Pauper</option>
        </select>
      </label>
      <label class="field">Minimum mana value<input id="adv-cmc-min" name="cmc_min" type="number" min="0" step="1" placeholder="0"></label>
      <label class="field">Maximum mana value<input id="adv-cmc-max" name="cmc_max" type="number" min="0" step="1" placeholder="10"></label>
      <div class="adv-actions">
        <button type="submit" class="btn-gold">Build and search</button>
        <button type="reset" class="btn-line">Clear filters</button>
      </div>
    </form>
  </section>
  <section id="syntax-panel" class="panel" hidden aria-labelledby="syntax-title">
    <div class="panel-head"><h2 id="syntax-title">Syntax Guide</h2><button type="button" class="close" data-close>Close</button></div>
    <p class="lead" style="margin:0;max-width:none">This local port implements a clean-room subset of Scryfall-style query grammar over the committed fixture. Combine terms with spaces (AND), <code>or</code> (OR), <code>-</code> (negation) and parentheses.</p>
    <ul class="guide">
      <li><code>name:darkhold</code> — card name contains; quote phrases: <code>name:"Abrupt Decay"</code></li>
      <li><code>type:land</code>, <code>type:artifact</code> — type line contains.</li>
      <li><code>oracle:draw</code>, <code>oracle:"draw a card"</code> — rules text contains.</li>
      <li><code>color:wb</code> — card contains all listed colours; <code>color_identity:wu</code> — colour identity.</li>
      <li><code>set:mdd</code>, <code>set:gk1</code> — exact set code.</li>
      <li><code>rarity:mythic</code>, <code>cmc&lt;=3</code>, <code>price&lt;1</code> — numeric comparisons: <code>&lt;</code>, <code>&lt;=</code>, <code>=</code>, <code>!=</code>, <code>&gt;</code>, <code>&gt;=</code>.</li>
      <li><code>legal:modern</code>, <code>legal:commander</code>, <code>legal:legacy</code> — legal or restricted in that format.</li>
      <li><code>is:foil</code>, <code>is:reprint</code>, <code>is:promo</code>, <code>is:digital</code> — fixture flags.</li>
    </ul>
  </section>
  <section id="sets-panel" class="panel" data-workflow=sets-panel hidden aria-labelledby="sets-title">
    <div class="panel-head"><h2 id="sets-title">All Sets</h2><button type="button" class="close" data-close>Close</button></div>
    <p class="lead" style="margin:.35rem 0 0;max-width:none;font-size:.8rem">Sets embedded in the local fixture. Choose a set to search its cards.</p>
    <ul id="set-list" class="sets-list"></ul>
  </section>
  <section id="random-panel" class="panel" hidden aria-labelledby="random-title">
    <div class="panel-head"><h2 id="random-title">Random Card</h2><button type="button" class="close" data-close>Close</button></div>
    <div id="random-card" class="random-wrap"></div>
  </section>
  <p id="status" class="status" role="status" aria-live="polite"></p>
  <div id="cards" class="grid"></div>
  <details><summary>Raw JSON response</summary><pre id="out">No query yet.</pre></details>
  <footer class="site-foot">
    <div class="foot-grid">
      <div class="foot-col"><h2>Cards</h2><ul>
        <li><button type="button" data-action="advanced">Advanced Search</button></li>
        <li><button type="button" data-action="syntax">Syntax Guide</button></li>
        <li><button type="button" data-action="sets">All Sets</button></li>
        <li><button type="button" data-action="random">Random Card</button></li>
      </ul></div>
      <div class="foot-col"><h2>Local API</h2><ul>
        <li><a href="/sets">/sets</a></li><li><a href="/symbology">/symbology</a></li>
        <li><a href="/catalog/rarities">/catalog/rarities</a></li><li><a href="/bulk-data">/bulk-data</a></li>
      </ul></div>
      <div class="foot-col"><h2>Port</h2><ul>
        <li><a href="/healthz">/healthz</a></li><li><a href="/cards/migrations">/cards/migrations</a></li>
        <li><a href="/prices">/prices</a></li><li><a href="/cards/random">/cards/random</a></li>
      </ul></div>
    </div>
    <p class="legal">Card names and Magic: The Gathering are trademarks of Wizards of the Coast. Not affiliated with or endorsed by Wizards. Local fixture only; no scraping.</p>
  </footer>
</main>
<script>
const out=document.getElementById('out');
const cardsEl=document.getElementById('cards');
const statusEl=document.getElementById('status');
const panels=['advanced','syntax','sets','random'];
function esc(s){return String(s==null?'':s).replace(/[&<>"']/g,function(c){return {'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c];});}
function cardHtml(c){return '<article class="card"><span class="mana">'+esc((c.mana_cost||'').replace(/[{}]/g,''))+'</span><h2>'+esc(c.name)+'</h2><div class="type">'+esc(c.type_line||'')+'</div><div class="oracle">'+esc(c.oracle_text||'')+'</div><div class="meta"><span>'+esc(c.rarity||'')+'</span><span>'+esc(c.colors?c.colors.join(''):'')+'</span></div><div class="set">'+esc(c.set_name||c.set||'')+' · '+esc(c.set||'')+'</div></article>';}
async function run(q){
  statusEl.textContent='Searching…';cardsEl.innerHTML='';
  try{
    const r=await fetch('/cards/search?q='+encodeURIComponent(q));
    const data=await r.json();out.textContent=JSON.stringify(data,null,2);
    if(!r.ok){statusEl.textContent='Error: '+(data.details||data.code||r.status);return;}
    const rows=data.data||[];
    statusEl.textContent=rows.length?rows.length+(rows.length===1?' card':' cards')+' found'+(data.total_cards>rows.length?' (showing '+rows.length+' of '+data.total_cards+')':''):'No cards found for '+q;
    cardsEl.innerHTML=rows.map(cardHtml).join('');
  }catch(e){statusEl.textContent='Search failed: '+e.message;}
}
function setExpanded(action,on){document.querySelectorAll('[data-action="'+action+'"]').forEach(b=>{if(b.hasAttribute('aria-controls'))b.setAttribute('aria-expanded',String(on));});}
function showPanel(name){
  panels.forEach(p=>{const el=document.getElementById(p+'-panel');if(el)el.hidden=(p!==name);setExpanded(p,p===name);});
  if(name==='sets')loadSets();
  if(name==='random')loadRandom();
  if(name==='advanced'){const n=document.getElementById('adv-name');if(n)n.focus();}
  if(name==='syntax'){const h=document.getElementById('syntax-title');if(h)h.focus&&h.focus();}
}
async function loadSets(){
  const list=document.getElementById('set-list');list.innerHTML='<li>Loading sets…</li>';
  try{const r=await fetch('/sets');const data=await r.json();const rows=data.data||[];
    list.innerHTML=rows.map(s=>'<li class="set-row"><button type="button" class="set-link" data-set-code="'+esc(s.code)+'"><span class="set-code">'+esc(String(s.code||'').toUpperCase())+'</span>'+esc(s.name||'')+'</button><span class="set-meta">'+esc(s.released_at||'')+' · '+esc(String(s.card_count==null?'':s.card_count))+' cards</span></li>').join('')||'<li>No sets.</li>';
  }catch(e){list.innerHTML='<li>Could not load sets: '+esc(e.message)+'</li>';}
}
async function loadRandom(){
  const box=document.getElementById('random-card');box.innerHTML='Loading a random card…';
  try{const r=await fetch('/cards/random');const data=await r.json();out.textContent=JSON.stringify(data,null,2);if(!r.ok){box.innerHTML='Could not pick a random card: '+esc(data.details||data.code||r.status);return;}box.innerHTML=cardHtml(data);}
  catch(e){box.innerHTML='Could not pick a random card: '+esc(e.message);}
}
function qval(v){v=String(v).replace(/"/g,'').trim();return /\\s/.test(v)?'"'+v+'"':v;}
document.getElementById('s').onsubmit=e=>{e.preventDefault();const q=new FormData(e.target).get('q')||'';showPanel('');run(q);};
document.getElementById('adv').onsubmit=e=>{
  e.preventDefault();const f=new FormData(e.target);const parts=[];
  if((f.get('name')||'').trim())parts.push('name:'+qval(f.get('name')));
  if((f.get('type')||'').trim())parts.push('type:'+qval(f.get('type')));
  if((f.get('oracle')||'').trim())parts.push('oracle:'+qval(f.get('oracle')));
  if((f.get('color')||'').trim())parts.push('color:'+String(f.get('color')).replace(/\\s+/g,''));
  if((f.get('set')||'').trim())parts.push('set:'+String(f.get('set')).trim().toLowerCase());
  if((f.get('legal')||'').trim())parts.push('legal:'+String(f.get('legal')).trim().toLowerCase());
  if((f.get('cmc_min')||'').trim())parts.push('cmc>='+String(f.get('cmc_min')).trim());
  if((f.get('cmc_max')||'').trim())parts.push('cmc<='+String(f.get('cmc_max')).trim());
  if(!parts.length){statusEl.textContent='Choose at least one advanced filter.';return;}
  const q=parts.join(' ');document.querySelector('#s input').value=q;showPanel('');run(q);
};
document.getElementById('adv').onreset=()=>{statusEl.textContent='';};
document.addEventListener('click',e=>{
  const close=e.target.closest('[data-close]');if(close){showPanel('');return;}
  const setBtn=e.target.closest('[data-set-code]');
  if(setBtn){const q='set:'+setBtn.dataset.setCode;document.querySelector('#s input').value=q;showPanel('');run(q);document.getElementById('s').scrollIntoView({behavior:'smooth',block:'start'});return;}
  const actionBtn=e.target.closest('[data-action]');
  if(actionBtn){const a=actionBtn.dataset.action;if(a==='search'){document.querySelector('#s input').focus();document.getElementById('s').scrollIntoView({behavior:'smooth',block:'start'});}else showPanel(a);return;}
  const chip=e.target.closest('[data-q]');
  if(chip){const q=chip.dataset.q;document.querySelector('#s input').value=q;showPanel('');run(q);}
});
run('set:mdd');
</script>
</body>
</html>"##;

type Db = Arc<Mutex<Connection>>;

#[derive(ClapParser)]
#[command(name = "port-p01-scryfall", version, about = "Local clean-room Scryfall-compatible card API")]
struct Cli {
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
    #[arg(long, global = true)]
    headless: bool,
    #[arg(long, global = true)]
    import: Option<PathBuf>,
    #[arg(long, global = true)]
    export: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    Serve {
        #[arg(long, default_value = "127.0.0.1:18101")]
        addr: String,
    },
    Search {
        q: String,
        #[arg(long, default_value = "cards")]
        unique: String,
        #[arg(long, default_value = "name")]
        order: String,
        #[arg(long, default_value = "auto")]
        dir: String,
        #[arg(long, default_value_t = 1)]
        page: u32,
    },
    Card { id: String },
    Named {
        #[arg(long)]
        exact: Option<String>,
        #[arg(long)]
        fuzzy: Option<String>,
    },
    Autocomplete { q: String },
    Set { code: String },
    Catalog { name: String },
    Sets,
    Symbology,
    Rulings { id: String },
    Legalities { id: String },
    BulkData,
    Collection { file: PathBuf },
    Export { file: PathBuf },
}

fn main() {
    if let Err(err) = run() {
        eprintln!("error: {err:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    let data_dir = resolve_data_dir(PORT_ID, cli.data_dir.as_deref())?;
    let mut conn = open_db(&data_dir, &[MIGRATION])?;
    seed_if_empty(&mut conn, &data_dir)?;
    if let Some(path) = &cli.import {
        import_file(&mut conn, &data_dir, path)?;
    }
    if let Some(path) = &cli.export {
        export_file(&conn, path)?;
    }
    let db: Db = Arc::new(Mutex::new(conn));
    match cli.command.unwrap_or(Command::Serve { addr: "127.0.0.1:18101".into() }) {
        Command::Serve { addr } => {
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(async move {
                let app = router(db);
                let listener = tokio::net::TcpListener::bind(&addr).await?;
                eprintln!("port-p01-scryfall listening on http://{addr}");
                axum::serve(listener, app).await?;
                Ok::<(), anyhow::Error>(())
            })?;
        }
        Command::Search { q, unique, order, dir, page } => {
            let req = SearchRequest { q, unique, order, dir, page };
            print_json(&api_anyhow(search(&db, &req))?);
        }
        Command::Card { id } => print_json(&api_anyhow(card_response(&db, &id))?),
        Command::Named { exact, fuzzy } => {
            if exact.is_some() == fuzzy.is_some() {
                anyhow::bail!("exactly one of --exact or --fuzzy is required");
            }
            let name = exact.or(fuzzy).unwrap();
            print_json(&api_anyhow(named_response(&db, &name))?);
        }
        Command::Autocomplete { q } => print_json(&api_anyhow(autocomplete(&db, &q))?),
        Command::Set { code } => print_json(&api_anyhow(set_response(&db, &code))?),
        Command::Catalog { name } => print_json(&api_anyhow(catalog_response(&db, &name))?),
        Command::Sets => print_json(&api_anyhow(sets_response(&db))?),
        Command::Symbology => print_json(&api_anyhow(symbology_response(&db))?),
        Command::Rulings { id } => print_json(&api_anyhow(rulings_response(&db, &id))?),
        Command::Legalities { id } => print_json(&api_anyhow(legalities_response(&db, &id))?),
        Command::BulkData => print_json(&api_anyhow(bulk_response(&db))?),
        Command::Collection { file } => {
            let raw = std::fs::read_to_string(&file)?;
            let body: Value = serde_json::from_str(&raw)?;
            print_json(&api_anyhow(collection_response(&db, &body))?);
        }
        Command::Export { file } => export_file(&db.lock().unwrap(), &file)?,
    }
    Ok(())
}

fn print_json(value: &Value) {
    println!("{}", serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".into()));
}

fn seed_if_empty(conn: &mut Connection, data_dir: &Path) -> Result<()> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))?;
    if count == 0 {
        let mut imported = 0usize;
        for line in FIXTURE_CARDS.lines().filter(|l| !l.trim().is_empty()) {
            let card: Value = serde_json::from_str(line)?;
            upsert_card(conn, &card)?;
            imported += 1;
        }
        for set_value in serde_json::from_str::<Vec<Value>>(FIXTURE_SETS)? {
            upsert_set(conn, &set_value)?;
        }
        for (name, values) in serde_json::from_str::<Map<String, Value>>(FIXTURE_CATALOGS)? {
            conn.execute(
                "INSERT OR REPLACE INTO catalogs(name, data) VALUES (?1, ?2)",
                params![name, values.to_string()],
            )?;
        }
        for value in serde_json::from_str::<Vec<Value>>(FIXTURE_SYMBOLOGY)? {
            let symbol = value.get("symbol").and_then(|v| v.as_str()).unwrap_or("").to_string();
            conn.execute(
                "INSERT OR REPLACE INTO symbology(symbol, data) VALUES (?1, ?2)",
                params![symbol, value.to_string()],
            )?;
        }
        for (card_id, entries) in serde_json::from_str::<Map<String, Value>>(FIXTURE_RULINGS)? {
            if let Some(list) = entries.as_array() {
                for entry in list {
                    conn.execute(
                        "INSERT INTO rulings(card_id, data) VALUES (?1, ?2)",
                        params![card_id, entry.to_string()],
                    )?;
                }
            }
        }
        for value in serde_json::from_str::<Vec<Value>>(FIXTURE_BULK)? {
            let id = value.get("id").and_then(|v| v.as_str()).unwrap_or("bulk").to_string();
            conn.execute(
                "INSERT OR REPLACE INTO bulk_data(id, data) VALUES (?1, ?2)",
                params![id, value.to_string()],
            )?;
        }
        let digest = sha256_hex(FIXTURE_CARDS.as_bytes());
        conn.execute(
            "INSERT INTO imports(source, sha256, bytes) VALUES (?1, ?2, ?3)",
            params!["embedded:fixtures/cards.jsonl", digest, FIXTURE_CARDS.len() as i64],
        )?;
        record_provenance(data_dir, "embedded:fixtures/cards.jsonl", &digest, FIXTURE_CARDS.len())?;
        conn.execute(
            "INSERT OR REPLACE INTO meta(key, value) VALUES ('fixture_cards', ?1)",
            params![imported.to_string()],
        )?;
    }
    Ok(())
}

fn import_file(conn: &mut Connection, data_dir: &Path, path: &Path) -> Result<()> {
    let raw = std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    let digest = sha256_hex(raw.as_bytes());
    let cards: Vec<Value> = if raw.trim_start().starts_with('[') {
        serde_json::from_str(&raw)?
    } else {
        raw.lines().filter(|l| !l.trim().is_empty()).map(serde_json::from_str).collect::<std::result::Result<_, _>>()?
    };
    let mut count = 0usize;
    for card in cards {
        if card.get("object").and_then(|v| v.as_str()) == Some("card") {
            upsert_card(conn, &card)?;
            if let Some(set_value) = set_from_card(&card) {
                upsert_set(conn, &set_value)?;
            }
            count += 1;
        }
    }
    conn.execute(
        "INSERT INTO imports(source, sha256, bytes) VALUES (?1, ?2, ?3)",
        params![format!("file:{}", path.display()), digest, raw.len() as i64],
    )?;
    record_provenance(data_dir, &format!("file:{}", path.display()), &digest, raw.len())?;
    eprintln!("imported {count} cards from {}", path.display());
    Ok(())
}

fn export_file(conn: &Connection, path: &Path) -> Result<()> {
    let mut stmt = conn.prepare("SELECT data FROM cards ORDER BY set_code, collector_number, id")?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
    let mut out = String::new();
    let mut count = 0usize;
    for row in rows {
        out.push_str(&row?);
        out.push('\n');
        count += 1;
    }
    std::fs::write(path, out)?;
    eprintln!("exported {count} cards to {}", path.display());
    Ok(())
}

fn upsert_card(conn: &Connection, card: &Value) -> Result<()> {
    let id = card.get("id").and_then(|v| v.as_str()).context("card missing id")?;
    let oracle_id = card.get("oracle_id").and_then(|v| v.as_str());
    let name = card.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let set_code = card.get("set").and_then(|v| v.as_str());
    let collector_number = card.get("collector_number").and_then(|v| v.as_str());
    let lang = card.get("lang").and_then(|v| v.as_str());
    let rarity = card.get("rarity").and_then(|v| v.as_str());
    let type_line = card.get("type_line").and_then(|v| v.as_str());
    let oracle_text = card.get("oracle_text").and_then(|v| v.as_str());
    let mana_cost = card.get("mana_cost").and_then(|v| v.as_str());
    let cmc = card.get("cmc").and_then(|v| v.as_f64());
    let colors = compact_json(card.get("colors"));
    let color_identity = compact_json(card.get("color_identity"));
    let legalities = compact_json(card.get("legalities"));
    let prices = compact_json(card.get("prices"));
    conn.execute(
        "INSERT OR REPLACE INTO cards
         (id, oracle_id, name, set_code, collector_number, lang, rarity, type_line, oracle_text, mana_cost, cmc, colors, color_identity, legalities, prices, data)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
        params![id, oracle_id, name, set_code, collector_number, lang, rarity, type_line, oracle_text, mana_cost, cmc, colors, color_identity, legalities, prices, card.to_string()],
    )?;
    Ok(())
}

fn compact_json(value: Option<&Value>) -> String {
    value.map(|v| v.to_string()).unwrap_or_else(|| "null".into())
}

fn set_from_card(card: &Value) -> Option<Value> {
    let code = card.get("set")?.as_str()?;
    Some(json!({
        "object": "set", "id": card.get("set_id"), "code": code,
        "name": card.get("set_name"), "set_type": card.get("set_type"),
        "released_at": card.get("released_at"), "card_count": 0,
        "digital": card.get("digital").and_then(|v| v.as_bool()).unwrap_or(false),
        "foil_only": false, "icon_svg_uri": null,
        "scryfall_uri": card.get("scryfall_set_uri"), "uri": card.get("set_uri")
    }))
}

fn upsert_set(conn: &Connection, set_value: &Value) -> Result<()> {
    let code = set_value.get("code").and_then(|v| v.as_str()).unwrap_or("unknown");
    let id = set_value.get("id").and_then(|v| v.as_str());
    conn.execute(
        "INSERT OR IGNORE INTO sets(code, id, data) VALUES (?1, ?2, ?3)",
        params![code, id, set_value.to_string()],
    )?;
    Ok(())
}

fn db_err_status(message: impl Into<String>) -> (StatusCode, Json<Value>) {
    (StatusCode::INTERNAL_SERVER_ERROR, Json(error_json(500, "internal_error", &message.into())))
}

fn error_json(status: u16, code: &str, details: &str) -> Value {
    json!({"object": "error", "code": code, "status": status, "details": details})
}

type ApiResult = std::result::Result<Value, (StatusCode, Json<Value>)>;

fn api_anyhow(result: ApiResult) -> Result<Value> {
    result.map_err(|(status, Json(value))| anyhow::anyhow!("HTTP {}: {}", status.as_u16(), value))
}

fn card_row_to_json(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let data: String = row.get(0)?;
    Ok(serde_json::from_str(&data).unwrap_or(Value::Null))
}

fn all_cards(db: &Db) -> std::result::Result<Vec<Value>, (StatusCode, Json<Value>)> {
    let conn = db.lock().map_err(|e| db_err_status(e.to_string()))?;
    let mut stmt = conn.prepare("SELECT data FROM cards").map_err(|e| db_err_status(e.to_string()))?;
    let rows = stmt.query_map([], card_row_to_json).map_err(|e| db_err_status(e.to_string()))?;
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| db_err_status(e.to_string()))
}

fn find_card(db: &Db, id: &str) -> std::result::Result<Option<Value>, (StatusCode, Json<Value>)> {
    let conn = db.lock().map_err(|e| db_err_status(e.to_string()))?;
    let mut stmt = conn
        .prepare("SELECT data FROM cards WHERE id = ?1 OR oracle_id = ?1 LIMIT 1")
        .map_err(|e| db_err_status(e.to_string()))?;
    let mut rows = stmt.query([id]).map_err(|e| db_err_status(e.to_string()))?;
    if let Some(row) = rows.next().map_err(|e| db_err_status(e.to_string()))? {
        let data: String = row.get(0).map_err(|e| db_err_status(e.to_string()))?;
        Ok(serde_json::from_str(&data).ok())
    } else {
        Ok(None)
    }
}

#[derive(Debug, Clone)]
enum Expr {
    And(Vec<Expr>),
    Or(Vec<Expr>),
    Not(Box<Expr>),
    Filter(Filter),
}

#[derive(Debug, Clone)]
struct Filter {
    field: Option<String>,
    value: String,
}

fn tokenize_query(input: &str) -> Result<Vec<String>, String> {
    let mut tokens = Vec::new();
    let mut chars = input.chars().peekable();
    while let Some(&ch) = chars.peek() {
        if ch.is_whitespace() {
            chars.next();
            continue;
        }
        if ch == '(' || ch == ')' {
            tokens.push(ch.to_string());
            chars.next();
            continue;
        }
        let mut token = String::new();
        let mut quoted_only = false;
        if ch == '"' {
            quoted_only = true;
            chars.next();
            let mut closed = false;
            for c in chars.by_ref() {
                if c == '"' {
                    closed = true;
                    break;
                }
                token.push(c);
            }
            if !closed {
                return Err("unterminated quoted phrase".into());
            }
        } else {
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() || c == '(' || c == ')' {
                    break;
                }
                if c == '"' {
                    chars.next();
                    let mut closed = false;
                    for q in chars.by_ref() {
                        if q == '"' {
                            closed = true;
                            break;
                        }
                        token.push(q);
                    }
                    if !closed {
                        return Err("unterminated quoted phrase".into());
                    }
                    continue;
                }
                token.push(c);
                chars.next();
            }
        }
        if !token.is_empty() {
            if quoted_only {
                tokens.push(format!("\u{1}{token}"));
            } else {
                tokens.push(token);
            }
        }
    }
    Ok(tokens)
}
struct QueryParser {
    tokens: Vec<String>,
    pos: usize,
}

impl QueryParser {
    fn parse(input: &str) -> Result<Expr, String> {
        let tokens = tokenize_query(input)?;
        if tokens.is_empty() {
            return Err("query is empty".into());
        }
        let mut parser = QueryParser { tokens, pos: 0 };
        let expr = parser.parse_or()?;
        if parser.pos < parser.tokens.len() {
            return Err(format!("unexpected token: {}", parser.tokens[parser.pos]));
        }
        Ok(expr)
    }
    fn peek(&self) -> Option<&str> {
        self.tokens.get(self.pos).map(String::as_str)
    }
    fn parse_or(&mut self) -> Result<Expr, String> {
        let mut terms = vec![self.parse_and()?];
        while let Some(tok) = self.peek() {
            if tok.eq_ignore_ascii_case("or") {
                self.pos += 1;
                terms.push(self.parse_and()?);
            } else {
                break;
            }
        }
        Ok(if terms.len() == 1 { terms.remove(0) } else { Expr::Or(terms) })
    }
    fn parse_and(&mut self) -> Result<Expr, String> {
        let mut terms = Vec::new();
        while let Some(tok) = self.peek() {
            if tok == ")" || tok.eq_ignore_ascii_case("or") {
                break;
            }
            terms.push(self.parse_unary()?);
        }
        if terms.is_empty() {
            return Err("expected query term".into());
        }
        Ok(if terms.len() == 1 { terms.remove(0) } else { Expr::And(terms) })
    }
    fn parse_unary(&mut self) -> Result<Expr, String> {
        let tok = self.peek().ok_or("unexpected end of query")?.to_string();
        if let Some(rest) = tok.strip_prefix('-') {
            self.pos += 1;
            if rest.is_empty() {
                return Ok(Expr::Not(Box::new(self.parse_unary()?)));
            }
            // Reinsert the negated term without the leading hyphen.
            self.tokens.insert(self.pos, rest.to_string());
            let inner = self.parse_unary()?;
            return Ok(Expr::Not(Box::new(inner)));
        }
        if tok == "(" {
            self.pos += 1;
            let inner = self.parse_or()?;
            if self.peek() != Some(")") {
                return Err("missing closing parenthesis".into());
            }
            self.pos += 1;
            return Ok(inner);
        }
        if tok == ")" {
            return Err("unexpected closing parenthesis".into());
        }
        self.pos += 1;
        let (field, value) = if tok.starts_with('\u{1}') {
            (None, tok[1..].to_string())
        } else if let Some((f, v)) = split_numeric_term(&tok) {
            (Some(f), v)
        } else if let Some((f, v)) = tok.split_once(':') {
            if f.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !v.is_empty() {
                (Some(f.to_ascii_lowercase()), v.to_string())
            } else {
                (None, tok)
            }
        } else {
            (None, tok)
        };
        if value.is_empty() {
            return Err("empty query value".into());
        }
        Ok(Expr::Filter(Filter { field, value }))
    }
}

fn split_numeric_term(token: &str) -> Option<(String, String)> {
    for field in ["cmc", "mv", "price", "usd"] {
        if let Some(rest) = token.strip_prefix(field) {
            if ["<=", ">=", "!=", "=", "<", ">"].iter().any(|op| rest.starts_with(op)) {
                return Some((field.to_string(), rest.to_string()));
            }
        }
    }
    None
}

fn parse_num(value: &str) -> Option<(String, f64)> {
    let ops = ["<=", ">=", "!=", "=", "<", ">"];
    for op in ops {
        if let Some(rest) = value.strip_prefix(op) {
            return rest.parse::<f64>().ok().map(|n| (op.to_string(), n));
        }
    }
    value.parse::<f64>().ok().map(|n| ("=".to_string(), n))
}

fn compare_num(actual: Option<f64>, expected: &str) -> bool {
    let Some(actual) = actual else { return false };
    let Some((op, rhs)) = parse_num(expected) else { return false };
    match op.as_str() {
        "=" => (actual - rhs).abs() < 1e-9,
        "!=" => (actual - rhs).abs() >= 1e-9,
        "<" => actual < rhs,
        "<=" => actual <= rhs,
        ">" => actual > rhs,
        ">=" => actual >= rhs,
        _ => false,
    }
}

fn lower_contains(haystack: &str, needle: &str) -> bool {
    haystack.to_ascii_lowercase().contains(&needle.to_ascii_lowercase())
}

fn card_matches(card: &Value, filter: &Filter) -> bool {
    let field = filter.field.as_deref().unwrap_or("");
    let value = filter.value.as_str();
    let text = |key: &str| card.get(key).and_then(|v| v.as_str()).unwrap_or("");
    let bool_flag = |key: &str| card.get(key).and_then(|v| v.as_bool()).unwrap_or(false);
    match field {
        "" => {
            let hay = format!(
                "{} {} {} {}",
                text("name"),
                text("type_line"),
                text("oracle_text"),
                text("flavor_text")
            );
            lower_contains(&hay, value)
        }
        "name" => lower_contains(text("name"), value),
        "type" | "t" => lower_contains(text("type_line"), value),
        "oracle" | "o" => lower_contains(text("oracle_text"), value),
        "flavor" | "ft" => lower_contains(text("flavor_text"), value),
        "artist" | "a" => lower_contains(text("artist"), value),
        "set" | "e" | "s" => text("set").eq_ignore_ascii_case(value),
        "set_name" => lower_contains(text("set_name"), value),
        "id" | "oracle_id" | "oracleid" => {
            text("id").eq_ignore_ascii_case(value) || text("oracle_id").eq_ignore_ascii_case(value)
        }
        "lang" => text("lang").eq_ignore_ascii_case(value),
        "rarity" | "r" => text("rarity").eq_ignore_ascii_case(value),
        "cmc" | "mv" => compare_num(card.get("cmc").and_then(|v| v.as_f64()), value),
        "price" | "usd" => compare_num(
            card.get("prices").and_then(|p| p.get("usd")).and_then(|v| v.as_str()).and_then(|s| s.parse().ok()),
            value,
        ),
        "color" | "c" | "color_identity" => {
            let key = if field == "color_identity" { "color_identity" } else { "colors" };
            let colors: Vec<String> = card
                .get(key)
                .and_then(|v| v.as_array())
                .map(|arr| arr.iter().filter_map(|x| x.as_str().map(|s| s.to_ascii_lowercase())).collect())
                .unwrap_or_default();
            let wanted: Vec<String> = value.chars().map(|c| c.to_ascii_lowercase().to_string()).collect();
            wanted.iter().all(|w| colors.contains(w))
        }
        "legal" | "f" => {
            let format = value.to_ascii_lowercase();
            let status = card.get("legalities").and_then(|l| l.get(&format)).and_then(|v| v.as_str()).unwrap_or("not_legal");
            status == "legal" || status == "restricted"
        }
        "is" => match value.to_ascii_lowercase().as_str() {
            "foil" => bool_flag("foil") || card.get("finishes").and_then(|f| f.as_array()).map(|a| a.iter().any(|v| v.as_str() == Some("foil"))).unwrap_or(false),
            "nonfoil" => bool_flag("nonfoil"),
            "promo" => bool_flag("promo"),
            "reprint" => bool_flag("reprint"),
            "reserved" => bool_flag("reserved"),
            "digital" => bool_flag("digital"),
            "highres" => bool_flag("highres_image"),
            "oversized" => bool_flag("oversized"),
            "full_art" | "fullart" => bool_flag("full_art"),
            _ => false,
        },
        _ => {
            let hay = format!("{} {}", card.to_string(), value);
            lower_contains(&hay, value)
        }
    }
}

fn eval_expr(expr: &Expr, card: &Value) -> bool {
    match expr {
        Expr::And(terms) => terms.iter().all(|term| eval_expr(term, card)),
        Expr::Or(terms) => terms.iter().any(|term| eval_expr(term, card)),
        Expr::Not(inner) => !eval_expr(inner, card),
        Expr::Filter(filter) => card_matches(card, filter),
    }
}

fn unique_cards(cards: Vec<Value>, unique: &str) -> Vec<Value> {
    let mut seen = std::collections::HashSet::new();
    cards
        .into_iter()
        .filter(|card| match unique {
            "prints" => true,
            "art" => {
                let key = format!(
                    "{}:{}",
                    card.get("oracle_id").and_then(|v| v.as_str()).unwrap_or(""),
                    card.get("illustration_id").and_then(|v| v.as_str()).unwrap_or(
                        card.get("id").and_then(|v| v.as_str()).unwrap_or("")
                    )
                );
                seen.insert(key)
            }
            _ => seen.insert(card.get("oracle_id").and_then(|v| v.as_str()).unwrap_or(
                card.get("id").and_then(|v| v.as_str()).unwrap_or("")
            ).to_string()),
        })
        .collect()
}

fn order_cards(mut cards: Vec<Value>, order: &str, dir: &str) -> Vec<Value> {
    let desc = match dir {
        "desc" => true,
        "asc" => false,
        _ => matches!(order, "released" | "price" | "cmc"),
    };
    cards.sort_by(|a, b| {
        let str_key = |card: &Value, key: &str| card.get(key).and_then(|v| v.as_str()).unwrap_or("").to_ascii_lowercase();
        let cmp = match order {
            "released" => str_key(a, "released_at").cmp(&str_key(b, "released_at")),
            "set" => str_key(a, "set").cmp(&str_key(b, "set")).then_with(|| str_key(a, "collector_number").cmp(&str_key(b, "collector_number"))),
            "cmc" => a.get("cmc").and_then(|v| v.as_f64()).unwrap_or(0.0).partial_cmp(&b.get("cmc").and_then(|v| v.as_f64()).unwrap_or(0.0)).unwrap_or(std::cmp::Ordering::Equal),
            "price" => {
                let p = |card: &Value| card.get("prices").and_then(|p| p.get("usd")).and_then(|v| v.as_str()).and_then(|s| s.parse::<f64>().ok()).unwrap_or(f64::MAX);
                p(a).partial_cmp(&p(b)).unwrap_or(std::cmp::Ordering::Equal)
            }
            "rarity" => str_key(a, "rarity").cmp(&str_key(b, "rarity")),
            _ => str_key(a, "name").cmp(&str_key(b, "name")),
        };
        if desc { cmp.reverse() } else { cmp }
    });
    cards
}

struct SearchRequest {
    q: String,
    unique: String,
    order: String,
    dir: String,
    page: u32,
}

fn search(db: &Db, req: &SearchRequest) -> ApiResult {
    let expr = QueryParser::parse(&req.q).map_err(|e| (StatusCode::BAD_REQUEST, Json(error_json(400, "bad_query", &e))))?;
    if !matches!(req.unique.as_str(), "cards" | "art" | "prints") {
        return Err((StatusCode::BAD_REQUEST, Json(error_json(400, "bad_query", "unique must be cards, art or prints"))));
    }
    if req.page == 0 {
        return Err((StatusCode::BAD_REQUEST, Json(error_json(400, "bad_query", "page must be >= 1"))));
    }
    let cards = all_cards(db)?;
    let filtered: Vec<Value> = cards.into_iter().filter(|card| eval_expr(&expr, card)).collect();
    let unique = unique_cards(filtered, &req.unique);
    let total = unique.len();
    let sorted = order_cards(unique, &req.order, &req.dir);
    let per_page = 175usize;
    let start = ((req.page as usize) - 1) * per_page;
    let data: Vec<Value> = sorted.into_iter().skip(start).take(per_page).collect();
    let mut out = json!({
        "object": "list",
        "total_cards": total,
        "has_more": start + data.len() < total,
        "data": data,
    });
    if start + data.len() < total {
        out["next_page"] = json!(format!("/cards/search?q={}&page={}", urlencode(&req.q), req.page + 1));
    }
    Ok(out)
}

fn urlencode(s: &str) -> String {
    s.bytes().map(|b| match b {
        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
        _ => format!("%{b:02X}"),
    }).collect()
}

fn named_response(db: &Db, name: &str) -> ApiResult {
    let cards = all_cards(db)?;
    let found = cards.into_iter().find(|c| {
        c.get("name").and_then(|v| v.as_str()).map(|n| n.eq_ignore_ascii_case(name)).unwrap_or(false)
    }).or_else(|| {
        let needle = name.to_ascii_lowercase();
        // Fuzzy match on supplied card names: prefix first, then substring.
        let cards = all_cards(db).ok()?;
        cards.into_iter().find(|c| c.get("name").and_then(|v| v.as_str()).map(|n| n.to_ascii_lowercase().starts_with(&needle)).unwrap_or(false))
            .or_else(|| {
                let cards = all_cards(db).ok()?;
                cards.into_iter().find(|c| c.get("name").and_then(|v| v.as_str()).map(|n| n.to_ascii_lowercase().contains(&needle)).unwrap_or(false))
            })
    });
    found.ok_or_else(|| (StatusCode::NOT_FOUND, Json(error_json(404, "not_found", &format!("No card found with the name {name}")))))
}

fn card_response(db: &Db, id: &str) -> ApiResult {
    find_card(db, id)?.ok_or_else(|| (StatusCode::NOT_FOUND, Json(error_json(404, "not_found", &format!("card {id} not found")))))
}

fn autocomplete(db: &Db, q: &str) -> ApiResult {
    if q.trim().is_empty() {
        return Err((StatusCode::BAD_REQUEST, Json(error_json(400, "bad_query", "q is required"))));
    }
    let needle = q.to_ascii_lowercase();
    let mut names: Vec<Value> = all_cards(db)?
        .into_iter()
        .filter_map(|c| c.get("name").and_then(|v| v.as_str()).filter(|n| n.to_ascii_lowercase().contains(&needle)).map(|n| json!(n)))
        .collect();
    names.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
    names.dedup();
    Ok(json!({"object": "catalog", "total_values": names.len(), "data": names}))
}

fn sets_response(db: &Db) -> ApiResult {
    let conn = db.lock().map_err(|e| db_err_status(e.to_string()))?;
    let mut stmt = conn.prepare("SELECT data FROM sets ORDER BY code").map_err(|e| db_err_status(e.to_string()))?;
    let rows = stmt.query_map([], card_row_to_json).map_err(|e| db_err_status(e.to_string()))?;
    let data: Vec<Value> = rows.collect::<rusqlite::Result<_>>().map_err(|e| db_err_status(e.to_string()))?;
    Ok(json!({"object": "list", "has_more": false, "data": data}))
}

fn set_response(db: &Db, code: &str) -> ApiResult {
    let conn = db.lock().map_err(|e| db_err_status(e.to_string()))?;
    let mut stmt = conn.prepare("SELECT data FROM sets WHERE code = ?1 COLLATE NOCASE OR id = ?1 COLLATE NOCASE LIMIT 1").map_err(|e| db_err_status(e.to_string()))?;
    let mut rows = stmt.query([code]).map_err(|e| db_err_status(e.to_string()))?;
    if let Some(row) = rows.next().map_err(|e| db_err_status(e.to_string()))? {
        let data: String = row.get(0).map_err(|e| db_err_status(e.to_string()))?;
        Ok(serde_json::from_str(&data).map_err(|e| db_err_status(e.to_string()))?)
    } else {
        Err((StatusCode::NOT_FOUND, Json(error_json(404, "not_found", &format!("set {code} not found")))))
    }
}

fn catalog_response(db: &Db, name: &str) -> ApiResult {
    let conn = db.lock().map_err(|e| db_err_status(e.to_string()))?;
    let mut stmt = conn.prepare("SELECT data FROM catalogs WHERE name = ?1").map_err(|e| db_err_status(e.to_string()))?;
    let mut rows = stmt.query([name]).map_err(|e| db_err_status(e.to_string()))?;
    if let Some(row) = rows.next().map_err(|e| db_err_status(e.to_string()))? {
        let data: String = row.get(0).map_err(|e| db_err_status(e.to_string()))?;
        let values: Value = serde_json::from_str(&data).map_err(|e| db_err_status(e.to_string()))?;
        let total = values.as_array().map(|a| a.len()).unwrap_or(0);
        Ok(json!({"object": "catalog", "uri": format!("https://api.scryfall.com/catalog/{name}"), "total_values": total, "data": values}))
    } else {
        Err((StatusCode::NOT_FOUND, Json(error_json(404, "not_found", &format!("catalog {name} not found (available: sets, rarities, languages, card-types, subtypes, keywords)")))))
    }
}

fn symbology_response(db: &Db) -> ApiResult {
    let conn = db.lock().map_err(|e| db_err_status(e.to_string()))?;
    let mut stmt = conn.prepare("SELECT data FROM symbology ORDER BY symbol").map_err(|e| db_err_status(e.to_string()))?;
    let rows = stmt.query_map([], card_row_to_json).map_err(|e| db_err_status(e.to_string()))?;
    let data: Vec<Value> = rows.collect::<rusqlite::Result<_>>().map_err(|e| db_err_status(e.to_string()))?;
    Ok(json!({"object": "list", "has_more": false, "data": data}))
}

fn rulings_response(db: &Db, id: &str) -> ApiResult {
    let card = find_card(db, id)?.ok_or_else(|| (StatusCode::NOT_FOUND, Json(error_json(404, "not_found", &format!("card {id} not found")))))?;
    let actual_id = card.get("id").and_then(|v| v.as_str()).unwrap_or(id);
    let conn = db.lock().map_err(|e| db_err_status(e.to_string()))?;
    let mut stmt = conn.prepare("SELECT data FROM rulings WHERE card_id = ?1 OR oracle_id = ?1").map_err(|e| db_err_status(e.to_string()))?;
    let rows = stmt.query_map([actual_id], card_row_to_json).map_err(|e| db_err_status(e.to_string()))?;
    let data: Vec<Value> = rows.collect::<rusqlite::Result<_>>().map_err(|e| db_err_status(e.to_string()))?;
    Ok(json!({"object": "list", "has_more": false, "data": data}))
}

fn legalities_response(db: &Db, id: &str) -> ApiResult {
    let card = card_response(db, id)?;
    let mut map = card.get("legalities").cloned().unwrap_or_else(|| json!({}));
    if let Some(obj) = map.as_object_mut() {
        obj.insert("object".into(), json!("legalities"));
    }
    Ok(map)
}

fn bulk_response(db: &Db) -> ApiResult {
    let conn = db.lock().map_err(|e| db_err_status(e.to_string()))?;
    let mut stmt = conn.prepare("SELECT data FROM bulk_data ORDER BY id").map_err(|e| db_err_status(e.to_string()))?;
    let rows = stmt.query_map([], card_row_to_json).map_err(|e| db_err_status(e.to_string()))?;
    let data: Vec<Value> = rows.collect::<rusqlite::Result<_>>().map_err(|e| db_err_status(e.to_string()))?;
    Ok(json!({"object": "list", "has_more": false, "data": data}))
}

fn collection_response(db: &Db, body: &Value) -> ApiResult {
    let identifiers = body.get("identifiers").and_then(|v| v.as_array()).ok_or_else(|| {
        (StatusCode::BAD_REQUEST, Json(error_json(400, "bad_request", "identifiers array is required")))
    })?;
    let cards = all_cards(db)?;
    let mut found = Vec::new();
    let mut not_found = Vec::new();
    for ident in identifiers {
        let matched = if let Some(id) = ident.get("id").and_then(|v| v.as_str()) {
            cards.iter().find(|c| c.get("id").and_then(|v| v.as_str()) == Some(id)).cloned()
        } else if let Some(oid) = ident.get("oracle_id").and_then(|v| v.as_str()) {
            cards.iter().find(|c| c.get("oracle_id").and_then(|v| v.as_str()) == Some(oid)).cloned()
        } else if let Some(name) = ident.get("name").and_then(|v| v.as_str()) {
            cards.iter().find(|c| {
                c.get("name").and_then(|v| v.as_str()).map(|n| n.eq_ignore_ascii_case(name)).unwrap_or(false)
                    && ident.get("set").and_then(|v| v.as_str()).map(|s| c.get("set").and_then(|v| v.as_str()).map(|cs| cs.eq_ignore_ascii_case(s)).unwrap_or(false)).unwrap_or(true)
                    && ident.get("collector_number").and_then(|v| v.as_str()).map(|n| c.get("collector_number").and_then(|v| v.as_str()) == Some(n)).unwrap_or(true)
            }).cloned()
        } else {
            None
        };
        if let Some(card) = matched {
            found.push(card);
        } else {
            not_found.push(ident.clone());
        }
    }
    Ok(json!({"object": "list", "not_found": not_found, "data": found}))
}

fn router(db: Db) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/cards/search", get(http_search))
        .route("/cards/random", get(http_random))
        .route("/cards/named", get(http_named))
        .route("/cards/autocomplete", get(http_autocomplete))
        .route("/cards/collection", post(http_collection))
        .route("/cards/manifest", post(http_manifest))
        .route("/cards/migrations", get(http_migrations))
        .route("/cards/{id}", get(http_card))
        .route("/cards/{id}/rulings", get(http_rulings))
        .route("/cards/{id}/legalities", get(http_legalities))
        .route("/sets", get(http_sets))
        .route("/sets/{code}", get(http_set))
        .route("/symbology", get(http_symbology))
        .route("/catalog/{name}", get(http_catalog))
        .route("/bulk-data", get(http_bulk))
        .route("/prices", get(http_prices))
        .route("/", get(http_ui))
        .route("/{*path}", get(http_ui_asset))
        .with_state(db)
}

async fn healthz(State(db): State<Db>) -> Json<Value> {
    let cards = all_cards(&db).map(|c| c.len()).unwrap_or(0);
    Json(health_payload(PORT_ID, json!({"cards": cards, "routes": 17})))
}

async fn http_search(State(db): State<Db>, Query(query): Query<HashMap<String, String>>) -> Response {
    let Some(q) = query.get("q") else {
        return json_status(StatusCode::BAD_REQUEST, error_json(400, "bad_query", "q is required"));
    };
    let req = SearchRequest {
        q: q.clone(),
        unique: query.get("unique").cloned().unwrap_or_else(|| "cards".into()),
        order: query.get("order").cloned().unwrap_or_else(|| "name".into()),
        dir: query.get("dir").cloned().unwrap_or_else(|| "auto".into()),
        page: query.get("page").and_then(|p| p.parse().ok()).unwrap_or(1),
    };
    api_response(search(&db, &req))
}

async fn http_random(State(db): State<Db>, Query(query): Query<HashMap<String, String>>) -> Response {
    let mut cards = match all_cards(&db) {
        Ok(c) => c,
        Err(e) => return api_response(Err(e)),
    };
    if let Some(q) = query.get("q") {
        let req = SearchRequest { q: q.clone(), unique: "prints".into(), order: "name".into(), dir: "asc".into(), page: 1 };
        match search(&db, &req) {
            Ok(result) => {
                cards = result.get("data").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            }
            Err(e) => return api_response(Err(e)),
        }
    }
    if cards.is_empty() {
        return json_status(StatusCode::NOT_FOUND, error_json(404, "not_found", "no cards available"));
    }
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as usize).unwrap_or(0);
    api_response(Ok(cards[nanos % cards.len()].clone()))
}

async fn http_named(State(db): State<Db>, Query(query): Query<HashMap<String, String>>) -> Response {
    match (query.get("exact"), query.get("fuzzy")) {
        (Some(exact), None) | (None, Some(exact)) => api_response(named_response(&db, exact)),
        _ => json_status(StatusCode::BAD_REQUEST, error_json(400, "bad_request", "exactly one of exact or fuzzy is required")),
    }
}

async fn http_autocomplete(State(db): State<Db>, Query(query): Query<HashMap<String, String>>) -> Response {
    let Some(q) = query.get("q") else {
        return json_status(StatusCode::BAD_REQUEST, error_json(400, "bad_query", "q is required"));
    };
    api_response(autocomplete(&db, q))
}

async fn http_collection(State(db): State<Db>, body: Result<Json<Value>, axum::extract::rejection::JsonRejection>) -> Response {
    match body {
        Ok(Json(value)) => api_response(collection_response(&db, &value)),
        Err(e) => json_status(StatusCode::BAD_REQUEST, error_json(400, "bad_request", &e.to_string())),
    }
}

async fn http_manifest(State(db): State<Db>, body: Result<Json<Value>, axum::extract::rejection::JsonRejection>) -> Response {
    let _ = body;
    match all_cards(&db) {
        Ok(cards) => api_response(Ok(json!({"object": "manifest", "total_cards": cards.len(), "data": cards.iter().map(|c| json!({"id": c.get("id"), "oracle_id": c.get("oracle_id"), "name": c.get("name")})).collect::<Vec<_>>()}))),
        Err(e) => api_response(Err(e)),
    }
}

async fn http_migrations(State(_db): State<Db>) -> Response {
    api_response(Ok(json!({"object": "list", "has_more": false, "data": []})))
}

async fn http_card(State(db): State<Db>, AxPath(id): AxPath<String>) -> Response {
    api_response(card_response(&db, &id))
}

async fn http_rulings(State(db): State<Db>, AxPath(id): AxPath<String>) -> Response {
    api_response(rulings_response(&db, &id))
}

async fn http_legalities(State(db): State<Db>, AxPath(id): AxPath<String>) -> Response {
    api_response(legalities_response(&db, &id))
}

async fn http_sets(State(db): State<Db>) -> Response {
    api_response(sets_response(&db))
}

async fn http_set(State(db): State<Db>, AxPath(code): AxPath<String>) -> Response {
    api_response(set_response(&db, &code))
}

async fn http_symbology(State(db): State<Db>) -> Response {
    api_response(symbology_response(&db))
}

async fn http_catalog(State(db): State<Db>, AxPath(name): AxPath<String>) -> Response {
    api_response(catalog_response(&db, &name))
}

async fn http_bulk(State(db): State<Db>) -> Response {
    api_response(bulk_response(&db))
}

async fn http_prices(State(db): State<Db>) -> Response {
    match all_cards(&db) {
        Ok(cards) => {
            let data: Vec<Value> = cards.into_iter().map(|c| json!({
                "id": c.get("id"), "oracle_id": c.get("oracle_id"), "name": c.get("name"), "prices": c.get("prices")
            })).collect();
            api_response(Ok(json!({"object": "list", "has_more": false, "data": data})))
        }
        Err(e) => api_response(Err(e)),
    }
}

async fn http_ui() -> Response {
    ui_response("/")
}

async fn http_ui_asset(AxPath(path): AxPath<String>) -> Response {
    ui_response(&path)
}

fn ui_response(path: &str) -> Response {
    if let Some((mime, bytes)) = port_ui::get(path) {
        let mut response = (StatusCode::OK, bytes).into_response();
        response.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_str(&mime).unwrap_or(HeaderValue::from_static("application/octet-stream")));
        response
    } else {
        // Embedded clean-room search UI for the root path; unknown paths use API-style 404 JSON.
        if path == "/" || path == "index.html" {
            return (StatusCode::OK, [(header::CONTENT_TYPE, "text/html; charset=utf-8")], UI_HTML).into_response();
        }
        json_status(StatusCode::NOT_FOUND, error_json(404, "not_found", &format!("no route or asset for /{path}")))
    }
}

fn json_status(status: StatusCode, value: Value) -> Response {
    (status, Json(value)).into_response()
}

fn api_response(result: ApiResult) -> Response {
    match result {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err((status, Json(value))) => (status, Json(value)).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db() -> (Db, tempfile::TempDir) {
        let dir = tempfile::TempDir::new().unwrap();
        let mut conn = open_db(dir.path(), &[MIGRATION]).unwrap();
        seed_if_empty(&mut conn, dir.path()).unwrap();
        (Arc::new(Mutex::new(conn)), dir)
    }

    #[test]
    fn p01_search_grammar() {
        let (db, _d) = temp_db();
        let req = SearchRequest { q: "set:mdd or name:swarmyard".into(), unique: "cards".into(), order: "name".into(), dir: "asc".into(), page: 1 };
        let result = search(&db, &req).unwrap();
        assert_eq!(result["total_cards"], 4);
        assert_eq!(result["object"], "list");
    }

    #[test]
    fn p01_negation_phrases_parentheses() {
        let (db, _d) = temp_db();
        let req = SearchRequest { q: "(set:mdd -name:darkhold) or name:\"Abrupt Decay\"".into(), unique: "cards".into(), order: "name".into(), dir: "asc".into(), page: 1 };
        let result = search(&db, &req).unwrap();
        let names: Vec<_> = result["data"].as_array().unwrap().iter().filter_map(|c| c["name"].as_str()).collect();
        assert!(names.contains(&"Temple of Khonshu"));
        assert!(names.contains(&"Abrupt Decay"));
        assert!(!names.contains(&"The Darkhold"));
    }

    #[test]
    fn p01_numeric_comparison_terms() {
        let (db, _d) = temp_db();
        let req = |q: &str| SearchRequest { q: q.into(), unique: "cards".into(), order: "name".into(), dir: "asc".into(), page: 1 };
        assert_eq!(search(&db, &req("name:Darkhold cmc<=3")).unwrap()["total_cards"], 1);
        assert_eq!(search(&db, &req("name:Darkhold cmc>3")).unwrap()["total_cards"], 0);
        assert_eq!(search(&db, &req("name:Darkhold mv=3")).unwrap()["total_cards"], 1);
        assert_eq!(search(&db, &req("price>=90")).unwrap()["total_cards"], 1);
    }

    #[test]
    fn p01_named_and_not_found_errors() {
        let (db, _d) = temp_db();
        assert_eq!(named_response(&db, "Abrupt Decay").unwrap()["name"], "Abrupt Decay");
        let err = named_response(&db, "Definitely Not A Card").unwrap_err();
        assert_eq!(err.0, StatusCode::NOT_FOUND);
        assert_eq!(err.1.0["object"], "error");
        let err = search(&db, &SearchRequest { q: "name:\"unterminated".into(), unique: "cards".into(), order: "name".into(), dir: "asc".into(), page: 1 }).unwrap_err();
        assert_eq!(err.0, StatusCode::BAD_REQUEST);
        assert_eq!(err.1.0["code"], "bad_query");
    }

    #[test]
    fn p01_sets_symbology_catalogs() {
        let (db, _d) = temp_db();
        assert_eq!(sets_response(&db).unwrap()["data"].as_array().unwrap().len(), 8);
        assert_eq!(set_response(&db, "MDD").unwrap()["code"], "mdd");
        assert!(!symbology_response(&db).unwrap()["data"].as_array().unwrap().is_empty());
        assert_eq!(catalog_response(&db, "rarities").unwrap()["object"], "catalog");
    }

    #[test]
    fn p01_collection_and_autocomplete() {
        let (db, _d) = temp_db();
        let body = json!({"identifiers":[{"name":"Abrupt Decay","set":"gk1","collector_number":"57"},{"id":"missing"}]});
        let res = collection_response(&db, &body).unwrap();
        assert_eq!(res["data"].as_array().unwrap().len(), 1);
        assert_eq!(res["not_found"].as_array().unwrap().len(), 1);
        let auto = autocomplete(&db, "dark").unwrap();
        assert_eq!(auto["data"][0], "The Darkhold");
    }

    #[test]
    fn p01_legalities_rulings_bulk_prices() {
        let (db, _d) = temp_db();
        let abrupt_id = all_cards(&db).unwrap().into_iter().find(|c| c["name"] == "Abrupt Decay").unwrap()["id"].as_str().unwrap().to_string();
        let leg = legalities_response(&db, &abrupt_id).unwrap();
        assert_eq!(leg["object"], "legalities");
        assert_eq!(rulings_response(&db, &abrupt_id).unwrap()["object"], "list");
        assert_eq!(bulk_response(&db).unwrap()["data"].as_array().unwrap().len(), 1);
        let price = all_cards(&db).unwrap().into_iter().find(|c| c["name"] == "The Darkhold").unwrap();
        assert_eq!(price["prices"]["usd"], "99.99");
    }

    #[test]
    fn p01_multilingual_flags() {
        let (db, _d) = temp_db();
        let card = all_cards(&db).unwrap().into_iter().find(|c| c["name"] == "The Darkhold").unwrap();
        assert_eq!(card["lang"], "en");
        assert_eq!(card["set"], "mdd");
        assert_eq!(card["finishes"][0], "nonfoil");
        assert!(card.get("variation").is_some());
    }

    #[test]
    fn p01_image_uri_variants() {
        let (db, _d) = temp_db();
        let card = all_cards(&db).unwrap().into_iter().find(|c| c["name"] == "The Darkhold").unwrap();
        let uris = card["image_uris"].as_object().unwrap();
        for key in ["small", "normal", "large", "png", "art_crop", "border_crop"] {
            assert!(uris.contains_key(key), "missing image_uri {key}");
        }
    }

    #[test]
    fn p01_import_export_roundtrip() {
        let dir = tempfile::TempDir::new().unwrap();
        let mut conn = open_db(dir.path(), &[MIGRATION]).unwrap();
        seed_if_empty(&mut conn, dir.path()).unwrap();
        let out = dir.path().join("export.jsonl");
        export_file(&conn, &out).unwrap();
        let lines = std::fs::read_to_string(&out).unwrap().lines().count();
        assert_eq!(lines, 11);
        let digest = port_core::sha256_file(&out).unwrap();
        assert_eq!(digest.len(), 64);
    }

    #[test]
    fn p01_fixture_exact_match() {
        let (db, _d) = temp_db();
        let got = named_response(&db, "Abrupt Decay").unwrap();
        let expected: Value = FIXTURE_CARDS.lines().filter(|l| !l.trim().is_empty()).map(|l| serde_json::from_str::<Value>(l).unwrap()).find(|c| c["name"] == "Abrupt Decay").unwrap();
        assert_eq!(got, expected);
    }

    #[test]
    fn p01_ui_embeds_workflows() {
        for needle in [
            "Advanced Search", "Syntax Guide", "All Sets", "Random Card",
            "id=\"advanced-panel\"", "id=\"syntax-panel\"", "id=\"sets-panel\"", "id=\"random-panel\"",
            "aria-label=\"Primary\"", "fetch('/cards/search", "fetch('/sets'", "fetch('/cards/random'",
            "data-action=\"advanced\"", "data-action=\"syntax\"", "data-action=\"sets\"", "data-action=\"random\"", "data-workflow=sets-panel",
        ] {
            assert!(UI_HTML.contains(needle), "UI_HTML missing {needle}");
        }
    }

    #[test]
    fn p01_unique_and_pagination() {
        let (db, _d) = temp_db();
        let req = SearchRequest { q: "set:mdd".into(), unique: "prints".into(), order: "name".into(), dir: "asc".into(), page: 1 };
        let result = search(&db, &req).unwrap();
        assert_eq!(result["total_cards"], 3);
        assert_eq!(result["has_more"], false);
    }
}
