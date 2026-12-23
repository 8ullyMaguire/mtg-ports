const $ = (id) => document.getElementById(id);
let currentDetail = null;

async function api(path, options = {}) {
  const res = await fetch(path, {
    headers: { 'content-type': 'application/json' },
    ...options,
  });
  const body = await res.json().catch(() => ({ error: 'invalid_json' }));
  if (!res.ok) {
    const detail = body.detail || body.message || '';
    throw new Error(`${res.status} ${body.error || 'error'}${detail ? `: ${detail}` : ''}`);
  }
  return body;
}

function show(el, value) {
  el.textContent = typeof value === 'string' ? value : JSON.stringify(value, null, 2);
}

async function refreshHealth() {
  try {
    const h = await api('/healthz');
    show($('healthStatus'), `Health: ${h.status} · v${h.version} · decks=${h.decks} · imports=${h.imports} · fixtures=${h.fixture_count} · ui_assets=${h.ui_assets}`);
  } catch (err) {
    show($('healthStatus'), `Health error: ${err.message}`);
  }
}

async function refreshDecks() {
  try {
    const params = new URLSearchParams();
    const source = $('filterSource').value;
    const username = $('filterUser').value.trim();
    if (source) params.set('source', source);
    if (username) params.set('username', username);
    const qs = params.toString();
    const data = await api(`/api/decks${qs ? `?${qs}` : ''}`);
    const body = $('decksBody');
    body.innerHTML = '';
    for (const d of data.decks) {
      const tr = document.createElement('tr');
      const cells = [d.id, d.source, d.username, d.name, d.format, d.card_count, d.problematic_count, d.origin];
      for (const cell of cells) {
        const td = document.createElement('td');
        td.textContent = String(cell ?? '');
        tr.appendChild(td);
      }
      const actionTd = document.createElement('td');
      const view = document.createElement('button');
      view.type = 'button';
      view.className = 'row-button';
      view.textContent = 'View';
      view.setAttribute('aria-label', `View deck ${d.name}`);
      view.addEventListener('click', () => showDeck(d.id));
      actionTd.appendChild(view);
      tr.appendChild(actionTd);
      body.appendChild(tr);
    }
    if (!data.decks.length) {
      const tr = document.createElement('tr');
      const td = document.createElement('td');
      td.colSpan = 9;
      td.textContent = qs ? 'No decks match this filter.' : 'No decks yet.';
      tr.appendChild(td);
      body.appendChild(tr);
    }
    const filtered = qs ? ' (filtered)' : '';
    $('decksCount').textContent = `${data.count} deck(s)${filtered}`;
  } catch (err) {
    $('decksCount').textContent = `Deck list error: ${err.message}`;
  }
}

async function showDeck(id) {
  try {
    const d = await api(`/api/decks/${id}`);
    currentDetail = d;
    $('deckDetail').hidden = false;
    $('deckDetailSummary').textContent = `#${d.id} · ${d.name} · ${d.source} / ${d.username} · ${d.format} · ${d.card_count} cards · ${d.problematic_count} problematic · ${d.origin}`;
    const warn = $('deckDetailWarning');
    if (d.problematic_count > 0) {
      warn.hidden = false;
      warn.textContent = `Warning: ${d.problematic_count} card(s) might not have been imported incorrectly, check your deck.`;
    } else {
      warn.hidden = true;
      warn.textContent = '';
    }
    const links = $('deckDetailLinks');
    links.textContent = '';
    if (d.public_url) {
      links.append('Public source: ');
      const a = document.createElement('a');
      a.href = d.public_url;
      a.target = '_blank';
      a.rel = 'noopener noreferrer';
      a.textContent = d.public_url;
      links.appendChild(a);
    } else {
      links.textContent = 'No public deck URL recorded.';
    }
    $('deckDetailContent').textContent = d.dck_content;
    const heading = $('deckDetailHeading');
    heading.setAttribute('tabindex', '-1');
    heading.focus();
  } catch (err) {
    $('deckDetail').hidden = false;
    $('deckDetailSummary').textContent = `Deck detail error: ${err.message}`;
    $('deckDetailWarning').hidden = true;
    $('deckDetailLinks').textContent = '';
    $('deckDetailContent').textContent = '';
  }
}

function closeDetail() {
  currentDetail = null;
  $('deckDetail').hidden = true;
}

