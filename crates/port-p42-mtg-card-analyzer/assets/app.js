"use strict";

const $ = (id) => document.getElementById(id);

function node(tag, className, text) {
  const out = document.createElement(tag);
  if (className) out.className = className;
  if (text !== undefined && text !== null) out.textContent = String(text);
  return out;
}

function clearNode(target) {
  while (target.firstChild) target.removeChild(target.firstChild);
}

function setStatus(id, text, kind) {
  const el = $(id);
  if (!el) return;
  el.textContent = text;
  el.dataset.kind = kind || "";
}

function chip(text, kind) {
  return node("span", "chip" + (kind ? ` chip-${kind}` : ""), text);
}

function formatError(message) {
  const labels = {
    not_found: "Not found",
    bad_request: "Invalid request",
    bad_image: "Unsupported image",
    unsupported_decode: "Unsupported image format",
  };
  return String(message || "Request failed").replace(
    /^([a-z_]+):\s*/,
    (match, code) => `${labels[code] || code.replace(/_/g, " ")}: `
  );
}

async function api(path, options) {
  const res = await fetch(path, options);
  const text = await res.text();
  let body;
  try {
    body = text ? JSON.parse(text) : {};
  } catch {
    body = { detail: text };
  }
  if (!res.ok) {
    throw new Error(body.detail || body.error || `HTTP ${res.status}`);
  }
  return body;
}

function statGrid(pairs) {
  const dl = node("dl", "stat-grid");
  for (const [label, value] of pairs) {
    dl.appendChild(node("dt", null, label));
    dl.appendChild(node("dd", null, value === null || value === undefined || value === "" ? "-" : String(value)));
  }
  return dl;
}

function detailBlock(title, children) {
  const block = node("div", "detail-block");
  block.appendChild(node("h4", null, title));
  for (const child of children) {
    if (child) block.appendChild(child);
  }
  return block;
}

function showRaw(wrapId, preId, data) {
  const wrap = $(wrapId);
  $(preId).textContent = JSON.stringify(data, null, 2);
  wrap.hidden = false;
}

function hideRaw(wrapId, preId) {
  const wrap = $(wrapId);
  if (wrap) wrap.hidden = true;
  if (preId && $(preId)) $(preId).textContent = "";
}

function decisionKind(decision) {
  if (decision === "matched") return "ok";
  if (decision === "error") return "error";
  return "warn";
}

async function loadNames() {
  try {
    const data = await api("/api/names");
    const list = $("card-names");
    clearNode(list);
    for (const name of data.names || []) {
      const option = document.createElement("option");
      option.value = name;
      list.appendChild(option);
    }
  } catch (err) {
    console.warn("names load failed", err);
  }
}

