const $ = (id) => document.getElementById(id);
const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;'}[c]));

async function api(method, url, body) {
  const res = await fetch(url, {
    method,
    headers: body === undefined ? {} : {'Content-Type': 'application/json'},
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await res.text();
  let data;
  try { data = JSON.parse(text); } catch { data = {raw: text}; }
  if (!res.ok) throw Object.assign(new Error(data.message || data.error || res.statusText), {status: res.status, data});
  return data;
}

function fillFormats(formats, select) {
  select.innerHTML = formats.map((f) =>
    `<option value="${esc(f.id)}">${esc(f.name)}</option>`).join('');
}

async function loadFormats() {
  const data = await api('GET', '/api/formats');
  fillFormats(data.formats, $('formatSelect'));
  fillFormats(data.formats, $('cardFormat'));
  $('formatsBody').innerHTML = data.formats.map((f) => `
    <tr>
      <td>${esc(f.id)}</td>
      <td>${esc(f.name)}</td>
      <td>${f.sets_count}</td>
      <td>${f.banned_count}</td>
      <td><code>${esc(String(f.sha256).slice(0, 12))}…</code></td>
    </tr>`).join('');
  if (data.formats.length) await showFormat($('formatSelect').value);
}

async function showFormat(id) {
  if (!id) return;
  const f = await api('GET', `/api/formats/${encodeURIComponent(id)}`);
  $('formatInfo').innerHTML = `
    <p><strong>${esc(f.name)}</strong> — ${esc(f.description || '')}</p>
    <p>Sets: ${f.sets_count} · Banned: ${f.banned_count} · Restricted: ${f.restricted_count} ·
       Min maindeck: ${esc(f.rules.min_maindeck)} · Max copies: ${esc(f.rules.max_copies)} ·
       Max sideboard: ${esc(f.rules.max_sideboard)}</p>
    <p>Sets: <code>${esc((f.sets || []).join(', '))}</code></p>
    <p>Banned: <code>${esc((f.banned || []).join(', ') || '—')}</code></p>
    <p>Source: ${esc(f.source || '')} · SHA-256 <code>${esc(f.sha256)}</code></p>`;
}

function renderValidation(v) {
  const errors = (v.errors || []).map((e) => `<li class="bad"><code>${esc(e.code)}</code>: ${esc(e.message)}</li>`).join('');
  const rows = (v.cards || []).map((c) => `
    <tr>
      <td>${esc(c.name)}</td>
      <td>${c.quantity}</td>
      <td class="${c.legal ? 'ok' : 'bad'}">${c.legal ? 'legal' : 'illegal'}</td>
      <td>${esc((c.reasons || []).join(', ') || '—')}</td>
      <td>${esc((c.messages || []).join('; ') || '—')}</td>
      <td>${esc((c.legal_printings || []).join(', ') || '—')}</td>
    </tr>`).join('');
  $('validationOut').innerHTML = `
    <p class="${v.valid ? 'ok' : 'bad'}"><strong>${v.valid ? 'Deck is valid' : 'Deck is invalid'}</strong>
       (${esc(v.format_id)}; main ${v.parsed.maindeck_count}, side ${v.parsed.sideboard_count})</p>
    ${errors ? `<ul>${errors}</ul>` : ''}
    <table>
      <thead><tr><th>Card</th><th>Qty</th><th>Verdict</th><th>Reasons</th><th>Details</th><th>Legal printings</th></tr></thead>
      <tbody>${rows}</tbody>
    </table>
    <details><summary>Raw JSON</summary><pre>${esc(JSON.stringify(v, null, 2))}</pre></details>`;
}

$('formatSelect').addEventListener('change', (e) => showFormat(e.target.value).catch(showError('formatInfo')));
$('validateForm').addEventListener('submit', async (e) => {
  e.preventDefault();
  const out = $('resultOutput');
  const format = $('formatSelect').value;
  const decklist = $('deckInput').value;
  out.value = 'Checking...';
  out.setAttribute('aria-busy', 'true');
  try {
    const r = await api('POST', '/api/validate/cardlist', {format, decklist});
    out.value = r.text || '';
    try {
      const v = await api('POST', '/api/validate', {format, decklist});
      renderValidation(v);
    } catch (err) {
      $('validationOut').innerHTML = `<p class="bad">${esc(err.message)}</p>`;
    }
  } catch (err) {
    out.value = err.message;
  } finally {
    out.removeAttribute('aria-busy');
  }
});
$('cardForm').addEventListener('submit', async (e) => {
  e.preventDefault();
  try {
    const params = new URLSearchParams({card: $('cardName').value, quantity: $('cardQty').value});
    if ($('cardSet').value.trim()) params.set('set', $('cardSet').value.trim());
    const r = await api('GET', `/api/formats/${encodeURIComponent($('cardFormat').value)}/legality?${params}`);
    const c = r.card;
    $('cardOut').innerHTML = `<p class="${c.legal ? 'ok' : 'bad'}"><strong>${esc(c.name)}</strong>:
      ${c.legal ? 'legal' : 'illegal'} — reasons: ${esc((c.reasons || []).join(', ') || 'none')}</p>
      <pre>${esc(JSON.stringify(r, null, 2))}</pre>`;
  } catch (err) {
    $('cardOut').innerHTML = `<p class="bad">${esc(err.message)}</p>`;
  }
});
$('importForm').addEventListener('submit', async (e) => {
  e.preventDefault();
  try {
    const def = JSON.parse($('formatJson').value);
    const r = await api('POST', '/api/import/format', {definition: def});
    $('importOut').innerHTML = `<p class="ok">Imported ${esc((r.format_ids || []).join(', '))} · SHA-256 <code>${esc(r.sha256)}</code></p>`;
    await loadFormats();
  } catch (err) {
    $('importOut').innerHTML = `<p class="bad">${esc(err.message)}</p>`;
  }
});
function showError(target) {
  return (err) => { $(target).innerHTML = `<p class="bad">${esc(err.message)}</p>`; };
}

loadFormats().catch(showError('formatInfo'));
