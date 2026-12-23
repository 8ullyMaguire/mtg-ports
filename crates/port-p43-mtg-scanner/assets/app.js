const $ = (id) => document.getElementById(id);

async function api(path, options = {}) {
  const res = await fetch(path, {
    headers: { 'content-type': 'application/json' },
    ...options,
  });
  const body = await res.json().catch(() => ({ error: 'invalid_json' }));
  if (!res.ok) {
    const detail = body.detail || body.message || body.error || 'request failed';
    throw new Error(`${res.status} ${detail}`);
  }
  return body;
}

function node(tag, attrs = {}, ...children) {
  const el = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs || {})) {
    if (value === null || value === undefined || value === false) continue;
    if (key === 'class') el.className = value;
    else if (key === 'text') el.textContent = value;
    else el.setAttribute(key, value);
  }
  for (const child of children.flat()) {
    if (child === null || child === undefined || child === false) continue;
    el.append(child.nodeType ? child : document.createTextNode(String(child)));
  }
  return el;
}

function clear(el) {
  el.replaceChildren();
}

function message(el, kind, text) {
  clear(el);
  el.append(node('p', { class: `status-msg ${kind}`, text }));
}

function badge(text) {
  const cls = String(text || '').toLowerCase().replace(/[^a-z0-9_]/g, '_');
  return node('span', { class: `badge ${cls}`, text: String(text ?? '—') });
}

function rawDetails(label, obj) {
  return node(
    'details',
    { class: 'raw' },
    node('summary', { text: label }),
    node('pre', { text: JSON.stringify(obj, null, 2) })
  );
}

function kvGrid(pairs) {
  const dl = node('dl', { class: 'kv' });
  for (const [term, value] of pairs) {
    dl.append(node('div', {}, node('dt', { text: term }), node('dd', { text: value ?? '—' })));
  }
  return dl;
}

function stagesList(workflow) {
  const steps = Array.isArray(workflow)
    ? workflow
    : Array.isArray(workflow?.states)
      ? workflow.states.map((state, i) => ({ state, seconds: workflow.stage_seconds?.[i] }))
      : [];
  if (!steps.length) return null;
  const ul = node('ul', { class: 'stages', 'aria-label': 'Scan workflow stages' });
  for (const step of steps) {
    const secs = typeof step.seconds === 'number' ? ` · ${step.seconds}s` : '';
    ul.append(node('li', { text: `${step.state}${secs}` }));
  }
  return ul;
}

function summaryRow(title, status, ...extra) {
  const row = node('div', { class: 'summary' }, node('strong', { text: title }));
  if (status) row.append(badge(status));
  for (const item of extra) if (item) row.append(item);
  return row;
}

function cardSummary(card, filter, status, extraPairs = []) {
  const pairs = [
    ['Collector number', card?.number || '—'],
    ['Set', card?.extention || '—'],
    ['Language', card?.lang || '—'],
    ['Type', card?.type || '—'],
    ['Filter bin', filter?.bin ?? '—'],
    ['Filter label', filter?.label || '—'],
    ...extraPairs,
  ];
  return kvGrid(pairs);
}

function renderScanResult(result) {
  const el = $('scanResult');
  clear(el);
  const ocrText = result.ocr?.text ?? '';
  const confidence = typeof result.ocr?.confidence === 'number'
    ? `${Math.round(result.ocr.confidence * 100)}%`
    : '—';
  const image = result.image
    ? `${result.image.width}×${result.image.height} · ${result.image.bits_per_pixel}-bit ${result.image.format}`
    : '—';
  el.append(
    summaryRow(`Scan #${result.id}`, result.status),
    cardSummary(result.card, result.filter, result.status, [
      ['OCR text', ocrText || '(empty)'],
      ['OCR confidence', confidence],
      ['Image', image],
      ['Duration', result.duration_ms != null ? `${result.duration_ms} ms` : '—'],
    ]),
    stagesList(result.workflow),
    rawDetails('Raw JSON response', result)
  );
}

