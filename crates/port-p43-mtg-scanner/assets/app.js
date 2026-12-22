const $ = (id) => document.getElementById(id);

async function api(path, options = {}) {
  const res = await fetch(path, {
    headers: { 'content-type': 'application/json' },
    ...options,
  });
  const body = await res.json().catch(() => ({ error: 'invalid_json' }));
  if (!res.ok) {
    throw new Error(`${res.status} ${body.error || 'error'}: ${body.message || ''}`);
  }
  return body;
}

function show(el, value) {
  el.textContent = typeof value === 'string' ? value : JSON.stringify(value, null, 2);
}

async function refreshHealth() {
  try {
    const health = await api('/healthz');
    show($('healthStatus'), `Health: ${health.status} · v${health.version} · scans=${health.scans} · batches=${health.batches} · fixtures=${health.fixture_count} · ui_assets=${health.ui_assets}`);
    show($('workflowInfo'), health.workflow);
  } catch (err) {
    show($('healthStatus'), `Health error: ${err.message}`);
  }
}

async function refreshFilters() {
  try {
    const filters = await api('/api/filters');
    show($('filterResult'), filters);
  } catch (err) {
    show($('filterResult'), `Filter error: ${err.message}`);
  }
}

async function refreshScans() {
  try {
    const data = await api('/api/scans?limit=50');
    const body = $('scansBody');
    body.innerHTML = '';
    for (const scan of data.scans) {
      const tr = document.createElement('tr');
      const cells = [scan.id, scan.filename || scan.source_path || '', scan.ocr_text, scan.number, scan.extention, scan.lang, scan.type, scan.filter_bin, scan.status];
      for (const cell of cells) {
        const td = document.createElement('td');
        td.textContent = String(cell ?? '');
        tr.appendChild(td);
      }
      body.appendChild(tr);
    }
    if (!data.scans.length) {
      const tr = document.createElement('tr');
      const td = document.createElement('td');
      td.colSpan = 9;
      td.textContent = 'No scans yet.';
      tr.appendChild(td);
      body.appendChild(tr);
    }
  } catch (err) {
    show($('scanResult'), `History error: ${err.message}`);
  }
}

async function refreshProvenance() {
  try {
    const prov = await api('/api/provenance');
    show($('provenance'), prov);
  } catch (err) {
    show($('provenance'), `Provenance error: ${err.message}`);
  }
}

async function refreshAll() {
  await Promise.all([refreshHealth(), refreshFilters(), refreshScans(), refreshProvenance()]);
}

$('scanForm').addEventListener('submit', async (event) => {
  event.preventDefault();
  try {
    const file = $('scanFile').files[0];
    const path = $('scanPath').value.trim();
    let payload;
    if (file) {
      const dataUrl = await new Promise((resolve, reject) => {
        const reader = new FileReader();
        reader.onload = () => resolve(reader.result);
        reader.onerror = () => reject(new Error('file read failed'));
        reader.readAsDataURL(file);
      });
      payload = { image_base64: dataUrl, filename: file.name };
    } else if (path) {
      payload = { path };
    } else {
      payload = { ocr_text: $('ocrText').value };
    }
    const result = await api('/api/scan', { method: 'POST', body: JSON.stringify(payload) });
    show($('scanResult'), result);
    await Promise.all([refreshScans(), refreshHealth()]);
  } catch (err) {
    show($('scanResult'), `Scan error: ${err.message}`);
  }
});

$('parseButton').addEventListener('click', async () => {
  try {
    const result = await api('/api/parse', { method: 'POST', body: JSON.stringify({ text: $('ocrText').value }) });
    show($('scanResult'), result);
  } catch (err) {
    show($('scanResult'), `Parse error: ${err.message}`);
  }
});

$('refreshButton').addEventListener('click', refreshAll);

$('filterForm').addEventListener('submit', async (event) => {
  event.preventDefault();
  try {
    const payload = {
      index: Number($('filterIndex').value),
      type: $('filterType').value || null,
      ext: $('filterExt').value.trim() || null,
    };
    const result = await api('/api/filters/set', { method: 'POST', body: JSON.stringify(payload) });
    show($('filterResult'), result);
    await refreshFilters();
  } catch (err) {
    show($('filterResult'), `Filter error: ${err.message}`);
  }
});

$('filterClearButton').addEventListener('click', async () => {
  try {
    const result = await api('/api/filters/clear', {
      method: 'POST',
      body: JSON.stringify({ index: Number($('filterIndex').value) }),
    });
    show($('filterResult'), result);
    await refreshFilters();
  } catch (err) {
    show($('filterResult'), `Filter error: ${err.message}`);
  }
});

$('batchForm').addEventListener('submit', async (event) => {
  event.preventDefault();
  try {
    const result = await api('/api/queue/batch', {
      method: 'POST',
      body: JSON.stringify({ dir: $('batchDir').value.trim() }),
    });
    show($('batchResult'), result);
    await Promise.all([refreshScans(), refreshHealth()]);
  } catch (err) {
    show($('batchResult'), `Batch error: ${err.message}`);
  }
});

refreshAll();
