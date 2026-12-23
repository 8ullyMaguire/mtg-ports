// P23 macaco local port UI: clean-room collection organiser wired to the local JSON API.
'use strict';

const LANGUAGES = [
  ['grc', 'Ancient Greek'], ['ar', 'Arabic'], ['cs', 'Chinese Simplified'], ['ct', 'Chinese Traditional'],
  ['en', 'English'], ['fr', 'French'], ['de', 'German'], ['he', 'Hebrew'], ['it', 'Italian'],
  ['jp', 'Japanese'], ['ko', 'Korean'], ['la', 'Latin'], ['ph', 'Phyrexian'], ['pt', 'Portuguese (Brazil)'],
  ['ru', 'Russian'], ['sa', 'Sanskrit'], ['sp', 'Spanish']
];

const state = {
  settings: null,
  root: null,
  collection: {},
  viewCards: [],
  folders: [],
  folder: '.',
  search: '',
  colors: new Set(),
  cmc: null,
  rarity: null,
  type: null,
  sort: 'name',
  order: 'asc',
  group: 'identical',
  stacks: [],
  stackMap: new Map(),
  selected: new Set(),
  activeKey: null,
  cacheBust: 0,
  lastExport: null,
  stats: null,
  setsLoaded: false
};

const el = (id) => document.getElementById(id);

function escapeHtml(value) {
  return String(value ?? '').replace(/[&<>"']/g, (c) => (
    { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]
  ));
}

async function api(path, options) {
  const response = await fetch(path, options);
  const text = await response.text();
  let data = null;
  try { data = text ? JSON.parse(text) : null; } catch (_) { data = text; }
  if (!response.ok) {
    const message = data && (data.details || data.error || data.message)
      ? (data.details || data.error || data.message) : (response.status + ' ' + response.statusText);
    throw new Error(String(message));
  }
  return data;
}

function postJson(path, body) {
  return api(path, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body ?? {})
  });
}

function folderLabel(folder) { return folder === '.' ? 'Collection' : folder; }

function currencySymbol() { return state.settings && state.settings.currency === 'usd' ? '$' : '€'; }

function badgePrice(value) {
  if (value === null || value === undefined || Number.isNaN(Number(value))) return '';
  const v = Number(value);
  return state.settings && state.settings.currency === 'usd' ? '$' + v.toFixed(2) : v.toFixed(2) + '€';
}

function marketPrice(value) {
  if (value === null || value === undefined || Number.isNaN(Number(value))) return 'N/A';
  return Number(value).toFixed(2) + ' ' + currencySymbol();
}

function sortFolders(keys) {
  return keys.slice().sort((a, b) => {
    if (a === '.') return -1;
    if (b === '.') return 1;
    return a.localeCompare(b, undefined, { sensitivity: 'base' });
  });
}

function languageName(code) {
  const found = LANGUAGES.find(([c]) => c === code);
  return found ? found[1] : (code || '');
}

function folderOptions(selected) {
  const list = sortFolders(Object.keys(state.collection || {}));
  const value = selected || state.folder || '.';
  if (!list.includes(value)) list.push(value);
  return list.map((folder) => `<option value="${escapeHtml(folder)}"${folder === value ? ' selected' : ''}>${escapeHtml(folderLabel(folder))}</option>`).join('');
}

function languageOptions(selected) {
  const has = LANGUAGES.some(([c]) => c === selected);
  const list = has || !selected ? LANGUAGES : LANGUAGES.concat([[selected, selected]]);
  return list.map(([code, name]) => `<option value="${escapeHtml(code)}"${code === selected ? ' selected' : ''}>${escapeHtml(name)}</option>`).join('');
}

/* ------------------------------------------------------------------ Theme */
function loadSettingsIntoForm() {
  const s = state.settings || {};
  el('setting-language').value = s.language || 'de';
  el('setting-currency').value = s.currency || 'eur';
  el('setting-theme').value = s.theme || 'rounded';
  el('setting-dark').value = s.darkMode || 'auto';
  el('setting-empty').checked = s.emptyFolders !== false;
  applyTheme();
  el('settings-summary').textContent = 'Language ' + (s.language || 'de') + ' · ' + (s.currency || 'eur')
    + ' · theme ' + (s.theme || 'rounded') + ' (' + document.documentElement.dataset.mode + ')'
    + (s.path ? ' · collection ' + s.path : '');
  if (s.path) {
    el('collection-folder').value = s.path;
    el('open-folder').value = s.path;
  }
}

function applyTheme() {
  const s = state.settings || {};
  const theme = s.theme || 'rounded';
  document.documentElement.dataset.theme = theme;
  const prefersDark = window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches;
  const mode = theme === 'glass' ? 'light' : theme === 'oled' ? 'dark'
    : (s.darkMode === 'light' || s.darkMode === 'dark') ? s.darkMode : (prefersDark ? 'dark' : 'light');
  document.documentElement.dataset.mode = mode;
}

async function loadSettings() {
  state.settings = await api('/api/settings');
  loadSettingsIntoForm();
}

/* --------------------------------------------------------------- Queries */
function buildQuery() {
  const parts = [];
  if (state.colors.size) parts.push('color=' + [...state.colors].join(','));
  if (state.cmc !== null) parts.push('cmc=' + (state.cmc === '9+' ? '+9' : state.cmc));
  if (state.rarity) parts.push('rarity=' + state.rarity);
  if (state.type) parts.push('type=' + state.type);
  parts.push('sort=' + state.sort);
  parts.push('order=' + state.order);
  let q = parts.join(' ');
  if (state.search.trim()) q += (q ? ' ' : '') + state.search.trim();
  return q;
}

