'use strict';

const $ = (id) => document.getElementById(id);

const state = {
  decks: [],
  matches: null,
  loaded: false,
};

async function api(path, options) {
  const res = await fetch(path, options);
  const text = await res.text();
  let body;
  try { body = JSON.parse(text); } catch { body = text; }
  if (!res.ok) {
    const msg = body && body.details ? body.details : text;
    throw new Error(msg || ('HTTP ' + res.status));
  }
  return body;
}

function el(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined && text !== null) node.textContent = String(text);
  return node;
}

let toastTimer = null;
function showToast(message, isError) {
  const toast = $('toast');
  if (!toast) return;
  toast.textContent = message;
  toast.className = 'toast' + (isError ? ' error' : '');
  toast.hidden = false;
  if (toastTimer) clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { toast.hidden = true; }, 5000);
}

function stat(label, value, accent) {
  const node = el('div', 'stat' + (accent ? ' accent' : ''));
  node.append(el('strong', null, value), el('span', null, label));
  return node;
}

function miniRow(key, value) {
  const row = el('div', 'mini-row');
  row.append(el('span', 'k', key), el('span', 'v', value));
  return row;
}

function emptyRow(colspan, message) {
  const tr = el('tr');
  const td = el('td', 'empty', message);
  td.colSpan = colspan;
  tr.append(td);
  return tr;
}

function table(headers, rows, label) {
  const wrap = el('table');
  if (label) wrap.setAttribute('aria-label', label);
  const thead = el('thead');
  const hr = el('tr');
  for (const header of headers) {
    const th = el('th', null, header);
    th.scope = 'col';
    hr.append(th);
  }
  thead.append(hr);
  const tbody = el('tbody');
  for (const row of rows) tbody.append(row);
  wrap.append(thead, tbody);
  return wrap;
}

function switchView(name) {
  const views = document.querySelectorAll('main .view');
  let found = false;
  for (const view of views) {
    const active = view.dataset.view === name;
    view.hidden = !active;
    if (active) found = true;
  }
  if (!found) return;
  for (const item of document.querySelectorAll('.nav-item')) {
    if (item.dataset.view === name) item.setAttribute('aria-current', 'page');
    else item.removeAttribute('aria-current');
  }
  if (history.replaceState) history.replaceState(null, '', '#' + name);
  window.scrollTo(0, 0);
}

function switchSettings(name) {
  for (const item of document.querySelectorAll('.settings-item')) {
    if (item.dataset.settings === name) item.setAttribute('aria-current', 'true');
    else item.removeAttribute('aria-current');
  }
  for (const panel of document.querySelectorAll('.settings-panel')) {
    panel.hidden = panel.dataset.settingsPanel !== name;
  }
  if (name === 'data') loadProvenance();
}

function renderWildcards(collection) {
  const box = $('wildcards');
  if (!box) return;
  box.textContent = '';
  const wildcards = collection.wildcards || {};
  const tiers = ['Common', 'Uncommon', 'Rare', 'Mythic'];
  let any = false;
  for (const tier of tiers) {
    if (tier in wildcards) any = true;
    box.append(miniRow(tier, wildcards[tier] !== undefined ? wildcards[tier] : 0));
  }
  if (!any) box.append(miniRow('Wildcards', 'none tracked'));
}

function renderBoosters(collection) {
  const box = $('boosters');
  if (!box) return;
  box.textContent = '';
  const boosters = collection.boosters || [];
  if (!boosters.length) {
    box.append(miniRow('Boosters', 'none tracked'));
    return;
  }
  for (const booster of boosters) {
    box.append(miniRow(booster.set_code, 'x' + booster.count));
  }
  box.append(miniRow('Vault progress', collection.vault_progress));
}

function renderCollectionSummary(collection) {
  const box = $('collection-summary');
  if (!box) return;
  box.textContent = '';
  box.append(
    stat('collection copies', collection.copies, true),
    stat('distinct cards', collection.distinct),
    stat('wildcards', collection.wildcard_total),
    stat('boosters', collection.booster_total),
    stat('vault progress', collection.vault_progress),
  );
  const unresolved = $('unresolved');
  if (unresolved) {
    const ids = collection.unresolved_grp_ids || [];
    if (!ids.length) {
      unresolved.textContent = 'All owned grpIds resolve to a catalog card name.';
    } else {
      unresolved.textContent = 'Unmapped grpIds kept numeric (never guessed): ' + ids.join(', ');
    }
  }
}