function renderScan(report) {
  const panel = $("scan-summary");
  clearNode(panel);
  const decision = String(report.decision || "unknown");
  const head = node("div", "result-head");
  head.appendChild(node("h3", "result-title", "Scan results"));
  head.appendChild(chip(decision.replace(/_/g, " "), decisionKind(decision)));
  panel.appendChild(head);

  const card = report.card || {};
  const extracted = report.extracted || {};
  const printings = Array.isArray(report.printings) ? report.printings : [];
  const displayName = report.matched_name || extracted.title_text || "No card match";
  const cardWrap = node("div", "result-card");
  cardWrap.appendChild(node("div", "result-name", `1. ${displayName}`));
  const sets = [...new Set(printings.map((p) => p.set_name).filter(Boolean))];
  if (sets.length) {
    cardWrap.appendChild(node("div", "result-line", `Sets: ${sets.join(", ")}`));
  } else if (card.set_name) {
    cardWrap.appendChild(node("div", "result-line", `Set: ${card.set_name}`));
  }
  const printingText = printings.map(
    (p) => `${p.set_code || "?"} #${p.collector_number || "?"} (${p.verified ? "verified" : "unverified"})`
  );
  if (printingText.length) {
    cardWrap.appendChild(node("div", "result-line", `Printings: ${printingText.join(", ")}`));
  }
  const lines = [];
  if (card.mana_cost) lines.push(`Mana: ${card.mana_cost} (MV ${card.mana_value ?? "?"})`);
  const colors = Array.isArray(card.colors) && card.colors.length ? card.colors.join(", ") : "colorless";
  lines.push(`Colors: ${colors}`);
  if (card.type_line) lines.push(`Type: ${card.type_line}`);
  if (lines.length) cardWrap.appendChild(node("div", "result-line", lines.join(" | ")));
  panel.appendChild(cardWrap);

  const grid = node("div", "detail-grid");

  const extraction = detailBlock("Extraction", [
    statGrid([
      ["Title", extracted.title_text],
      ["Type line", extracted.type_line],
      ["Set / collector", `${extracted.set_code || "-"} #${extracted.collector_number || "-"}`],
      ["Rarity", extracted.rarity],
      [
        "OCR confidence",
        extracted.ocr_confidence !== undefined && extracted.ocr_confidence !== null
          ? `${Math.round(Number(extracted.ocr_confidence) * 100)}%`
          : null,
      ],
      ["Printing verified", report.verified_printing ? "yes" : "no"],
    ]),
  ]);
  grid.appendChild(extraction);

  if (card.name || card.mana_cost || card.type_line) {
    const analysisChildren = [
      statGrid([
        ["Mana cost", card.mana_cost],
        ["Mana value", card.mana_value],
        ["Curve bucket", card.curve ? card.curve.bucket : null],
        [
          "Color identity",
          Array.isArray(card.color_identity) && card.color_identity.length
            ? card.color_identity.join(", ")
            : "colorless",
        ],
      ]),
    ];
    const tags = node("div", "chip-row");
    for (const kw of card.keywords || []) tags.appendChild(chip(kw));
    for (const theme of (card.synergy && card.synergy.themes) || [] ) tags.appendChild(chip(theme));
    if (tags.childElementCount) analysisChildren.push(tags);
    grid.appendChild(detailBlock("Card analysis", analysisChildren));
  }

  const persisted = report.persistence || {};
  grid.appendChild(
    detailBlock("Persistence", [
      statGrid([
        ["Collection requested", persisted.collection_requested ? "yes" : "no"],
        ["Collection written", persisted.collection_written ? "yes" : "no"],
        ["Needs attention", persisted.needs_attention_written ? "yes" : "no"],
        ["Local cache / log", persisted.local_cache_enabled ? "on" : "off"],
      ]),
    ])
  );

  if (card.oracle_text) {
    grid.appendChild(detailBlock("Oracle text", [node("p", "oracle", card.oracle_text)]));
  }
  panel.appendChild(grid);
  panel.hidden = false;
}