/* ----------------------------------------------------------- Collection */
async function loadCollection(options) {
  const q = buildQuery();
  let payload;
  try {
    payload = await api('/api/collection' + (q ? '?q=' + encodeURIComponent(q) : ''));
  } catch (err) {
    if (state.root) {
      // A bad q should not blank the shell; fall back to the unfiltered payload.
      payload = await api('/api/collection');
      setFooterMessage('Filter error: ' + err.message);
    } else {
      throw err;
    }
  }
  state.root = payload.folder || null;
  state.collection = payload.collection || {};
  state.viewCards = Array.isArray(payload.view) ? payload.view : null;
  state.folders = sortFolders(Object.keys(state.collection));
  if (!state.root) {
    state.folders = [];
  }
  if (!state.folders.includes(state.folder)) {
    state.folder = state.folders.includes('.') ? '.' : (state.folders[0] || '.');
  }
  buildStacks();
  renderAll();
  if (state.root && state.stats && !options?.skipStats) loadStatistics().catch(() => {});
  return payload;
}

function selectFolder(folder) {
  if (state.root) state.folder = folder;
  state.selected = new Set();
  state.activeKey = null;
  if (state.search || state.colors.size || state.cmc !== null || state.rarity || state.type) {
    // Filters stay active across folders; stacks are limited to the selected folder.
    buildStacks();
    renderAll();
  } else {
    buildStacks();
    renderAll();
  }
  if (state.root) loadStatistics().catch(() => {});
}

function buildStacks() {
  const base = state.viewCards !== null
    ? state.viewCards.filter((card) => card.folder === state.folder)
    : (state.collection[state.folder] || []);
  const map = new Map();
  for (const card of base) {
    const key = state.group === 'name'
      ? 'name:' + String(card.name || '').toLowerCase()
      : ['id', card.edition, card.number, card.language, card.foil ? 'f' : ''].join(':').toLowerCase();
    if (!map.has(key)) {
      const price = card.metadata && card.metadata.price !== undefined ? Number(card.metadata.price) : NaN;
      map.set(key, {
        key,
        cards: [],
        name: card.name || 'Unknown',
        edition: card.edition || '',
        number: card.number || '',
        language: card.language || '',
        foil: !!card.foil,
        folder: card.folder || state.folder,
        price: Number.isNaN(price) ? null : price,
        count: 0
      });
    }
    const stack = map.get(key);
    stack.cards.push(card);
    stack.count = stack.cards.length;
  }
  state.stackMap = map;
  state.stacks = [...map.values()];
  for (const key of [...state.selected]) {
    if (!map.has(key)) state.selected.delete(key);
  }
  if (state.activeKey && !map.has(state.activeKey)) {
    state.activeKey = state.selected.size ? [...state.selected][0] : null;
  }
  if (!state.activeKey && state.selected.size) state.activeKey = [...state.selected][0];
}

/* ------------------------------------------------------------- Rendering */
function renderAll() {
  const loaded = !!state.root;
  el('app').dataset.view = loaded ? 'loaded' : 'empty';
  el('empty-state').hidden = loaded;
  el('grid-wrap').hidden = !loaded;
  el('reload-collection').disabled = !loaded;
  el('search').disabled = !loaded;
  for (const btn of document.querySelectorAll('.mana-btn')) btn.disabled = !loaded;
  if (!loaded) {
    el('library').setAttribute('aria-hidden', 'true');
    el('sidebar').setAttribute('aria-hidden', 'true');
  } else {
    el('library').removeAttribute('aria-hidden');
    el('sidebar').removeAttribute('aria-hidden');
  }
  renderFolderList();
  renderGrid();
  renderSidebar();
  renderFooter();
  renderFilterState();
}

function renderFolderList() {
  if (!state.root) { el('folder-list').innerHTML = ''; return; }
  const emptySetting = state.settings && state.settings.emptyFolders === false;
  const folders = state.folders.filter((f) => {
    if (!emptySetting) return true;
    const count = (state.collection[f] || []).length;
    return count > 0 || f === state.folder;
  });
  el('folder-list').innerHTML = folders.map((folder) => {
    const count = (state.collection[folder] || []).length;
    const active = folder === state.folder;
    return `<button type="button" class="folder-row${active ? ' active' : ''}${folder === '.' ? '' : ' other'}" data-folder="${escapeHtml(folder)}"${active ? ' aria-current="true"' : ''}>
      <span class="folder-glyph" aria-hidden="true"></span>
      <span class="folder-name">${escapeHtml(folderLabel(folder))}</span>
      <span class="folder-count">${count}</span>
    </button>`;
  }).join('');
  for (const row of el('folder-list').querySelectorAll('.folder-row')) {
    const folder = row.dataset.folder;
    row.addEventListener('click', () => selectFolder(folder));
    row.addEventListener('dragover', (event) => {
      if (event.dataTransfer && [...event.dataTransfer.types].includes('text/plain')) {
        event.preventDefault();
        row.classList.add('drop-target');
      }
    });
    row.addEventListener('dragleave', () => row.classList.remove('drop-target'));
    row.addEventListener('drop', async (event) => {
      event.preventDefault();
      row.classList.remove('drop-target');
      const fsurl = event.dataTransfer && event.dataTransfer.getData('text/plain');
      if (fsurl) await moveCard(fsurl, folder);
    });
  }
}

function imageUrl(card, extra) {
  const parts = [encodeURIComponent(card.edition || ''), encodeURIComponent(card.number || ''), encodeURIComponent(card.language || '')];
  let url = '/api/image/' + parts.join('/');
  const qs = [];
  if (card.foil) qs.push('foil=1');
  if (extra) qs.push(extra);
  if (state.cacheBust) qs.push('v=' + state.cacheBust);
  return url + (qs.length ? '?' + qs.join('&') : '');
}

function placeholderHtml(stack) {
  return `<span class="art-placeholder"><span class="art-symbol">MaCaCo</span><span class="art-set">${escapeHtml((stack.edition || '').toUpperCase())} ${escapeHtml(stack.number || '')}</span></span>`;
}

