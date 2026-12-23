/* P45 Ironsmith UI — plain JS, no build step, talks only to the local binary. */
'use strict';

const S = {
  gameId: null,
  game: null,
  legal: [],
  selectedPerm: null,
  pendingPlan: null,
  playingAs: 'auto',
  targeting: null,
  autoPass: false,
  holdPriority: false,
  autoPassBusy: false,
  lastAutoHash: null,
  decisionSelection: null,
  cardDefs: {},
  help: null,
  helpMap: {},
  stopModes: {},
  previewEl: null,
  endTurnBusy: false,
  menuOpen: false,
  lastFocused: null,
  booting: false
};

const PHASE_GROUPS = [
  { key: 'untap', label: 'Untap', phases: ['untap'] },
  { key: 'upkeep', label: 'Upkeep', phases: ['upkeep'] },
  { key: 'draw', label: 'Draw', phases: ['draw'] },
  { key: 'main1', label: 'Main I', phases: ['precombat_main'] },
  { key: 'combat', label: 'Combat', phases: ['begin_combat', 'declare_attackers', 'declare_blockers', 'combat_damage', 'end_combat'] },
  { key: 'main2', label: 'Main II', phases: ['postcombat_main'] },
  { key: 'end', label: 'End', phases: ['end_step'] },
  { key: 'cleanup', label: 'Cleanup', phases: ['cleanup'] }
];
const COMBAT_STEPS = [
  ['begin_combat', 'Beginning'],
  ['declare_attackers', 'Attackers'],
  ['declare_blockers', 'Blockers'],
  ['combat_damage', 'Damage'],
  ['end_combat', 'End']
];
const STOP_CYCLE = [
  ['no_stop', 'No stop'],
  ['if_can_act', 'Stop if I can act'],
  ['every_time', 'Stop every time']
];
const PHASE_LABELS = {
  untap: 'Untap', upkeep: 'Upkeep', draw: 'Draw', precombat_main: 'Main I',
  begin_combat: 'Beginning of combat', declare_attackers: 'Declare attackers',
  declare_blockers: 'Declare blockers', combat_damage: 'Combat damage',
  end_combat: 'End of combat', postcombat_main: 'Main II', end_step: 'End step', cleanup: 'Cleanup'
};
const ZONE_LABELS = { library: 'Deck', graveyard: 'Graveyard', exile: 'Exile', command: 'Command' };

function $(id) { return document.getElementById(id); }

function mk(tag, cls, text) {
  const el = document.createElement(tag);
  if (cls) el.className = cls;
  if (text !== undefined && text !== null) el.textContent = text;
  return el;
}

async function api(path, method, body) {
  const opts = { method: method || 'GET', headers: {} };
  if (body !== undefined) {
    opts.headers['content-type'] = 'application/json';
    opts.body = JSON.stringify(body);
  }
  const res = await fetch(path, opts);
  const text = await res.text();
  let data;
  try { data = JSON.parse(text); } catch (e) { data = { raw: text }; }
  if (!res.ok) {
    const err = new Error((data && (data.detail || data.error)) || res.statusText);
    err.status = res.status;
    err.data = data;
    throw err;
  }
  return data;
}

function setText(id, value) { const el = $(id); if (el) el.textContent = value; }

/* ---------- data loading ---------- */

async function refreshHealth() {
  try {
    const h = await api('/healthz');
    setText('health', `online · ${h.port} v${h.version} · cards ${h.cards} · routes ${h.routes} · wasm exports ${h.wasm_exports} · ${h.runtime}`);
  } catch (e) {
    setText('health', 'offline: ' + e.message);
  }
}

async function loadCardDefs() {
  try {
    const data = await api('/api/cards');
    const map = {};
    for (const c of data.cards || []) map[c.name] = c;
    S.cardDefs = map;
  } catch (e) { /* cards fall back to text chips */ }
}

async function loadHelp() {
  try {
    const data = await api('/api/help');
    S.help = data;
    S.helpMap = {};
    for (const p of data.phases || []) S.helpMap[p.phase] = p.explain;
  } catch (e) { /* help is optional */ }
}

async function loadPuzzles() {
  try {
    const data = await api('/api/puzzles');
    const sel = $('puzzleSelect');
    for (const p of data.puzzles) {
      const opt = document.createElement('option');
      opt.value = p.id;
      opt.textContent = `${p.name} (${p.id})`;
      sel.appendChild(opt);
    }
  } catch (e) { /* puzzles are optional */ }
}

function loadStopModes() {
  try {
    const raw = JSON.parse(localStorage.getItem('p45.stopModes') || '{}');
    if (raw && typeof raw === 'object') S.stopModes = raw;
  } catch (e) { S.stopModes = {}; }
}

function saveStopModes() {
  try { localStorage.setItem('p45.stopModes', JSON.stringify(S.stopModes)); } catch (e) { /* private mode */ }
}

/* ---------- phases ---------- */

function phaseList() {
  return ['untap', 'upkeep', 'draw', 'precombat_main', 'begin_combat', 'declare_attackers',
    'declare_blockers', 'combat_damage', 'end_combat', 'postcombat_main', 'end_step', 'cleanup'];
}

function groupForPhase(phase) {
  return PHASE_GROUPS.find(g => g.phases.includes(phase)) || null;
}

function stopMode(key) {
  const label = (S.stopModes[key] || 'no_stop');
  return STOP_CYCLE.find(s => s[0] === label) ? label : 'no_stop';
}

function stopLabel(key) {
  const m = stopMode(key);
  return (STOP_CYCLE.find(s => s[0] === m) || STOP_CYCLE[0])[1];
}

function cycleStop(key) {
  const order = STOP_CYCLE.map(s => s[0]);
  const idx = order.indexOf(stopMode(key));
  S.stopModes[key] = order[(idx + 1) % order.length];
  saveStopModes();
  renderPhases();
  scheduleAutoPass();
}

function currentPhaseStopMode() {
  if (!S.game) return 'no_stop';
  const g = groupForPhase(S.game.phase);
  return g ? stopMode(g.key) : 'no_stop';
}

function renderPhaseExplain() {
  const el = $('phaseExplain');
  if (!el) return;
  if (!S.game) {
    el.textContent = 'Create a game from the Menu to start a table.';
    return;
  }
  el.textContent = S.helpMap[S.game.phase] || S.game.phase_explanation || PHASE_LABELS[S.game.phase] || S.game.phase;
}

