(function () {
  "use strict";
  const $ = (id) => document.getElementById(id);
  const formatPct = (v) => (v === null || v === undefined ? "" : (Number(v) * 100).toFixed(1) + "%");
  let currentReport = null;
  let currentReportName = null;
  let currentReportFormat = "text";

  function showError(message) {
    const box = $("result-error");
    if (box) {
      box.hidden = !message;
      box.textContent = message || "";
    }
    const err = $("deck-error");
    if (err) err.textContent = message || "";
  }

  function setActiveNav() {
    const onAbout = window.location.pathname === "/about";
    document.querySelectorAll("nav a[data-nav]").forEach((a) => {
      if ((onAbout && a.dataset.nav === "about") || (!onAbout && a.dataset.nav === "simulator")) {
        a.setAttribute("aria-current", "page");
      } else {
        a.removeAttribute("aria-current");
      }
    });
  }

  function setView() {
    const about = window.location.pathname === "/about";
    const appView = $("app-view");
    const aboutView = $("about-view");
    if (appView && aboutView) {
      appView.hidden = about;
      aboutView.hidden = !about;
    }
    setActiveNav();
    document.title = about
      ? "About — Manabase"
      : "Manabase — mana-base Monte Carlo simulator";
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

  function escapeHtml(s) {
    return String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
  }

  function el(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined) node.textContent = text;
    return node;
  }

  function renderSources(report) {
    const panel = $("sources-panel");
    const summary = $("sources-summary");
    const body = $("sources-body");
    panel.hidden = false;
    summary.innerHTML = "";
    const items = [
      ["Deck", report.deck_size, "summary"],
      ["Lands", report.land_count, "summary"],
      ["Mana sources", report.mana_source_count, "summary"],
      ["W", report.colored_sources.W, "W"], ["U", report.colored_sources.U, "U"],
      ["B", report.colored_sources.B, "B"], ["R", report.colored_sources.R, "R"],
      ["G", report.colored_sources.G, "G"],
    ];
    for (const [label, value, cls] of items) {
      const span = document.createElement("span");
      span.className = "tag color-" + cls;
      span.textContent = label + ": " + value;
      summary.appendChild(span);
    }
    body.innerHTML = "";
    for (const row of report.sources) {
      const tr = document.createElement("tr");
      const cells = [
        row.count, row.name, row.is_land ? "yes" : "no",
        (row.colors || []).join(" "), (row.effects || []).join(" "),
      ];
      cells.forEach((val, idx) => {
        const td = document.createElement("td");
        if (idx === 0) td.className = "num";
        td.textContent = String(val);
        tr.appendChild(td);
      });
      body.appendChild(tr);
    }
  }

  function renderRun(output) {
    showError("");
    if (output._sources) renderSources(output._sources);
    $("results-empty").hidden = true;
    $("results-body").hidden = false;
    $("run-count").textContent = "(" + output.trials + " trials, " + output.maxturns + " turns)";
    $("summary").textContent = "Last run — deck: " + (output.deck_name || "deck") + " · " +
      (output.on_the_draw ? "On the Draw" : "On the Play") + " · mulligans " +
      (output.mulligans ? "on" : "off") + " · seed " + output.seed;
    const hsRow = $("hand-sizes");
    hsRow.innerHTML = "";
    for (const hs of ["7", "6", "5", "4"]) {
      const kept = (output.hand_sizes || {})[hs] || 0;
      const pct = output.trials ? (kept / output.trials * 100).toFixed(1) : "0.0";
      const span = el("span", "tag", "Kept " + hs + ": " + kept + " (" + pct + "%)");
      hsRow.appendChild(span);
    }
    const head = $("cards-head");
    let headHtml = '<tr><th scope="col">Card</th><th scope="col" class="num">CMC</th><th scope="col" class="num">Drawn</th>';
    for (let i = 1; i <= output.maxturns; i++) headHtml += '<th scope="col" class="num">Cast by T' + i + "</th>";
    headHtml += "</tr>";
    head.innerHTML = headHtml;
    const body = $("cards-body");
    body.innerHTML = "";
    for (const card of output.cards || []) {
      const tr = document.createElement("tr");
      let html = "<td>" + escapeHtml(card.card) + '</td><td class="num">' + card.cmc +
        '</td><td class="num">' + card.drawn + "</td>";
      for (let i = 0; i < output.maxturns; i++) {
        const p = (card.probabilities || [])[i];
        html += '<td class="num">' + formatPct(p) + "</td>";
      }
      tr.innerHTML = html;
      body.appendChild(tr);
    }
    if (output.lines && output.lines.length) {
      $("lines-panel").hidden = false;
      $("lines-text").textContent = output.lines.join("\n");
    } else {
      $("lines-panel").hidden = true;
    }
    const name = output.deck_name || "deck";
    loadReport(name, currentReportFormat || "text");
    refreshHistory();
  }

  function renderReportFormat(fmt) {
    if (!currentReport) return;
    currentReportFormat = fmt;
    const pre = $("report-pre");
    const frame = $("report-html");
    document.querySelectorAll(".tab[data-format]").forEach((btn) => {
      btn.setAttribute("aria-pressed", btn.dataset.format === fmt ? "true" : "false");
    });
    if (fmt === "html") {
      pre.hidden = true;
      frame.hidden = false;
      frame.srcdoc = currentReport.html || "<p>No HTML report available.</p>";
      return;
    }
    pre.hidden = false;
    frame.hidden = true;
    if (fmt === "reddit") {
      pre.textContent = currentReport.reddit || "";
    } else if (fmt === "json") {
      const view = {
        object: currentReport.object,
        deck_name: currentReport.deck_name,
        deck_sha256: currentReport.deck_sha256,
        maxturns: currentReport.maxturns,
        trials: currentReport.trials,
        on_the_draw: currentReport.on_the_draw,
        mulligans: currentReport.mulligans,
        hand_sizes: currentReport.hand_sizes,
        cards: currentReport.cards,
      };
      pre.textContent = JSON.stringify(view, null, 2);
    } else {
      pre.textContent = currentReport.text || "";
    }
  }

  async function loadReport(name, fmt) {
    try {
      const data = await getJson("/api/report?name=" + encodeURIComponent(name));
      currentReport = data;
      currentReportName = name;
      const panel = $("report-panel");
      panel.hidden = false;
      $("report-deck-name").textContent = "— " + name;
      const link = $("report-json-link");
      link.href = "/api/report?name=" + encodeURIComponent(name);
      renderReportFormat(fmt || "text");
    } catch (e) {
      const msg = String(e.message || e);
      const box = $("result-error");
      box.hidden = false;
      box.textContent = msg;
    }
  }

  async function loadSample() {
    try {
      const sample = await getJson("/api/sample-deck");
      $("deck-code").value = sample.code;
      showError("");
    } catch (e) { showError(String(e.message || e)); }
  }

  async function loadFetchSample() {
    try {
      const sample = await getJson("/api/sample-fetch-deck");
      $("deck-code").value = sample.code;
      showError("");
    } catch (e) { showError(String(e.message || e)); }
  }

  async function run() {
    const btn = $("run-btn");
    const oldLabel = btn.textContent;
    btn.disabled = true;
    btn.textContent = "Running…";
    [document.querySelector(".results")].forEach((p) => { if (p) p.setAttribute("aria-busy", "true"); });
    try {
      const body = readInputs();
      const sources = await postJson("/api/sources", { code: body.code });
      const output = await postJson("/api/run", body);
      output._sources = sources;
      renderRun(output);
    } catch (e) { showError(String(e.message || e)); }
    finally {
      btn.disabled = false;
      btn.textContent = oldLabel;
      const p = document.querySelector(".results");
      if (p) p.removeAttribute("aria-busy");
    }
  }

  async function lines() {
    try {
      const body = readInputs();
      body.trials = 1;
      const output = await postJson("/api/lines", body);
      showError("");
      $("lines-panel").hidden = false;
      $("lines-panel").open = true;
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

  async function loadBenchmarks() {
    const err = $("bench-error");
    try {
      const deckSize = Number($("bench-deck-size").value || 60);
      const lands = Number($("bench-lands").value || 24);
      const data = await getJson("/api/benchmarks?deck_size=" + encodeURIComponent(deckSize) +
        "&lands=" + encodeURIComponent(lands));
      err.textContent = "";
      const out = $("bench-output");
      out.innerHTML = "";
      const keepCard = el("div", "bench-card");
      keepCard.appendChild(el("h3", "", "Opening hand kept"));
      const keepWrap = el("div", "table-wrap");
      const keepTable = el("table", "table");
      const keepCap = el("caption", "sr-only", "Keep probability by opening hand size");
      keepTable.appendChild(keepCap);
      const keepHead = el("thead");
      keepHead.innerHTML = '<tr><th scope="col">Hand size</th><th scope="col" class="num">Kept</th></tr>';
      keepTable.appendChild(keepHead);
      const keepBody = el("tbody");
      ["7", "6", "5", "4"].forEach((hs) => {
        const tr = document.createElement("tr");
        tr.appendChild(el("td", "", hs + " cards"));
        const v = data.keep_probability ? data.keep_probability[hs] : null;
        tr.appendChild(el("td", "num", formatPct(v)));
        keepBody.appendChild(tr);
      });
      keepTable.appendChild(keepBody);
      keepWrap.appendChild(keepTable);
      keepCard.appendChild(keepWrap);
      out.appendChild(keepCard);

      const castCard = el("div", "bench-card");
      castCard.appendChild(el("h3", "", "Spells cast on time"));
      const castWrap = el("div", "table-wrap");
      const castTable = el("table", "table");
      castTable.appendChild(el("caption", "sr-only", "Cast on time probability by CMC and turn order"));
      const castHead = el("thead");
      castHead.innerHTML = '<tr><th scope="col">CMC</th><th scope="col" class="num">On the draw</th><th scope="col" class="num">On the play</th></tr>';
      castTable.appendChild(castHead);
      const castBody = el("tbody");
      const keys = Object.keys(data.on_the_play || {}).sort((a, b) => Number(a) - Number(b));
      keys.forEach((k) => {
        const tr = document.createElement("tr");
        tr.appendChild(el("td", "", "CMC " + k));
        tr.appendChild(el("td", "num", formatPct(data.on_the_draw ? data.on_the_draw[k] : null)));
        tr.appendChild(el("td", "num", formatPct(data.on_the_play ? data.on_the_play[k] : null)));
        castBody.appendChild(tr);
      });
      castTable.appendChild(castBody);
      castWrap.appendChild(castTable);
      castCard.appendChild(castWrap);
      out.appendChild(castCard);
    } catch (e) {
      err.textContent = String(e.message || e);
    }
  }

  async function refreshHistory() {
    try {
      const [decksData, simsData] = await Promise.all([getJson("/api/decks"), getJson("/api/simulations")]);
      const decks = decksData.decks || [];
      const sims = simsData.simulations || [];
      const has = decks.length > 0 || sims.length > 0;
      $("history-empty").hidden = has;
      $("history-body").hidden = !has;
      if (!has) return;
      const body = $("decks-body");
      body.innerHTML = "";
      for (const d of decks) {
        const tr = document.createElement("tr");
        const tdCheck = document.createElement("td");
        const cb = document.createElement("input");
        cb.type = "checkbox";
        cb.className = "compare-check";
        cb.value = d.name;
        cb.setAttribute("aria-label", "Select " + d.name + " for comparison");
        tdCheck.appendChild(cb);
        tr.appendChild(tdCheck);
        tr.appendChild(el("td", "", d.name));
        tr.appendChild(el("td", "num", String(d.trials)));
        tr.appendChild(el("td", "num", String(d.maxturns)));
        tr.appendChild(el("td", "", d.on_the_draw ? "On the draw" : "On the play"));
        tr.appendChild(el("td", "", d.updated_at || ""));
        const tdAct = document.createElement("td");
        const btn = document.createElement("button");
        btn.type = "button";
        btn.textContent = "View report";
        btn.addEventListener("click", () => {
          $("report-panel").hidden = false;
          loadReport(d.name, currentReportFormat || "text");
        });
        tdAct.appendChild(btn);
        tr.appendChild(tdAct);
        body.appendChild(tr);
      }
      const simBody = $("sims-body");
      simBody.innerHTML = "";
      for (const s of sims.slice().reverse().slice(0, 10)) {
        const tr = document.createElement("tr");
        tr.appendChild(el("td", "num", String(s.id)));
        tr.appendChild(el("td", "", s.deck_name));
        tr.appendChild(el("td", "num", String(s.trials)));
        tr.appendChild(el("td", "num", String(s.maxturns)));
        tr.appendChild(el("td", "", s.on_the_draw ? "On the draw" : "On the play"));
        tr.appendChild(el("td", "", s.seed));
        tr.appendChild(el("td", "", s.created_at || ""));
        simBody.appendChild(tr);
      }
    } catch (e) {
      const box = $("result-error");
      if (box) { box.hidden = false; box.textContent = String(e.message || e); }
    }
  }

  async function compareDecks() {
    const err = $("compare-error");
    const pre = $("compare-pre");
    try {
      const names = Array.from(document.querySelectorAll(".compare-check:checked")).map((c) => c.value);
      if (names.length < 2) {
        err.textContent = "Select at least two decks to compare.";
        pre.hidden = true;
        return;
      }
      const data = await getJson("/api/compare?names=" + encodeURIComponent(names.join(",")));
      err.textContent = "";
      pre.hidden = false;
      pre.textContent = data.reddit || "";
    } catch (e) {
      err.textContent = String(e.message || e);
      pre.hidden = true;
    }
  }

  window.addEventListener("DOMContentLoaded", () => {
    setView();
    if ($("load-sample")) $("load-sample").addEventListener("click", loadSample);
    if ($("load-fetch-sample")) $("load-fetch-sample").addEventListener("click", loadFetchSample);
    if ($("run-btn")) $("run-btn").addEventListener("click", run);
    if ($("lines-btn")) $("lines-btn").addEventListener("click", lines);
    if ($("parse-btn")) $("parse-btn").addEventListener("click", parseDeck);
    if ($("sources-btn")) $("sources-btn").addEventListener("click", sources);
    if ($("bench-btn")) $("bench-btn").addEventListener("click", loadBenchmarks);
    if ($("compare-btn")) $("compare-btn").addEventListener("click", compareDecks);
    document.querySelectorAll(".tab[data-format]").forEach((btn) => {
      btn.addEventListener("click", () => renderReportFormat(btn.dataset.format));
    });
    if (window.location.pathname !== "/about") {
      loadSample();
      loadBenchmarks();
      refreshHistory();
    }
  });
})();