function renderGrid() {
  if (!state.root) { el('grid').innerHTML = ''; el('no-results').hidden = true; return; }
  const stacks = state.stacks;
  el('no-results').hidden = stacks.length > 0;
  el('grid').innerHTML = stacks.map((stack) => {
    const selected = state.selected.has(stack.key);
    const first = stack.cards[0];
    const label = stack.name + ', ' + stack.edition.toUpperCase() + ' ' + stack.number + ', ' + labelQuantity(stack);
    return `<button type="button" class="card-stack${selected ? ' selected' : ''}" data-key="${escapeHtml(stack.key)}" draggable="true" aria-pressed="${selected}" aria-label="${escapeHtml(label)}">
      <span class="tile-art">
        <img alt="" src="${escapeHtml(imageUrl(first))}" loading="lazy">
        ${placeholderHtml(stack)}
        ${stack.price !== null ? `<span class="tile-badge price-badge">${escapeHtml(badgePrice(stack.price))}</span>` : ''}
        ${stack.count > 1 ? `<span class="tile-badge count-badge">${stack.count}x</span>` : ''}
      </span>
      <span class="card-name">${escapeHtml(stack.name)}</span>
      <span class="card-sub">${escapeHtml(stack.edition.toUpperCase())}${stack.foil ? ' · foil' : ''}</span>
    </button>`;
  }).join('');
  for (const img of el('grid').querySelectorAll('.tile-art img')) {
    img.addEventListener('error', () => { img.style.display = 'none'; });
  }
  for (const tile of el('grid').querySelectorAll('.card-stack')) {
    const key = tile.dataset.key;
    tile.addEventListener('click', (event) => {
      if (event.ctrlKey || event.metaKey) {
        if (state.selected.has(key)) state.selected.delete(key); else state.selected.add(key);
        state.activeKey = key;
      } else {
        state.selected = new Set([key]);
        state.activeKey = key;
      }
      renderGrid();
      renderSidebar();
    });
    tile.addEventListener('dragstart', (event) => {
      const stack = state.stackMap.get(key);
      if (stack && stack.cards[0] && event.dataTransfer) {
        event.dataTransfer.setData('text/plain', stack.cards[0].fsurl);
        event.dataTransfer.effectAllowed = 'move';
      }
    });
  }
}

function labelQuantity(stack) {
  return stack.count > 1 ? stack.count + ' copies' : '1 copy';
}

function renderPreview(stack) {
  if (!stack) {
    el('preview').innerHTML = `<div class="preview-box" aria-hidden="true"><span class="art-placeholder"><span class="art-symbol">MaCaCo</span></span></div>`;
    return;
  }
  const card = stack.cards[0];
  el('preview').innerHTML = `<div class="preview-box">
      <img alt="" src="${escapeHtml(imageUrl(card))}">
      <span class="art-placeholder"><span class="art-symbol">MaCaCo</span><span class="art-set">${escapeHtml((stack.edition || '').toUpperCase())} ${escapeHtml(stack.number || '')}</span></span>
    </div>
    <p class="preview-caption">${escapeHtml(stack.name)}</p>`;
  const img = el('preview').querySelector('img');
  if (img) img.addEventListener('error', () => { img.style.display = 'none'; });
}

function priceRows(card) {
  const meta = (card && card.metadata) || {};
  const market = meta.price !== undefined ? meta.price : null;
  let kingdom = null;
  if (Array.isArray(meta.prices) && meta.prices.length) kingdom = meta.prices[0];
  return `<div class="price-rows">
    <div class="price-row"><span>Card Market</span><span>${escapeHtml(marketPrice(market))}</span></div>
    <div class="price-row"><span>Card Kingdom</span><span>${kingdom === null || kingdom === undefined ? 'N/A' : Number(kingdom).toFixed(2) + ' $'}</span></div>
  </div>`;
}

function cardTextBox(stack, card) {
  const meta = (card && card.metadata) || {};
  const rows = [];
  rows.push(`<div class="card-text-head"><strong>${escapeHtml(stack.name)}</strong><span>${escapeHtml(meta.mana || '')}</span></div>`);
  if (meta.type) rows.push(`<p class="card-type">${escapeHtml(meta.type)}</p>`);
  if (meta.text) rows.push(`<p class="card-rules">${escapeHtml(meta.text)}</p>`);
  if (meta.flavor) rows.push(`<p class="card-flavor">${escapeHtml(meta.flavor)}</p>`);
  return `<div class="card-text-box">${rows.join('')}</div>`;
}

