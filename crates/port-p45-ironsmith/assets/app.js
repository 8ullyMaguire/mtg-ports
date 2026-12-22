/* P45 Ironsmith UI — plain JS, no build step, talks only to the local binary. */
'use strict';

const S = { gameId: null, game: null, legal: [], selectedPerm: null, pendingPlan: null };

function $(id) { return document.getElementById(id); }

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

async function refreshHealth() {
  try {
    const h = await api('/healthz');
    setText('health', `online · ${h.port} v${h.version} · cards ${h.cards} · routes ${h.routes} · wasm exports ${h.wasm_exports} · ${h.runtime}`);
  } catch (e) {
    setText('health', 'offline: ' + e.message);
  }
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

function phaseList() {
  return ['untap', 'upkeep', 'draw', 'precombat_main', 'begin_combat', 'declare_attackers',
    'declare_blockers', 'combat_damage', 'end_combat', 'postcombat_main', 'end_step', 'cleanup'];
}

function renderPhases() {
  const track = $('phaseTrack');
  track.innerHTML = '';
  const cur = S.game ? S.game.phase : null;
  const order = phaseList();
  const idx = cur ? order.indexOf(cur) : -1;
  order.forEach((p, i) => {
    const chip = document.createElement('span');
    chip.className = 'phase-chip' + (p === cur ? ' current' : (idx >= 0 && i < idx ? ' done' : ''));
    chip.textContent = p;
    chip.title = cur === p && S.game ? (S.game.phase_explanation || '') : p;
    track.appendChild(chip);
  });
}

function cardName(game, cardId) {
  if (game.cards && game.cards[cardId]) return game.cards[cardId].def_name;
  return 'card #' + cardId;
}

function permLabel(game, perm) {
  if (perm.is_token) return `${perm.token_subtype || 'Token'} ${perm.token_power || 1}/${perm.token_toughness || 1}`;
  let label = perm.def_name;
  const counters = perm.counters || {};
  const keys = Object.keys(counters);
  if (keys.length) label += ' [' + keys.map(k => `${counters[k]} ${k}`).join(', ') + ']';
  if (perm.tapped) label += ' (tapped)';
  return label;
}

function renderPlayers() {
  const wrap = $('players');
  wrap.innerHTML = '';
  if (!S.game) return;
  const g = S.game;
  g.players.forEach((p, idx) => {
    const card = document.createElement('div');
    card.className = 'player-card' + (idx === g.active ? ' active' : '');
    const head = document.createElement('div');
    head.className = 'player-head';
    head.innerHTML = `<strong>${p.name}${idx === g.active ? ' (active)' : ''}${idx === g.priority ? ' · priority' : ''}</strong><span class="life">${p.life} life</span>`;
    card.appendChild(head);

    const handPile = document.createElement('div');
    handPile.className = 'pile';
    handPile.innerHTML = '<div class="pile-title">Hand (' + p.hand.length + ')</div>';
    const handRow = document.createElement('div');
    handRow.className = 'battle-row';
    p.hand.forEach(cid => {
      const name = cardName(g, cid);
      const legalPlay = S.legal.find(a => a.type === 'play_land' && a.card === cid);
      const legalCast = S.legal.find(a => a.type === 'cast_spell' && a.card === cid);
      const chip = document.createElement('span');
      chip.className = 'card-chip';
      chip.textContent = name;
      if (legalPlay) {
        const btn = document.createElement('button');
        btn.type = 'button';
        btn.textContent = 'Play land';
        btn.onclick = () => doAction({ type: 'play_land', player: idx, card: cid });
        chip.appendChild(btn);
      }
      if (legalCast) {
        const btn = document.createElement('button');
        btn.type = 'button';
        btn.textContent = 'Cast';
        btn.title = `Cost ${legalCast.mana_cost}` + (legalCast.modes && legalCast.modes.length ? ' · choose mode' : '');
        btn.onclick = () => castFromLegal(idx, legalCast);
        chip.appendChild(btn);
      }
      if (idx === g.priority && p.land_played && g.phase.match(/main/) && legalPlay === undefined && !legalCast) {
        chip.title = 'Land already played this turn';
      }
      handRow.appendChild(chip);
    });
    handPile.appendChild(handRow);
    card.appendChild(handPile);

    const bfPile = document.createElement('div');
    bfPile.className = 'pile';
    const mine = g.battlefield.filter(b => b.controller === idx);
    bfPile.innerHTML = '<div class="pile-title">Battlefield (' + mine.length + ')</div>';
    const bfRow = document.createElement('div');
    bfRow.className = 'battle-row';
    mine.forEach(perm => {
      const el = document.createElement('span');
      el.className = 'perm' + (perm.tapped ? ' tapped' : '');
      el.textContent = permLabel(g, perm);
      el.onclick = () => inspectPerm(perm.id);
      bfRow.appendChild(el);
    });
    bfPile.appendChild(bfRow);
    card.appendChild(bfPile);

    const grave = document.createElement('div');
    grave.className = 'pile';
    grave.innerHTML = `<div class="pile-title">Graveyard (${p.graveyard.length}) · Library (${p.library.length}) · Pool ${(p.pool && p.pool.total) || 0}</div>`;
    card.appendChild(grave);
    wrap.appendChild(card);
  });
}

function renderStack() {
  const el = $('stack');
  el.innerHTML = '';
  if (!S.game || !S.game.stack.length) {
    el.textContent = 'Stack empty';
    return;
  }
  S.game.stack.forEach((item, i) => {
    const div = document.createElement('div');
    div.className = 'stack-item';
    if (item.name) {
      div.textContent = `${i + 1}. ${item.name} (${item.kind}) — controller ${item.controller}${item.mode !== undefined && item.mode !== null ? ' · mode ' + item.mode : ''}${item.x !== undefined && item.x !== null ? ' · X=' + item.x : ''}`;
    } else {
      div.textContent = JSON.stringify(item);
    }
    el.appendChild(div);
  });
}

function renderLog() {
  if (!S.game) { setText('gameLog', 'No log yet.'); return; }
  const lines = S.game.log.slice(-40).map(l => `T${l.turn} ${l.phase}: ${l.text}`);
  setText('gameLog', lines.join('\n') || 'No log yet.');
}

function renderPanels() {
  const dec = $('decisionPanel');
  const trg = $('triggerPanel');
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
      b.onclick = () => {
        opts.querySelectorAll('.option').forEach(x => x.classList.remove('selected'));
        b.classList.add('selected');
        S.decisionSelection = o;
      };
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
}

function render() {
  renderPhases();
  renderPlayers();
  renderStack();
  renderLog();
  renderPanels();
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
    `hash ${(g.state_hash || '').slice(0, 12)}`,
    g.game_over ? `GAME OVER: ${g.game_over.winner} wins (${g.game_over.reason})` : '',
    g.clock ? `clock: ${Math.round(Math.min(...g.clock.remaining_ms) / 1000)}s min remaining` : ''
  ].filter(Boolean).join(' · ');
  setText('gameStatus', status);
  if (g.phase_explanation) setText('turnHelp', g.phase_explanation);
}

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
  render();
}