function renderAnalyze(data) {
  const panel = $("analyze-summary");
  clearNode(panel);
  const mana = data.mana_analysis || {};
  const colors = data.color_analysis || {};
  const curve = data.curve || {};
  const text = data.text_analysis || {};
  const synergy = data.synergy || {};

  const head = node("div", "result-head");
  head.appendChild(node("h3", "result-title", "Card analysis"));
  head.appendChild(chip(data.rarity || "card"));
  panel.appendChild(head);

  const cardWrap = node("div", "result-card");
  cardWrap.appendChild(node("div", "result-name", data.name || "Unknown card"));
  const lines = [];
  if (data.mana_cost) lines.push(`Mana: ${data.mana_cost} (MV ${data.mana_value ?? "?"})`);
  if (data.type_line) lines.push(`Type: ${data.type_line}`);
  if (lines.length) cardWrap.appendChild(node("div", "result-line", lines.join(" | ")));
  panel.appendChild(cardWrap);

  const grid = node("div", "detail-grid");
  grid.appendChild(
    detailBlock("Mana", [
      statGrid([
        ["Cost", data.mana_cost],
        ["Mana value", data.mana_value],
        ["Generic", mana.generic],
        ["Colored pips", Object.entries(mana.colored_pips || {}).map(([k, v]) => `${k}:${v}`).join(", ")],
        ["Hybrid", Array.isArray(mana.hybrid) && mana.hybrid.length ? mana.hybrid.join(", ") : "none"],
        ["X symbols", mana.x_symbols],
      ]),
    ])
  );
  grid.appendChild(
    detailBlock("Identity & curve", [
      statGrid([
        ["Colors", Array.isArray(data.colors) && data.colors.length ? data.colors.join(", ") : "colorless"],
        [
          "Color identity",
          Array.isArray(data.color_identity) && data.color_identity.length
            ? data.color_identity.join(", ")
            : "colorless",
        ],
        ["Classification", colors.classification],
        ["Curve bucket", curve.bucket],
        ["Words / lines / chars", `${text.word_count ?? "-"} / ${text.line_count ?? "-"} / ${text.char_count ?? "-"}`],
      ]),
    ])
  );
  const tags = node("div", "chip-row");
  for (const kw of synergy.keywords || data.keywords || []) tags.appendChild(chip(kw));
  for (const theme of synergy.themes || text.themes || []) tags.appendChild(chip(theme));
  if (tags.childElementCount) {
    grid.appendChild(detailBlock("Keywords & themes", [tags]));
  }
  panel.appendChild(grid);

  if (data.oracle_text) panel.appendChild(detailBlock("Oracle text", [node("p", "oracle", data.oracle_text)]));

  const printings = Array.isArray(data.available_printings) ? data.available_printings : [];
  if (printings.length) {
    const list = node("div", "detail-block");
    list.style.marginTop = "0.85rem";
    list.appendChild(node("h4", null, `Available printings (${printings.length})`));
    for (const p of printings) {
      list.appendChild(
        node("div", "result-line", `${p.set_name} (${p.set_code}) #${p.collector_number} · ${p.rarity}`)
      );
    }
    panel.appendChild(list);
  }
  panel.hidden = false;
}

$("scan-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  const file = $("scan-file").files[0];
  if (!file) {
    setStatus("scan-status", "Choose a card image before scanning.", "error");
    return;
  }
  if (!/\.(bmp|png|jpe?g|gif)$/i.test(file.name)) {
    setStatus("scan-status", "Unsupported file type. Use a BMP, JPEG, PNG or GIF image.", "error");
    return;
  }
  setStatus("scan-status", "Reading and analyzing image...", "pending");
  try {
    const buffer = await file.arrayBuffer();
    let binary = "";
    const bytes = new Uint8Array(buffer);
    for (let i = 0; i < bytes.length; i += 0x8000) {
      binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
    }
    const data = await api("/api/scan", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        filename: file.name,
        data_base64: btoa(binary),
        query: $("scan-query").checked,
        enable_collection: $("scan-collection").checked,
        debug: $("scan-debug").checked,
      }),
    });
    renderScan(data);
    showRaw("scan-raw-wrap", "scan-result", data);
    setStatus("scan-status", `Decision: ${data.decision}`, decisionKind(data.decision));
    refreshCollection();
    refreshLog();
  } catch (err) {
    hideRaw("scan-raw-wrap", "scan-result");
    const panel = $("scan-summary");
    clearNode(panel);
    panel.hidden = true;
    setStatus("scan-status", `Error: ${formatError(err.message)}`, "error");
    refreshLog();
  }
});

$("analyze-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  const name = $("card-name").value.trim();
  if (!name) {
    setStatus("analyze-status", "Enter a card name to analyze.", "error");
    return;
  }
  setStatus("analyze-status", "Analyzing card...", "pending");
  try {
    const data = await api(`/api/analyze?name=${encodeURIComponent(name)}`);
    renderAnalyze(data);
    showRaw("analyze-raw-wrap", "analyze-result", data);
    setStatus("analyze-status", `Analyzed ${data.name}`, "ok");
  } catch (err) {
    hideRaw("analyze-raw-wrap", "analyze-result");
    const panel = $("analyze-summary");
    clearNode(panel);
    panel.hidden = true;
    setStatus("analyze-status", `Error: ${formatError(err.message)}`, "error");
  }
});