function renderDecks(decks) {
  const box = $('decks');
  const select = $('deck-id');
  if (!box) return;
  box.textContent = '';
  state.decks = decks;
  if (!decks.length) {
    box.append(el('p', 'empty', 'No decks imported yet — import a Player.log with DeckSummaries to see them here.'));
  } else {
    const rows = decks.map((deck) => {
      const tr = el('tr');
      tr.append(
        el('td', null, deck.name),
        el('td', null, deck.main_count),
        el('td', null, deck.sideboard_count),
        el('td', null, deck.source || '—'),
        el('td', null, deck.updated_at || '—'),
      );
      const actions = el('td');
      const view = el('button', 'link-btn', 'View');
      view.type = 'button';
      view.dataset.deckId = deck.id;
      actions.append(view);
      tr.append(actions);
      return tr;
    });
    box.append(table(['Name', 'Main', 'Sideboard', 'Source', 'Updated', 'Actions'], rows, 'Imported decks'));
  }
  if (select) {
    const current = select.value;
    select.textContent = '';
    for (const deck of decks) {
      const opt = el('option', null, deck.name + ' (' + deck.main_count + ' main / ' + deck.sideboard_count + ' side)');
      opt.value = deck.id;
      select.append(opt);
    }
    if (current && decks.some((d) => d.id === current)) select.value = current;
  }
}

function matchRows(matches, limit) {
  const rows = [];
  const list = limit ? matches.matches.slice(0, limit) : matches.matches;
  for (const m of list) {
    const tr = el('tr');
    tr.append(
      el('td', null, m.match_id),
      el('td', 'result ' + (m.result || ''), m.result),
      el('td', null, m.winning_team),
      el('td', null, m.event_id || '—'),
    );
    rows.push(tr);
  }
  if (!rows.length) rows.push(emptyRow(4, 'No matches recorded yet — import a Player.log with completed matches.'));
  return rows;
}

function renderMatches(matches) {
  const matchesBox = $('matches');
  if (matchesBox) {
    matchesBox.textContent = '';
    matchesBox.append(table(['Match', 'Result', 'Winning team', 'Event'], matchRows(matches), 'Completed match history'));
  }
  const homeBox = $('home-matches');
  if (homeBox) {
    homeBox.textContent = '';
    homeBox.append(table(['Match', 'Result', 'Winning team', 'Event'], matchRows(matches, 5), 'Recent completed matches'));
  }
  const statsBox = $('history-stats');
  if (statsBox) {
    statsBox.textContent = '';
    const rate = matches.count ? ((matches.wins / matches.count) * 100).toFixed(1) + '%' : '—';
    statsBox.append(
      stat('matches', matches.count),
      stat('wins', matches.wins, true),
      stat('losses', matches.losses),
      stat('draws', matches.draws),
      stat('win rate', rate, true),
    );
  }
}

async function loadSummary() {
  const summary = $('summary');
  try {
    const [health, collection, decks, matches] = await Promise.all([
      api('/healthz'),
      api('/api/collection'),
      api('/api/decks'),
      api('/api/matches'),
    ]);
    state.loaded = true;
    state.matches = matches;
    if ($('app-version')) $('app-version').textContent = health.version || '0.1.0';
    if ($('footer-version')) $('footer-version').textContent = health.version || '0.1.0';
    if (summary) {
      summary.textContent = '';
      summary.append(
        stat('collection copies', health.collection_copies, true),
        stat('distinct cards', health.collection_distinct),
        stat('wildcards', health.wildcards),
        stat('boosters', health.boosters),
        stat('vault progress', health.vault_progress),
        stat('decks', health.decks),
        stat('matches', health.matches),
      );
    }
    renderWildcards(collection);
    renderBoosters(collection);
    renderCollectionSummary(collection);
    renderDecks(decks.decks || []);
    renderMatches(matches);
  } catch (err) {
    if (summary) summary.textContent = 'Failed to load summary: ' + err.message;
    showToast('Failed to load summary: ' + err.message, true);
  }
}

async function loadProvenance() {
  const box = $('provenance-text');
  if (!box) return;
  try {
    const [prov, stats] = await Promise.all([api('/provenance'), api('/stats')]);
    box.textContent = '';
    box.append(
      miniRow('Import records', prov.imports),
      miniRow('Provenance records', (prov.records || []).length),
      miniRow('Collection copies', stats.collection_copies),
      miniRow('Decks', stats.decks),
      miniRow('Matches', stats.matches),
      miniRow('Network', stats.network || 'disabled'),
    );
    for (const fixture of prov.embedded_fixtures || []) {
      box.append(miniRow(fixture.path, String(fixture.sha256 || '').slice(0, 12) + '…'));
    }
  } catch (err) {
    box.textContent = 'Failed to load provenance: ' + err.message;
  }
}

