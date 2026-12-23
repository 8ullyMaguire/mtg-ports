let allCards = [];
let currentFile = null;
let currentData = null;
let currentMode = 'identify';
let previewUrl = null;

function escapeHtml(value) {
  return String(value).replace(/[&<>"']/g, (ch) => ({
    '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;'
  }[ch]));
}

function setStatus(text, tone) {
  const el = document.getElementById('resultStatus');
  el.textContent = text;
  el.className = 'result-status' + (tone ? ' is-' + tone : '');
}

async function loadIndex() {
  const rows = document.getElementById('indexRows');
  try {
    const res = await fetch('/api/index');
    const data = await res.json();
    allCards = data.cards || [];
    renderIndex();
  } catch (err) {
    rows.innerHTML = `<tr><td colspan="7">Failed to load index: ${escapeHtml(String(err))}</td></tr>`;
  }
}

function renderIndex() {
  const rows = document.getElementById('indexRows');
  const count = document.getElementById('indexCount');
  const q = (document.getElementById('indexFilter').value || '').trim().toLowerCase();
  if (!allCards.length) {
    rows.innerHTML = '<tr><td colspan="7">Index is empty.</td></tr>';
    if (count) count.textContent = '0 indexed cards';
    return;
  }
  const filtered = allCards.filter((c) => {
    const hay = `${c.name} ${c.set_code} ${c.collector_number}`.toLowerCase();
    return !q || hay.includes(q);
  });
  if (!filtered.length) {
    rows.innerHTML = '<tr><td colspan="7">No indexed cards match that filter.</td></tr>';
  } else {
    rows.innerHTML = filtered.map((c) => {
      const shaShort = `${c.image_sha256.slice(0, 12)}…`;
      return `<tr>` +
        `<td class="thumb-cell"><img src="/api/cards/${c.id}/image" alt="${escapeHtml(c.name)} card thumbnail" loading="lazy"></td>` +
        `<td>${c.id}</td>` +
        `<td><a href="/api/cards/${c.id}">${escapeHtml(c.name)}</a></td>` +
        `<td>${escapeHtml(c.set_code)}</td>` +
        `<td>${escapeHtml(c.collector_number)}</td>` +
        `<td>${c.width}x${c.height}</td>` +
        `<td class="sha-cell"><a href="/api/cards/${c.id}/image" title="${escapeHtml(c.image_sha256)}">${escapeHtml(shaShort)}</a></td>` +
        `</tr>`;
    }).join('');
  }
  if (count) count.textContent = `Showing ${filtered.length} of ${allCards.length} indexed cards`;
}

async function loadLimitations() {
  const list = document.getElementById('limitationsList');
  try {
    const res = await fetch('/api/limitations');
    const data = await res.json();
    list.innerHTML = data.limitations.map((l) => (
      `<li><strong>${escapeHtml(l.id)}</strong>` +
      `<span>${escapeHtml(l.behavior)}</span>` +
      `<span class="port-note">Local port: ${escapeHtml(l.port_behavior)}</span></li>`
    )).join('');
  } catch (err) {
    list.innerHTML = `<li>Failed to load limitations: ${escapeHtml(String(err))}</li>`;
  }
}

async function loadSamples() {
  const box = document.getElementById('samples');
  try {
    const res = await fetch('/api/fixtures');
    const data = await res.json();
    const scenes = data.scenes || [];
    if (!scenes.length) {
      box.innerHTML = '<span class="muted">No embedded sample scenes.</span>';
      return;
    }
    box.innerHTML = scenes.map((s) => (
      `<button type="button" class="sample-btn" data-url="${escapeHtml(s.url)}" data-name="${escapeHtml(s.name)}">${escapeHtml(s.name.replace(/\.png$/, ''))}</button>`
    )).join('');
    box.querySelectorAll('.sample-btn').forEach((btn) => {
      btn.addEventListener('click', async () => {
        btn.disabled = true;
        try {
          const response = await fetch(btn.dataset.url);
          if (!response.ok) throw new Error(`fixture ${response.status}`);
          const blob = await response.blob();
          const file = new File([blob], btn.dataset.name, { type: 'image/png' });
          await selectFile(file);
          await runDetection();
        } catch (err) {
          setStatus(`Could not load sample: ${String(err)}`, 'error');
        } finally {
          btn.disabled = false;
        }
      });
    });
  } catch (err) {
    box.innerHTML = `<span class="muted">Samples unavailable: ${escapeHtml(String(err))}</span>`;
  }
}

