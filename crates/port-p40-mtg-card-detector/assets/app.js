async function loadIndex() {
  const rows = document.getElementById('indexRows');
  try {
    const res = await fetch('/api/index');
    const data = await res.json();
    if (!data.cards || data.cards.length === 0) {
      rows.innerHTML = '<tr><td colspan="6">Index is empty.</td></tr>';
      return;
    }
    rows.innerHTML = data.cards.map((c) => (
      `<tr><td>${c.id}</td><td><a href="/api/cards/${c.id}">${escapeHtml(c.name)}</a></td>` +
      `<td>${escapeHtml(c.set_code)}</td><td>${escapeHtml(c.collector_number)}</td>` +
      `<td>${c.width}x${c.height}</td><td><a href="/api/cards/${c.id}/image">${escapeHtml(c.image_sha256)}</a></td></tr>`
    )).join('');
  } catch (err) {
    rows.innerHTML = `<tr><td colspan="6">Failed to load index: ${escapeHtml(String(err))}</td></tr>`;
  }
}

async function loadLimitations() {
  const list = document.getElementById('limitationsList');
  try {
    const res = await fetch('/api/limitations');
    const data = await res.json();
    list.innerHTML = data.limitations.map((l) => (
      `<li><strong>${escapeHtml(l.id)}</strong>: ${escapeHtml(l.behavior)} ${escapeHtml(l.port_behavior)}</li>`
    )).join('');
  } catch (err) {
    list.innerHTML = `<li>Failed to load limitations: ${escapeHtml(String(err))}</li>`;
  }
}

function escapeHtml(value) {
  return String(value).replace(/[&<>"']/g, (ch) => ({
    '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;'
  }[ch]));
}

document.getElementById('identifyForm').addEventListener('submit', async (event) => {
  event.preventDefault();
  const fileInput = document.getElementById('image');
  const mode = document.getElementById('mode').value;
  const out = document.getElementById('result');
  if (!fileInput.files || fileInput.files.length === 0) {
    out.textContent = 'Choose a PNG image first.';
    return;
  }
  const bytes = await fileInput.files[0].arrayBuffer();
  out.textContent = `Running ${mode}…`;
  try {
    const res = await fetch(`/api/${mode}`, {
      method: 'POST',
      headers: {'Content-Type': 'image/png'},
      body: bytes,
    });
    const data = await res.json();
    out.textContent = JSON.stringify(data, null, 2);
  } catch (err) {
    out.textContent = `Request failed: ${String(err)}`;
  }
});

loadIndex();
loadLimitations();
