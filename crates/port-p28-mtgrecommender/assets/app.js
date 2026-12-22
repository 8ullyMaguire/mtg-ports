"use strict";

async function api(path, options) {
  const resp = await fetch(path, options || {});
  const text = await resp.text();
  let body;
  try {
    body = text ? JSON.parse(text) : null;
  } catch (_err) {
    body = { raw: text };
  }
  if (!resp.ok) {
    const detail = body && body.detail ? body.detail : ("HTTP " + resp.status);
    throw new Error(detail);
  }
  return body;
}

function show(el, value) {
  el.textContent = typeof value === "string" ? value : JSON.stringify(value, null, 2);
}

function showError(el, error) {
  if (!error) {
    el.hidden = true;
    el.textContent = "";
    return;
  }
  el.hidden = false;
  el.textContent = String(error.message || error);
}

async function runAction(errorEl, outputEl, fn) {
  showError(errorEl, null);
  try {
    const result = await fn();
    show(outputEl, result);
    return result;
  } catch (err) {
    showError(errorEl, err);
    return null;
  }
}

function limitValue(id) {
  const raw = document.getElementById(id).value;
  const n = parseInt(raw, 10);
  return Number.isFinite(n) && n > 0 ? n : 5;
}

async function loadStatus() {
  const summary = document.getElementById("status-summary");
  try {
    const s = await api("/api/status");
    summary.textContent = "";
    const pills = [
      "decks: " + s.decks,
      "cards: " + s.cards,
      "corpora: " + s.corpora,
      "models: " + s.models,
      "evaluations: " + s.evaluations,
      "runtime: " + s.runtime,
      "python: " + String(s.python_runtime),
      "network: " + s.network
    ];
    for (const label of pills) {
      const span = document.createElement("span");
      span.className = "pill";
      span.textContent = label;
      summary.appendChild(span);
    }
    show(document.getElementById("global-output"), s);
  } catch (err) {
    summary.textContent = "Status failed: " + err.message;
  }
}

function wire() {
  document.getElementById("status-button").addEventListener("click", loadStatus);

  document.getElementById("corpus-button").addEventListener("click", () => {
    runAction(document.getElementById("data-error"), document.getElementById("data-output"),
      () => api("/api/corpus"));
  });
  document.getElementById("features-button").addEventListener("click", () => {
    runAction(document.getElementById("data-error"), document.getElementById("data-output"),
      () => api("/api/features"));
  });
  document.getElementById("provenance-button").addEventListener("click", () => {
    runAction(document.getElementById("data-error"), document.getElementById("data-output"),
      () => api("/api/provenance"));
  });

  document.getElementById("rec-cards-form").addEventListener("submit", (ev) => {
    ev.preventDefault();
    const err = document.getElementById("rec-cards-error");
    const out = document.getElementById("rec-cards-output");
    const commander = document.getElementById("rec-cards-commander").value.trim();
    const deck = document.getElementById("rec-cards-input").value;
    const limit = limitValue("rec-cards-limit");
    const body = commander ? { commander, limit } : { deck, limit };
    runAction(err, out, () => api("/api/recommend-cards", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body)
    }));
  });

  document.getElementById("rec-decks-form").addEventListener("submit", (ev) => {
    ev.preventDefault();
    const err = document.getElementById("rec-decks-error");
    const out = document.getElementById("rec-decks-output");
    const deck = document.getElementById("rec-decks-input").value;
    const limit = limitValue("rec-decks-limit");
    runAction(err, out, () => api("/api/recommend-decks", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ deck, limit })
    }));
  });

  document.getElementById("similar-form").addEventListener("submit", (ev) => {
    ev.preventDefault();
    const err = document.getElementById("similar-error");
    const out = document.getElementById("similar-output");
    const card = document.getElementById("similar-card").value.trim();
    const limit = limitValue("similar-limit");
    runAction(err, out, () => api("/api/similar?card=" + encodeURIComponent(card) + "&limit=" + limit));
  });

  document.getElementById("versatile-button").addEventListener("click", () => {
    const err = document.getElementById("similar-error");
    const out = document.getElementById("versatile-output");
    runAction(err, out, () => api("/api/versatile?limit=10"));
  });

  document.getElementById("clusters-form").addEventListener("submit", (ev) => {
    ev.preventDefault();
    const err = document.getElementById("clusters-error");
    const out = document.getElementById("clusters-output");
    const clusters = parseInt(document.getElementById("clusters-count").value, 10);
    const seed = parseInt(document.getElementById("clusters-seed").value, 10);
    const iterations = parseInt(document.getElementById("clusters-iterations").value, 10);
    runAction(err, out, () => api("/api/clusters", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ clusters, seed, iterations })
    }));
  });

  document.getElementById("train-submit").addEventListener("click", () => {
    const err = document.getElementById("clusters-error");
    const out = document.getElementById("clusters-output");
    const clusters = parseInt(document.getElementById("clusters-count").value, 10);
    const seed = parseInt(document.getElementById("clusters-seed").value, 10);
    const iterations = parseInt(document.getElementById("clusters-iterations").value, 10);
    runAction(err, out, () => api("/api/train", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ clusters, seed, iterations, name: "ui-trained" })
    }));
  });

  document.getElementById("eval-submit").addEventListener("click", () => {
    const err = document.getElementById("eval-error");
    const out = document.getElementById("eval-output");
    runAction(err, out, () => api("/api/eval", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ clusters: 4, seed: 42, iterations: 100, k: 5 })
    }));
  });

  document.getElementById("models-button").addEventListener("click", () => {
    const err = document.getElementById("eval-error");
    const out = document.getElementById("models-output");
    runAction(err, out, () => api("/api/models"));
  });

  document.getElementById("import-state-button").addEventListener("click", () => {
    runAction(document.getElementById("data-error"), document.getElementById("data-output"),
      () => api("/api/export"));
  });

  document.getElementById("corpus-import-submit").addEventListener("click", () => {
    const err = document.getElementById("data-error");
    const out = document.getElementById("data-output");
    const fileInput = document.getElementById("corpus-file");
    const file = fileInput.files && fileInput.files[0];
    if (!file) {
      showError(err, new Error("choose a local corpus JSON file first"));
      return;
    }
    runAction(err, out, async () => {
      const text = await file.text();
      return api("/api/import-corpus", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: text
      });
    });
  });

  const quick = document.getElementById("rec-cards-input");
  if (quick) {
    quick.value = "4 Lightning Bolt\n4 Lava Spike\n4 Rift Bolt\n2 Mountain";
  }
  const deckInput = document.getElementById("rec-decks-input");
  if (deckInput) {
    deckInput.value = "4 Lightning Bolt\n4 Lava Spike\n4 Rift Bolt\n2 Mountain";
  }
  loadStatus();
}

document.addEventListener("DOMContentLoaded", wire);