function renderPhases() {
  const track = $('phaseTrack');
  if (!track) return;
  track.innerHTML = '';
  const cur = S.game ? S.game.phase : null;
  const curGroup = cur ? groupForPhase(cur) : null;
  const curIdx = curGroup ? PHASE_GROUPS.indexOf(curGroup) : -1;
  PHASE_GROUPS.forEach((g, i) => {
    const btn = mk('button', 'phase-chip');
    btn.type = 'button';
    btn.dataset.group = g.key;
    btn.dataset.stop = stopMode(g.key);
    if (cur && g.phases.includes(cur)) btn.classList.add('current');
    else if (curIdx >= 0 && i < curIdx) btn.classList.add('done');
    const dot = mk('span', 'stop-dot');
    dot.setAttribute('aria-hidden', 'true');
    btn.appendChild(dot);
    btn.appendChild(mk('span', 'phase-label', g.label));
    const explain = g.phases.map(p => S.helpMap[p] || PHASE_LABELS[p] || p).filter(Boolean)[0] || g.label;
    btn.title = `${g.label} — ${stopLabel(g.key)}. Click to cycle stop mode. ${explain}`;
    btn.setAttribute('aria-label', `${g.label}: ${stopLabel(g.key)}`);
    btn.addEventListener('click', () => cycleStop(g.key));
    track.appendChild(btn);
  });
  if (cur && curGroup && curGroup.key === 'combat') {
    const row = mk('div', 'combat-track');
    COMBAT_STEPS.forEach(([phase, label]) => {
      const step = mk('span', 'combat-step' + (cur === phase ? ' current' : ''), label);
      step.title = S.helpMap[phase] || PHASE_LABELS[phase] || phase;
      row.appendChild(step);
    });
    track.appendChild(row);
  }
  renderPhaseExplain();
}

/* ---------- card metadata ---------- */

function nameOfCard(game, cardId) {
  if (game && game.cards && game.cards[cardId]) return game.cards[cardId].def_name;
  return 'card #' + cardId;
}

function cardName(game, cardId) { return nameOfCard(game, cardId); }

function pipInfo(sym) {
  if (typeof sym === 'string') {
    const k = sym.toLowerCase();
    const map = { white: 'W', blue: 'U', black: 'B', red: 'R', green: 'G', colorless: 'C', x: 'X' };
    if (map[k]) return { cls: k === 'white' ? 'white' : k, text: map[k] };
    return { cls: 'generic', text: sym.slice(0, 2) };
  }
  if (sym && typeof sym === 'object') {
    if (Object.prototype.hasOwnProperty.call(sym, 'generic')) return { cls: 'generic', text: String(sym.generic) };
    if (Object.prototype.hasOwnProperty.call(sym, 'phyrexian')) {
      const c = String(sym.phyrexian || '').slice(0, 1).toUpperCase();
      return { cls: 'phyrexian', text: 'P' + c };
    }
    if (Object.prototype.hasOwnProperty.call(sym, 'x')) return { cls: 'x', text: 'X' };
  }
  return null;
}

function symbolsOf(def) {
  if (!def || !def.mana_cost) return [];
  if (Array.isArray(def.mana_cost)) return def.mana_cost;
  return def.mana_cost.symbols || [];
}

function costText(def) {
  const syms = symbolsOf(def);
  if (!syms.length) return '';
  return syms.map(s => {
    const p = pipInfo(s);
    if (!p) return '';
    if (p.cls === 'generic') return `{${p.text}}`;
    return `{${p.text}}`;
  }).join('');
}

function buildPips(def) {
  const wrap = mk('span', 'mana-cost');
  for (const sym of symbolsOf(def)) {
    const p = pipInfo(sym);
    if (!p) continue;
    const pip = mk('span', 'pip ' + p.cls, p.text);
    pip.setAttribute('aria-hidden', 'true');
    wrap.appendChild(pip);
  }
  return wrap;
}

function typeLine(def) {
  if (!def) return '';
  const types = (def.types || []).join(' ');
  const subs = (def.subtypes || []).join(' ');
  return subs ? `${types} — ${subs}` : types;
}

function cardPalette(def) {
  if (!def) return 'colorless';
  const colors = def.colors || [];
  if (colors.length > 1) return 'multi';
  if (colors.length === 1) {
    const map = { W: 'white', U: 'blue', B: 'black', R: 'red', G: 'green' };
    return map[colors[0]] || 'colorless';
  }
  if ((def.types || []).includes('Land')) return 'land';
  return 'colorless';
}

function showPreview(def, anchor) {
  const box = $('cardPreview');
  if (!box) return;
  if (!def) { hidePreview(); return; }
  box.innerHTML = '';
  const title = mk('div', 'preview-title');
  title.appendChild(mk('span', 'preview-name', def.name || ''));
  title.appendChild(buildPips(def));
  box.appendChild(title);
  box.appendChild(mk('div', 'preview-type', typeLine(def) || ''));
  box.appendChild(mk('p', 'preview-text', def.oracle_text || 'No rules text.'));
  const stats = mk('div', 'preview-stats');
  stats.appendChild(mk('span', '', def.set ? `${def.set} ${def.collector || ''}`.trim() : ''));
  stats.appendChild(mk('span', '', (def.power !== null && def.power !== undefined) ? `${def.power}/${def.toughness}` : ''));
  box.appendChild(stats);
  box.hidden = false;
  const r = anchor.getBoundingClientRect();
  const bw = box.offsetWidth || 280;
  const bh = box.offsetHeight || 150;
  if (window.innerWidth < 720) {
    box.style.left = '8px';
    box.style.top = Math.max(8, window.innerHeight - bh - 10) + 'px';
  } else {
    let left = r.right + 10;
    if (left + bw > window.innerWidth - 8) left = Math.max(8, r.left - bw - 10);
    let top = Math.max(8, r.top - 12);
    if (top + bh > window.innerHeight - 8) top = Math.max(8, window.innerHeight - bh - 8);
    box.style.left = left + 'px';
    box.style.top = top + 'px';
  }
}

function hidePreview() {
  const box = $('cardPreview');
  if (!box) return;
  box.hidden = true;
  box.innerHTML = '';
}

function attachPreview(el, def) {
  if (!def) return;
  el.addEventListener('mouseenter', () => showPreview(def, el));
  el.addEventListener('mouseleave', hidePreview);
  el.addEventListener('focusin', () => showPreview(def, el));
  el.addEventListener('focusout', (ev) => {
    if (!ev.relatedTarget || !el.contains(ev.relatedTarget)) hidePreview();
  });
}

/* ---------- rendering ---------- */

function permLabel(game, perm) {
  if (perm.is_token) return `${perm.token_subtype || 'Token'} ${perm.token_power || 1}/${perm.token_toughness || 1}`;
  let label = perm.def_name;
  const counters = perm.counters || {};
  const keys = Object.keys(counters);
  if (keys.length) label += ' [' + keys.map(k => `${counters[k]} ${k}`).join(', ') + ']';
  if (perm.tapped) label += ' (tapped)';
  return label;
}