function renderSidebar() {
  const selectedStacks = [...state.selected].map((key) => state.stackMap.get(key)).filter(Boolean);
  if (selectedStacks.length > 1) {
    const active = state.stackMap.get(state.activeKey) || selectedStacks[0];
    renderPreview(active);
    el('detail-panel').innerHTML = '';
    el('multi-panel').hidden = false;
    el('multi-panel').innerHTML = `<h2>Selected cards (${selectedStacks.reduce((n, s) => n + s.count, 0)})</h2>
      <ul class="multi-list">${selectedStacks.map((stack) => `<li>
        <span>${escapeHtml(stack.name)} <span class="multi-meta">${escapeHtml(stack.edition.toUpperCase())} ${escapeHtml(stack.number)} ×${stack.count}</span></span>
        <button type="button" class="multi-open" data-key="${escapeHtml(stack.key)}">Show</button>
      </li>`).join('')}</ul>
      <div class="multi-actions">
        <button type="button" id="delete-selected">Delete selected</button>
        <button type="button" id="clear-selection">Clear selection</button>
      </div>
      <p class="sheet-note">Ctrl-click tiles to add or remove stacks. Drag a tile onto a folder to move it. Press Delete to remove selected files.</p>`;
    for (const btn of el('multi-panel').querySelectorAll('.multi-open')) {
      btn.addEventListener('click', () => {
        state.selected = new Set([btn.dataset.key]);
        state.activeKey = btn.dataset.key;
        renderGrid();
        renderSidebar();
      });
    }
    el('delete-selected').addEventListener('click', deleteSelected);
    el('clear-selection').addEventListener('click', () => { clearSelection(); });
    return;
  }
  el('multi-panel').hidden = true;
  el('multi-panel').innerHTML = '';
  const stack = selectedStacks.length === 1 ? selectedStacks[0] : null;
  if (!stack) {
    renderPreview(null);
    renderAddPanel();
    return;
  }
  const card = stack.cards[0];
  renderPreview(stack);
  el('detail-panel').innerHTML = `<form id="update-form" class="detail-form" autocomplete="off">
      <p class="name-line">${escapeHtml(stack.name)}</p>
      <label class="field-row" for="edit-edition"><span>Edition:</span><input id="edit-edition" type="text" value="${escapeHtml((stack.edition || '').toUpperCase())}" required></label>
      <label class="field-row" for="edit-number"><span>Number:</span><input id="edit-number" type="text" value="${escapeHtml(stack.number || '')}" required></label>
      <label class="field-row" for="edit-language"><span>Language:</span><select id="edit-language">${languageOptions(stack.language)}</select></label>
      <label class="field-row" for="edit-folder"><span>Folder:</span><select id="edit-folder">${folderOptions(card.folder)}</select></label>
      <label class="field-row check-row" for="edit-foil"><span>Foil:</span><input id="edit-foil" type="checkbox"${stack.foil ? ' checked' : ''}></label>
      <button type="submit" class="wide-btn">Update Card</button>
      <button type="button" class="wide-btn" id="delete-card">Delete Card</button>
      <p id="detail-status" class="sheet-note" aria-live="polite">Ctrl-Click to select the entire stack. ${escapeHtml(labelQuantity(stack))} selected.</p>
      ${priceRows(card)}
      ${cardTextBox(stack, card)}
    </form>`;
  el('update-form').addEventListener('submit', async (event) => {
    event.preventDefault();
    const status = el('detail-status');
    try {
      status.textContent = 'Updating…';
      const payload = await postJson('/api/cards', {
        fsurl: card.fsurl,
        edition: el('edit-edition').value.trim(),
        number: el('edit-number').value.trim(),
        language: el('edit-language').value,
        foil: el('edit-foil').checked,
        folder: el('edit-folder').value.trim() || '.'
      });
      const updated = payload && payload.card;
      await loadCollection();
      if (updated) {
        const key = ['id', updated.edition, updated.number, updated.language, updated.foil ? 'f' : ''].join(':').toLowerCase();
        if (updated.folder === state.folder && state.stackMap.has(key)) {
          state.selected = new Set([key]);
          state.activeKey = key;
        } else if (updated.folder !== state.folder) {
          state.folder = updated.folder;
          state.selected = new Set();
          state.activeKey = null;
          buildStacks();
        }
        renderGrid();
        renderSidebar();
        renderFolderList();
      }
      setFooterMessage('Card updated: ' + (updated ? updated.name : 'saved') + '.');
    } catch (err) {
      status.textContent = 'Update failed: ' + err.message;
    }
  });
  el('delete-card').addEventListener('click', () => deleteCards([card]));
}

function renderAddPanel() {
  el('detail-panel').innerHTML = `<form id="add-form" class="detail-form" autocomplete="off">
      <p class="name-line">Add Card</p>
      <label class="field-row" for="add-edition"><span>Edition:</span><input id="add-edition" type="text" placeholder="c21" required></label>
      <label class="field-row" for="add-number"><span>Number:</span><input id="add-number" type="text" placeholder="263" required></label>
      <label class="field-row" for="add-language"><span>Language:</span><select id="add-language">${languageOptions((state.settings && state.settings.language) || 'en')}</select></label>
      <label class="field-row" for="add-folder"><span>Folder:</span><select id="add-folder">${folderOptions(state.folder)}</select></label>
      <label class="field-row check-row" for="add-foil"><span>Foil:</span><input id="add-foil" type="checkbox"></label>
      <button type="submit" class="wide-btn">Add Card</button>
      <button type="button" class="wide-btn" id="open-catalog">Search catalog</button>
      <p id="detail-status" class="sheet-note" aria-live="polite"></p>
      ${priceRows(null)}
    </form>`;
  el('add-form').addEventListener('submit', async (event) => {
    event.preventDefault();
    const status = el('detail-status');
    try {
      status.textContent = 'Adding…';
      const payload = await postJson('/api/cards', {
        edition: el('add-edition').value.trim(),
        number: el('add-number').value.trim(),
        language: el('add-language').value,
        foil: el('add-foil').checked,
        folder: el('add-folder').value.trim() || '.'
      });
      const added = payload && payload.card;
      // Follow the card to its destination folder so the new stack is visible.
      if (added && added.folder && added.folder !== state.folder) state.folder = added.folder;
      await loadCollection();
      if (added) {
        const key = ['id', added.edition, added.number, added.language, added.foil ? 'f' : ''].join(':').toLowerCase();
        if (state.stackMap.has(key)) { state.selected = new Set([key]); state.activeKey = key; }
        renderGrid();
        renderSidebar();
        renderFolderList();
      }
      setFooterMessage('Card added: ' + (added ? added.name : 'saved') + '.');
    } catch (err) {
      status.textContent = 'Add failed: ' + err.message;
    }
  });
  el('open-catalog').addEventListener('click', () => openCatalog());
}

function renderFooter() {
  if (!state.root) {
    el('status-text').textContent = 'No collection open.';
    return;
  }
  let cards = 0;
  let total = 0;
  for (const list of Object.values(state.collection)) {
    for (const card of list) {
      cards += 1;
      const p = card.metadata && card.metadata.price;
      if (p !== undefined && p !== null && !Number.isNaN(Number(p))) total += Number(p);
    }
  }
  const folders = Object.keys(state.collection).length;
  const money = state.settings && state.settings.currency === 'usd'
    ? '$' + total.toFixed(2) : total.toFixed(2) + '€';
  el('status-text').innerHTML = `Collection with <strong>${cards}</strong> cards in <strong>${folders}</strong> folders worth <strong>${money}</strong>.`;
}

let footerTimer = null;
function setFooterMessage(message) {
  if (!state.root) return;
  el('status-text').textContent = message;
  if (footerTimer) clearTimeout(footerTimer);
  footerTimer = setTimeout(() => { footerTimer = null; renderFooter(); }, 4000);
}

