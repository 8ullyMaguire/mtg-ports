// P23 macaco local port UI: plain fetch calls to the local JSON API.
const state = { folder: null, settings: null };

async function api(path, options) {
  const response = await fetch(path, options);
  const text = await response.text();
  let data = null;
  try { data = text ? JSON.parse(text) : null; } catch (_) { data = text; }
  if (!response.ok) {
    const message = data && data.details ? data.details : (response.status + ' ' + response.statusText);
    throw new Error(message);
  }
  return data;
}

function el(id) { return document.getElementById(id); }

function escapeHtml(value) {
  return String(value ?? '').replace(/[&<>"']/g, (c) => (
    { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]
  ));
}

async function loadSettings() {
  state.settings = await api('/api/settings');
  el('setting-language').value = state.settings.language || 'de';
  el('setting-currency').value = state.settings.currency || 'eur';
  el('setting-theme').value = state.settings.theme || 'rounded';
  el('setting-dark').value = state.settings.darkMode || 'auto';
  el('setting-empty').checked = state.settings.emptyFolders !== false;
  document.documentElement.dataset.theme = state.settings.theme || 'rounded';
  const grim = window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches;
  const scheme = state.settings.theme === 'glass' ? 'light' : state.settings.theme === 'oled' ? 'dark'
    : (state.settings.darkMode === 'light' || state.settings.darkMode === 'dark') ? state.settings.darkMode
    : (grim ? 'dark' : 'light');
  document.documentElement.dataset.mode = scheme;
  el('settings-summary').textContent = 'Language ' + state.settings.language + ' · ' + state.settings.currency
    + ' · theme ' + state.settings.theme + ' (' + scheme + ')';
  if (state.settings.path) el('collection-folder').value = state.settings.path;
}

function renderCollection(payload) {
  state.folder = payload.folder;
  el('folders').innerHTML = (payload.folders || []).map((f) => '<p>' + escapeHtml(f) + '</p>').join('');
  const map = payload.collection || {};
  const parts = [];
  for (const [folder, cards] of Object.entries(map)) {
    parts.push('<h3>' + escapeHtml(folder) + ' <small>(' + cards.length + ')</small></h3>');
    parts.push('<ul class="card-list">' + cards.map((card) => (
      '<li><strong>' + escapeHtml(card.name) + '</strong> <span>' + escapeHtml(card.edition)
      + ' ' + escapeHtml(card.number) + ' ' + escapeHtml(card.language) + (card.foil ? ' foil' : '')
      + '</span> <button type="button" data-fsurl="' + escapeHtml(card.fsurl) + '" data-action="preview">Preview</button>'
      + '</li>'
    )).join('') + '</ul>');
  }
  el('cards').innerHTML = parts.join('') || '<p>No cards loaded.</p>';
  for (const button of el('cards').querySelectorAll('[data-action="preview"]')) {
    button.addEventListener('click', async () => {
      const card = Object.values(map).flat().find((c) => c.fsurl === button.dataset.fsurl);
      if (card) await previewCard(card);
    });
  }
}

async function previewCard(card) {
  el('statistics-output').textContent = JSON.stringify({
    name: card.name, edition: card.edition, number: card.number,
    language: card.language, foil: card.foil, folder: card.folder,
    fsurl: card.fsurl, metadata: card.metadata
  }, null, 2);
}

async function openCollection(event) {
  if (event) event.preventDefault();
  const folder = el('collection-folder').value.trim();
  const remember = el('remember-folder').checked;
  const payload = await api('/api/collection/open', {
    method: 'POST', headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ folder, remember })
  });
  renderCollection(payload);
}

async function applyFilter(event) {
  event.preventDefault();
  const q = el('filter-query').value.trim();
  const payload = await api('/api/collection' + (q ? '?q=' + encodeURIComponent(q) : ''));
  if (payload.view) {
    el('cards').innerHTML = '<h3>Filtered (' + payload.view.length + ')</h3><ul class="card-list">' + payload.view.map((card) => (
      '<li><strong>' + escapeHtml(card.name) + '</strong> <span>' + escapeHtml(card.edition)
      + ' ' + escapeHtml(card.number) + '</span></li>'
    )).join('') + '</ul>';
  } else {
    renderCollection(payload);
  }
}

async function runSearch(event) {
  event.preventDefault();
  const q = el('search-query').value.trim();
  const payload = await api('/api/search?q=' + encodeURIComponent(q));
  el('search-results').innerHTML = '<h3>Results (' + payload.total + ')</h3><ul class="card-list">' + payload.cards.map((card) => (
    '<li><strong>' + escapeHtml(card.name) + '</strong> <span>' + escapeHtml(card.edition)
    + ' ' + escapeHtml(card.number) + ' · ' + escapeHtml(card.rarity) + ' · ' + card.metadata.price
    + ' · ' + (card.owned ? 'owned' : 'missing') + '</span> <button type="button" class="pick-card"'
    + ' data-edition="' + escapeHtml(card.edition) + '" data-number="' + escapeHtml(card.number) + '">Use</button></li>'
  )).join('') + '</ul>';
  for (const button of el('search-results').querySelectorAll('.pick-card')) {
    button.addEventListener('click', () => {
      el('add-edition').value = button.dataset.edition.toLowerCase();
      el('add-number').value = button.dataset.number.toLowerCase();
    });
  }
}