async function loadDeck(id) {
  const panel = $('deck-detail-panel');
  const box = $('deck-detail');
  if (!panel || !box) return;
  try {
    const deck = await api('/api/decks/' + encodeURIComponent(id));
    box.textContent = '';
    const title = el('h3', 'subhead', deck.name + ' — ' + deck.main_count + ' main / ' + deck.sideboard_count + ' sideboard');
    box.append(title);
    const meta = el('p', 'hint', 'Source: ' + (deck.source || '—') + ' · Updated: ' + (deck.updated_at || '—') + ' · Total: ' + deck.total_count + ' cards');
    box.append(meta);
    const zone = (name, cards) => {
      const rows = (cards || []).map((card) => {
        const tr = el('tr');
        tr.append(
          el('td', null, card.qty),
          el('td', null, card.name === null ? '(unmapped grp ' + card.grp_id + ')' : card.name),
          el('td', 'rarity-' + (card.rarity || 'common'), card.rarity || '—'),
          el('td', null, card.set_code || '—'),
          el('td', null, card.grp_id),
        );
        return tr;
      });
      if (!rows.length) rows.push(emptyRow(5, 'No cards in ' + name.toLowerCase() + '.'));
      const wrap = el('div', 'table-wrap');
      wrap.append(table(['Qty', 'Card', 'Rarity', 'Set', 'grpId'], rows, deck.name + ' ' + name));
      return wrap;
    };
    box.append(el('h3', 'subhead', 'Main deck'), zone('Main deck', deck.main));
    box.append(el('h3', 'subhead', 'Sideboard'), zone('Sideboard', deck.sideboard));
    panel.hidden = false;
    panel.scrollIntoView({ behavior: 'smooth', block: 'start' });
  } catch (err) {
    showToast('Deck load error: ' + err.message, true);
  }
}

function renderDeckbuild(result) {
  const box = $('deckbuild-view');
  if (!box) return;
  box.textContent = '';
  box.hidden = false;

  const summary = el('div', 'plan-summary');
  summary.append(
    el('span', 'plan-badge' + (result.craftable ? ' ok' : ' missing'), result.craftable ? 'Craftable with current collection and wildcards' : 'Missing cards or wildcards still needed'),
    el('span', 'plan-badge', 'Coverage ' + result.coverage_pct + '%'),
    el('span', 'plan-badge', 'Owned ' + result.owned_total + ' / ' + result.desired_total),
    el('span', 'plan-badge', 'Main ' + result.owned_main + '/' + result.desired_main + ' · Sideboard ' + result.owned_sideboard + '/' + result.desired_sideboard),
    el('span', 'plan-badge', 'Basics needed ' + result.basics_needed),
  );
  box.append(summary);

  const grid = el('div', 'plan-grid');
  const missingWrap = el('div');
  missingWrap.append(el('h3', 'subhead', 'Missing cards'));
  const missingRows = (result.missing || []).map((card) => {
    const tr = el('tr');
    tr.append(
      el('td', null, card.qty),
      el('td', null, card.name),
      el('td', 'rarity-' + (card.rarity || 'common'), card.rarity || '—'),
      el('td', null, card.zone),
      el('td', null, card.basic ? 'basic land (no wildcard cost)' : '—'),
    );
    return tr;
  });
  if (!missingRows.length) missingRows.push(emptyRow(5, 'Nothing missing — you own every copy in this deck.'));
  const missingTable = el('div', 'table-wrap');
  missingTable.append(table(['Qty', 'Card', 'Rarity', 'Zone', 'Wildcard note'], missingRows, 'Missing cards'));
  missingWrap.append(missingTable);

  const planWrap = el('div');
  planWrap.append(el('h3', 'subhead', 'Wildcard plan'));
  const planRows = (result.wildcard_plan || []).map((entry) => {
    const tr = el('tr');
    tr.append(
      el('td', null, entry.rarity),
      el('td', null, entry.needed),
      el('td', null, entry.available),
      el('td', null, entry.shortfall),
      el('td', null, entry.craftable ? 'craftable' : 'shortfall'),
    );
    return tr;
  });
  if (!planRows.length) planRows.push(emptyRow(5, 'No wildcards required.'));
  const planTable = el('div', 'table-wrap');
  planTable.append(table(['Rarity', 'Needed', 'Available', 'Shortfall', 'Status'], planRows, 'Wildcard plan'));
  planWrap.append(planTable);

  grid.append(missingWrap, planWrap);
  box.append(grid);

  const suggestWrap = el('div');
  suggestWrap.append(el('h3', 'subhead', 'Suggested owned cards'));
  const suggestions = result.suggestions || [];
  if (!suggestions.length) {
    suggestWrap.append(el('p', 'empty', 'No owned non-basic cards outside this deck to suggest.'));
  } else {
    for (const suggestion of suggestions) {
      suggestWrap.append(miniRow(suggestion.name + ' · ' + suggestion.rarity + ' · ' + (suggestion.set_code || '—'), 'owned ' + suggestion.qty_owned));
    }
  }
  box.append(suggestWrap);
}