function viewSeat() {
  if (!S.game) return 0;
  return S.playingAs === 'auto' ? S.game.priority : Number(S.playingAs);
}

function currentTargetSlot() {
  if (!S.targeting) return null;
  return S.targeting.slots[S.targeting.chosen.length] || null;
}

function targetableOpt(kind, key, value) {
  const slot = currentTargetSlot();
  if (!slot) return false;
  return slot.options.some(o => o.kind === kind && o[key] === value);
}

function buildCardEl(game, cardId, playerIdx, legalPlay, legalCast) {
  const name = cardName(game, cardId);
  const def = S.cardDefs[name] || null;
  const card = mk('div', 'game-card hand-card');
  card.dataset.color = cardPalette(def);
  card.dataset.card = String(cardId);
  card.setAttribute('role', 'group');
  const ariaBits = [name];
  if (def) {
    const ct = costText(def);
    if (ct) ariaBits.push(ct);
    const tl = typeLine(def);
    if (tl) ariaBits.push(tl);
  }
  card.setAttribute('aria-label', ariaBits.join(', '));
  card.tabIndex = 0;

  const head = mk('div', 'card-head');
  head.appendChild(mk('span', 'card-name', name));
  if (def) head.appendChild(buildPips(def));
  card.appendChild(head);
  card.appendChild(mk('div', 'card-art'));
  if (def) {
    card.appendChild(mk('div', 'card-type', typeLine(def)));
    if (def.oracle_text) card.appendChild(mk('div', 'card-text', def.oracle_text));
    if (def.power !== null && def.power !== undefined) {
      card.appendChild(mk('div', 'card-pt', `${def.power}/${def.toughness}`));
    }
  }

  const actions = mk('div', 'card-actions');
  if (legalPlay) {
    const btn = mk('button', '', 'Play land');
    btn.type = 'button';
    btn.setAttribute('aria-label', `Play ${name} as a land`);
    btn.addEventListener('click', (ev) => { ev.stopPropagation(); doAction({ type: 'play_land', player: playerIdx, card: cardId }); });
    actions.appendChild(btn);
  }
  if (legalCast) {
    const btn = mk('button', '', 'Cast');
    btn.type = 'button';
    btn.title = `Cost ${legalCast.mana_cost}` + (legalCast.modes && legalCast.modes.length ? ' · choose mode' : '');
    btn.setAttribute('aria-label', `Cast ${name}`);
    btn.addEventListener('click', (ev) => { ev.stopPropagation(); castFromLegal(playerIdx, legalCast, btn); });
    actions.appendChild(btn);
  }
  if (actions.children.length) card.appendChild(actions);

  card.addEventListener('click', (ev) => {
    if (ev.target && ev.target.closest && ev.target.closest('button')) return;
    if (legalPlay) doAction({ type: 'play_land', player: playerIdx, card: cardId });
    else if (legalCast) castFromLegal(playerIdx, legalCast, card);
  });
  attachPreview(card, def);
  return card;
}

function buildHandBacks(count, playerName) {
  const wrap = mk('div', 'hand-backs');
  wrap.setAttribute('role', 'img');
  wrap.setAttribute('aria-label', `${playerName}'s hand: ${count} hidden cards`);
  wrap.title = `${playerName}'s hand: ${count} cards (hidden)`;
  const shown = Math.min(count, 8);
  for (let i = 0; i < shown; i++) {
    const back = mk('span', 'hand-back');
    back.setAttribute('aria-hidden', 'true');
    wrap.appendChild(back);
  }
  return wrap;
}

function buildPermEl(game, perm) {
  const el = mk('div', 'perm game-card');
  el.dataset.permId = String(perm.id);
  const def = perm.is_token ? null : (S.cardDefs[perm.def_name] || null);
  if (def) el.dataset.color = cardPalette(def);
  const label = permLabel(game, perm);
  el.title = def && def.oracle_text ? `${perm.def_name}: ${def.oracle_text}` : label;
  el.setAttribute('aria-label', label);
  el.tabIndex = 0;
  const head = mk('div', 'card-head');
  head.appendChild(mk('span', 'card-name', perm.is_token ? label : perm.def_name));
  if (def) head.appendChild(buildPips(def));
  el.appendChild(head);
  if (perm.tapped) {
    const tag = mk('span', 'tap-tag', 'tapped');
    el.appendChild(tag);
  }
  if (def && def.power !== null && def.power !== undefined) {
    el.appendChild(mk('div', 'card-pt', `${def.power}/${def.toughness}`));
  }
  if (perm.counters && Object.keys(perm.counters).length) {
    const cs = Object.keys(perm.counters).map(k => `${perm.counters[k]} ${k}`).join(', ');
    el.appendChild(mk('span', 'tap-tag', cs));
  }
  attachPreview(el, def);
  if (targetableOpt('permanent', 'id', perm.id)) {
    el.classList.add('targetable');
    el.addEventListener('click', () => selectTargetOption({ kind: 'permanent', id: perm.id }));
  } else {
    el.addEventListener('click', () => inspectPerm(perm.id));
  }
  return el;
}

function showZone(playerIdx, key) {
  if (!S.game) return;
  const p = S.game.players[playerIdx];
  if (!p) return;
  const names = (p[key] || []).map(cid => cardName(S.game, cid));
  const label = ZONE_LABELS[key] || key;
  let text;
  if (key === 'library') {
    text = `${p.name}'s Deck — ${names.length} cards (order hidden).\nTop card is not revealed by the table view.`;
  } else {
    text = `${p.name}'s ${label} (${names.length})\n` + (names.length ? names.map((n, i) => `${i + 1}. ${n}`).join('\n') : 'Empty.');
  }
  S.selectedPerm = null;
  setText('inspector', text);
}

function buildZonePile(player, idx, key) {
  const cards = player[key] || [];
  const label = ZONE_LABELS[key] || key;
  const btn = mk('button', 'zone-pile');
  btn.type = 'button';
  btn.dataset.zone = key;
  btn.setAttribute('aria-label', `${player.name}'s ${label}, ${cards.length} cards`);
  btn.title = `${label}: ${cards.length}`;
  const icon = mk('span', 'zone-icon', key === 'library' ? '▤' : key === 'graveyard' ? '⚑' : '✦');
  icon.setAttribute('aria-hidden', 'true');
  btn.appendChild(icon);
  btn.appendChild(mk('span', 'zone-count', String(cards.length)));
  btn.addEventListener('click', () => showZone(idx, key));
  return btn;
}