async function selectFile(file) {
  if (!file) return;
  const isPng = file.type === 'image/png' || /\.png$/i.test(file.name);
  if (!isPng) {
    setStatus('Choose a PNG image (other formats are rejected by the local API).', 'error');
    return;
  }
  currentFile = file;
  currentData = null;
  if (previewUrl) URL.revokeObjectURL(previewUrl);
  previewUrl = URL.createObjectURL(file);
  const preview = document.getElementById('preview');
  preview.src = previewUrl;
  preview.alt = `Preview of ${file.name}`;
  document.getElementById('stage').hidden = false;
  document.getElementById('overlay').innerHTML = '';
  document.getElementById('fileHint').textContent = `${file.name} · ${(file.size / 1024).toFixed(1)} KB`;
  document.getElementById('summary').hidden = true;
  document.getElementById('summary').innerHTML = '';
  document.getElementById('detections').innerHTML = '';
  document.getElementById('resultActions').hidden = true;
  document.getElementById('rawDetails').hidden = true;
  document.getElementById('result').textContent = 'No image run yet.';
  setStatus(`Ready: ${file.name}. Choose a mode and press Run detector.`, '');
}

function overlayFor(data, mode, width, height) {
  const svg = document.getElementById('overlay');
  svg.innerHTML = '';
  svg.setAttribute('viewBox', `0 0 ${width} ${height}`);
  const ns = 'http://www.w3.org/2000/svg';
  const fontSize = Math.max(12, Math.round(width / 26));
  const band = fontSize + 8;
  (data.detections || []).forEach((det) => {
    const box = det.box || {};
    const x = Number(box.x) || 0;
    const y = Number(box.y) || 0;
    const w = Number(box.width) || 0;
    const h = Number(box.height) || 0;
    let label = 'card';
    if (mode === 'identify') {
      const result = det.result || {};
      label = result.status === 'matched' && result.card ? result.card.name : (result.reason || 'card');
    }
    const rect = document.createElementNS(ns, 'rect');
    rect.setAttribute('class', 'box');
    rect.setAttribute('x', x);
    rect.setAttribute('y', y);
    rect.setAttribute('width', w);
    rect.setAttribute('height', h);
    svg.appendChild(rect);

    const labelW = Math.min(width - x, Math.max(34, label.length * fontSize * 0.62 + 10));
    const labelY = y - band >= 0 ? y - band : y + 2;
    const bg = document.createElementNS(ns, 'rect');
    bg.setAttribute('class', 'label-bg');
    bg.setAttribute('x', x);
    bg.setAttribute('y', labelY);
    bg.setAttribute('width', labelW);
    bg.setAttribute('height', band);
    svg.appendChild(bg);
    const text = document.createElementNS(ns, 'text');
    text.setAttribute('class', 'label-text');
    text.setAttribute('x', x + 5);
    text.setAttribute('y', labelY + 4);
    text.setAttribute('style', `font-size:${fontSize}px`);
    text.textContent = label;
    svg.appendChild(text);
  });
}

function pill(text, cls) {
  return `<span class="pill ${cls || ''}">${escapeHtml(text)}</span>`;
}

