"use strict";

const $ = (id) => document.getElementById(id);

function setStatus(id, text) {
  const el = $(id);
  if (el) el.textContent = text;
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

async function loadNames() {
  try {
    const data = await api("/api/names");
    const list = $("card-names");
    list.innerHTML = "";
    for (const name of data.names || []) {
      const option = document.createElement("option");
      option.value = name;
      list.appendChild(option);
    }
  } catch (err) {
    console.warn("names load failed", err);
  }
}

$("scan-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  const file = $("scan-file").files[0];
  if (!file) return;
  setStatus("scan-status", "Reading and analyzing image...");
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
      body: JSON.stringify({ filename: file.name, data_base64: btoa(binary) }),
    });
    $("scan-result").textContent = JSON.stringify(data, null, 2);
    setStatus("scan-status", `Decision: ${data.decision}`);
    refreshCollection();
    refreshLog();
  } catch (err) {
    setStatus("scan-status", `Error: ${err.message}`);
  }
});

$("analyze-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  const name = $("card-name").value.trim();
  if (!name) return;
  setStatus("analyze-status", "Analyzing card...");
  try {
    const data = await api(`/api/analyze?name=${encodeURIComponent(name)}`);
    $("analyze-result").textContent = JSON.stringify(data, null, 2);
    setStatus("analyze-status", `Analyzed ${data.name}`);
  } catch (err) {
    setStatus("analyze-status", `Error: ${err.message}`);
  }
});

async function refreshCollection() {
  try {
    const data = await api("/api/collection");
    const box = $("collection-list");
    box.innerHTML = "";
    if (!data.count) {
      box.textContent = "No saved collection entries yet.";
      return;
    }
    for (const entry of data.entries) {
      const row = document.createElement("div");
      row.className = "card-row";
      row.innerHTML = `<span><strong>${entry.card_name}</strong> (${entry.card_set})</span><span>qty ${entry.quantity} · $${entry.estimated_value.toFixed(2)}</span>`;
      box.appendChild(row);
    }
  } catch (err) {
    $("collection-list").textContent = `Error: ${err.message}`;
  }
}

$("collection-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  setStatus("collection-status", "Updating...");
  try {
    await api("/api/collection/update", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        card_name: $("col-name").value.trim(),
        set: $("col-set").value.trim().toUpperCase(),
        quantity: Number($("col-qty").value),
      }),
    });
    setStatus("collection-status", "Updated.");
    refreshCollection();
  } catch (err) {
    setStatus("collection-status", `Error: ${err.message}`);
  }
});

async function refreshLog() {
  try {
    const data = await api("/api/log?limit=20");
    const box = $("log-list");
    box.innerHTML = "";
    if (!data.count) {
      box.textContent = "No scans logged yet.";
      return;
    }
    for (const entry of data.entries) {
      const row = document.createElement("div");
      row.className = "log-row";
      row.innerHTML = `<span>#${entry.seq} ${entry.decision}</span><span>${entry.matchedName || "-"} · ${entry.filePath}</span>`;
      box.appendChild(row);
    }
  } catch (err) {
    $("log-list").textContent = `Error: ${err.message}`;
  }
}

async function refreshDiagnostics() {
  try {
    const data = await api("/api/diagnostics?limit=5");
    $("diag-result").textContent = JSON.stringify(data, null, 2);
  } catch (err) {
    $("diag-result").textContent = `Error: ${err.message}`;
  }
}

$("refresh-collection").addEventListener("click", refreshCollection);
$("refresh-log").addEventListener("click", refreshLog);
$("refresh-diag").addEventListener("click", refreshDiagnostics);

loadNames();
refreshCollection();
refreshLog();
refreshDiagnostics();