function buildSeat(game, p, idx, seatIdx) {
  const seat = mk('div', 'seat ' + (idx === seatIdx ? 'local' : 'opponent'));
  seat.dataset.playerIdx = String(idx);
  const hud = mk('div', 'seat-hud');

  const head = mk('div', 'player-head');
  head.dataset.playerIdx = String(idx);
  const life = mk('span', 'life-badge', String(p.life));
  life.setAttribute('aria-label', `${p.name} life total ${p.life}`);
  head.appendChild(life);
  const identity = mk('div', 'seat-identity');
  const tags = [];
  if (idx === game.active) tags.push('active');
  if (idx === game.priority) tags.push('priority');
  if (idx === seatIdx) tags.push('playing');
  const nameRow = mk('div');
  nameRow.appendChild(mk('span', 'seat-name', p.name));
  if (tags.length) {
    const tg = mk('span', 'seat-tags', ' · ' + tags.join(' · '));
    nameRow.appendChild(tg);
  }
  identity.appendChild(nameRow);
  head.appendChild(identity);
  if (targetableOpt('player', 'player', idx)) {
    head.classList.add('targetable');
    head.addEventListener('click', () => selectTargetOption({ kind: 'player', player: idx }));
  }
  hud.appendChild(head);

  const piles = mk('div', 'zone-piles');
  piles.appendChild(buildZonePile(p, idx, 'library'));
  piles.appendChild(buildZonePile(p, idx, 'graveyard'));
  piles.appendChild(buildZonePile(p, idx, 'exile'));
  hud.appendChild(piles);
  hud.appendChild(mk('span', 'mana-pool', `Pool ${(p.pool && p.pool.total) || 0}`));
  seat.appendChild(hud);

  const isLocal = idx === seatIdx;
  const canAct = isLocal && !S.targeting;
  if (!isLocal) {
    if (p.hand.length) seat.appendChild(buildHandBacks(p.hand.length, p.name));
    const bf = mk('div', 'battlefield');
    const mine = game.battlefield.filter(b => b.controller === idx);
    if (mine.length) mine.forEach(perm => bf.appendChild(buildPermEl(game, perm)));
    else bf.appendChild(mk('span', 'bf-empty', 'No permanents on the battlefield'));
    seat.appendChild(bf);
    return seat;
  }

  const bf = mk('div', 'battlefield');
  const mine = game.battlefield.filter(b => b.controller === idx);
  if (mine.length) mine.forEach(perm => bf.appendChild(buildPermEl(game, perm)));
  else bf.appendChild(mk('span', 'bf-empty', 'No permanents on the battlefield'));
  seat.appendChild(bf);

  const handTitle = mk('div', 'pile-title');
  handTitle.textContent = `Hand (${p.hand.length})`;
  seat.appendChild(handTitle);
  const handFan = mk('div', 'hand-fan');
  if (!p.hand.length) {
    handFan.appendChild(mk('span', 'bf-empty', 'No cards in hand'));
  } else {
    p.hand.forEach(cid => {
      const legalPlay = canAct ? S.legal.find(a => a.type === 'play_land' && a.card === cid) : undefined;
      const legalCast = canAct ? S.legal.find(a => a.type === 'cast_spell' && a.card === cid) : undefined;
      handFan.appendChild(buildCardEl(game, cid, idx, legalPlay, legalCast));
    });
  }
  seat.appendChild(handFan);
  return seat;
}

function renderPlayers() {
  const wrap = $('players');
  if (!wrap) return;
  wrap.innerHTML = '';
  hidePreview();
  const empty = $('arenaEmpty');
  if (!S.game) {
    if (empty) empty.hidden = false;
    return;
  }
  if (empty) empty.hidden = true;
  const g = S.game;
  const seatIdx = viewSeat();
  const order = [...g.players.keys()].sort((a, b) => (a === seatIdx ? 1 : 0) - (b === seatIdx ? 1 : 0));
  for (const idx of order) {
    wrap.appendChild(buildSeat(g, g.players[idx], idx, seatIdx));
  }
}

function renderStack() {
  const el = $('stack');
  if (!el) return;
  el.innerHTML = '';
  if (!S.game || !S.game.stack.length) {
    el.textContent = 'Stack empty';
    return;
  }
  S.game.stack.forEach((item, i) => {
    const div = mk('div', 'stack-item');
    if (item.id !== undefined) div.dataset.stackId = String(item.id);
    if (item.name) {
      div.textContent = `${i + 1}. ${item.name} (${item.kind}) — controller ${item.controller}${item.mode !== undefined && item.mode !== null ? ' · mode ' + item.mode : ''}${item.x !== undefined && item.x !== null ? ' · X=' + item.x : ''}`;
    } else {
      div.textContent = JSON.stringify(item);
    }
    if (item.id !== undefined && targetableOpt('spell', 'id', item.id)) {
      div.classList.add('targetable');
      div.addEventListener('click', () => selectTargetOption({ kind: 'spell', id: item.id }));
    }
    el.appendChild(div);
  });
}

function renderSeatSelect() {
  const sel = $('playingAs');
  if (!sel) return;
  const g = S.game;
  const wanted = g ? ['auto', ...g.players.map((_, i) => String(i))] : ['auto'];
  const have = [...sel.options].map(o => o.value);
  if (JSON.stringify(wanted) !== JSON.stringify(have)) {
    sel.innerHTML = '';
    const auto = document.createElement('option');
    auto.value = 'auto';
    auto.textContent = 'Priority holder (auto)';
    sel.appendChild(auto);
    if (g) g.players.forEach((p, i) => {
      const o = document.createElement('option');
      o.value = String(i);
      o.textContent = `${i}: ${p.name}`;
      sel.appendChild(o);
    });
  }
  if (![...sel.options].some(o => o.value === String(S.playingAs))) S.playingAs = 'auto';
  sel.value = String(S.playingAs);
}

function targetElement(t) {
  if (t.kind === 'permanent') return document.querySelector(`[data-perm-id="${t.id}"]`);
  if (t.kind === 'player') return document.querySelector(`.player-head[data-player-idx="${t.player}"]`);
  if (t.kind === 'spell') return document.querySelector(`[data-stack-id="${t.id}"]`);
  return null;
}

function renderTargeting() {
  const banner = $('targetBanner');
  const overlay = $('targetOverlay');
  if (!banner || !overlay) return;
  if (!S.targeting || !S.game) {
    banner.hidden = true;
    overlay.innerHTML = '';
    return;
  }
  const slot = currentTargetSlot();
  banner.hidden = false;
  setText('targetPrompt', `Choose ${slot ? slot.spec : 'target'} (${S.targeting.chosen.length + 1} of ${S.targeting.slots.length}) — click a highlighted target`);
  overlay.setAttribute('viewBox', `0 0 ${window.innerWidth} ${window.innerHeight}`);
  let markup = '';
  for (const t of S.targeting.chosen) {
    const el = targetElement(t);
    if (!el) continue;
    const r = el.getBoundingClientRect();
    const x = r.left + r.width / 2;
    const y = r.top + r.height / 2;
    markup += `<line class="target-arrow" x1="${S.targeting.source.x}" y1="${S.targeting.source.y}" x2="${x}" y2="${y}"></line><circle cx="${x}" cy="${y}" r="5"></circle>`;
  }
  overlay.innerHTML = markup;
}