async function refreshImports() {
  try {
    const data = await api('/api/imports');
    const body = $('importsBody');
    body.innerHTML = '';
    for (const imp of data.imports) {
      const tr = document.createElement('tr');
      const cells = [
        imp.id,
        imp.source,
        imp.kind,
        imp.ref ?? '',
        imp.deck_count,
        imp.card_count,
        imp.sha256 ? `${imp.sha256.slice(0, 12)}…` : '',
        imp.imported_at,
      ];
      for (const cell of cells) {
        const td = document.createElement('td');
        td.textContent = String(cell ?? '');
        tr.appendChild(td);
      }
      const sha = tr.children[6];
      if (sha && imp.sha256) sha.title = imp.sha256;
      body.appendChild(tr);
    }
    if (!data.imports.length) {
      const tr = document.createElement('tr');
      const td = document.createElement('td');
      td.colSpan = 8;
      td.textContent = 'No imports yet.';
      tr.appendChild(td);
      body.appendChild(tr);
    }
  } catch (err) {
    const body = $('importsBody');
    body.innerHTML = '';
    const tr = document.createElement('tr');
    const td = document.createElement('td');
    td.colSpan = 8;
    td.textContent = `Import history error: ${err.message}`;
    tr.appendChild(td);
    body.appendChild(tr);
  }
}

async function refreshConfig() {
  try {
    show($('configInfo'), await api('/api/config'));
  } catch (err) {
    show($('configInfo'), `Config error: ${err.message}`);
  }
}

async function refreshProvenance() {
  try {
    show($('provenance'), await api('/api/provenance'));
  } catch (err) {
    show($('provenance'), `Provenance error: ${err.message}`);
  }
}

async function refreshAll() {
  await Promise.all([refreshHealth(), refreshDecks(), refreshImports(), refreshConfig(), refreshProvenance()]);
}

$('fetchForm').addEventListener('submit', async (event) => {
  event.preventDefault();
  try {
    const result = await api('/api/fetch', {
      method: 'POST',
      body: JSON.stringify({ source: $('source').value, username: $('username').value.trim() }),
    });
    show($('fetchResult'), result);
    await Promise.all([refreshDecks(), refreshImports(), refreshHealth(), refreshConfig()]);
  } catch (err) {
    show($('fetchResult'), `Fetch error: ${err.message}`);
  }
});

$('importForm').addEventListener('submit', async (event) => {
  event.preventDefault();
  try {
    const result = await api('/api/import-deck', {
      method: 'POST',
      body: JSON.stringify({
        source: $('importSource').value,
        username: $('importUser').value.trim(),
        deck_id: $('importDeckId').value.trim(),
        payload: $('importPayload').value,
      }),
    });
    show($('importResult'), result);
    await Promise.all([refreshDecks(), refreshImports(), refreshHealth()]);
  } catch (err) {
    show($('importResult'), `Import error: ${err.message}`);
  }
});

$('configForm').addEventListener('submit', async (event) => {
  event.preventDefault();
  try {
    const result = await api('/api/config/set', {
      method: 'POST',
      body: JSON.stringify({ key: $('configKey').value, value: $('configValue').value }),
    });
    show($('configInfo'), result);
    await refreshConfig();
  } catch (err) {
    show($('configInfo'), `Config error: ${err.message}`);
  }
});

$('deckFilterForm').addEventListener('submit', (event) => {
  event.preventDefault();
  refreshDecks();
});

$('clearFilterButton').addEventListener('click', () => {
  $('filterSource').value = '';
  $('filterUser').value = '';
  refreshDecks();
});

$('copyDckButton').addEventListener('click', async () => {
  if (!currentDetail) return;
  const button = $('copyDckButton');
  try {
    await navigator.clipboard.writeText(currentDetail.dck_content);
    button.textContent = 'Copied';
  } catch (_err) {
    button.textContent = 'Copy failed';
  }
  setTimeout(() => { button.textContent = 'Copy .dck'; }, 1500);
});

$('downloadDckButton').addEventListener('click', () => {
  if (!currentDetail) return;
  const safe = (currentDetail.name || 'deck').replace(/[\\/:*?"<>|]/g, '').trim() || 'deck';
  const blob = new Blob([currentDetail.dck_content], { type: 'text/plain' });
  const url = URL.createObjectURL(blob);
  const link = document.createElement('a');
  link.href = url;
  link.download = `${safe}.dck`;
  document.body.appendChild(link);
  link.click();
  link.remove();
  URL.revokeObjectURL(url);
});

$('closeDetailButton').addEventListener('click', closeDetail);
$('refreshButton').addEventListener('click', refreshAll);

refreshAll();