async function removeCollection(cardName, cardSet) {
  setStatus("collection-status", `Removing ${cardName} (${cardSet})...`, "pending");
  try {
    await api(
      `/api/collection?card_name=${encodeURIComponent(cardName)}&set=${encodeURIComponent(cardSet)}`,
      { method: "DELETE" }
    );
    setStatus("collection-status", `Removed ${cardName} (${cardSet}).`, "ok");
    refreshCollection();
  } catch (err) {
    setStatus("collection-status", `Error: ${formatError(err.message)}`, "error");
  }
}

async function refreshCollection() {
  const box = $("collection-list");
  try {
    const data = await api("/api/collection");
    clearNode(box);
    if (!data.count) {
      box.appendChild(node("p", "empty", "No saved collection entries yet."));
      return;
    }
    for (const entry of data.entries) {
      const row = node("div", "card-row");
      const main = node("div", "row-main");
      main.appendChild(node("strong", null, entry.card_name));
      main.appendChild(
        node(
          "span",
          "row-meta",
          `(${entry.card_set}) · qty ${entry.quantity} · $${Number(entry.estimated_value || 0).toFixed(2)}`
        )
      );
      const remove = node("button", "btn-danger", `Remove ${entry.card_name} (${entry.card_set})`);
      remove.type = "button";
      remove.addEventListener("click", () => removeCollection(entry.card_name, entry.card_set));
      row.appendChild(main);
      row.appendChild(remove);
      box.appendChild(row);
    }
  } catch (err) {
    clearNode(box);
    box.appendChild(node("p", "empty", `Error: ${formatError(err.message)}`));
  }
}

$("collection-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  const cardName = $("col-name").value.trim();
  const cardSet = $("col-set").value.trim().toUpperCase();
  const quantity = Number($("col-qty").value);
  if (!cardName || !cardSet) {
    setStatus("collection-status", "Enter both a card name and a set code.", "error");
    return;
  }
  if (!Number.isInteger(quantity) || quantity < 0) {
    setStatus("collection-status", "Quantity must be a whole number that is zero or greater.", "error");
    return;
  }
  setStatus("collection-status", "Updating...", "pending");
  try {
    const data = await api("/api/collection/update", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ card_name: cardName, set: cardSet, quantity }),
    });
    setStatus(
      "collection-status",
      `Updated ${data.card_name} (${data.card_set}) to qty ${data.quantity} · $${Number(data.estimated_value || 0).toFixed(2)}.`,
      "ok"
    );
    refreshCollection();
  } catch (err) {
    setStatus("collection-status", `Error: ${formatError(err.message)}`, "error");
  }
});

async function refreshLog() {
  const box = $("log-list");
  try {
    const [data, stats] = await Promise.all([api("/api/log?limit=20"), api("/api/log/stats")]);
    const decisions = Object.entries(stats.byDecision || {})
      .map(([key, value]) => `${key} ${value}`)
      .join(", ");
    const confidence =
      stats.avgTopConfidence === null || stats.avgTopConfidence === undefined
        ? "n/a"
        : `${Math.round(Number(stats.avgTopConfidence) * 100)}%`;
    $("log-stats").textContent =
      `Total ${stats.total} · errors ${stats.errorCount} · avg top confidence ${confidence}` +
      (decisions ? ` · by decision: ${decisions}` : "");
    clearNode(box);
    if (!data.count) {
      box.appendChild(node("p", "empty", "No scans logged yet."));
      return;
    }
    for (const entry of data.entries) {
      const row = node("div", "log-row");
      const left = node("div", "row-main");
      left.appendChild(node("strong", null, `#${entry.seq}`));
      left.appendChild(chip(String(entry.decision || "unknown"), decisionKind(entry.decision)));
      left.appendChild(node("span", null, entry.matchedName || "-"));
      row.appendChild(left);
      const detail = [];
      if (entry.percentage !== undefined && entry.percentage !== null) {
        detail.push(`${Math.round(Number(entry.percentage) * 100)}%`);
      }
      if (entry.duration_ms !== undefined && entry.duration_ms !== null) detail.push(`${entry.duration_ms} ms`);
      if (entry.error) detail.push(entry.error);
      const right = node("span", "log-file", `${entry.filePath || ""}${detail.length ? " · " + detail.join(" · ") : ""}`);
      row.appendChild(right);
      box.appendChild(row);
    }
  } catch (err) {
    clearNode(box);
    box.appendChild(node("p", "empty", `Error: ${formatError(err.message)}`));
  }
}