function renderLog() {
  if (!S.game) { setText('gameLog', 'No log yet.'); return; }
  const lines = S.game.log.slice(-40).map(l => `T${l.turn} ${l.phase}: ${l.text}`);
  setText('gameLog', lines.join('\n') || 'No log yet.');
}

function renderPanels() {
  const dec = $('decisionPanel');
  const trg = $('triggerPanel');
  const mana = $('manaPanel');
  if (S.game && S.game.pending_decision) {
    const panel = S.game.pending_decision;
    dec.hidden = false;
    setText('decisionPrompt', panel.prompt || `Choose (${panel.kind}, min ${panel.min}, max ${panel.max})`);
    const opts = $('decisionOptions');
    opts.innerHTML = '';
    panel.options.forEach(o => {
      const b = document.createElement('button');
      b.type = 'button';
      b.className = 'option';
      b.textContent = o;
      b.addEventListener('click', () => {
        opts.querySelectorAll('.option').forEach(x => x.classList.remove('selected'));
        b.classList.add('selected');
        S.decisionSelection = o;
      });
      opts.appendChild(b);
    });
  } else {
    dec.hidden = true;
  }
  if (S.game && S.game.pending_triggers && S.game.pending_triggers.length) {
    trg.hidden = false;
    const list = $('triggerList');
    list.innerHTML = '';
    for (const t of S.game.pending_triggers) {
      const li = document.createElement('li');
      li.textContent = `${t.source} (controller ${t.controller}): ${t.text}`;
      list.appendChild(li);
    }
  } else {
    trg.hidden = true;
  }
  const empty = $('decisionEmpty');
  if (empty) empty.hidden = !dec.hidden || !trg.hidden || (mana && !mana.hidden);
}

function renderTurnStrip() {
  const g = S.game;
  if (!g) {
    setText('turnLabel', 'TURN 1');
    setText('priorityLabel', 'PRIORITY');
    setText('activeLabel', 'No active player');
    return;
  }
  const active = g.players[g.active] ? g.players[g.active].name : '—';
  const priority = g.players[g.priority] ? g.players[g.priority].name : '—';
  setText('turnLabel', `TURN ${g.turn}`);
  setText('priorityLabel', `${priority.toUpperCase()} — PRIORITY`);
  setText('activeLabel', `${active} active`);
}

function render() {
  renderPhases();
  renderSeatSelect();
  renderPlayers();
  renderStack();
  renderLog();
  renderPanels();
  renderTargeting();
  updateAutoLabels();
  renderTurnStrip();
  if (!S.game) {
    setText('gameStatus', 'No game yet.');
    return;
  }
  const g = S.game;
  const status = [
    `game ${g.id}`,
    `turn ${g.turn}`,
    `phase ${g.phase}`,
    `priority ${g.players[g.priority].name}`,
    g.goldfish ? 'goldfish' : '',
    `hash ${(g.state_hash || '').slice(0, 12)}`,
    g.game_over ? `GAME OVER: ${g.game_over.winner} wins (${g.game_over.reason})` : '',
    g.clock ? `clock: ${Math.round(Math.min(...g.clock.remaining_ms) / 1000)}s min remaining` : ''
  ].filter(Boolean).join(' · ');
  setText('gameStatus', status);
  renderPhaseExplain();
}

/* ---------- actions ---------- */

async function inspectPerm(permId) {
  if (!S.gameId) return;
  S.selectedPerm = permId;
  try {
    const trace = await api(`/api/games/${S.gameId}/layers/${permId}`);
    setText('inspector', JSON.stringify(trace, null, 2));
  } catch (e) {
    setText('inspector', 'Layer trace failed: ' + e.message);
  }
}

async function refreshGame() {
  if (!S.gameId) return;
  const data = await api(`/api/games/${S.gameId}`);
  S.game = data.game;
  S.legal = data.legal || [];
  if (S.playingAs !== 'auto') {
    try {
      const legal = await api(`/api/games/${S.gameId}/legal?player=${S.playingAs}`);
      S.legal = legal.actions || [];
    } catch (e) { /* keep priority legal */ }
  }
  render();
  scheduleAutoPass();
}

async function doAction(action) {
  if (!S.gameId) return null;
  try {
    const data = await api(`/api/games/${S.gameId}/action`, 'POST', { action });
    S.game = data.game;
    S.legal = data.legal || [];
    S.targeting = null;
    render();
    renderEvents(data.events);
    scheduleAutoPass();
    return data;
  } catch (e) {
    setText('gameStatus', 'Action rejected: ' + e.message);
    return null;
  }
}

function renderEvents(events) {
  if (!events || !events.length) return;
  const el = $('inspector');
  if (!el) return;
  el.textContent = 'Last events:\n' + events.join('\n') + '\n\n' + el.textContent;
}

function finishCastAction(playerIdx, legalCast, targets, sourceEl) {
  const action = { type: 'cast_spell', player: playerIdx, card: legalCast.card, targets };
  if (legalCast.modes && legalCast.modes.length > 1) {
    const choice = window.prompt('Choose mode (0-based index):\n' + legalCast.modes.map((m, i) => `${i}: ${m}`).join('\n'), '0');
    if (choice === null) return;
    action.mode = parseInt(choice, 10) || 0;
  }
  doAction(action);
}

function castFromLegal(playerIdx, legalCast, sourceEl) {
  if (!legalCast) return;
  const needs = legalCast.targets || [];
  if (!needs.length) {
    finishCastAction(playerIdx, legalCast, [], sourceEl);
    return;
  }
  const slotOpts = legalCast.target_options || [];
  const slots = needs.map((spec, i) => ({ spec, options: slotOpts[i] || [] }));
  const empty = slots.find(s => !s.options.length);
  if (empty) {
    setText('gameStatus', `No legal ${empty.spec} available.`);
    return;
  }
  const r = sourceEl ? sourceEl.getBoundingClientRect() : { left: 20, top: 20, width: 0, height: 0 };
  S.targeting = {
    playerIdx,
    legalCast,
    slots,
    chosen: [],
    source: { x: r.left + r.width / 2, y: r.top + r.height / 2 },
    sourceEl
  };
  render();
}

