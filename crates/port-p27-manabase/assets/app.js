(function () {
  "use strict";
  const $ = (id) => document.getElementById(id);
  const formatPct = (v) => (v === null || v === undefined ? "" : (Number(v) * 100).toFixed(1) + "%");

  function showError(message) {
    const box = $("result-error");
    if (box) {
      box.hidden = !message;
      box.textContent = message || "";
    }
    const err = $("deck-error");
    if (err) err.textContent = message || "";
  }

  function setView() {
    const about = window.location.pathname === "/about";
    const appView = $("app-view");
    const aboutView = $("about-view");
    if (appView && aboutView) {
      appView.hidden = about;
      aboutView.hidden = !about;
    }
  }

  function readInputs() {
    const order = document.querySelector('input[name="order"]:checked');
    const seedRaw = $("seed").value.trim();
    const body = {
      code: $("deck-code").value,
      trials: Number($("trials").value || 1000),
      maxturns: Number($("maxturns").value || 5),
      on_the_draw: order ? order.value === "draw" : false,
      mulligans: $("mulligans").checked,
      name: $("deck-name").value.trim() || "deck",
    };
    if (seedRaw !== "") body.seed = Number(seedRaw);
    return body;
  }

  async function postJson(path, body) {
    const resp = await fetch(path, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body),
    });
    const data = await resp.json().catch(() => ({}));
    if (!resp.ok) throw new Error(data.detail || data.error || ("HTTP " + resp.status));
    return data;
  }

  async function getJson(path) {
    const resp = await fetch(path);
    const data = await resp.json().catch(() => ({}));
    if (!resp.ok) throw new Error(data.detail || data.error || ("HTTP " + resp.status));
    return data;
  }

  function renderSources(report) {
    const panel = $("sources-panel");
    const summary = $("sources-summary");
    const body = $("sources-body");
    panel.hidden = false;
    summary.innerHTML = "";
    const items = [
      ["Deck", report.deck_size], ["Lands", report.land_count],
      ["Mana sources", report.mana_source_count],
      ["W", report.colored_sources.W], ["U", report.colored_sources.U],
      ["B", report.colored_sources.B], ["R", report.colored_sources.R],
      ["G", report.colored_sources.G],
    ];
    for (const [label, value] of items) {
      const span = document.createElement("span");
      span.className = "tag";
      span.textContent = label + ": " + value;
      summary.appendChild(span);
    }
    body.innerHTML = "";
    for (const row of report.sources) {
      const tr = document.createElement("tr");
      const cells = [row.count, row.name, row.is_land ? "yes" : "no", (row.colors || []).join(" "), (row.effects || []).join(" ")];
      for (const val of cells) {
        const td = document.createElement("td");
        td.textContent = String(val);
        tr.appendChild(td);
      }
      body.appendChild(tr);
    }
  }

  function renderRun(output) {
    showError("");
    renderSourcesData(output._sources);
    $("run-count").textContent = "(" + output.trials + " trials, " + output.maxturns + " turns)";
    $("summary").textContent = "Deck: " + (output.deck_name || "deck") + " — " +
      (output.on_the_draw ? "On the Draw" : "On the Play") + ", mulligans " +
      (output.mulligans ? "on" : "off") + ", seed " + output.seed;
    const hsRow = $("hand-sizes");
    hsRow.innerHTML = "";
    for (const hs of ["7", "6", "5", "4"]) {
      const kept = (output.hand_sizes || {})[hs] || 0;
      const pct = output.trials ? (kept / output.trials * 100).toFixed(1) : "0.0";
      const span = document.createElement("span");
      span.className = "tag";
      span.textContent = "Kept " + hs + ": " + kept + " (" + pct + "%)";
      hsRow.appendChild(span);
    }
    const head = $("cards-head");
    let headHtml = "<tr><th>Card</th><th>CMC</th><th>Drawn</th>";
    for (let i = 1; i <= output.maxturns; i++) headHtml += "<th>Cast by T" + i + "</th>";
    headHtml += "</tr>";
    head.innerHTML = headHtml;
    const body = $("cards-body");
    body.innerHTML = "";
    for (const card of output.cards || []) {
      const tr = document.createElement("tr");
      let html = "<td>" + escapeHtml(card.card) + "</td><td>" + card.cmc +
        "</td><td>" + card.drawn + "</td>";
      for (let i = 0; i < output.maxturns; i++) {
        const p = (card.probabilities || [])[i];
        html += "<td>" + formatPct(p) + "</td>";
      }
      tr.innerHTML = html;
      body.appendChild(tr);
    }
    $("report-link").textContent = "Cumulative JSON: /api/report?name=" + encodeURIComponent(output.deck_name || "deck");
    if (output.lines && output.lines.length) {
      $("lines-panel").hidden = false;
      $("lines-text").textContent = output.lines.join("\n");
    } else {
      $("lines-panel").hidden = true;
    }
  }

  function renderSourcesData(report) {
    if (report) renderSources(report);
  }

  function escapeHtml(s) {
    return String(s).replace(/[&<>"']/g, (c) => ({"&":"&amp;","<":"&lt;",">":"&gt;",'"':"&quot;","'":"&#39;"}[c]));
  }

  async function loadSample() {
    try {
      const sample = await getJson("/api/sample-deck");
      $("deck-code").value = sample.code;
      showError("");
    } catch (e) { showError(String(e.message || e)); }
  }

  async function run() {
    try {
      const body = readInputs();
      const sources = await postJson("/api/sources", { code: body.code });
      const output = await postJson("/api/run", body);
      output._sources = sources;
      renderRun(output);
    } catch (e) { showError(String(e.message || e)); }
  }

  async function lines() {
    try {
      const body = readInputs();
      body.trials = 1;
      const output = await postJson("/api/lines", body);
      $("lines-panel").hidden = false;
      $("lines-text").textContent = (output.lines || []).join("\n");
    } catch (e) { showError(String(e.message || e)); }
  }

  async function parseDeck() {
    try {
      const body = readInputs();
      const out = await postJson("/api/parse", { code: body.code });
      $("summary").textContent = "Parsed " + out.deck_size + " cards (" + out.unique_cards +
        " unique; " + out.land_count + " lands, " + out.nonland_count + " nonlands)";
      showError("");
    } catch (e) { showError(String(e.message || e)); }
  }

  async function sources() {
    try {
      const body = readInputs();
      renderSources(await postJson("/api/sources", { code: body.code }));
      showError("");
    } catch (e) { showError(String(e.message || e)); }
  }

  window.addEventListener("DOMContentLoaded", () => {
    setView();
    if ($("load-sample")) $("load-sample").addEventListener("click", loadSample);
    if ($("run-btn")) $("run-btn").addEventListener("click", run);
    if ($("lines-btn")) $("lines-btn").addEventListener("click", lines);
    if ($("parse-btn")) $("parse-btn").addEventListener("click", parseDeck);
    if ($("sources-btn")) $("sources-btn").addEventListener("click", sources);
    if (window.location.pathname !== "/about") loadSample();
  });
})();