function renderFilterState() {
  for (const btn of document.querySelectorAll('.mana-btn')) {
    btn.setAttribute('aria-pressed', state.colors.has(btn.dataset.color) ? 'true' : 'false');
  }
  for (const chip of document.querySelectorAll('#cmc-filter .chip')) {
    chip.setAttribute('aria-pressed', state.cmc === chip.dataset.cmc ? 'true' : 'false');
  }
  for (const chip of document.querySelectorAll('#rarity-filter .chip')) {
    chip.setAttribute('aria-pressed', state.rarity === chip.dataset.rarity ? 'true' : 'false');
  }
  for (const chip of document.querySelectorAll('#type-filter .chip')) {
    chip.setAttribute('aria-pressed', state.type === chip.dataset.type ? 'true' : 'false');
  }
  el('sort-by').value = state.sort;
  el('sort-order').value = state.order;
  el('group-by').value = state.group;
  const active = state.search.trim() || state.colors.size || state.cmc !== null || state.rarity || state.type;
  el('menu-filter').setAttribute('aria-pressed', active ? 'true' : 'false');
}

let refreshTimer = null;
function scheduleRefresh(delay) {
  if (refreshTimer) clearTimeout(refreshTimer);
  refreshTimer = setTimeout(() => {
    refreshTimer = null;
    loadCollection().catch((err) => setFooterMessage('Refresh failed: ' + err.message));
  }, delay === undefined ? 140 : delay);
}

/* --------------------------------------------------------- Statistics */
async function loadStatistics() {
  if (!state.root) return;
  const payload = await api('/api/statistics?folder=' + encodeURIComponent(state.folder));
  state.stats = payload;
  renderStatistics(payload);
  if (!el('statistics-popover').hidden) {
    // Already open: refresh content.
  }
}

function renderStatistics(stats) {
  const title = folderLabel(state.folder);
  el('stats-title').textContent = title;
  const s = stats || {};
  const mana = s.mana || {};
  const values = mana.values || {};
  const max = Math.max(1, ...Object.values(values).map(Number));
  const bars = [];
  for (let i = 1; i <= 8; i += 1) {
    const v = Number(values[String(i)] || 0);
    const pct = v > 0 ? Math.max(8, Math.round((v / max) * 100)) : 2;
    bars.push(`<span class="mana-bar-col" title="${v} cards at mana value ${i}"><span class="mana-bar" style="height:${pct}%"></span><em>${i}</em></span>`);
  }
  const types = s.types || {};
  const typeRows = Object.entries(types).map(([name, count]) => `<div class="stats-row"><span>${escapeHtml(name)}</span><strong>${Number(count)}</strong></div>`).join('');
  el('stats-body').innerHTML = `<div class="stats-section"><div class="stats-label">Mana</div>
      <div class="mana-bars" role="img" aria-label="Mana curve chart for mana values 1 to 8">${bars.join('')}</div>
      <div class="stats-row"><span class="stats-label">Average Mana</span><strong>${Number(mana.avg || 0).toFixed(1)}</strong></div>
    </div>
    <div class="stats-section"><div class="stats-label">Price</div>
      <div class="stats-row"><span>Total</span><strong>${escapeHtml(marketPrice(s.price && s.price.sum))}</strong></div>
      <div class="stats-row"><span>Average</span><strong>${escapeHtml(marketPrice(s.price && s.price.avg))}</strong></div>
    </div>
    <div class="stats-section"><div class="stats-row"><span>Cards Total</span><strong>${Number(s.cards || 0)}</strong></div>
      ${typeRows}
    </div>`;
}

function drawSeven() {
  const cards = state.viewCards !== null
    ? state.viewCards.filter((card) => card.folder === state.folder)
    : (state.collection[state.folder] || []);
  if (!cards.length) {
    el('draw-result').innerHTML = '<p class="sheet-note">No cards in the current view to draw.</p>';
  } else {
    const pool = cards.slice();
    const picked = [];
    while (picked.length < 7 && pool.length) {
      const idx = Math.floor(Math.random() * pool.length);
      picked.push(pool.splice(idx, 1)[0]);
    }
    el('draw-result').innerHTML = picked.map((card) => `<div class="result-item">
      <span><strong>${escapeHtml(card.name)}</strong> <span class="result-meta">${escapeHtml((card.edition || '').toUpperCase())} ${escapeHtml(card.number)} · ${escapeHtml(languageName(card.language))}${card.foil ? ' · foil' : ''}</span></span>
    </div>`).join('');
  }
  closePopovers();
  el('draw-dialog').showModal();
}

/* -------------------------------------------------------------- Actions */
async function openCollectionFrom(folderInput, rememberInput, statusNode) {
  const folder = folderInput.value.trim();
  if (!folder) return;
  if (statusNode) statusNode.textContent = 'Opening…';
  try {
    await postJson('/api/collection/open', { folder, remember: rememberInput ? rememberInput.checked : false });
    state.folder = '.';
    state.selected = new Set();
    state.activeKey = null;
    state.stats = null;
    const dialog = folderInput.closest('dialog');
    if (dialog) dialog.close();
    await loadCollection();
  } catch (err) {
    if (statusNode) statusNode.textContent = 'Open failed: ' + err.message;
    else el('status-text').textContent = 'Open failed: ' + err.message;
  }
}

async function reloadCollection() {
  if (!state.root) return;
  try {
    await postJson('/api/collection/reload', {});
    await loadCollection();
    setFooterMessage('Collection reloaded.');
  } catch (err) {
    setFooterMessage('Reload failed: ' + err.message);
  }
}

async function moveCard(fsurl, folder) {
  try {
    await postJson('/api/cards/move', { fsurl, folder });
    await loadCollection();
    setFooterMessage('Moved card to ' + folderLabel(folder) + '.');
  } catch (err) {
    setFooterMessage('Move failed: ' + err.message);
  }
}

async function deleteSelected() {
  const stacks = [...state.selected].map((key) => state.stackMap.get(key)).filter(Boolean);
  const cards = stacks.flatMap((stack) => stack.cards);
  await deleteCards(cards);
}