function renderResult(data, mode) {
  const width = (data.image && data.image.width) || 1;
  const height = (data.image && data.image.height) || 1;
  overlayFor(data, mode, width, height);

  const summary = document.getElementById('summary');
  const pills = [];
  if (mode === 'identify') {
    pills.push(pill(`status: ${data.status}`, data.status === 'matched' ? 'match' : (data.status === 'refused' ? 'refuse' : '')));
    pills.push(pill(`${data.matches || 0} matched`));
    pills.push(pill(`${data.refusals || 0} refused`));
    pills.push(pill(`${data.index_entries || 0} indexed cards`));
  } else {
    pills.push(pill(`status: ${data.status || 'ok'}`, (data.count || 0) > 0 ? 'match' : 'refuse'));
    pills.push(pill(`${data.count || 0} boxes`));
  }
  pills.push(pill(`${width}×${height} px`));
  summary.innerHTML = pills.join('');
  summary.hidden = false;

  const detections = document.getElementById('detections');
  const list = data.detections || [];
  if (!list.length) {
    const reason = data.reason ? `${data.reason}: ${data.detail || ''}` : 'No card-like rectangles were detected.';
    detections.innerHTML = `<div class="det-card refused"><div class="det-thumb placeholder" aria-hidden="true">?</div><div><p class="det-title">No detections</p><p class="det-meta">${escapeHtml(reason)}</p></div></div>`;
  } else {
    detections.innerHTML = list.map((det, idx) => {
      const box = det.box || {};
      const geom = `box x=${box.x} y=${box.y} w=${box.width} h=${box.height}`;
      if (mode === 'identify') {
        const result = det.result || {};
        if (result.status === 'matched' && result.card) {
          const card = result.card;
          const conf = Math.round((Number(result.confidence) || 0) * 100);
          return `<div class="det-card">` +
            `<img class="det-thumb" src="/api/cards/${card.id}/image" alt="${escapeHtml(card.name)} card thumbnail">` +
            `<div><p class="det-title">${idx + 1}. ${escapeHtml(card.name)}</p>` +
            `<p class="det-meta">${escapeHtml(card.set_code)} #${escapeHtml(card.collector_number)} · ${geom}</p>` +
            `<div class="meter" role="img" aria-label="match confidence ${conf} percent"><span style="width:${conf}%"></span></div>` +
            `<p class="det-distance">confidence ${Number(result.confidence).toFixed(4)} · combined ${result.combined_distance} ` +
            `(dhash ${result.dhash_distance}, ahash ${result.ahash_distance}, colour ${result.color_delta}) · threshold ${result.threshold}</p></div></div>`;
        }
        return `<div class="det-card refused">` +
          `<div class="det-thumb placeholder" aria-hidden="true">!</div>` +
          `<div><p class="det-title">${idx + 1}. Refused: ${escapeHtml(result.reason || 'no_match')}</p>` +
          `<p class="det-meta">${geom}</p>` +
          `<p class="det-distance">${escapeHtml(result.detail || '')}</p></div></div>`;
      }
      return `<div class="det-card">` +
        `<div class="det-thumb placeholder" aria-hidden="true">box</div>` +
        `<div><p class="det-title">${idx + 1}. Detected box</p>` +
        `<p class="det-meta">${geom}</p>` +
        `<p class="det-distance">fill ${det.fill_ratio} · aspect ${det.aspect_ratio} · detection confidence ${det.detection_confidence}</p></div></div>`;
    }).join('');
  }

  if (mode === 'identify') {
    if (data.status === 'matched') {
      setStatus(`Matched ${data.matches} card(s) from the local index.`, 'ok');
    } else if (data.status === 'partial') {
      setStatus(`Matched ${data.matches} and refused ${data.refusals} detection(s).`, 'warn');
    } else {
      const reason = data.detections && data.detections[0] && data.detections[0].result
        ? data.detections[0].result.reason : (data.reason || 'refused');
      setStatus(`Refused: ${reason}.`, 'warn');
    }
  } else {
    setStatus((data.count || 0) > 0 ? `Detected ${data.count} card box(es).` : 'No card-like rectangles detected.', (data.count || 0) > 0 ? 'ok' : 'warn');
  }

  document.getElementById('rawDetails').hidden = false;
  document.getElementById('result').textContent = JSON.stringify(data, null, 2);
  document.getElementById('resultActions').hidden = false;
  currentData = data;
  currentMode = mode;
}

async function runDetection() {
  if (!currentFile) {
    setStatus('Choose a PNG image first.', 'error');
    return;
  }
  const mode = document.getElementById('mode').value;
  const runBtn = document.getElementById('runBtn');
  runBtn.disabled = true;
  runBtn.textContent = 'Running…';
  setStatus(`Running ${mode}…`, '');
  try {
    const bytes = await currentFile.arrayBuffer();
    const res = await fetch(`/api/${mode}`, {
      method: 'POST',
      headers: {'Content-Type': 'image/png'},
      body: bytes,
    });
    const data = await res.json();
    if (!res.ok) {
      throw new Error(`${data.error || res.status}: ${data.message || 'request failed'}`);
    }
    renderResult(data, mode);
  } catch (err) {
    setStatus(`Request failed: ${String(err)}`, 'error');
  } finally {
    runBtn.disabled = false;
    runBtn.textContent = 'Run detector';
  }
}