function renderParseResult(result) {
  const el = $('scanResult');
  clear(el);
  el.append(
    summaryRow('Parsed OCR text', result.status),
    cardSummary(result.card, result.filter, result.status, [
      ['OCR line', result.ocr?.text || '(empty)'],
    ]),
    rawDetails('Raw JSON response', result)
  );
}

let filterData = null;
let filterNotice = null;

function renderFilters(data, notice = null) {
  const el = $('filterResult');
  clear(el);
  if (notice) el.append(node('p', { class: `status-msg ${notice.kind}`, text: notice.text }));
  if (!data) return;
  el.append(
    summaryRow(`${data.count} custom filter${data.count === 1 ? '' : 's'}`, null,
      node('span', { class: 'hint', text: `Angle ${data.angle}°` }))
  );
  const entries = Object.entries(data.filters || {}).sort(([a], [b]) => Number(a) - Number(b));
  if (!entries.length) {
    el.append(node('p', { class: 'empty', text: 'No custom filters configured — cards fall through to the reserved bins or end_of_line.' }));
  } else {
    const tbody = node('tbody');
    for (const [index, rule] of entries) {
      tbody.append(node('tr', {},
        node('td', { text: index }),
        node('td', { text: rule.type || 'any' }),
        node('td', { text: rule.ext || 'any' }),
      ));
    }
    const table = node('table', {},
      node('caption', { text: 'Configured custom filters (bins 3–15)' }),
      node('thead', {}, node('tr', {},
        node('th', { scope: 'col', text: 'Bin' }),
        node('th', { scope: 'col', text: 'Type' }),
        node('th', { scope: 'col', text: 'Extension' }),
      )),
      tbody
    );
    el.append(node('div', { class: 'table-wrap' }, table));
  }
  el.append(rawDetails('Raw JSON response', data));
}

function renderScans(data) {
  const body = $('scansBody');
  clear(body);
  if (!data.scans.length) {
    const td = node('td', { colspan: '9', class: 'empty', text: 'No scans yet — scan a BMP or run a batch to populate history.' });
    body.append(node('tr', {}, td));
    return;
  }
  for (const scan of data.scans) {
    body.append(node('tr', {},
      node('td', { text: String(scan.id) }),
      node('td', { text: scan.filename || scan.source_path || '' }),
      node('td', { text: scan.ocr_text || '' }),
      node('td', { text: scan.number || '' }),
      node('td', { text: scan.extention || '' }),
      node('td', { text: scan.lang || '' }),
      node('td', { text: scan.type || '' }),
      node('td', { text: scan.filter_bin || '' }),
      node('td', {}, badge(scan.status || 'unknown'))
    ));
  }
}

function renderBatches(data) {
  const el = $('batchesList');
  clear(el);
  if (!data.batches.length) {
    el.append(node('p', { class: 'empty', text: 'No batch runs recorded yet.' }));
    return;
  }
  const tbody = node('tbody');
  for (const b of data.batches) {
    tbody.append(node('tr', {},
      node('td', {}, node('code', { text: b.id })),
      node('td', { text: b.kind }),
      node('td', { class: 'num', text: `${b.processed}/${b.total}` }),
      node('td', { class: 'num', text: String(b.ok) }),
      node('td', { class: 'num', text: String(b.unreadable) }),
      node('td', { class: 'num', text: String(b.errors) }),
      node('td', { class: 'num', text: `${b.seconds_per_card}s` }),
      node('td', { text: b.created_at || '' })
    ));
  }
  el.append(node('div', { class: 'table-wrap' }, node('table', {},
    node('caption', { text: 'Recent batch runs (newest first)' }),
    node('thead', {}, node('tr', {},
      node('th', { scope: 'col', text: 'Batch' }),
      node('th', { scope: 'col', text: 'Kind' }),
      node('th', { scope: 'col', class: 'num', text: 'Done/Total' }),
      node('th', { scope: 'col', class: 'num', text: 'Routed' }),
      node('th', { scope: 'col', class: 'num', text: 'Unreadable' }),
      node('th', { scope: 'col', class: 'num', text: 'Errors' }),
      node('th', { scope: 'col', class: 'num', text: 'Sec/card' }),
      node('th', { scope: 'col', text: 'Created' }),
    )),
    tbody
  )));
}