function summaryCard(label, value) {
  const card = node("div", "summary-card");
  card.appendChild(node("p", "label", label));
  card.appendChild(node("p", "value", value === null || value === undefined || value === "" ? "-" : String(value)));
  return card;
}

async function refreshDiagnostics() {
  const summary = $("diag-summary");
  const provBox = $("prov-summary");
  try {
    const [data, provenance] = await Promise.all([
      api("/api/diagnostics?limit=5"),
      api("/api/provenance"),
    ]);
    $("diag-result").textContent = JSON.stringify(data, null, 2);
    clearNode(summary);
    clearNode(provBox);
    const app = data.application || {};
    summary.appendChild(summaryCard("Runtime", data.runtime));
    summary.appendChild(summaryCard("Version", app.version));
    summary.appendChild(summaryCard("Port", app.name));
    summary.appendChild(summaryCard("Name index", data.name_index ? `${data.name_index.uniqueNames} unique` : "-"));
    summary.appendChild(summaryCard("Operations shown", Array.isArray(data.operations) ? data.operations.length : "-"));
    summary.appendChild(summaryCard("Storage adapter", data.config ? data.config.storageAdapter : "-"));
    summary.appendChild(summaryCard("Data directory", data.databases ? data.databases.data_dir : "-"));

    const checks = node("ul", "check-list");
    for (const check of data.environment_checks || []) {
      const li = node("li");
      li.appendChild(chip(check.ok ? "pass" : "fail", check.ok ? "ok" : "error"));
      li.appendChild(node("strong", null, check.name));
      if (check.detail) li.appendChild(node("span", "detail", check.detail));
      checks.appendChild(li);
    }
    if (checks.childElementCount) {
      provBox.appendChild(node("h3", "section-subtitle", "Environment checks"));
      provBox.appendChild(checks);
    }

    const hashes = Array.isArray(provenance.fixture_hashes) ? provenance.fixture_hashes : [];
    const wrap = node("div", "table-wrap");
    const table = node("table", "prov-table");
    const caption = node("caption", null, `Provenance: ${provenance.count || 0} record(s), ${hashes.length} embedded fixture hash(es)`);
    table.appendChild(caption);
    const thead = node("thead");
    const hr = node("tr");
    for (const label of ["Fixture", "Bytes", "SHA-256"]) {
      const th = node("th", null, label);
      th.scope = "col";
      hr.appendChild(th);
    }
    thead.appendChild(hr);
    table.appendChild(thead);
    const tbody = node("tbody");
    for (const item of hashes) {
      const tr = node("tr");
      tr.appendChild(node("td", null, item.name));
      tr.appendChild(node("td", null, item.bytes));
      tr.appendChild(node("td", null, item.sha256));
      tbody.appendChild(tr);
    }
    table.appendChild(tbody);
    wrap.appendChild(table);
    const provDetails = node("details", "raw-wrap");
    provDetails.appendChild(node("summary", null, `Embedded fixture hashes (${hashes.length})`));
    provDetails.appendChild(wrap);
    provBox.appendChild(provDetails);
  } catch (err) {
    clearNode(summary);
    clearNode(provBox);
    $("diag-result").textContent = `Error: ${formatError(err.message)}`;
  }
}

$("refresh-collection").addEventListener("click", refreshCollection);
$("refresh-log").addEventListener("click", refreshLog);
$("refresh-diag").addEventListener("click", refreshDiagnostics);

loadNames();
refreshCollection();
refreshLog();
refreshDiagnostics();