async function runSearch(event) {
  if (event) event.preventDefault();
  const status = $('search-status');
  const tbody = document.querySelector('#search-results tbody');
  const params = new URLSearchParams();
  const q = $('q').value.trim();
  if (q) params.set('q', q);
  const rarity = $('rarity').value;
  if (rarity) params.set('rarity', rarity);
  const set = $('set').value.trim();
  if (set) params.set('set', set);
  const limit = $('limit').value.trim();
  if (limit) params.set('limit', limit);
  if ($('owned').checked) params.set('owned', 'true');
  status.textContent = 'Searching…';
  status.classList.remove('error');
  tbody.textContent = '';
  try {
    const result = await api('/api/cards?' + params.toString());
    for (const c of result.cards) {
      const tr = el('tr');
      const name = c.name === null ? '(unmapped grp ' + c.grp_id + ')' : c.name;
      tr.append(
        el('td', null, c.grp_id),
        el('td', null, name),
        el('td', 'rarity-' + (c.rarity || 'common'), c.rarity || '—'),
        el('td', null, c.set_code || '—'),
        el('td', null, c.owned),
      );
      tbody.append(tr);
    }
    if (!result.cards.length) tbody.append(emptyRow(5, 'No cards match those filters.'));
    status.textContent = result.count + ' of ' + result.total + ' matching cards shown';
  } catch (err) {
    status.textContent = 'Search error: ' + err.message;
    status.classList.add('error');
    showToast('Search error: ' + err.message, true);
  }
}

async function runImport(event) {
  event.preventDefault();
  const status = $('import-status');
  if (status) { status.textContent = 'Importing…'; status.classList.remove('error'); }
  try {
    const result = await api('/api/import-log', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ log: $('log-text').value, source: $('log-source').value || 'ui:player.log' }),
    });
    const message = 'Imported ' + result.records + ' records: ' + result.collection_copies + ' collection copies, ' + result.decks_imported + ' decks, ' + result.matches_added + ' new matches.';
    if (status) status.textContent = message;
    showToast(message, false);
    await loadSummary();
  } catch (err) {
    if (status) { status.textContent = 'Import error: ' + err.message; status.classList.add('error'); }
    showToast('Import error: ' + err.message, true);
  }
}

async function runDeckbuild(event) {
  event.preventDefault();
  const status = $('deckbuild-status');
  const out = $('deckbuild-output');
  const view = $('deckbuild-view');
  const deckId = $('deck-id').value;
  if (!deckId) {
    status.textContent = 'No saved deck selected.';
    showToast('No saved deck selected.', true);
    return;
  }
  status.textContent = 'Building plan…';
  status.classList.remove('error');
  try {
    const result = await api('/api/deckbuild', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ deck_id: deckId }),
    });
    out.textContent = JSON.stringify(result, null, 2);
    renderDeckbuild(result);
    status.textContent = (result.craftable ? 'Craftable with current collection and wildcards.' : 'Missing cards or wildcards still needed.') + ' Coverage ' + result.coverage_pct + '%.';
  } catch (err) {
    status.textContent = 'Deckbuild error: ' + err.message;
    status.classList.add('error');
    out.textContent = '';
    if (view) { view.hidden = true; view.textContent = ''; }
    showToast('Deckbuild error: ' + err.message, true);
  }
}

for (const node of document.querySelectorAll('[data-view]')) {
  node.addEventListener('click', (event) => {
    const view = node.dataset.view;
    if (node.id === 'open-settings') event.preventDefault();
    switchView(view);
  });
}
for (const node of document.querySelectorAll('.settings-item')) {
  node.addEventListener('click', () => switchSettings(node.dataset.settings));
}
for (const node of document.querySelectorAll('#decks [data-deck-id], #decks button[data-deck-id]')) {
  node.addEventListener('click', () => loadDeck(node.dataset.deckId));
}
const decksBox = $('decks');
if (decksBox) {
  decksBox.addEventListener('click', (event) => {
    const button = event.target.closest('[data-deck-id]');
    if (button) loadDeck(button.dataset.deckId);
  });
}
if ($('deck-detail-close')) {
  $('deck-detail-close').addEventListener('click', () => { $('deck-detail-panel').hidden = true; });
}
if ($('toast')) $('toast').addEventListener('click', () => { $('toast').hidden = true; });
$('refresh').addEventListener('click', loadSummary);
$('search-form').addEventListener('submit', runSearch);
$('import-form').addEventListener('submit', runImport);
$('deckbuild-form').addEventListener('submit', runDeckbuild);

const initial = (location.hash || '#home').replace('#', '');
if (['home', 'decks', 'history', 'collection', 'settings'].includes(initial)) switchView(initial);
loadSummary();