async function addCard(event) {
  event.preventDefault();
  const body = {
    edition: el('add-edition').value, number: el('add-number').value,
    language: el('add-language').value, folder: el('add-folder').value,
    foil: el('add-foil').checked
  };
  const payload = await api('/api/cards', {
    method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body)
  });
  el('statistics-output').textContent = JSON.stringify(payload.card, null, 2);
}

async function showSets(event) {
  if (event) event.preventDefault();
  const payload = await api('/api/sets');
  el('set-list').innerHTML = '<ul>' + payload.sets.map((s) => (
    '<li><button type="button" class="set-pick" data-edition="' + escapeHtml(s.edition) + '">'
    + escapeHtml(s.edition) + '</button> ' + escapeHtml(s.name) + ' · ' + s.count + ' printings · '
    + s.owned + ' owned</li>'
  )).join('') + '</ul>';
  for (const button of el('set-list').querySelectorAll('.set-pick')) {
    button.addEventListener('click', () => { el('set-edition').value = button.dataset.edition; showSetCards(); });
  }
  await showSetCards();
}

async function showSetCards(event) {
  if (event) event.preventDefault();
  const edition = el('set-edition').value.trim();
  const payload = await api('/api/sets/' + encodeURIComponent(edition) + '/cards');
  el('set-cards').innerHTML = '<h3>' + escapeHtml(payload.edition) + '</h3><ul class="card-list">' + payload.cards.map((card) => (
    '<li><strong>' + escapeHtml(card.name) + '</strong> <span>' + escapeHtml(card.number)
    + ' · ' + escapeHtml(card.rarity) + ' · ' + (card.cached ? 'cached' : 'not cached') + '</span></li>'
  )).join('') + '</ul>';
}

async function importText(event) {
  event.preventDefault();
  const text = el('import-text').value;
  const payload = await api('/api/import-text', {
    method: 'POST', headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ text, folder: el('import-folder').value, format: 'auto' })
  });
  el('statistics-output').textContent = JSON.stringify(payload, null, 2);
}

async function exportText(format) {
  const payload = await api('/api/export?format=' + encodeURIComponent(format));
  el('export-output').textContent = payload.text;
}

async function importCache(event) {
  event.preventDefault();
  const file = el('cache-file').files[0];
  if (!file) return;
  const bytes = new Uint8Array(await file.arrayBuffer());
  let binary = '';
  for (const b of bytes) binary += String.fromCharCode(b);
  const payload = await api('/api/cache/import', {
    method: 'POST', headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({
      edition: el('cache-edition').value, number: el('cache-number').value,
      language: el('cache-language').value, image_base64: btoa(binary)
    })
  });
  el('cache-output').textContent = JSON.stringify(payload, null, 2);
}

async function checkCache() {
  const payload = await api('/api/cache/check', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: '{}' });
  el('cache-output').textContent = JSON.stringify(payload, null, 2);
}

async function saveSettings(event) {
  event.preventDefault();
  state.settings = await api('/api/settings', {
    method: 'POST', headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({
      language: el('setting-language').value, currency: el('setting-currency').value,
      theme: el('setting-theme').value, darkMode: el('setting-dark').value,
      emptyFolders: el('setting-empty').checked
    })
  });
  await loadSettings();
}

async function loadStatistics() {
  const payload = await api('/api/statistics');
  el('statistics-output').textContent = JSON.stringify(payload, null, 2);
}

async function handleFile(file) {
  const name = file.name.toLowerCase();
  if (name.endsWith('.txt') || name.endsWith('.dec')) {
    const text = await file.text();
    el('import-text').value = text;
    return;
  }
  el('statistics-output').textContent = 'Delver backup path (server-local): ' + file.name;
}

function wireDragDrop() {
  const zone = el('dropzone');
  zone.addEventListener('dragover', (event) => { event.preventDefault(); zone.classList.add('dragging'); });
  zone.addEventListener('dragleave', () => zone.classList.remove('dragging'));
  zone.addEventListener('drop', async (event) => {
    event.preventDefault();
    zone.classList.remove('dragging');
    const file = event.dataTransfer && event.dataTransfer.files[0];
    if (file) await handleFile(file);
  });
  zone.addEventListener('keydown', (event) => { if (event.key === 'Enter' || event.key === ' ') el('file-input').click(); });
  el('file-input').addEventListener('change', async () => {
    if (el('file-input').files[0]) await handleFile(el('file-input').files[0]);
  });
}

async function init() {
  await loadSettings();
  await showSets();
  await loadStatistics();
  el('open-form').addEventListener('submit', openCollection);
  el('filter-form').addEventListener('submit', applyFilter);
  el('search-form').addEventListener('submit', runSearch);
  el('add-form').addEventListener('submit', addCard);
  el('sets-form').addEventListener('submit', showSetCards);
  el('import-text-form').addEventListener('submit', importText);
  el('cache-import-form').addEventListener('submit', importCache);
  el('cache-check').addEventListener('click', checkCache);
  el('export-macaco').addEventListener('click', () => exportText('macaco'));
  el('export-manabox').addEventListener('click', () => exportText('manabox'));
  el('export-deckstats').addEventListener('click', () => exportText('deckstats'));
  el('settings-form').addEventListener('submit', saveSettings);
  el('stats-refresh').addEventListener('click', loadStatistics);
  wireDragDrop();
  try { renderCollection(await api('/api/collection')); } catch (_) { /* empty collection is fine */ }
}

init().catch((err) => {
  el('statistics-output').textContent = 'Error: ' + err.message;
});