function renderSets(data, query) {
  const el = $('setsResult');
  clear(el);
  const label = query ? `${data.count} set${data.count === 1 ? '' : 's'} matching “${query}”` : `${data.count} sets in the embedded catalog`;
  $('setsCount').textContent = label;
  if (!data.sets.length) {
    el.append(node('p', { class: 'empty', text: 'No sets match that search.' }));
    return;
  }
  const tbody = node('tbody');
  for (const set of data.sets) {
    tbody.append(node('tr', {},
      node('td', {}, node('code', { text: set.code })),
      node('td', { text: set.name }),
      node('td', { text: set.release_date }),
      node('td', { class: 'num', text: set.card_count != null ? String(set.card_count) : '—' })
    ));
  }
  el.append(node('div', { class: 'table-wrap short' }, node('table', {},
    node('caption', { text: 'Embedded set catalog (codes validate OCR extensions)' }),
    node('thead', {}, node('tr', {},
      node('th', { scope: 'col', text: 'Code' }),
      node('th', { scope: 'col', text: 'Name' }),
      node('th', { scope: 'col', text: 'Released' }),
      node('th', { scope: 'col', class: 'num', text: 'Cards' }),
    )),
    tbody
  )));
}

function renderWorkflow(workflow) {
  const el = $('workflowInfo');
  clear(el);
  if (!workflow) return;
  el.append(
    summaryRow(`Nominal workflow: ${workflow.seconds_per_card}s per card`, null,
      node('span', { class: 'hint', text: `Camera settle ${workflow.camera_settle_seconds}s` })),
    stagesList(workflow),
    rawDetails('Raw workflow JSON', workflow)
  );
}

function renderProvenance(prov) {
  const el = $('provenance');
  clear(el);
  el.append(
    summaryRow(`${prov.count} provenance entr${prov.count === 1 ? 'y' : 'ies'}`, null,
      node('span', { class: 'hint', text: `${prov.fixture_hashes?.length || 0} embedded fixture hashes · ${prov.manifest || 0} regression fixtures` })),
    kvGrid([
      ['Attribution', prov.attribution || '—'],
      ['Embedded hashes', String(prov.fixture_hashes?.length || 0)],
      ['Regression fixtures', String(prov.manifest || 0)],
    ]),
    rawDetails('Raw provenance JSON', prov)
  );
}

async function refreshHealth() {
  try {
    const health = await api('/healthz');
    $('healthStatus').textContent = `Scanner ${health.status} · v${health.version} · ${health.scans} scan${health.scans === 1 ? '' : 's'} · ${health.batches} batch${health.batches === 1 ? '' : 'es'} · ${health.filters} filter${health.filters === 1 ? '' : 's'}`;
    renderWorkflow(health.workflow);
  } catch (err) {
    $('healthStatus').textContent = `Health error: ${err.message}`;
  }
}

async function refreshFilters() {
  try {
    filterData = await api('/api/filters');
    renderFilters(filterData, filterNotice);
  } catch (err) {
    message($('filterResult'), 'error', `Filter error: ${err.message}`);
  }
}

async function refreshScans() {
  try {
    renderScans(await api('/api/scans?limit=50'));
  } catch (err) {
    $('scanResult').textContent = `History error: ${err.message}`;
  }
}

async function refreshBatches() {
  try {
    renderBatches(await api('/api/batches'));
  } catch (err) {
    message($('batchesList'), 'error', `Batch history error: ${err.message}`);
  }
}

async function refreshAngle() {
  try {
    const { config } = await api('/api/config');
    $('angleInput').value = config.angle.value;
    $('angleMeta').textContent = `Current angle: ${config.angle.value}° (${config.angle.source})`;
  } catch (err) {
    $('angleMeta').textContent = `Angle error: ${err.message}`;
  }
}

async function refreshProvenance() {
  try {
    renderProvenance(await api('/api/provenance'));
  } catch (err) {
    message($('provenance'), 'error', `Provenance error: ${err.message}`);
  }
}