async function deleteCards(cards) {
  if (!cards.length) return;
  const ok = window.confirm('Delete ' + cards.length + ' card file' + (cards.length === 1 ? '' : 's') + '?');
  if (!ok) return;
  try {
    for (const card of cards) {
      await postJson('/api/cards/delete', { fsurl: card.fsurl });
    }
    clearSelection();
    await loadCollection();
    setFooterMessage('Deleted ' + cards.length + ' card file' + (cards.length === 1 ? '' : 's') + '.');
  } catch (err) {
    setFooterMessage('Delete failed: ' + err.message);
  }
}

function clearSelection() {
  state.selected = new Set();
  state.activeKey = null;
  renderGrid();
  renderSidebar();
}

/* -------------------------------------------------------------- Popovers */
function closePopovers() {
  for (const id of ['filter-popover', 'statistics-popover', 'main-menu']) el(id).hidden = true;
  for (const id of ['menu-filter', 'menu-statistics', 'menu-main']) {
    el(id).setAttribute('aria-expanded', 'false');
  }
}

function togglePopover(popoverId, buttonId) {
  const pop = el(popoverId);
  const wasOpen = !pop.hidden;
  closePopovers();
  if (!wasOpen) {
    pop.hidden = false;
    el(buttonId).setAttribute('aria-expanded', 'true');
    if (popoverId === 'statistics-popover') loadStatistics().catch(() => {});
  }
}

/* --------------------------------------------------------- Catalog/sets */
function openCatalog() {
  closePopovers();
  el('catalog-dialog').showModal();
  if (!state.setsLoaded) showSets().catch(() => {});
}

async function runSearch(event) {
  event.preventDefault();
  const q = el('search-query').value.trim();
  if (!q) return;
  el('search-results').textContent = 'Searching…';
  try {
    const payload = await api('/api/search?q=' + encodeURIComponent(q));
    el('search-results').innerHTML = `<p class="result-meta">Results (${Number(payload.total || 0)})</p>` + (payload.cards || []).map((card) => `<div class="result-item">
      <span><strong>${escapeHtml(card.name)}</strong> <span class="result-meta">${escapeHtml((card.edition || '').toUpperCase())} ${escapeHtml(card.number)} · ${escapeHtml(card.rarity || '')} · ${escapeHtml(marketPrice(card.metadata && card.metadata.price))} · ${card.owned ? 'owned' : 'missing'}</span></span>
      <button type="button" class="pick-card" data-edition="${escapeHtml(card.edition)}" data-number="${escapeHtml(card.number)}">Use</button>
    </div>`).join('');
    for (const btn of el('search-results').querySelectorAll('.pick-card')) {
      btn.addEventListener('click', () => {
        fillAddFields(btn.dataset.edition, btn.dataset.number);
        el('catalog-dialog').close();
      });
    }
  } catch (err) {
    el('search-results').textContent = 'Search failed: ' + err.message;
  }
}

function fillAddFields(edition, number) {
  const ed = el('add-edition') || el('edit-edition');
  const num = el('add-number') || el('edit-number');
  if (ed) ed.value = edition;
  if (num) num.value = number;
  if (el('add-edition')) el('add-edition').focus();
}

async function showSets() {
  const payload = await api('/api/sets');
  state.setsLoaded = true;
  el('set-list').innerHTML = (payload.sets || []).map((s) => `<div class="result-item">
    <span><strong>${escapeHtml((s.edition || '').toUpperCase())}</strong> <span class="result-meta">${escapeHtml(s.name)} · ${Number(s.count)} printings · ${Number(s.owned)} owned</span></span>
    <button type="button" class="set-pick" data-edition="${escapeHtml(s.edition)}">Show</button>
  </div>`).join('');
  for (const btn of el('set-list').querySelectorAll('.set-pick')) {
    btn.addEventListener('click', () => { el('set-edition').value = btn.dataset.edition; showSetCards().catch(() => {}); });
  }
  el('set-edition').value = (payload.sets && payload.sets[0] && payload.sets[0].edition) || 'c21';
  await showSetCards();
}

async function showSetCards(event) {
  if (event) event.preventDefault();
  const edition = el('set-edition').value.trim();
  if (!edition) return;
  try {
    const payload = await api('/api/sets/' + encodeURIComponent(edition) + '/cards');
    el('set-cards').innerHTML = `<p class="result-meta">${escapeHtml((payload.edition || edition).toUpperCase())} (${(payload.cards || []).length})</p>` + (payload.cards || []).map((card) => `<div class="result-item">
      <span><strong>${escapeHtml(card.name)}</strong> <span class="result-meta">${escapeHtml(card.number)} · ${escapeHtml(card.rarity || '')} · ${card.cached ? 'cached' : 'not cached'}</span></span>
      <button type="button" class="pick-card" data-edition="${escapeHtml(card.edition || edition)}" data-number="${escapeHtml(card.number)}">Use</button>
    </div>`).join('');
    for (const btn of el('set-cards').querySelectorAll('.pick-card')) {
      btn.addEventListener('click', () => {
        fillAddFields(btn.dataset.edition, btn.dataset.number);
        el('catalog-dialog').close();
      });
    }
  } catch (err) {
    el('set-cards').textContent = 'Set cards failed: ' + err.message;
  }
}

/* --------------------------------------------------------- Import/export */
async function importText(event) {
  event.preventDefault();
  const status = el('import-text-status');
  status.textContent = 'Importing…';
  try {
    const payload = await postJson('/api/import-text', {
      text: el('import-text').value,
      folder: el('import-folder').value.trim() || '.',
      format: el('import-format').value
    });
    status.textContent = 'Imported: ' + JSON.stringify(payload.imported ?? payload.result ?? payload);
    await loadCollection();
  } catch (err) {
    status.textContent = 'Import failed: ' + err.message;
  }
}

