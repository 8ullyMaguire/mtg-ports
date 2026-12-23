(function () {
  "use strict";

  const $ = (id) => document.getElementById(id);
  const RUNS_DEFAULT = 5000;

  function utf8ToB64(text) {
    const bytes = new TextEncoder().encode(text);
    let bin = "";
    for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
    return btoa(bin);
  }

  function b64ToUtf8(b64) {
    const bin = atob(b64);
    const bytes = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
    return new TextDecoder().decode(bytes);
  }

  function fmtNum(n) {
    return Number(n || 0).toLocaleString("en-US");
  }

  function currentRuns() {
    const raw = Number($("runs").value);
    return Number.isFinite(raw) && raw >= 1 ? Math.floor(raw) : RUNS_DEFAULT;
  }

  function updateRunCount(done, total) {
    const el = $("run-count");
    if (el) el.textContent = `(${fmtNum(done)} / ${fmtNum(total)} runs)`;
  }

  function setDeckDanger(on) {
    const ta = $("deck-code");
    if (!ta) return;
    ta.classList.toggle("is-danger", Boolean(on));
  }

  function isAboutView() {
    const about = $("about-view");
    return Boolean(about && !about.hidden);
  }

  function selectedLands() {
    return Array.from(document.querySelectorAll("#mulligan-on-lands input:checked"))
      .map((el) => Number(el.value))
      .sort((a, b) => a - b);
  }

  function onThePlay() {
    const checked = document.querySelector('input[name="turn-order"]:checked');
    return checked ? checked.value === "true" : true;
  }

  function readInputs() {
    return {
      code: $("deck-code").value,
      on_the_play: onThePlay(),
      initial_hand_size: 7,
      mulligan_down_to: Number($("mulligan-down-to").value),
      mulligan_on_lands: selectedLands(),
      cards_to_keep: $("cards-to-keep").value,
    };
  }

  function applyInputs(inputs) {
    if (!inputs) return;
    if (typeof inputs.code === "string") $("deck-code").value = inputs.code;
    if (typeof inputs.on_the_play === "boolean") {
      document.querySelectorAll('input[name="turn-order"]').forEach((el) => {
        el.checked = (el.value === "true") === inputs.on_the_play;
      });
    }
    if (typeof inputs.mulligan_down_to === "number") {
      $("mulligan-down-to").value = String(inputs.mulligan_down_to);
    }
    if (Array.isArray(inputs.mulligan_on_lands)) {
      const wanted = new Set(inputs.mulligan_on_lands.map(Number));
      document.querySelectorAll("#mulligan-on-lands input").forEach((el) => {
        el.checked = wanted.has(Number(el.value));
      });
    }
    if (typeof inputs.cards_to_keep === "string") $("cards-to-keep").value = inputs.cards_to_keep;
    updateLandLabel();
  }

  function updateLandLabel() {
    const label = $("mulligan-lands-label");
    if (label) {
      const lands = selectedLands();
      label.textContent = lands.length ? `[ ${lands.join(", ")} ]` : "[ ]";
    }
  }

  function parseCardsToKeep(text) {
    if (!text || !text.trim()) return [];
    const groups = [];
    let current = [];
    for (const line of text.split(/\r?\n/)) {
      const trimmed = line.trim();
      if (!trimmed) {
        if (current.length) {
          groups.push(current);
          current = [];
        }
      } else {
        current.push(trimmed);
      }
    }
    if (current.length) groups.push(current);
    return groups;
  }

  function writePermalink() {
    const inputs = readInputs();
    const url = new URL(window.location.href);
    url.searchParams.set("v0", utf8ToB64(JSON.stringify(inputs)));
    history.replaceState({}, "", url);
  }

  function manaBadges(costString, counts) {
    let html = "";
    if (counts) {
      const order = ["w", "u", "b", "r", "g", "c"];
      for (const key of order) {
        const n = Number(counts[key] || 0);
        for (let i = 0; i < n; i++) {
          html += `<span class="mana mana-${key}" aria-hidden="true">${key.toUpperCase()}</span>`;
        }
      }
      return html;
    }
    if (!costString) return "";
    const symbols = costString.match(/\{[^}]+\}/g) || [];
    for (const raw of symbols) {
      let inside = raw.slice(1, -1).replace("/", "").replace(/X/gi, "1").toLowerCase();
      if (!/^[wubrgc0-9]+$/.test(inside)) inside = "c";
      const cls = /^[wubrg]$/.test(inside) ? inside : "c";
      const text = inside.toUpperCase();
      html += `<span class="mana mana-${cls}" aria-hidden="true">${text}</span>`;
    }
    return html;
  }

  function manaCounts(counts) {
    const order = ["w", "u", "b", "r", "g", "c"];
    let html = "";
    for (const key of order) {
      const n = Number((counts && counts[key]) || 0);
      if (n > 0) {
        html += `<span class="mana-count"><span class="mana mana-${key}" aria-hidden="true">${key.toUpperCase()}</span>${n}</span>`;
      }
    }
    return html || `<span class="muted">—</span>`;
  }

  function recommendedLandCount(cmc, deckSize) {
    let result = 18;
    if (cmc < 0.8) result = 18;
    else if (cmc < 1.12) result = 19;
    else if (cmc < 1.44) result = 20;
    else if (cmc < 1.76) result = 21;
    else if (cmc < 2.08) result = 22;
    else if (cmc < 2.4) result = 23;
    else if (cmc < 2.72) result = 24;
    else if (cmc < 3.04) result = 25;
    else if (cmc < 3.36) result = 26;
    else if (cmc < 3.68) result = 27;
    else result = 28;
    return (deckSize / 60) * result;
  }

  function showError(message) {
    const box = $("result-error");
    if (box) {
      if (message) {
        box.hidden = false;
        box.textContent = message;
      } else {
        box.hidden = true;
        box.textContent = "";
      }
    }
    const err = $("deck-error");
    if (err) err.textContent = message || "";
  }

  function clearResults() {
    $("results-body").innerHTML = "";
    $("lands-body").innerHTML = "";
    $("stats-tags").innerHTML = "";
    $("chart-bars").innerHTML = "";
    $("chart-panel").hidden = true;
    $("stats-panel").hidden = true;
  }

  function render(output, runs) {
    const totalRuns = runs;
    const obs = output.card_observations || [];
    updateRunCount(totalRuns, totalRuns);
    const body = $("results-body");
    body.innerHTML = "";
    const chartBars = $("chart-bars");
    chartBars.innerHTML = "";
    for (const row of obs) {
      const card = row.card;
      const o = row.observations || {};
      const pGiven = o.cmc > 0 ? (o.mana / o.cmc) * 100 : 0;
      const pMana = totalRuns > 0 ? (o.mana / totalRuns) * 100 : 0;
      const pPlay = totalRuns > 0 ? (o.play / totalRuns) * 100 : 0;
      const offset = card.turn - row.cmc;
      const offsetHtml = offset !== 0 ? ` (+${offset})` : "";
      const note = card.mana_cost_string.includes("{X}") ? "*" : "";
      const splitNote = card.name.includes("//") ? "†" : "";
      const tr = document.createElement("tr");
      if (pGiven >= 90) tr.className = "is-selected";
      tr.innerHTML =
        `<td>${row.card_count}</td>` +
        `<td>${escapeHtml(card.name)}<sup class="footnote-symbol">${splitNote}${note}</sup></td>` +
        `<td>${manaBadges(card.mana_cost_string)}</td>` +
        `<td>${card.turn}${offsetHtml}</td>` +
        `<td>${pGiven.toFixed(2)}</td>` +
        `<td>${pMana.toFixed(2)}</td>` +
        `<td>${pPlay.toFixed(2)}</td>`;
      body.appendChild(tr);

      const chartRow = document.createElement("div");
      chartRow.className = "chart-row" + (pGiven >= 90 ? " highlighted" : "");
      chartRow.setAttribute("role", "listitem");
      chartRow.setAttribute("aria-label", `${card.name}: ${pGiven.toFixed(1)} percent`);
      const width = Math.max(0, Math.min(100, pGiven));
      chartRow.innerHTML =
        `<span class="chart-name">${escapeHtml(card.name)}</span>` +
        `<span class="chart-track"><span class="chart-fill" style="width:${width.toFixed(1)}%"></span></span>` +
        `<span class="chart-value">${pGiven.toFixed(1)}%</span>`;
      chartBars.appendChild(chartRow);
    }
    $("chart-panel").hidden = obs.length === 0;

    const landsBody = $("lands-body");
    landsBody.innerHTML = "";
    for (const row of output.land_counts || []) {
      const card = row.card;
      const tr = document.createElement("tr");
      const kind = (card.kind || "Unknown").replace("Land", "");
      tr.innerHTML =
        `<td>${row.card_count}</td>` +
        `<td>${escapeHtml(card.name)}</td>` +
        `<td>${manaBadges("", card.mana_cost)}</td>` +
        `<td>${escapeHtml(kind)}</td>`;
      landsBody.appendChild(tr);
    }

    const stats = $("stats-tags");
    const landsTotal = (output.total_land_counts && output.total_land_counts.total) || 0;
    const runDiv = totalRuns || 1;
    const avgHand = (output.accumulated_opening_hand_size || 0) / runDiv;
    const avgLands = (output.accumulated_opening_hand_land_count || 0) / runDiv;
    const avgCmc = output.deck_average_cmc || 0;
    const recLands = recommendedLandCount(avgCmc, output.deck_size || 0);
    stats.innerHTML =
      `<span class="tag"><strong>${pad(output.deck_size, 2)} cards</strong> <span class="mana-inline" aria-label="Cards by color">${manaCounts(output.non_land_counts)}</span></span>` +
      `<span class="tag"><strong>${pad(landsTotal, 2)} lands</strong> <span class="mana-inline" aria-label="Lands by color">${manaCounts(output.total_land_counts)}</span></span>` +
      `<span class="tag"><strong>${avgHand.toFixed(2)}</strong> | Expected cards in opening hand</span>` +
      `<span class="tag"><strong>${avgLands.toFixed(2)}</strong> | Expected lands in opening hand</span>` +
      `<span class="tag"><strong>${avgCmc.toFixed(2)}</strong> | Average non-land CMC</span>` +
      `<span class="tag"><strong>${recLands.toFixed(1)}</strong> | Recommended land count</span>`;
    $("stats-panel").hidden = false;
  }

  function pad(n, width) {
    const s = String(n);
    return s.length >= width ? s : "0".repeat(width - s.length) + s;
  }

  function escapeHtml(value) {
    return String(value)
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;")
      .replace(/'/g, "&#39;");
  }

  let timer = null;
  let requestId = 0;

  async function runSimulation() {
    const inputs = readInputs();
    const runs = currentRuns();
    const seedRaw = $("seed").value.trim();
    const payload = {
      code: inputs.code,
      runs,
      on_the_play: inputs.on_the_play,
      initial_hand_size: 7,
      mulligan_down_to: inputs.mulligan_down_to,
      mulligan_on_lands: inputs.mulligan_on_lands,
      acceptable_hand_list: parseCardsToKeep(inputs.cards_to_keep),
      cards_to_keep: inputs.cards_to_keep,
    };
    if (seedRaw !== "") payload.seed = Number(seedRaw);
    // Supersede any in-flight run, even when the deck becomes empty.
    const myId = ++requestId;
    if (!inputs.code.trim()) {
      showError("");
      clearResults();
      updateRunCount(0, runs);
      setDeckDanger(true);
      return;
    }
    updateRunCount(0, runs);
    try {
      const res = await fetch("/api/run", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(payload),
      });
      const data = await res.json();
      if (myId !== requestId) return;
      if (!res.ok) {
        showError(data.detail || data.error || `HTTP ${res.status}`);
        clearResults();
        updateRunCount(0, runs);
        setDeckDanger(true);
        return;
      }
      showError("");
      setDeckDanger(false);
      render(data, runs);
    } catch (err) {
      if (myId !== requestId) return;
      showError(String(err));
      clearResults();
      updateRunCount(0, runs);
    }
  }

  function scheduleRun() {
    writePermalink();
    if (timer) clearTimeout(timer);
    timer = setTimeout(runSimulation, 120);
  }

  function copyShareLink() {
    if (!isAboutView()) writePermalink();
    if (navigator.clipboard) navigator.clipboard.writeText(window.location.href).catch(() => {});
  }

  function wire() {
    updateLandLabel();

    // The header Copy link button is present on both the calculator and About views.
    $("copy-link").addEventListener("click", copyShareLink);

    const about = window.location.pathname.replace(/\/+$/, "") === "/about";
    if (about) {
      $("calculator-view").hidden = true;
      $("about-view").hidden = false;
      return;
    }

    updateRunCount(0, currentRuns());

    const params = new URLSearchParams(window.location.search);
    const v0 = params.get("v0");
    if (v0) {
      try {
        applyInputs(JSON.parse(b64ToUtf8(v0)));
      } catch (err) {
        showError("Invalid v0 permalink payload");
      }
    }
    ["deck-code", "mulligan-down-to", "cards-to-keep", "seed"].forEach((id) => {
      const el = $(id);
      if (el) el.addEventListener("input", scheduleRun);
      if (el) el.addEventListener("change", scheduleRun);
    });
    $("runs").addEventListener("input", () => {
      if (!$("deck-code").value.trim()) updateRunCount(0, currentRuns());
      scheduleRun();
    });
    $("runs").addEventListener("change", scheduleRun);
    document.querySelectorAll('#mulligan-on-lands input, input[name="turn-order"]').forEach((el) => {
      el.addEventListener("change", () => {
        updateLandLabel();
        scheduleRun();
      });
    });
    $("run-now").addEventListener("click", () => {
      writePermalink();
      runSimulation();
    });
    $("load-sample").addEventListener("click", async () => {
      try {
        const res = await fetch("/api/sample-deck");
        const data = await res.json();
        $("deck-code").value = data.code || "";
        scheduleRun();
      } catch (err) {
        showError(String(err));
      }
    });
    if ($("deck-code").value.trim()) runSimulation();
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", wire);
  } else {
    wire();
  }
})();