function selectTargetOption(opt) {
  if (!S.targeting || !S.game) return;
  const slot = currentTargetSlot();
  if (!slot) return;
  const legal = slot.options.find(o => o.kind === opt.kind && (opt.kind === 'player' ? o.player === opt.player : o.id === opt.id));
  if (!legal) return;
  const target = legal.kind === 'player'
    ? { kind: 'player', player: legal.player }
    : legal.kind === 'permanent'
      ? { kind: 'permanent', id: legal.id }
      : { kind: 'spell', id: legal.id };
  S.targeting.chosen.push(target);
  if (S.targeting.chosen.length >= S.targeting.slots.length) {
    const { playerIdx, legalCast, chosen, sourceEl } = S.targeting;
    S.targeting = null;
    finishCastAction(playerIdx, legalCast, chosen, sourceEl);
  } else {
    render();
  }
}

function cancelTargeting() {
  S.targeting = null;
  render();
}

function scheduleAutoPass() {
  setTimeout(() => { maybeAutoPass(); }, 0);
}

async function maybeAutoPass() {
  if (!S.gameId || !S.game || !S.autoPass || S.holdPriority || S.autoPassBusy || S.targeting) return;
  const g = S.game;
  if (g.game_over || g.pending_decision || (g.pending_triggers && g.pending_triggers.length)) return;
  if (currentPhaseStopMode() === 'every_time') return;
  if (S.playingAs !== 'auto' && Number(S.playingAs) !== g.priority) return;
  if (!(S.legal.length === 1 && S.legal[0].type === 'pass_priority')) return;
  if (S.lastAutoHash === g.state_hash) return;
  S.autoPassBusy = true;
  S.lastAutoHash = g.state_hash;
  try {
    const data = await api(`/api/games/${S.gameId}/auto-pass`, 'POST', { hold_priority: false });
    S.game = data.game;
    S.legal = data.legal || [];
    render();
    renderEvents(data.events);
  } catch (e) {
    setText('gameStatus', 'Auto-pass failed: ' + e.message);
  } finally {
    S.autoPassBusy = false;
  }
}

function updateAutoLabels() {
  setText('autoPassToggle', `Auto-pass: ${S.autoPass ? 'on' : 'off'}`);
  setText('holdPriorityToggle', `Hold priority: ${S.holdPriority ? 'on' : 'off'}`);
}

async function toggleAutoSetting(key) {
  const value = key === 'auto_pass' ? !S.autoPass : !S.holdPriority;
  try {
    await api('/api/settings/set', 'POST', { key, value });
    if (key === 'auto_pass') S.autoPass = value;
    else S.holdPriority = value;
    updateAutoLabels();
    if (S.autoPass && !S.holdPriority) scheduleAutoPass();
  } catch (e) {
    setText('gameStatus', 'Setting failed: ' + e.message);
  }
}

function selectedPlayer() {
  return S.game ? S.game.priority : 0;
}

async function onNewGame(ev) {
  ev.preventDefault();
  const puzzleId = $('puzzleSelect').value;
  let body;
  if (puzzleId) {
    body = { puzzle_id: puzzleId };
  } else {
    const players = $('playerNames').value.split(',').map(s => s.trim()).filter(Boolean);
    body = { seed: parseInt($('seed').value, 10) || 45, players };
  }
  body.goldfish = Boolean($('goldfish') && $('goldfish').checked);
  try {
    const data = await api('/api/games', 'POST', body);
    S.gameId = data.game.id;
    S.game = data.game;
    S.playingAs = 'auto';
    S.targeting = null;
    S.lastAutoHash = null;
    await refreshGame();
    setText('inspector', 'New game ' + S.gameId + '\n' + (data.game.phase_explanation || ''));
  } catch (e) {
    setText('gameStatus', 'Could not create game: ' + e.message);
  }
}

async function autoStartGame() {
  if (S.gameId || S.booting) return;
  S.booting = true;
  try {
    const data = await api('/api/games', 'POST', { seed: 45, players: ['Alice', 'Bob'] });
    S.gameId = data.game.id;
    S.game = data.game;
    S.playingAs = 'auto';
    await refreshGame();
    setText('inspector', 'New game ' + S.gameId + '\n' + (data.game.phase_explanation || ''));
  } catch (e) {
    setText('gameStatus', 'Could not create game: ' + e.message);
  } finally {
    S.booting = false;
  }
}

async function onPass() {
  if (!S.game) return;
  if (S.game.pending_triggers && S.game.pending_triggers.length) {
    const order = S.game.pending_triggers.map(t => t.id);
    await doAction({ type: 'order_triggers', player: S.game.priority, order });
    return;
  }
  await doAction({ type: 'pass_priority', player: selectedPlayer() });
}

async function onEndTurn() {
  if (!S.gameId || !S.game || S.endTurnBusy) return;
  S.endTurnBusy = true;
  const startTurn = S.game.turn;
  const startActive = S.game.active;
  try {
    for (let i = 0; i < 240; i++) {
      const g = S.game;
      if (!g || g.game_over) break;
      if (g.turn !== startTurn || g.active !== startActive) break;
      if (g.pending_decision || (g.pending_triggers && g.pending_triggers.length)) break;
      const before = g.state_hash;
      const res = await doAction({ type: 'pass_priority', player: g.priority });
      if (!res) break;
      if (S.game && S.game.state_hash === before) break;
    }
  } finally {
    S.endTurnBusy = false;
  }
}

async function onAttack() {
  if (!S.game) return;
  const g = S.game;
  const attackers = g.battlefield
    .filter(p => p.controller === g.active && !p.tapped && !p.summoning_sick)
    .map(p => p.id);
  await doAction({ type: 'declare_attackers', player: g.active, attackers });
}

async function onBlock() {
  if (!S.game) return;
  await doAction({ type: 'declare_blockers', player: (S.game.active + 1) % S.game.players.length, blocks: [] });
}

async function onDecisionConfirm() {
  if (!S.game || !S.game.pending_decision) return;
  const choice = S.decisionSelection || S.game.pending_decision.options[0];
  await doAction({ type: 'choose_decision', player: S.game.priority, choice: [choice] });
  S.decisionSelection = null;
}

async function onTriggerConfirm() {
  if (!S.game) return;
  const order = S.game.pending_triggers.map(t => t.id);
  await doAction({ type: 'order_triggers', player: S.game.priority, order });
}

async function onResync() {
  if (!S.gameId) return;
  try {
    const data = await api(`/api/games/${S.gameId}/resync`);
    S.game = data.game;
    await refreshGame();
    setText('inspector', `Resync: replay_verified=${data.replay_verified} replay_hash=${data.replay_hash}`);
  } catch (e) {
    setText('gameStatus', 'Resync failed: ' + e.message);
  }
}

