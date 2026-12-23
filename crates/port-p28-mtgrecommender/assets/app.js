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

function el(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined && text !== null) node.textContent = String(text);
  return node;
}

function fmt(value, digits) {
  const d = digits === undefined ? 3 : digits;
  if (typeof value !== "number" || !isFinite(value)) return "n/a";
  return value.toFixed(d);
}

function pct(value) {
  if (typeof value !== "number" || !isFinite(value)) return "n/a";
  return (value * 100).toFixed(1) + "%";
}

function shortHash(value) {
  return typeof value === "string" && value.length > 12 ? value.slice(0, 12) + "…" : String(value || "");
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

function clearResult(resultEl, rawEl) {
  if (resultEl) resultEl.replaceChildren();
  if (rawEl) rawEl.textContent = "";
  const details = rawEl && rawEl.closest("details");
  if (details) details.open = false;
}

function setRaw(rawEl, data) {
  if (!rawEl) return;
  rawEl.textContent = JSON.stringify(data, null, 2);
  const details = rawEl.closest("details");
  if (details) details.open = false;
}

async function withBusy(button, task) {
  const label = button ? button.textContent : "";
  if (button) {
    button.disabled = true;
    button.textContent = "Working…";
    button.setAttribute("aria-busy", "true");
  }
  try {
    return await task();
  } finally {
    if (button) {
      button.disabled = false;
      button.textContent = label;
      button.removeAttribute("aria-busy");
    }
  }
}

async function runAction(button, errorEl, resultEl, rawEl, renderFn, fn) {
  showError(errorEl, null);
  try {
    const result = await withBusy(button, fn);
    setRaw(rawEl, result);
    if (renderFn && resultEl) renderFn(resultEl, result);
    else if (resultEl) resultEl.replaceChildren();
    return result;
  } catch (err) {
    showError(errorEl, err);
    clearResult(resultEl, rawEl);
    return null;
  }
}

function limitValue(id) {
  const raw = document.getElementById(id).value;
  const n = parseInt(raw, 10);
  return Number.isFinite(n) && n > 0 ? n : 5;
}

function resultBody(resultEl, heading, summary) {
  const wrap = el("div", "result-body");
  wrap.appendChild(el("h3", null, heading));
  if (summary) wrap.appendChild(el("p", "result-summary", summary));
  resultEl.replaceChildren(wrap);
  return wrap;
}

function chips(items, className) {
  const box = el("div", "chip-list");
  for (const item of items) box.appendChild(el("span", "chip " + (className || ""), item));
  return box;
}

function reasonText(reason) {
  if (reason.type === "co_occurrence") {
    return "Co-occurrence with " + reason.with + " (Jaccard " + fmt(reason.jaccard) + ", " + reason.co_decks + " decks)";
  }
  if (reason.type === "profile_similarity") {
    return "Profile similarity with " + reason.with + " (cosine " + fmt(reason.cosine) + ")";
  }
  if (reason.type === "cluster_affinity") {
    return "Affinity to cluster " + reason.cluster;
  }
  if (reason.type === "quantity_cosine") {
    return "Quantity cosine " + fmt(reason.value);
  }
  if (reason.type === "seed_containment") {
    return "Seed containment " + reason.shared_count + "/" + reason.seed_count;
  }
  if (reason.type === "jaccard_overlap") {
    return "Jaccard overlap " + reason.shared_count + "/" + reason.union_count;
  }
  return String(reason.type || "component").replace(/_/g, " ");
}

function reasonLine(reason) {
  return el("li", "reason-line",
    reasonText(reason) + ": " + fmt(reason.value) + " × " + fmt(reason.weight, 2) + " = " + fmt(reason.contribution));
}

function metricTable(caption, rows) {
  const wrap = el("div", "table-wrap");
  const table = el("table", "metric-table");
  if (caption) table.appendChild(el("caption", null, caption));
  const body = el("tbody");
  for (const row of rows) {
    const tr = el("tr");
    if (row.section) {
      tr.className = "section-row";
      const th = el("th", null, row.label);
      th.colSpan = 2;
      tr.appendChild(th);
    } else {
      tr.appendChild(el("th", null, row.label));
      tr.appendChild(el("td", null, row.value));
    }
    body.appendChild(tr);
  }
  table.appendChild(body);
  wrap.appendChild(table);
  return wrap;
}

function renderCardRecommendations(resultEl, data) {
  const seeds = (data.seeds || []).map((s) => s.name + (s.qty ? " ×" + s.qty : "")).join(", ");
  const heading = "Top " + (data.count || 0) + " card recommendations";
  const summary = (data.source === "commander" ? "Commander: " + ((data.seeds && data.seeds[0]) ? data.seeds[0].name : "") : "Seed cards: " + seeds) +
    ". Scores combine co-occurrence (50%), profile similarity (30%) and cluster affinity (20%).";
  const wrap = resultBody(resultEl, heading, summary);
  if (data.ignored_seed_cards && data.ignored_seed_cards.length) {
    wrap.appendChild(el("p", "result-note", "Ignored unknown seed cards: " + data.ignored_seed_cards.join(", ")));
  }
  const list = el("ol", "rank-list");
  (data.recommendations || []).forEach((rec, idx) => {
    const item = el("li", "rank-item");
    item.appendChild(el("span", "rank-badge", rec.rank || idx + 1));
    const main = el("div", "rank-main");
    main.appendChild(el("div", "rank-title", rec.card));
    const dist = (rec.cluster_distribution || []).map((v) => fmt(v, 2)).join(" / ");
    main.appendChild(el("div", "rank-meta", "Score " + fmt(rec.score) + " · in " + rec.decks_present + " decks · cluster mix " + dist));
    const reasons = el("ul", "reason-list");
    for (const reason of rec.reasons || []) reasons.appendChild(reasonLine(reason));
    main.appendChild(reasons);
    item.appendChild(main);
    list.appendChild(item);
  });
  wrap.appendChild(list);
}

function renderDeckRecommendations(resultEl, data) {
  const heading = "Top " + (data.count || 0) + " deck recommendations";
  const summary = "Ranked from your " + (data.source === "deck_id" ? "selected corpus deck" : "card list") +
    ". Scores combine quantity cosine (55%), seed containment (25%) and Jaccard overlap (20%).";
  const wrap = resultBody(resultEl, heading, summary);
  const list = el("ol", "rank-list");
  (data.recommendations || []).forEach((rec, idx) => {
    const item = el("li", "rank-item");
    item.appendChild(el("span", "rank-badge", rec.rank || idx + 1));
    const main = el("div", "rank-main");
    main.appendChild(el("div", "rank-title", rec.name + " · " + rec.archetype));
    main.appendChild(el("div", "rank-meta", rec.deck_id + " · score " + fmt(rec.score) +
      " · cosine " + fmt(rec.cosine) + " · containment " + fmt(rec.containment) +
      " · Jaccard " + fmt(rec.jaccard) + " · cluster " + rec.cluster));
    const reasons = el("ul", "reason-list");
    for (const reason of rec.reasons || []) reasons.appendChild(reasonLine(reason));
    main.appendChild(reasons);
    if (rec.shared_cards && rec.shared_cards.length) {
      main.appendChild(el("div", "rank-meta", "Shared cards (yours → deck):"));
      main.appendChild(chips(rec.shared_cards.map((c) => c.name + " " + c.user_qty + " → " + c.deck_qty)));
    }
    if (rec.suggested_cards && rec.suggested_cards.length) {
      main.appendChild(el("div", "rank-meta", "Suggested additions:"));
      main.appendChild(chips(rec.suggested_cards.map((c) => "+" + c.qty + " " + c.name)));
    }
    if (rec.missing_user_cards && rec.missing_user_cards.length) {
      main.appendChild(el("p", "result-note", "Not in this deck: " + rec.missing_user_cards.join(", ")));
    }
    item.appendChild(main);
    list.appendChild(item);
  });
  wrap.appendChild(list);
}

function renderSimilarCards(resultEl, data) {
  const heading = "Cards closest to " + data.card;
  const summary = "Ranked by Euclidean distance between cluster apparition-ratio vectors (lower distance is closer). Present in " +
    data.decks_present + " decks; metric " + data.metric + ".";
  const wrap = resultBody(resultEl, heading, summary);
  const list = el("ol", "rank-list");
  (data.similar || []).forEach((row, idx) => {
    const item = el("li", "rank-item");
    item.appendChild(el("span", "rank-badge", row.rank || idx + 1));
    const main = el("div", "rank-main");
    main.appendChild(el("div", "rank-title", row.card));
    main.appendChild(el("div", "rank-meta", "Distance " + fmt(row.distance, 4) + " · similarity " + fmt(row.similarity) +
      " · co-decks " + row.co_decks + " · Jaccard " + fmt(row.jaccard) +
      " · present in " + row.decks_present + " decks"));
    item.appendChild(main);
    list.appendChild(item);
  });
  wrap.appendChild(list);
}

function renderVersatile(resultEl, data) {
  const heading = "Most versatile cards (top " + (data.count || 0) + ")";
  const summary = "Ranked by cluster spread: higher variance means a card appears across more clusters (metric " + data.metric + ").";
  const wrap = resultBody(resultEl, heading, summary);
  const list = el("ol", "rank-list");
  (data.versatile || []).forEach((row, idx) => {
    const item = el("li", "rank-item");
    item.appendChild(el("span", "rank-badge", row.rank || idx + 1));
    const main = el("div", "rank-main");
    main.appendChild(el("div", "rank-title", row.card));
    main.appendChild(el("div", "rank-meta", "Clusters present " + row.clusters_present + " · decks " + row.decks_present +
      " · variance " + fmt(row.variance, 4)));
    item.appendChild(main);
    list.appendChild(item);
  });
  wrap.appendChild(list);
}

function renderClusters(resultEl, data) {
  const params = data.params || {};
  const heading = "K-means clusters (" + params.clusters + " clusters, seed " + params.seed + ", max " + params.iterations + " iterations)";
  const summary = "Model " + shortHash(data.model_sha256) + " · decks " + data.deck_count + " · vocabulary " + data.vocab_size +
    " · deck inertia " + fmt(data.deck_inertia, 2) + " · card inertia " + fmt(data.card_inertia, 2) +
    " · iterations run " + data.deck_iterations_run + "/" + data.card_iterations_run + ".";
  const wrap = resultBody(resultEl, heading, summary);
  for (const cluster of data.deck_clusters || []) {
    const block = el("details", "cluster-block");
    block.open = true;
    block.appendChild(el("summary", null, "Deck cluster " + cluster.cluster + " · " + cluster.size + " decks · inertia " + fmt(cluster.inertia, 2)));
    block.appendChild(chips(cluster.deck_ids || []));
    block.appendChild(el("p", "rank-meta", "Most common cards (total copies, decks present):"));
    block.appendChild(chips((cluster.top_cards || []).map((c) => c.name + " ×" + c.total_qty + " (" + c.decks_present + ")")));
    wrap.appendChild(block);
  }
  for (const cluster of data.card_clusters || []) {
    const block = el("details", "cluster-block");
    block.appendChild(el("summary", null, "Card cluster " + cluster.cluster + " · " + cluster.size + " cards"));
    block.appendChild(chips(cluster.cards || []));
    wrap.appendChild(block);
  }
}

function renderEvaluation(resultEl, data) {
  const params = data.params || {};
  const heading = "Evaluation benchmark #" + data.evaluation_id;
  const summary = "Deterministic leave-one-card-out and held-out-half deck benchmarks for " + params.clusters +
    " clusters, seed " + params.seed + ", max " + params.iterations + " iterations. Model " +
    shortHash(data.model_sha256) + " · corpus " + shortHash(data.corpus_sha256) + ".";
  const wrap = resultBody(resultEl, heading, summary);
  const loo = data.card_leave_one_out || {};
  const hold = data.deck_holdout || {};
  const clus = data.clustering || {};
  wrap.appendChild(metricTable("Card leave-one-out", [
    { label: "Cases / k", value: loo.cases + " / " + loo.k },
    { label: "Hits", value: loo.hits },
    { label: "Hit rate at k", value: pct(loo.hit_rate_at_k) },
    { label: "MRR", value: fmt(loo.mrr) },
    { label: "Top-1 accuracy", value: pct(loo.top1_rate) }
  ]));
  wrap.appendChild(metricTable("Deck holdout", [
    { label: "Cases", value: hold.cases },
    { label: "Top-1 accuracy", value: pct(hold.top1_accuracy) },
    { label: "Top-3 accuracy", value: pct(hold.top3_accuracy) },
    { label: "MRR", value: fmt(hold.mrr) }
  ]));
  wrap.appendChild(metricTable("Clustering", [
    { label: "Clusters", value: clus.clusters },
    { label: "Deck cluster sizes", value: (clus.deck_cluster_sizes || []).join(" / ") },
    { label: "Card cluster sizes", value: (clus.card_cluster_sizes || []).join(" / ") },
    { label: "Deterministic rebuild", value: clus.deterministic_rebuild ? "yes" : "no" }
  ]));
}

function renderModelList(resultEl, data) {
  const heading = "Saved models (" + data.count + ")";
  const summary = "Active model id " + data.active_id + ". Models are portable deterministic JSON artefacts trained from the active corpus.";
  const wrap = resultBody(resultEl, heading, summary);
  const t = el("div", "table-wrap");
  const table = el("table", "metric-table");
  table.appendChild(el("caption", null, "Model records"));
  const head = el("thead");
  const htr = el("tr");
  for (const label of ["Id", "Name", "Clusters", "Seed", "Iterations", "Status", "Digest"]) htr.appendChild(el("th", null, label));
  head.appendChild(htr);
  table.appendChild(head);
  const body = el("tbody");
  for (const m of data.models || []) {
    const tr = el("tr");
    tr.appendChild(el("td", null, m.id));
    tr.appendChild(el("td", null, m.name));
    tr.appendChild(el("td", null, m.clusters));
    tr.appendChild(el("td", null, m.seed));
    tr.appendChild(el("td", null, m.iterations));
    tr.appendChild(el("td", null, m.active ? "active" : "saved"));
    tr.appendChild(el("td", null, shortHash(m.sha256)));
    body.appendChild(tr);
  }
  table.appendChild(body);
  t.appendChild(table);
  wrap.appendChild(t);
}

function renderTrainedModel(resultEl, data) {
  const artifact = data.artifact || {};
  const params = artifact.params || {};
  const wrap = resultBody(resultEl, "Model trained and saved",
    "Model " + data.id + " (" + data.name + ") is now active: " + params.clusters + " clusters, seed " + params.seed +
    ", max " + params.iterations + " iterations.");
  wrap.appendChild(metricTable("Model artefact", [
    { label: "Schema", value: artifact.schema },
    { label: "Corpus version", value: artifact.corpus_version },
    { label: "Corpus digest", value: shortHash(artifact.corpus_sha256) },
    { label: "Artefact digest", value: shortHash(data.sha256) },
    { label: "Vocabulary size", value: (artifact.vocab || []).length },
    { label: "Deck centroids", value: ((artifact.deck_kmeans || {}).centroids || []).length },
    { label: "Card profiles", value: (artifact.card_profiles || []).length }
  ]));
}

function renderCorpus(resultEl, data) {
  const wrap = resultBody(resultEl, "Active corpus " + data.version,
    data.deck_count + " decks and " + data.card_count + " cards from " + data.source + " · digest " + shortHash(data.sha256) + ".");
  const t = el("div", "table-wrap");
  const table = el("table", "metric-table");
  table.appendChild(el("caption", null, "Decks in the active corpus"));
  const head = el("thead");
  const htr = el("tr");
  for (const label of ["Id", "Name", "Archetype", "Commander", "Cards"]) htr.appendChild(el("th", null, label));
  head.appendChild(htr);
  table.appendChild(head);
  const body = el("tbody");
  for (const deck of (data.corpus && data.corpus.decks) || []) {
    const tr = el("tr");
    tr.appendChild(el("td", null, deck.id));
    tr.appendChild(el("td", null, deck.name));
    tr.appendChild(el("td", null, deck.archetype || "n/a"));
    tr.appendChild(el("td", null, deck.commander || "—"));
    const total = (deck.cards || []).reduce((acc, c) => acc + (c.qty || 0), 0);
    tr.appendChild(el("td", null, (deck.cards || []).length + " entries / " + total + " cards"));
    body.appendChild(tr);
  }
  table.appendChild(body);
  t.appendChild(table);
  wrap.appendChild(t);
}

function renderFeatures(resultEl, data) {
  const wrap = resultBody(resultEl, "Feature pipeline",
    data.deck_count + " decks × " + data.card_count + " cards · " + data.total_copies + " total copies · feature dim " +
    data.feature_dim + " · cluster feature dim " + data.cluster_feature_dim + ".");
  const t = el("div", "table-wrap");
  const table = el("table", "metric-table");
  table.appendChild(el("caption", null, "Top co-occurrence pairs"));
  const head = el("thead");
  const htr = el("tr");
  for (const label of ["Card A", "Card B", "Co-decks", "Jaccard", "Lift"]) htr.appendChild(el("th", null, label));
  head.appendChild(htr);
  table.appendChild(head);
  const body = el("tbody");
  for (const row of (data.cooccurrence_top || []).slice(0, 10)) {
    const tr = el("tr");
    tr.appendChild(el("td", null, row.a));
    tr.appendChild(el("td", null, row.b));
    tr.appendChild(el("td", null, row.co_decks));
    tr.appendChild(el("td", null, fmt(row.jaccard)));
    tr.appendChild(el("td", null, fmt(row.lift)));
    body.appendChild(tr);
  }
  table.appendChild(body);
  t.appendChild(table);
  wrap.appendChild(t);
}

function renderProvenance(resultEl, data) {
  const wrap = resultBody(resultEl, "Provenance (" + data.count + " entries)",
    "Every seeded fixture, imported corpus and derived model is hashed here.");
  const t = el("div", "table-wrap");
  const table = el("table", "metric-table");
  table.appendChild(el("caption", null, "Recorded sources"));
  const head = el("thead");
  const htr = el("tr");
  for (const label of ["Source", "Bytes", "SHA-256"]) htr.appendChild(el("th", null, label));
  head.appendChild(htr);
  table.appendChild(head);
  const body = el("tbody");
  for (const row of data.entries || []) {
    const tr = el("tr");
    tr.appendChild(el("td", null, row.source));
    tr.appendChild(el("td", null, row.bytes));
    tr.appendChild(el("td", null, shortHash(row.sha256)));
    body.appendChild(tr);
  }
  table.appendChild(body);
  t.appendChild(table);
  wrap.appendChild(t);
}

function renderImportCorpus(resultEl, data) {
  const wrap = resultBody(resultEl, "Corpus imported: " + data.version,
    data.decks + " decks and " + data.cards + " cards from " + data.source + " · digest " + shortHash(data.sha256) + ".");
  wrap.appendChild(metricTable("Active snapshot", [
    { label: "Snapshot id", value: data.corpus_id },
    { label: "Bytes", value: data.bytes },
    { label: "Active", value: data.active ? "yes" : "no" },
    { label: "Model id", value: data.model_id },
    { label: "Model digest", value: shortHash(data.model_sha256) }
  ]));
}

async function loadStatus() {
  const summary = document.getElementById("status-summary");
  try {
    const s = await api("/api/status");
    summary.textContent = "";
    const domain = [
      s.decks + " decks",
      s.cards + " cards",
      s.corpora + (s.corpora === 1 ? " corpus" : " corpora"),
      s.models + (s.models === 1 ? " model" : " models"),
      s.evaluations + (s.evaluations === 1 ? " evaluation" : " evaluations")
    ];
    for (const label of domain) {
      summary.appendChild(el("span", "pill", label));
    }
    const tech = [
      String(s.runtime).replace(/-/g, " "),
      "Python: " + (s.python_runtime ? "required" : "not required"),
      "Network: " + s.network,
      "Local corpus only: " + (s.local_corpus_only ? "yes" : "no")
    ];
    for (const label of tech) summary.appendChild(el("span", "pill tech", label));
    document.getElementById("global-output").textContent = JSON.stringify(s, null, 2);
  } catch (err) {
    summary.textContent = "Status failed: " + err.message;
  }
}

function wire() {
  document.getElementById("status-button").addEventListener("click", loadStatus);

  document.getElementById("corpus-button").addEventListener("click", () => {
    runAction(document.getElementById("corpus-button"), document.getElementById("data-error"),
      document.getElementById("data-result"), document.getElementById("data-output"),
      renderCorpus, () => api("/api/corpus"));
  });
  document.getElementById("features-button").addEventListener("click", () => {
    runAction(document.getElementById("features-button"), document.getElementById("data-error"),
      document.getElementById("data-result"), document.getElementById("data-output"),
      renderFeatures, () => api("/api/features"));
  });
  document.getElementById("provenance-button").addEventListener("click", () => {
    runAction(document.getElementById("provenance-button"), document.getElementById("data-error"),
      document.getElementById("data-result"), document.getElementById("data-output"),
      renderProvenance, () => api("/api/provenance"));
  });

  document.getElementById("rec-cards-form").addEventListener("submit", (ev) => {
    ev.preventDefault();
    const button = ev.submitter || document.getElementById("rec-cards-submit");
    const commander = document.getElementById("rec-cards-commander").value.trim();
    const deck = document.getElementById("rec-cards-input").value;
    const limit = limitValue("rec-cards-limit");
    const body = commander ? { commander, limit } : { deck, limit };
    runAction(button, document.getElementById("rec-cards-error"),
      document.getElementById("rec-cards-result"), document.getElementById("rec-cards-output"),
      renderCardRecommendations, () => api("/api/recommend-cards", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(body)
      }));
  });

  document.getElementById("rec-decks-form").addEventListener("submit", (ev) => {
    ev.preventDefault();
    const button = ev.submitter || document.getElementById("rec-decks-submit");
    const deck = document.getElementById("rec-decks-input").value;
    const limit = limitValue("rec-decks-limit");
    runAction(button, document.getElementById("rec-decks-error"),
      document.getElementById("rec-decks-result"), document.getElementById("rec-decks-output"),
      renderDeckRecommendations, () => api("/api/recommend-decks", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ deck, limit })
      }));
  });

  document.getElementById("similar-form").addEventListener("submit", (ev) => {
    ev.preventDefault();
    const button = ev.submitter || document.getElementById("similar-submit");
    const card = document.getElementById("similar-card").value.trim();
    const limit = limitValue("similar-limit");
    runAction(button, document.getElementById("similar-error"),
      document.getElementById("similar-result"), document.getElementById("similar-output"),
      renderSimilarCards,
      () => api("/api/similar?card=" + encodeURIComponent(card) + "&limit=" + limit));
  });

  document.getElementById("versatile-button").addEventListener("click", () => {
    const button = document.getElementById("versatile-button");
    runAction(button, document.getElementById("similar-error"),
      document.getElementById("versatile-result"), document.getElementById("versatile-output"),
      renderVersatile, () => api("/api/versatile?limit=10"));
  });

  document.getElementById("clusters-form").addEventListener("submit", (ev) => {
    ev.preventDefault();
    const button = ev.submitter || document.getElementById("clusters-submit");
    const clusters = parseInt(document.getElementById("clusters-count").value, 10);
    const seed = parseInt(document.getElementById("clusters-seed").value, 10);
    const iterations = parseInt(document.getElementById("clusters-iterations").value, 10);
    runAction(button, document.getElementById("clusters-error"),
      document.getElementById("clusters-result"), document.getElementById("clusters-output"),
      renderClusters, () => api("/api/clusters", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ clusters, seed, iterations })
      }));
  });

  document.getElementById("train-submit").addEventListener("click", () => {
    const button = document.getElementById("train-submit");
    const clusters = parseInt(document.getElementById("clusters-count").value, 10);
    const seed = parseInt(document.getElementById("clusters-seed").value, 10);
    const iterations = parseInt(document.getElementById("clusters-iterations").value, 10);
    runAction(button, document.getElementById("clusters-error"),
      document.getElementById("clusters-result"), document.getElementById("clusters-output"),
      renderTrainedModel, () => api("/api/train", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ clusters, seed, iterations, name: "ui-trained" })
      }));
  });

  document.getElementById("eval-submit").addEventListener("click", () => {
    const button = document.getElementById("eval-submit");
    runAction(button, document.getElementById("eval-error"),
      document.getElementById("eval-result"), document.getElementById("eval-output"),
      renderEvaluation, () => api("/api/eval", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ clusters: 4, seed: 42, iterations: 100, k: 5 })
      }));
  });

  document.getElementById("models-button").addEventListener("click", () => {
    const button = document.getElementById("models-button");
    runAction(button, document.getElementById("eval-error"),
      document.getElementById("models-result"), document.getElementById("models-output"),
      renderModelList, () => api("/api/models"));
  });

  document.getElementById("corpus-import-submit").addEventListener("click", () => {
    const button = document.getElementById("corpus-import-submit");
    const err = document.getElementById("data-error");
    const resultEl = document.getElementById("data-result");
    const rawEl = document.getElementById("data-output");
    const fileInput = document.getElementById("corpus-file");
    const file = fileInput.files && fileInput.files[0];
    if (!file) {
      showError(err, new Error("choose a local corpus JSON file first"));
      return;
    }
    runAction(button, err, resultEl, rawEl, renderImportCorpus, async () => {
      const text = await file.text();
      return api("/api/import-corpus", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: text
      });
    }).then((result) => {
      if (result) loadStatus();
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

  if (window.location.pathname === "/about") {
    const aboutLink = document.getElementById("nav-about");
    const workbenchLink = document.getElementById("nav-workbench");
    if (aboutLink) aboutLink.setAttribute("aria-current", "page");
    if (workbenchLink) workbenchLink.removeAttribute("aria-current");
    const about = document.getElementById("about");
    if (about) about.scrollIntoView();
  }
  loadStatus();
}

document.addEventListener("DOMContentLoaded", wire);
