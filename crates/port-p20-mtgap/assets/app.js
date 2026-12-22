'use strict';

const $ = (id) => document.getElementById(id);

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

function card(title, value) {
  const el = document.createElement('div');
  el.className = 'card';
  const strong = document.createElement('strong');
  strong.textContent = String(value);
  const span = document.createElement('span');
  span.textContent = title;
  el.append(strong, span);
  return el;
}

async function loadSummary() {
  const summary = $('summary');
  const decksBox = $('decks');
  const matchesBox = $('matches');
  try {
    const health = await api('/healthz');
    summary.textContent = '';
    summary.append(
      card('collection copies', health.collection_copies),
      card('distinct cards', health.collection_distinct),
      card('wildcards', health.wildcards),
      card('boosters', health.boosters),
      card('vault progress', health.vault_progress),
      card('decks', health.decks),
      card('matches', health.matches),
    );

    const decks = await api('/api/decks');
    decksBox.textContent = '';
    if (!decks.decks.length) {
      decksBox.textContent = 'No decks imported yet.';
    } else {
      const select = $('deck-id');
      const current = select.value;
      select.textContent = '';
      for (const deck of decks.decks) {
        const opt = document.createElement('option');
        opt.value = deck.id;
        opt.textContent = deck.name + ' (' + deck.main_count + ' main / ' + deck.sideboard_count + ' side)';
        select.append(opt);
      }
      if (current) select.value = current;
      const list = document.createElement('ul');
      for (const deck of decks.decks) {
        const li = document.createElement('li');
        li.textContent = deck.name + ' — ' + deck.main_count + ' main, ' + deck.sideboard_count + ' side (id ' + deck.id + ')';
        list.append(li);
      }
      decksBox.append(list);
    }

    const matches = await api('/api/matches');
    matchesBox.textContent = '';
    const p = document.createElement('p');
    p.textContent = matches.wins + ' wins, ' + matches.losses + ' losses, ' + matches.draws + ' draws (' + matches.count + ' completed matches)';
    matchesBox.append(p);
    const table = document.createElement('table');
    table.setAttribute('aria-label', 'Completed match history');
    const thead = document.createElement('thead');
    const hr = document.createElement('tr');
    for (const label of ['Match', 'Result', 'Winning team']) {
      const th = document.createElement('th');
      th.scope = 'col';
      th.textContent = label;
      hr.append(th);
    }
    thead.append(hr);
    const tbody = document.createElement('tbody');
    for (const m of matches.matches) {
      const tr = document.createElement('tr');
      for (const value of [m.match_id, m.result, m.winning_team]) {
        const td = document.createElement('td');
        td.textContent = String(value);
        tr.append(td);
      }
      tbody.append(tr);
    }
    table.append(thead, tbody);
    matchesBox.append(table);
  } catch (err) {
    summary.textContent = 'Failed to load summary: ' + err.message;
  }
}

async function runSearch(event) {
  event.preventDefault();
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
  tbody.textContent = '';
  try {
    const result = await api('/api/cards?' + params.toString());
    for (const c of result.cards) {
      const tr = document.createElement('tr');
      for (const value of [c.grp_id, c.name === null ? '(unmapped grp ' + c.grp_id + ')' : c.name, c.rarity || '—', c.set_code || '—', c.owned]) {
        const td = document.createElement('td');
        td.textContent = String(value);
        tr.append(td);
      }
      tbody.append(tr);
    }
    status.textContent = result.count + ' shown of ' + result.total + ' matching cards';
  } catch (err) {
    status.textContent = 'Search error: ' + err.message;
  }
}

async function runImport(event) {
  event.preventDefault();
  const status = $('import-status');
  status.textContent = 'Importing…';
  try {
    const result = await api('/api/import-log', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ log: $('log-text').value, source: $('log-source').value || 'ui:player.log' }),
    });
    status.textContent = 'Imported ' + result.records + ' records: ' + result.collection_copies + ' collection copies, ' + result.decks_imported + ' decks, ' + result.matches_added + ' new matches.';
    await loadSummary();
  } catch (err) {
    status.textContent = 'Import error: ' + err.message;
  }
}

async function runDeckbuild(event) {
  event.preventDefault();
  const status = $('deckbuild-status');
  const out = $('deckbuild-output');
  const deckId = $('deck-id').value;
  if (!deckId) {
    status.textContent = 'No saved deck selected.';
    return;
  }
  status.textContent = 'Building plan…';
  try {
    const result = await api('/api/deckbuild', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ deck_id: deckId }),
    });
    out.textContent = JSON.stringify(result, null, 2);
    status.textContent = (result.craftable ? 'Craftable with current collection and wildcards.' : 'Missing cards or wildcards still needed.') + ' Coverage ' + result.coverage_pct + '%.';
  } catch (err) {
    status.textContent = 'Deckbuild error: ' + err.message;
    out.textContent = '';
  }
}

$('refresh').addEventListener('click', loadSummary);
$('search-form').addEventListener('submit', runSearch);
$('import-form').addEventListener('submit', runImport);
$('deckbuild-form').addEventListener('submit', runDeckbuild);
loadSummary();