async function onManaPlan(execute) {
  if (!S.gameId) { setText('manaResult', 'Create a game first.'); return; }
  const split = (v) => v.split(',').map(s => s.trim().toUpperCase()).filter(Boolean);
  const body = {
    player: selectedPlayer(),
    cost: $('manaCost').value.trim(),
    x: parseInt($('manaX').value, 10) || 0,
    require: split($('manaRequire').value),
    exclude: split($('manaExclude').value),
    prefer: split($('manaPrefer').value),
    pay_life: $('manaPayLife').value === 'true',
    execute: !!execute
  };
  try {
    const data = await api(`/api/games/${S.gameId}/mana-plan`, 'POST', body);
    S.pendingPlan = data.plan;
    setText('manaResult', JSON.stringify(data, null, 2));
    if (execute) await refreshGame();
  } catch (e) {
    setText('manaResult', 'Mana plan failed: ' + e.message);
  }
}

async function onManaUndo() {
  if (!S.gameId) return;
  try {
    const data = await api(`/api/games/${S.gameId}/mana-undo`, 'POST', {});
    setText('manaResult', JSON.stringify(data, null, 2));
    await refreshGame();
  } catch (e) {
    setText('manaResult', 'Undo failed: ' + e.message);
  }
}

async function onDeckParse() {
  const text = $('deckText').value;
  const format = $('deckFormat').value;
  try {
    const parsed = await api('/api/decks/parse', 'POST', { text });
    const leg = await api('/api/decks/legality', 'POST', { text, format });
    setText('deckResult', JSON.stringify({ total: parsed.total, deck_total: parsed.deck_total, commander_total: parsed.commander_total, legality: leg.report }, null, 2));
  } catch (e) {
    setText('deckResult', 'Deck error: ' + e.message);
  }
}

async function onCatalogue() {
  const q = $('catalogueQuery').value.trim();
  try {
    const data = await api('/api/decks/catalogue' + (q ? `?q=${encodeURIComponent(q)}` : ''));
    setText('deckResult', JSON.stringify(data, null, 2));
  } catch (e) {
    setText('deckResult', 'Catalogue error: ' + e.message);
  }
}

async function onLobbyCreate() {
  try {
    const data = await api('/api/lobbies', 'POST', { host: $('lobbyHost').value.trim(), format: $('lobbyFormat').value, public: true, hide_ip: true });
    $('lobbyCode').value = data.lobby.code;
    setText('lobbyResult', JSON.stringify(data, null, 2));
  } catch (e) { setText('lobbyResult', 'Lobby error: ' + e.message); }
}

async function lobbyCall(path, body) {
  const code = $('lobbyCode').value.trim();
  try {
    const data = await api(`/api/lobbies/${encodeURIComponent(code)}/${path}`, 'POST', body);
    setText('lobbyResult', JSON.stringify(data, null, 2));
  } catch (e) { setText('lobbyResult', 'Lobby error: ' + e.message); }
}

async function onSettingsSave(ev) {
  ev.preventDefault();
  const key = $('settingKey').value;
  let raw = $('settingValue').value;
  let value = raw;
  if (raw === 'true') value = true;
  else if (raw === 'false') value = false;
  else if (/^-?\d+(\.\d+)?$/.test(raw)) value = Number(raw);
  try {
    const data = await api('/api/settings/set', 'POST', { key, value });
    setText('settingsInfo', JSON.stringify(data, null, 2));
    const refreshed = await api('/api/settings');
    applySettings(refreshed.settings || {});
  } catch (e) { setText('settingsInfo', 'Settings error: ' + e.message); }
}

function applySettings(settings) {
  const root = document.documentElement;
  if (settings.theme) root.dataset.theme = String(settings.theme);
  if (settings.animations === false || settings.animations === 'off') root.dataset.animations = 'off';
  else root.dataset.animations = 'on';
  const scale = parseFloat(settings.card_scale);
  if (!Number.isNaN(scale) && scale > 0) root.style.setProperty('--card-scale', String(scale));
  if (settings.player_name) { const host = $('lobbyHost'); if (host && host.value === 'Alice') host.value = String(settings.player_name); }
  if (settings.preferred_format) {
    for (const id of ['deckFormat', 'lobbyFormat']) {
      const sel = $(id);
      if (sel && [...sel.options].some(o => o.value === settings.preferred_format)) sel.value = settings.preferred_format;
    }
  }
  const truthy = (v) => v === true || ['on', 'true', '1'].includes(String(v).toLowerCase());
  S.autoPass = truthy(settings.auto_pass);
  S.holdPriority = truthy(settings.hold_priority);
  updateAutoLabels();
  if (S.game) scheduleAutoPass();
}

async function loadSettings() {
  try {
    const data = await api('/api/settings');
    applySettings(data.settings || {});
    setText('settingsInfo', JSON.stringify(data, null, 2));
  } catch (e) { setText('settingsInfo', 'Settings error: ' + e.message); }
}

async function onCustomCard() {
  try {
    const spec = JSON.parse($('customCard').value);
    const data = await api('/api/cards/custom', 'POST', spec);
    if (data && data.card && data.card.name) S.cardDefs[data.card.name] = data.card;
    setText('customCardResult', JSON.stringify(data, null, 2));
  } catch (e) {
    setText('customCardResult', 'Compile error: ' + e.message);
  }
}

function populateHelp() {
  if (!S.help) return;
  const lines = S.help.shortcuts.map(s => `${s.keys.padEnd(8)} ${s.action}`).join('\n');
  const phases = S.help.phases.map(p => `${p.phase}: ${p.explain}`).join('\n');
  const box = $('turnHelp');
  box.hidden = false;
  box.textContent = 'Keyboard shortcuts\n' + lines + '\n\nPhases\n' + phases;
}

async function onHelp() {
  try {
    if (!S.help) await loadHelp();
    populateHelp();
    if (!S.menuOpen) openMenu('table');
  } catch (e) { setText('gameStatus', 'Help failed: ' + e.message); }
}

/* ---------- menu dialog ---------- */

function selectMenuPane(name) {
  const panes = ['play', 'table', 'settings', 'developer'];
  if (!panes.includes(name)) name = 'play';
  document.querySelectorAll('.menu-tabs [role="tab"]').forEach(tab => {
    const on = tab.dataset.pane === name;
    tab.setAttribute('aria-selected', on ? 'true' : 'false');
    tab.tabIndex = on ? 0 : -1;
  });
  panes.forEach(p => {
    const pane = $('pane-' + p);
    if (pane) pane.hidden = p !== name;
  });
}