function downloadAnnotated() {
  if (!currentData || !currentFile) return;
  const img = document.getElementById('preview');
  const width = img.naturalWidth || (currentData.image && currentData.image.width) || 1;
  const height = img.naturalHeight || (currentData.image && currentData.image.height) || 1;
  const canvas = document.createElement('canvas');
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext('2d');
  ctx.drawImage(img, 0, 0, width, height);
  const fontSize = Math.max(14, Math.round(width / 26));
  ctx.font = `700 ${fontSize}px ui-monospace, monospace`;
  (currentData.detections || []).forEach((det) => {
    const box = det.box || {};
    const x = Number(box.x) || 0;
    const y = Number(box.y) || 0;
    const w = Number(box.width) || 0;
    const h = Number(box.height) || 0;
    let label = 'card';
    if (currentMode === 'identify') {
      const result = det.result || {};
      label = result.status === 'matched' && result.card ? result.card.name : (result.reason || 'card');
    }
    ctx.strokeStyle = '#00ff00';
    ctx.lineWidth = Math.max(3, Math.round(width / 140));
    ctx.strokeRect(x, y, w, h);
    const labelW = Math.max(34, label.length * fontSize * 0.62 + 10);
    const labelH = fontSize + 8;
    const labelY = y - labelH >= 0 ? y - labelH : y + 2;
    ctx.fillStyle = '#00c853';
    ctx.fillRect(x, labelY, labelW, labelH);
    ctx.fillStyle = '#ffffff';
    ctx.fillText(label, x + 5, labelY + fontSize + 1);
  });
  canvas.toBlob((blob) => {
    if (!blob) return;
    const a = document.createElement('a');
    a.href = URL.createObjectURL(blob);
    a.download = `annotated-${currentFile.name || 'card.png'}`;
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(a.href), 1000);
  }, 'image/png');
}

function clearResult() {
  currentFile = null;
  currentData = null;
  if (previewUrl) {
    URL.revokeObjectURL(previewUrl);
    previewUrl = null;
  }
  const preview = document.getElementById('preview');
  preview.removeAttribute('src');
  preview.alt = 'Uploaded image preview';
  document.getElementById('stage').hidden = true;
  document.getElementById('overlay').innerHTML = '';
  document.getElementById('summary').hidden = true;
  document.getElementById('summary').innerHTML = '';
  document.getElementById('detections').innerHTML = '';
  document.getElementById('resultActions').hidden = true;
  document.getElementById('rawDetails').hidden = true;
  document.getElementById('rawDetails').open = false;
  document.getElementById('result').textContent = 'No image run yet.';
  document.getElementById('fileHint').textContent = 'A full, unobscured card on a plain background works best.';
  document.getElementById('image').value = '';
  setStatus('No image run yet.', '');
}

document.getElementById('identifyForm').addEventListener('submit', async (event) => {
  event.preventDefault();
  await runDetection();
});

document.getElementById('image').addEventListener('change', async () => {
  const fileInput = document.getElementById('image');
  if (fileInput.files && fileInput.files[0]) await selectFile(fileInput.files[0]);
});

const dropzone = document.getElementById('dropzone');
['dragenter', 'dragover'].forEach((name) => dropzone.addEventListener(name, (event) => {
  event.preventDefault();
  dropzone.classList.add('is-dragover');
}));
['dragleave', 'drop'].forEach((name) => dropzone.addEventListener(name, (event) => {
  event.preventDefault();
  dropzone.classList.remove('is-dragover');
}));
dropzone.addEventListener('drop', async (event) => {
  const file = event.dataTransfer && event.dataTransfer.files && event.dataTransfer.files[0];
  if (!file) return;
  try {
    const dt = new DataTransfer();
    dt.items.add(file);
    document.getElementById('image').files = dt.files;
  } catch (_) { /* state is still tracked in currentFile */ }
  await selectFile(file);
});

document.getElementById('mode').addEventListener('change', () => {
  if (currentFile && currentData) {
    setStatus('Mode changed — press Run detector to re-run.', '');
  }
});
document.getElementById('downloadBtn').addEventListener('click', downloadAnnotated);
document.getElementById('clearBtn').addEventListener('click', clearResult);
document.getElementById('indexFilter').addEventListener('input', renderIndex);

loadIndex();
loadLimitations();
loadSamples();