async function refreshSets(query = '') {
  const q = query.trim();
  try {
    const data = await api(`/api/sets${q ? `?q=${encodeURIComponent(q)}` : ''}`);
    renderSets(data, q);
  } catch (err) {
    message($('setsResult'), 'error', `Sets error: ${err.message}`);
  }
}

async function refreshAll() {
  await Promise.all([
    refreshHealth(),
    refreshFilters(),
    refreshScans(),
    refreshBatches(),
    refreshProvenance(),
    refreshAngle(),
  ]);
}

$('scanForm').addEventListener('submit', async (event) => {
  event.preventDefault();
  const file = $('scanFile').files[0];
  const path = $('scanPath').value.trim();
  const text = $('ocrText').value.trim();
  if (!file && !path && !text) {
    message($('scanResult'), 'error', 'Add a BMP file, a server path, or an OCR line before scanning.');
    return;
  }
  try {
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
      payload = { ocr_text: text };
    }
    const result = await api('/api/scan', { method: 'POST', body: JSON.stringify(payload) });
    renderScanResult(result);
    await Promise.all([refreshScans(), refreshHealth(), refreshProvenance()]);
  } catch (err) {
    message($('scanResult'), 'error', `Scan error: ${err.message}`);
  }
});

$('parseButton').addEventListener('click', async () => {
  const text = $('ocrText').value.trim();
  if (!text) {
    message($('scanResult'), 'error', 'Enter an OCR line such as M20 EN 032/269 C to parse.');
    return;
  }
  try {
    renderParseResult(await api('/api/parse', { method: 'POST', body: JSON.stringify({ text }) }));
  } catch (err) {
    message($('scanResult'), 'error', `Parse error: ${err.message}`);
  }
});

$('refreshButton').addEventListener('click', async () => {
  await refreshAll();
  await refreshSets($('setsQuery').value);
});

$('filterForm').addEventListener('submit', async (event) => {
  event.preventDefault();
  const index = Number($('filterIndex').value);
  if (!Number.isInteger(index)) {
    filterNotice = { kind: 'error', text: 'Filter bin must be a whole number between 3 and 15.' };
    renderFilters(filterData, filterNotice);
    return;
  }
  try {
    const result = await api('/api/filters/set', {
      method: 'POST',
      body: JSON.stringify({
        index,
        type: $('filterType').value || null,
        ext: $('filterExt').value.trim() || null,
      }),
    });
    filterNotice = { kind: 'ok', text: `Saved bin ${result.index}: ${result.rule.type || 'any type'} / ${result.rule.ext || 'any set'}` };
    await Promise.all([refreshFilters(), refreshHealth()]);
  } catch (err) {
    filterNotice = { kind: 'error', text: `Filter error: ${err.message}` };
    renderFilters(filterData, filterNotice);
  }
});

$('filterClearButton').addEventListener('click', async () => {
  const index = Number($('filterIndex').value);
  try {
    const result = await api('/api/filters/clear', {
      method: 'POST',
      body: JSON.stringify({ index }),
    });
    filterNotice = { kind: 'ok', text: `Cleared filter bin ${result.index}.` };
    await Promise.all([refreshFilters(), refreshHealth()]);
  } catch (err) {
    filterNotice = { kind: 'error', text: `Filter error: ${err.message}` };
    renderFilters(filterData, filterNotice);
  }
});

$('batchForm').addEventListener('submit', async (event) => {
  event.preventDefault();
  const dir = $('batchDir').value.trim();
  if (!dir) {
    message($('batchResult'), 'error', 'Enter a directory of BMP scans to queue.');
    return;
  }
  try {
    const result = await api('/api/queue/batch', {
      method: 'POST',
      body: JSON.stringify({ dir }),
    });
    const el = $('batchResult');
    clear(el);
    el.append(
      summaryRow(`Batch ${result.batch_id}`, result.errors ? 'error' : 'done', node('span', { class: 'hint', text: `${result.seconds_per_card}s/card · ~${result.estimated_seconds}s total` })),
      kvGrid([
        ['Total files', String(result.total)],
        ['Processed', String(result.processed)],
        ['Routed', String(result.ok)],
        ['Unreadable', String(result.unreadable)],
        ['Errors', String(result.errors)],
        ['Directory', result.dir],
      ]),
      stagesList(result.workflow),
      rawDetails('Raw JSON response', result)
    );
    await Promise.all([refreshScans(), refreshBatches(), refreshHealth(), refreshProvenance()]);
  } catch (err) {
    message($('batchResult'), 'error', `Batch error: ${err.message}`);
  }
});