function openMenu(pane) {
  const dlg = $('menuDialog');
  if (!dlg) return;
  S.lastFocused = document.activeElement;
  dlg.hidden = false;
  S.menuOpen = true;
  selectMenuPane(pane || 'play');
  const tab = document.querySelector(`.menu-tabs [data-pane="${pane || 'play'}"]`);
  if (tab) tab.focus();
}

function closeMenu() {
  const dlg = $('menuDialog');
  if (!dlg || dlg.hidden) return;
  dlg.hidden = true;
  S.menuOpen = false;
  if (S.lastFocused && typeof S.lastFocused.focus === 'function') S.lastFocused.focus();
}

function wireMenu() {
  const menuBtn = $('menuButton');
  if (menuBtn) menuBtn.addEventListener('click', () => openMenu('play'));
  const lobbyBtn = $('lobbyButton');
  if (lobbyBtn) lobbyBtn.addEventListener('click', () => openMenu('play'));
  const buildBtn = $('buildButton');
  if (buildBtn) buildBtn.addEventListener('click', () => openMenu('developer'));
  const closeBtn = $('menuClose');
  if (closeBtn) closeBtn.addEventListener('click', closeMenu);
  const dlg = $('menuDialog');
  if (dlg) dlg.addEventListener('click', (ev) => { if (ev.target === dlg) closeMenu(); });
  document.querySelectorAll('.menu-tabs [role="tab"]').forEach(tab => {
    tab.addEventListener('click', () => selectMenuPane(tab.dataset.pane));
    tab.addEventListener('keydown', (ev) => {
      const tabs = [...document.querySelectorAll('.menu-tabs [role="tab"]')];
      const i = tabs.indexOf(tab);
      let next = null;
      if (ev.key === 'ArrowRight') next = tabs[(i + 1) % tabs.length];
      else if (ev.key === 'ArrowLeft') next = tabs[(i - 1 + tabs.length) % tabs.length];
      else if (ev.key === 'Home') next = tabs[0];
      else if (ev.key === 'End') next = tabs[tabs.length - 1];
      if (next) {
        ev.preventDefault();
        selectMenuPane(next.dataset.pane);
        next.focus();
      }
    });
  });
  const helpLoad = $('helpLoadButton');
  if (helpLoad) helpLoad.addEventListener('click', onHelp);
  const menuPass = $('menuPassButton');
  if (menuPass) menuPass.addEventListener('click', onPass);
  const menuResync = $('menuResyncButton');
  if (menuResync) menuResync.addEventListener('click', onResync);
}

/* ---------- keyboard and wiring ---------- */

function onKey(ev) {
  if (ev.key === 'Escape') {
    if (S.menuOpen) { closeMenu(); return; }
    if (S.targeting) { cancelTargeting(); return; }
    const mana = $('manaPanel');
    if (mana) mana.hidden = true;
    const help = $('turnHelp');
    if (help) help.hidden = true;
    hidePreview();
    return;
  }
  if (S.menuOpen) return;
  if (ev.target && ['INPUT', 'TEXTAREA', 'SELECT'].includes(ev.target.tagName)) return;
  const k = ev.key;
  if (k === ' ') { ev.preventDefault(); onPass(); }
  else if (k === 'a' || k === 'A') onAttack();
  else if (k === 'b' || k === 'B') onBlock();
  else if (k === 'u' || k === 'U') onResync();
  else if (k === 'z' || k === 'Z') onManaUndo();
  else if (k === 'm' || k === 'M') { const p = $('manaPanel'); if (p) p.hidden = false; renderPanels(); }
  else if (k === '?') onHelp();
  else if (k === 'Escape') { if (S.targeting) cancelTargeting(); }
}

function wire() {
  $('newGameForm').addEventListener('submit', onNewGame);
  $('passButton').addEventListener('click', onPass);
  $('attackButton').addEventListener('click', onAttack);
  $('blockButton').addEventListener('click', onBlock);
  $('endTurnButton').addEventListener('click', onEndTurn);
  $('resyncButton').addEventListener('click', onResync);
  $('helpButton').addEventListener('click', onHelp);
  $('decisionConfirm').addEventListener('click', onDecisionConfirm);
  $('decisionCancel').addEventListener('click', () => { $('decisionPanel').hidden = true; renderPanels(); });
  $('triggerConfirm').addEventListener('click', onTriggerConfirm);
  $('manaPlanButton').addEventListener('click', () => onManaPlan(false));
  $('manaExecuteButton').addEventListener('click', () => onManaPlan(true));
  $('manaUndoButton').addEventListener('click', onManaUndo);
  $('manaToggle').addEventListener('click', () => { const p = $('manaPanel'); p.hidden = !p.hidden; renderPanels(); });
  $('deckParseButton').addEventListener('click', onDeckParse);
  $('catalogueButton').addEventListener('click', onCatalogue);
  $('lobbyCreateButton').addEventListener('click', onLobbyCreate);
  $('lobbyJoinButton').addEventListener('click', () => lobbyCall('join', { name: $('lobbyHost').value.trim() }));
  $('lobbyReadyButton').addEventListener('click', () => lobbyCall('ready', { name: $('lobbyHost').value.trim(), ready: true }));
  $('lobbyStartButton').addEventListener('click', () => lobbyCall('start', { name: $('lobbyHost').value.trim() }));
  $('lobbyChatButton').addEventListener('click', () => lobbyCall('chat', { name: $('lobbyHost').value.trim(), text: $('lobbyChat').value }));
  $('lobbyDisconnectButton').addEventListener('click', () => lobbyCall('disconnect', { name: $('lobbyHost').value.trim() }));
  $('lobbyTickButton').addEventListener('click', () => lobbyCall('tick', {}));
  $('settingsForm').addEventListener('submit', onSettingsSave);
  $('customCardButton').addEventListener('click', onCustomCard);
  $('autoPassToggle').addEventListener('click', () => toggleAutoSetting('auto_pass'));
  $('holdPriorityToggle').addEventListener('click', () => toggleAutoSetting('hold_priority'));
  $('targetCancel').addEventListener('click', cancelTargeting);
  $('playingAs').addEventListener('change', () => {
    const v = $('playingAs').value;
    S.playingAs = v === 'auto' ? 'auto' : Number(v);
    if (S.gameId) refreshGame();
  });
  window.addEventListener('resize', () => { if (S.targeting) renderTargeting(); if (!$('cardPreview').hidden) hidePreview(); });
  document.addEventListener('keydown', onKey);
  wireMenu();
}

document.addEventListener('DOMContentLoaded', async () => {
  loadStopModes();
  wire();
  refreshHealth();
  loadPuzzles();
  loadSettings();
  await Promise.all([loadCardDefs(), loadHelp()]);
  renderPhases();
  autoStartGame();
});
