// P32 mtg-mazz3rr embedded UI — relative API calls only, no external assets.
const deckForm = document.getElementById('deck-form');
const output = document.getElementById('output');
const cardForm = document.getElementById('card-form');
const cardOutput = document.getElementById('card-output');

async function api(path, options) {
  const resp = await fetch(path, options);
  const text = await resp.text();
  try { return { status: resp.status, body: JSON.parse(text) }; }
  catch { return { status: resp.status, body: text }; }
}

function show(el, value) {
  el.textContent = typeof value === 'string' ? value : JSON.stringify(value, null, 2);
}

if (deckForm) {
  deckForm.addEventListener('submit', async (ev) => {
    ev.preventDefault();
    const decklist = document.getElementById('decklist').value;
    const name = document.getElementById('deck-name').value;
    const format = document.getElementById('deck-format').value;
    const res = await api('/api/normalize', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ decklist, name: name || null, format: format || null }),
    });
    show(output, res.body);
  });
}

const importBtn = document.getElementById('import-deck');
if (importBtn) {
  importBtn.addEventListener('click', async () => {
    const decklist = document.getElementById('decklist').value;
    const source = document.getElementById('source').value;
    const name = document.getElementById('deck-name').value;
    const format = document.getElementById('deck-format').value;
    const res = await api('/api/import-deck?source=' + encodeURIComponent(source), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ decklist, name: name || null, format: format || null }),
    });
    show(output, res.body);
  });
}

const sampleBtn = document.getElementById('load-sample');
if (sampleBtn) {
  sampleBtn.addEventListener('click', async () => {
    const res = await api('/api/decks?limit=1');
    show(output, res.body);
  });
}

if (cardForm) {
  cardForm.addEventListener('submit', async (ev) => {
    ev.preventDefault();
    const raw = document.getElementById('cards-json').value;
    const res = await api('/api/import-cards?source=user-supplied', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: raw,
    });
    show(cardOutput, res.body);
  });
}
