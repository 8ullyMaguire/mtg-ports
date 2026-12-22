const $ = (id) => document.getElementById(id);

async function api(path, options = {}) {
  const res = await fetch(path, {
    headers: { 'content-type': 'application/json' },
    ...options,
  });
  const body = await res.json().catch(() => ({ error: 'invalid_json' }));
  if (!res.ok) {
    throw new Error(`${res.status} ${body.error || 'error'}: ${body.detail || body.message || ''}`);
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
    const data = await api('/api/decks');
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
      body.appendChild(tr);
    }
    if (!data.decks.length) {
      const tr = document.createElement('tr');
      const td = document.createElement('td');
      td.colSpan = 8;
      td.textContent = 'No decks yet.';
      tr.appendChild(td);
      body.appendChild(tr);
    }
  } catch (err) {
    show($('fetchResult'), `Deck list error: ${err.message}`);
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
  await Promise.all([refreshHealth(), refreshDecks(), refreshConfig(), refreshProvenance()]);
}

$('fetchForm').addEventListener('submit', async (event) => {
  event.preventDefault();
  try {
    const result = await api('/api/fetch', {
      method: 'POST',
      body: JSON.stringify({ source: $('source').value, username: $('username').value.trim() }),
    });
    show($('fetchResult'), result);
    await Promise.all([refreshDecks(), refreshHealth(), refreshConfig()]);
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
    await Promise.all([refreshDecks(), refreshHealth()]);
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

$('refreshButton').addEventListener('click', refreshAll);

refreshAll();