async function importDelver(event) {
  event.preventDefault();
  const status = el('import-delver-status');
  status.textContent = 'Importing…';
  try {
    const body = { file: el('delver-file').value.trim(), folder: el('delver-folder').value.trim() || '.' };
    const mapping = el('delver-mapping').value.trim();
    if (mapping) body.mapping = mapping;
    const payload = await postJson('/api/import-delver', body);
    status.textContent = 'Imported: ' + JSON.stringify(payload.imported ?? payload.result ?? payload);
    await loadCollection();
  } catch (err) {
    status.textContent = 'Import failed: ' + err.message;
  }
}

function exportPath() {
  const format = el('export-format').value;
  const folder = el('export-folder').value.trim();
  let path = '/api/export?format=' + encodeURIComponent(format);
  if (folder) path += '&folder=' + encodeURIComponent(folder);
  return { path, format, folder };
}

async function exportText(download) {
  const { path, format } = exportPath();
  const status = el('export-output');
  try {
    const payload = await api(path);
    const text = payload.text || '';
    state.lastExport = { text, format };
    status.textContent = text;
    if (download) {
      const ext = format === 'deckstats' ? 'dec' : 'txt';
      const blob = new Blob([text], { type: 'text/plain;charset=utf-8' });
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = 'collection.' + ext;
      document.body.appendChild(a);
      a.click();
      a.remove();
      setTimeout(() => URL.revokeObjectURL(url), 1000);
    }
  } catch (err) {
    status.textContent = 'Export failed: ' + err.message;
  }
}

function bytesToBase64(bytes) {
  let binary = '';
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode.apply(null, bytes.subarray(i, i + chunk));
  }
  return btoa(binary);
}

async function importCache(event) {
  event.preventDefault();
  const file = el('cache-file').files[0];
  const out = el('cache-output');
  if (!file) { out.textContent = 'Choose a JPEG file first.'; return; }
  try {
    const bytes = new Uint8Array(await file.arrayBuffer());
    const payload = await postJson('/api/cache/import', {
      edition: el('cache-edition').value.trim(),
      number: el('cache-number').value.trim(),
      language: el('cache-language').value.trim() || 'en',
      image_base64: bytesToBase64(bytes)
    });
    out.textContent = JSON.stringify(payload, null, 2);
    state.cacheBust = Date.now();
    renderGrid();
    renderSidebar();
  } catch (err) {
    out.textContent = 'Cache import failed: ' + err.message;
  }
}

async function checkCache() {
  const out = el('cache-output');
  try {
    const payload = await postJson('/api/cache/check', {});
    out.textContent = JSON.stringify(payload, null, 2);
  } catch (err) {
    out.textContent = 'Cache check failed: ' + err.message;
  }
}

async function importMetadata(event) {
  event.preventDefault();
  const status = el('metadata-status');
  let doc;
  try {
    doc = JSON.parse(el('metadata-text').value);
  } catch (err) {
    status.textContent = 'Invalid JSON: ' + err.message;
    return;
  }
  try {
    const payload = await postJson('/api/import-metadata', doc);
    status.textContent = 'Metadata imported: ' + JSON.stringify(payload.imported ?? payload.sets ?? payload);
    await loadSettings();
    await loadCollection();
  } catch (err) {
    status.textContent = 'Metadata import failed: ' + err.message;
  }
}

async function saveSettings(event) {
  event.preventDefault();
  try {
    state.settings = await postJson('/api/settings', {
      language: el('setting-language').value,
      currency: el('setting-currency').value,
      theme: el('setting-theme').value,
      darkMode: el('setting-dark').value,
      emptyFolders: el('setting-empty').checked
    });
    loadSettingsIntoForm();
    state.cacheBust = Date.now();
    await loadCollection();
    el('settings-summary').textContent += ' — saved.';
  } catch (err) {
    el('settings-summary').textContent = 'Save failed: ' + err.message;
  }
}

/* -------------------------------------------------------------- Drag/drop */
async function handleFile(file) {
  const name = file.name.toLowerCase();
  if (name.endsWith('.txt') || name.endsWith('.dec')) {
    el('import-text').value = await file.text();
    el('import-text-status').textContent = 'Loaded ' + file.name + ' into the text box. Choose Import text to import it.';
  } else {
    el('import-text-status').textContent = 'Unsupported file type: ' + file.name + '. Use a .txt or .dec collection file, or the DelverLens dialog for backups.';
  }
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
  zone.addEventListener('keydown', (event) => {
    if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); el('file-input').click(); }
  });
  el('file-input').addEventListener('change', async () => {
    if (el('file-input').files[0]) await handleFile(el('file-input').files[0]);
  });
}