async function doAction(action) {
  if (!S.gameId) return;
  try {
    const data = await api(`/api/games/${S.gameId}/action`, 'POST', { action });
    S.game = data.game;
    S.legal = data.legal || [];
    render();
    renderEvents(data.events);
  } catch (e) {
    setText('gameStatus', 'Action rejected: ' + e.message);
  }
}

function renderEvents(events) {
  if (!events || !events.length) return;
  const el = $('inspector');
  el.textContent = 'Last events:\n' + events.join('\n') + '\n\n' + el.textContent;
}

function castFromLegal(playerIdx, legalCast) {
  const g = S.game;
  const opponent = g.players.findIndex((_, i) => i !== playerIdx);
  let targets = [];
  const needs = legalCast.targets || [];
  if (needs.length) {
    const kind = needs[0];
    if (kind === 'player' || kind === 'any') {
      targets = [{ kind: 'player', player: opponent >= 0 ? opponent : 0 }];
    } else if (kind === 'creature' || kind === 'permanent') {
      const candidate = g.battlefield.find(p => p.controller !== playerIdx) || g.battlefield[0];
      if (!candidate) { setText('gameStatus', 'No permanent on the battlefield to target.'); return; }
      targets = [{ kind: 'permanent', id: candidate.id }];
    } else if (kind === 'spell') {
      const spell = g.stack.find(s => s.kind === 'spell');
      if (!spell) { setText('gameStatus', 'No spell on the stack to target.'); return; }
      targets = [{ kind: 'spell', id: spell.id }];
    }
  }
  const action = { type: 'cast_spell', player: playerIdx, card: legalCast.card, targets };
  if (legalCast.modes && legalCast.modes.length > 1) {
    const choice = window.prompt('Choose mode (0-based index):\n' + legalCast.modes.map((m, i) => `${i}: ${m}`).join('\n'), '0');
    if (choice === null) return;
    action.mode = parseInt(choice, 10) || 0;
  }
  doAction(action);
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
    const players = $('players').value.split(',').map(s => s.trim()).filter(Boolean);
    body = { seed: parseInt($('seed').value, 10) || 45, players };
  }
  try {
    const data = await api('/api/games', 'POST', body);
    S.gameId = data.game.id;
    S.game = data.game;
    await refreshGame();
    setText('inspector', 'New game ' + S.gameId + '\n' + (data.game.phase_explanation || ''));
  } catch (e) {
    setText('gameStatus', 'Could not create game: ' + e.message);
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
    setText('customCardResult', JSON.stringify(data, null, 2));
  } catch (e) { setText('customCardResult', 'Compile error: ' + e.message); }
}