$('angleForm').addEventListener('submit', async (event) => {
  event.preventDefault();
  const raw = $('angleInput').value.trim();
  const value = Number(raw);
  if (raw === '' || !Number.isFinite(value)) {
    message($('angleResult'), 'error', 'Enter a numeric angle in degrees.');
    return;
  }
  try {
    const result = await api('/api/config/set', {
      method: 'POST',
      body: JSON.stringify({ key: 'angle', value }),
    });
    message($('angleResult'), 'ok', `Angle saved: ${result.value}°.`);
    await Promise.all([refreshAngle(), refreshFilters()]);
  } catch (err) {
    message($('angleResult'), 'error', `Angle error: ${err.message}`);
  }
});

$('regressionButton').addEventListener('click', async () => {
  const button = $('regressionButton');
  button.disabled = true;
  const previous = button.textContent;
  button.textContent = 'Running…';
  try {
    const report = await api('/api/regression');
    const el = $('regressionResult');
    clear(el);
    el.append(
      summaryRow(`Regression: ${report.passed}/${report.total} passed`, report.failed ? 'fail' : 'pass'),
      rawDetails('Raw regression JSON', report)
    );
    const tbody = node('tbody');
    for (const c of report.cases || []) {
      tbody.append(node('tr', {},
        node('td', {}, node('code', { text: c.id })),
        node('td', { text: c.ocr_text }),
        node('td', { text: c.filter_bin }),
        node('td', {}, badge(c.passed ? 'pass' : 'fail'))
      ));
    }
    el.append(node('div', { class: 'table-wrap' }, node('table', {},
      node('caption', { text: 'Regression fixtures' }),
      node('thead', {}, node('tr', {},
        node('th', { scope: 'col', text: 'Fixture' }),
        node('th', { scope: 'col', text: 'OCR text' }),
        node('th', { scope: 'col', text: 'Bin' }),
        node('th', { scope: 'col', text: 'Result' }),
      )),
      tbody
    )));
  } catch (err) {
    message($('regressionResult'), 'error', `Regression error: ${err.message}`);
  } finally {
    button.disabled = false;
    button.textContent = previous;
  }
});

$('setsForm').addEventListener('submit', async (event) => {
  event.preventDefault();
  await refreshSets($('setsQuery').value);
});

$('exportButton').addEventListener('click', async () => {
  try {
    const state = await api('/api/export');
    const json = JSON.stringify(state, null, 2);
    const url = URL.createObjectURL(new Blob([json], { type: 'application/json' }));
    const link = node('a', { href: url, download: 'p43-state.json' });
    document.body.append(link);
    link.click();
    link.remove();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
    message($('transferResult'), 'ok', `Exported p43-state-v1: ${state.scans?.length || 0} scans, ${state.batches?.length || 0} batches, ${Object.keys(state.filters || {}).length} filters.`);
  } catch (err) {
    message($('transferResult'), 'error', `Export error: ${err.message}`);
  }
});

$('importButton').addEventListener('click', async () => {
  const file = $('importFile').files[0];
  if (!file) {
    message($('transferResult'), 'error', 'Choose a p43-state-v1 JSON file to import.');
    return;
  }
  try {
    const raw = await new Promise((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(reader.result);
      reader.onerror = () => reject(new Error('file read failed'));
      reader.readAsText(file);
    });
    JSON.parse(raw);
    const result = await api('/api/import', { method: 'POST', body: raw });
    message($('transferResult'), 'ok', `Imported ${result.scans} scans, ${result.batches} batches and ${result.filters} filters.`);
    await refreshAll();
    await refreshSets($('setsQuery').value);
  } catch (err) {
    message($('transferResult'), 'error', `Import error: ${err.message}`);
  }
});

async function boot() {
  await refreshAll();
  await refreshSets('');
}
boot();