/* ------------------------------------------------------------------- Wire */
function wireEvents() {
  // Toolbar
  el('open-collection').addEventListener('click', () => {
    closePopovers();
    if (!state.root) {
      el('collection-folder').focus();
      return;
    }
    el('open-status').textContent = '';
    el('open-dialog').showModal();
  });
  el('reload-collection').addEventListener('click', reloadCollection);
  el('search').addEventListener('input', () => {
    state.search = el('search').value;
    renderFilterState();
    scheduleRefresh(180);
  });
  for (const btn of document.querySelectorAll('.mana-btn')) {
    btn.addEventListener('click', () => {
      const color = btn.dataset.color;
      if (state.colors.has(color)) state.colors.delete(color); else state.colors.add(color);
      renderFilterState();
      scheduleRefresh(0);
    });
  }
  el('menu-filter').addEventListener('click', (event) => { event.stopPropagation(); togglePopover('filter-popover', 'menu-filter'); });
  el('menu-statistics').addEventListener('click', (event) => { event.stopPropagation(); togglePopover('statistics-popover', 'menu-statistics'); });
  el('menu-main').addEventListener('click', (event) => { event.stopPropagation(); togglePopover('main-menu', 'menu-main'); });
  el('open-settings').addEventListener('click', () => openDialog('settings-dialog'));

  // Empty-state open form + open dialog
  el('empty-open-form').addEventListener('submit', (event) => {
    event.preventDefault();
    openCollectionFrom(el('collection-folder'), el('remember-folder'), null);
  });
  el('open-form').addEventListener('submit', (event) => {
    event.preventDefault();
    openCollectionFrom(el('open-folder'), el('open-remember'), el('open-status'));
  });

  // Folder creation
  el('new-folder-form').addEventListener('submit', async (event) => {
    event.preventDefault();
    const input = el('new-folder');
    const name = input.value.trim();
    if (!name) return;
    if (!state.root) { el('status-text').textContent = 'Open a collection before creating folders.'; return; }
    const folder = state.folder === '.' ? name : state.folder + '/' + name;
    try {
      await postJson('/api/folders', { folder });
      input.value = '';
      await loadCollection();
      setFooterMessage('Created folder ' + folder + '.');
    } catch (err) {
      setFooterMessage('Create folder failed: ' + err.message);
    }
  });

  // Filter popover
  for (const chip of document.querySelectorAll('#cmc-filter .chip')) {
    chip.addEventListener('click', () => {
      state.cmc = state.cmc === chip.dataset.cmc ? null : chip.dataset.cmc;
      renderFilterState();
      loadCollection().catch((err) => setFooterMessage('Filter failed: ' + err.message));
    });
  }
  for (const chip of document.querySelectorAll('#rarity-filter .chip')) {
    chip.addEventListener('click', () => {
      state.rarity = state.rarity === chip.dataset.rarity ? null : chip.dataset.rarity;
      renderFilterState();
      loadCollection().catch((err) => setFooterMessage('Filter failed: ' + err.message));
    });
  }
  for (const chip of document.querySelectorAll('#type-filter .chip')) {
    chip.addEventListener('click', () => {
      state.type = state.type === chip.dataset.type ? null : chip.dataset.type;
      renderFilterState();
      loadCollection().catch((err) => setFooterMessage('Filter failed: ' + err.message));
    });
  }
  el('sort-by').addEventListener('change', () => { state.sort = el('sort-by').value; loadCollection().catch(() => {}); });
  el('sort-order').addEventListener('change', () => { state.order = el('sort-order').value; loadCollection().catch(() => {}); });
  el('group-by').addEventListener('change', () => {
    state.group = el('group-by').value;
    state.selected = new Set();
    state.activeKey = null;
    loadCollection().catch(() => {});
  });
  el('clear-filters').addEventListener('click', () => {
    state.search = '';
    state.colors = new Set();
    state.cmc = null;
    state.rarity = null;
    state.type = null;
    state.sort = 'name';
    state.order = 'asc';
    state.group = 'identical';
    el('search').value = '';
    renderFilterState();
    loadCollection().catch(() => {});
  });

  // Statistics / draw
  el('stats-close').addEventListener('click', closePopovers);
  el('draw-seven').addEventListener('click', drawSeven);

  // Main menu
  el('menu-update-metadata').addEventListener('click', () => { closePopovers(); openDialog('metadata-dialog'); });
  el('menu-import-delver').addEventListener('click', () => { closePopovers(); openDialog('import-delver-dialog'); });
  el('menu-import-text').addEventListener('click', () => { closePopovers(); openDialog('import-text-dialog'); });
  el('menu-export-text').addEventListener('click', () => { closePopovers(); openDialog('export-dialog'); });

  // Catalog
  el('search-form').addEventListener('submit', runSearch);
  el('sets-form').addEventListener('submit', showSetCards);

  // Import / export / metadata / settings / cache
  el('import-text-form').addEventListener('submit', importText);
  el('import-delver-form').addEventListener('submit', importDelver);
  el('export-preview').addEventListener('click', () => exportText(false));
  el('export-download').addEventListener('click', () => exportText(true));
  el('metadata-form').addEventListener('submit', importMetadata);
  el('settings-form').addEventListener('submit', saveSettings);
  el('cache-import-form').addEventListener('submit', importCache);
  el('cache-check').addEventListener('click', checkCache);
  wireDragDrop();

  // Dialog close buttons
  for (const btn of document.querySelectorAll('[data-close-dialog]')) {
    btn.addEventListener('click', () => {
      const dialog = btn.closest('dialog');
      if (dialog) dialog.close();
    });
  }
  for (const dialog of document.querySelectorAll('dialog')) {
    dialog.addEventListener('click', (event) => {
      if (event.target === dialog) dialog.close();
    });
  }

  // Outside clicks and popovers
  document.addEventListener('click', (event) => {
    const target = event.target;
    if (target.closest('.popover') || target.closest('.toolbar')) return;
    closePopovers();
  });
  document.addEventListener('keydown', (event) => {
    const tag = (event.target.tagName || '').toLowerCase();
    const typing = tag === 'input' || tag === 'textarea' || tag === 'select';
    if (event.key === 'Escape') {
      if (!document.querySelector('dialog[open]')) {
        closePopovers();
        if (!typing) clearSelection();
      }
      return;
    }
    if (typing || !state.root) return;
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'a') {
      event.preventDefault();
      state.selected = new Set(state.stacks.map((s) => s.key));
      state.activeKey = state.stacks.length ? state.stacks[0].key : null;
      renderGrid();
      renderSidebar();
    } else if (event.key === 'Delete' || event.key === 'Backspace') {
      if (state.selected.size) { event.preventDefault(); deleteSelected().catch(() => {}); }
    }
  });
  if (window.matchMedia) {
    const mq = window.matchMedia('(prefers-color-scheme: dark)');
    if (mq.addEventListener) mq.addEventListener('change', () => applyTheme());
  }
}

function openDialog(id) {
  const dialog = el(id);
  if (!dialog.open) dialog.showModal();
}

async function init() {
  await loadSettings();
  wireEvents();
  try {
    await loadCollection({ skipStats: true });
    if (state.root) { renderAll(); await loadStatistics(); }
  } catch (_) {
    state.root = null;
    state.collection = {};
    state.folders = [];
    state.viewCards = [];
    renderAll();
  }
}

init().catch((err) => {
  el('status-text').textContent = 'Error: ' + err.message;
});
