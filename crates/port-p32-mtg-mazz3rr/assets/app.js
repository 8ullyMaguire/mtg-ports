// P32 mtg-mazz3rr embedded UI — relative API calls only, no external assets.
(() => {
  const deckForm = document.getElementById('deck-form');
  const output = document.getElementById('output');
  const outputStatus = document.getElementById('output-status');
  const cardForm = document.getElementById('card-form');
  const cardOutput = document.getElementById('card-output');
  const cardOutputStatus = document.getElementById('card-output-status');

  async function api(path, options) {
    try {
      const resp = await fetch(path, options);
      const text = await resp.text();
      let body = text;
      try { body = JSON.parse(text); } catch (_) { /* keep raw text */ }
      return { status: resp.status, ok: resp.ok, body };
    } catch (err) {
      return { status: 0, ok: false, body: { error: 'network_error', detail: String(err) } };
    }
  }

  function renderResult(el, statusEl, res, okMessage) {
    const ok = res.ok;
    if (el) {
      el.textContent = typeof res.body === 'string' ? res.body : JSON.stringify(res.body, null, 2);
      el.dataset.state = ok ? 'ok' : 'err';
    }
    if (statusEl) {
      statusEl.textContent = ok
        ? `${okMessage} (HTTP ${res.status})`
        : `Request failed (HTTP ${res.status || 'network'})`;
      statusEl.dataset.state = ok ? 'ok' : 'err';
    }
  }

  function fieldValue(id) {
    const el = document.getElementById(id);
    return el ? el.value : '';
  }

  function setBusy(buttons, busy) {
    buttons.forEach((btn) => { if (btn) btn.disabled = busy; });
  }

  function deckPayload() {
    return {
      decklist: fieldValue('decklist'),
      name: fieldValue('deck-name') || null,
      author: fieldValue('deck-author') || null,
      format: fieldValue('deck-format') || null,
    };
  }

  if (deckForm) {
    const submitBtn = deckForm.querySelector('button[type="submit"]');
    const importBtn = document.getElementById('import-deck');
    const sampleBtn = document.getElementById('load-sample');
    let lastAction = 'normalize';

    const remember = (action) => {
      lastAction = action;
      if (outputStatus && outputStatus.dataset.state !== 'ok' && outputStatus.dataset.state !== 'err') {
        outputStatus.textContent = 'Request sent…';
      }
    };

    deckForm.addEventListener('submit', async (ev) => {
      ev.preventDefault();
      remember('normalize');
      setBusy([submitBtn, importBtn, sampleBtn], true);
      if (outputStatus) outputStatus.textContent = 'Normalising preview…';
      const res = await api('/api/normalize', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(deckPayload()),
      });
      renderResult(output, outputStatus, res, 'Preview ready');
      setBusy([submitBtn, importBtn, sampleBtn], false);
    });

    if (importBtn) {
      importBtn.addEventListener('click', async () => {
        const payload = deckPayload();
        if (!payload.decklist.trim()) {
          if (outputStatus) { outputStatus.textContent = 'Paste a decklist first.'; outputStatus.dataset.state = 'err'; }
          if (output) output.textContent = '';
          return;
        }
        remember('import');
        setBusy([submitBtn, importBtn, sampleBtn], true);
        if (outputStatus) outputStatus.textContent = 'Importing deck…';
        const source = fieldValue('source') || 'user-supplied';
        const res = await api('/api/import-deck?source=' + encodeURIComponent(source), {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify(payload),
        });
        renderResult(output, outputStatus, res, 'Deck import response');
        setBusy([submitBtn, importBtn, sampleBtn], false);
      });
    }

    if (sampleBtn) {
      sampleBtn.addEventListener('click', async () => {
        setBusy([submitBtn, importBtn, sampleBtn], true);
        if (outputStatus) outputStatus.textContent = 'Loading the embedded fixture deck…';
        const res = await api('/api/decks/p32-cleanroom-mono-red/export?format=arena-extended&raw=1');
        const textarea = document.getElementById('decklist');
        if (res.ok && textarea) {
          textarea.value = res.body;
          textarea.focus();
          if (output) { output.textContent = ''; output.dataset.state = ''; }
          if (outputStatus) {
            outputStatus.textContent = 'Fixture deck loaded into the textarea — choose Normalise (preview) or Import deck.';
            outputStatus.dataset.state = 'ok';
          }
        } else {
          renderResult(output, outputStatus, res, 'Fixture load');
        }
        setBusy([submitBtn, importBtn, sampleBtn], false);
      });
    }

    // Keep the last action available for debugging/automation without adding UI noise.
    deckForm.dataset.lastAction = () => lastAction;
  }

  if (cardForm) {
    const submitBtn = cardForm.querySelector('button[type="submit"]');
    cardForm.addEventListener('submit', async (ev) => {
      ev.preventDefault();
      const raw = fieldValue('cards-json').trim();
      if (!raw) {
        if (cardOutputStatus) { cardOutputStatus.textContent = 'Paste card bulk JSON first.'; cardOutputStatus.dataset.state = 'err'; }
        return;
      }
      setBusy([submitBtn], true);
      if (cardOutputStatus) cardOutputStatus.textContent = 'Importing card snapshot…';
      const version = fieldValue('cards-version');
      let path = '/api/import-cards?source=user-supplied';
      if (version) path += '&version=' + encodeURIComponent(version);
      const res = await api(path, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: raw,
      });
      renderResult(cardOutput, cardOutputStatus, res, 'Card snapshot import response');
      setBusy([submitBtn], false);
    });
  }
})();