async function onHelp() {
  try {
    const help = await api('/api/help');
    const lines = help.shortcuts.map(s => `${s.keys.padEnd(8)} ${s.action}`).join('\n');
    const phases = help.phases.map(p => `${p.phase}: ${p.explain}`).join('\n');
    const box = $('turnHelp');
    box.hidden = false;
    box.textContent = 'Keyboard shortcuts\n' + lines + '\n\nPhases\n' + phases;
  } catch (e) { setText('gameStatus', 'Help failed: ' + e.message); }
}

function onKey(ev) {
  if (ev.target && ['INPUT', 'TEXTAREA', 'SELECT'].includes(ev.target.tagName)) return;
  const k = ev.key;
  if (k === ' ') { ev.preventDefault(); onPass(); }
  else if (k === 'a' || k === 'A') onAttack();
  else if (k === 'b' || k === 'B') onBlock();
  else if (k === 'u' || k === 'U') onResync();
  else if (k === 'z' || k === 'Z') onManaUndo();
  else if (k === 'm' || k === 'M') { $('manaPanel').hidden = false; }
  else if (k === '?') onHelp();
  else if (k === 'Escape') { $('manaPanel').hidden = true; $('turnHelp').hidden = true; }
}

function wire() {
  $('newGameForm').addEventListener('submit', onNewGame);
  $('passButton').addEventListener('click', onPass);
  $('attackButton').addEventListener('click', onAttack);
  $('blockButton').addEventListener('click', onBlock);
  $('resyncButton').addEventListener('click', onResync);
  $('helpButton').addEventListener('click', onHelp);
  $('decisionConfirm').addEventListener('click', onDecisionConfirm);
  $('decisionCancel').addEventListener('click', () => { $('decisionPanel').hidden = true; });
  $('triggerConfirm').addEventListener('click', onTriggerConfirm);
  $('manaPlanButton').addEventListener('click', () => onManaPlan(false));
  $('manaExecuteButton').addEventListener('click', () => onManaPlan(true));
  $('manaUndoButton').addEventListener('click', onManaUndo);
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
  document.addEventListener('keydown', onKey);
}

document.addEventListener('DOMContentLoaded', () => {
  wire();
  refreshHealth();
  loadPuzzles();
  loadSettings();
  renderPhases();
});
