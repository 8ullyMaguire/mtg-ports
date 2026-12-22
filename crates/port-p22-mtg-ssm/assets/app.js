"use strict";

async function getJson(url, options) {
  const response = await fetch(url, options);
  const text = await response.text();
  let body;
  try {
    body = text ? JSON.parse(text) : {};
  } catch (err) {
    throw new Error("Invalid JSON response (" + response.status + "): " + text.slice(0, 200));
  }
  if (!response.ok) {
    throw new Error(body.error || ("HTTP " + response.status));
  }
  return body;
}

function el(id) {
  return document.getElementById(id);
}

function setText(id, value) {
  const node = el(id);
  if (node) node.textContent = value;
}

function td(text) {
  const cell = document.createElement("td");
  cell.textContent = text === null || text === undefined ? "" : String(text);
  return cell;
}

async function loadStatus() {
  try {
    const status = await getJson("/api/status");
    setText("stat-sets", status.sets);
    setText("stat-cards", status.cards);
    setText("stat-migrations", status.migrations);
    setText("stat-collections", status.collections);
    setText("stat-provenance", status.provenance_records);
  } catch (err) {
    setText("stat-sets", "error: " + err.message);
  }
}

function renderSearchResults(body) {
  setText("search-summary", body.count + " matching printing(s)");
  const tbody = el("search-results").querySelector("tbody");
  tbody.replaceChildren();
  for (const card of body.cards) {
    const row = document.createElement("tr");
    row.append(
      td(card.set_code),
      td(card.name),
      td(card.collector_number),
      td(card.layout),
      td(card.prices && card.prices.usd !== null ? Number(card.prices.usd).toFixed(2) : "—"),
      td(card.prices && card.prices.usd_foil !== null ? Number(card.prices.usd_foil).toFixed(2) : "—")
    );
    tbody.append(row);
  }
}

async function runSearch(event) {
  event.preventDefault();
  const form = el("search-form");
  const params = new URLSearchParams();
  for (const key of ["q", "set", "set_type", "layout"]) {
    const value = form.elements[key].value.trim();
    if (value) params.set(key, value);
  }
  try {
    const body = await getJson("/api/cards?" + params.toString());
    renderSearchResults(body);
  } catch (err) {
    setText("search-summary", "error: " + err.message);
  }
}

function renderCollectionSummary(summary) {
  const box = el("collection-summary");
  box.replaceChildren();
  const line = document.createElement("p");
  line.className = "good";
  line.textContent =
    "Collection " + (summary.name || "draft") + ": " + summary.total_cards +
    " card(s), " + summary.unique + " unique, USD " + Number(summary.value_usd).toFixed(2);
  box.append(line);
}

async function saveCollection(event) {
  event.preventDefault();
  const name = el("collection-name").value.trim();
  const csv = el("collection-csv").value;
  if (!name) {
    el("collection-summary").textContent = "error: collection name is required";
    return;
  }
  try {
    const body = await getJson("/api/collections", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name: name, csv: csv }),
    });
    renderCollectionSummary(body);
    await loadCollections();
    await loadStatus();
  } catch (err) {
    el("collection-summary").textContent = "error: " + err.message;
  }
}

async function showValue() {
  const csv = el("collection-csv").value;
  const name = el("collection-name").value.trim();
  try {
    const payload = { csv: csv };
    if (name) payload.name = name;
    const summary = await getJson("/api/collection/value", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(payload),
    });
    renderCollectionSummary(summary);
  } catch (err) {
    el("collection-summary").textContent = "error: " + err.message;
  }
}

function link(text, href, download) {
  const a = document.createElement("a");
  a.textContent = text;
  a.href = href;
  if (download) a.download = download;
  return a;
}

async function loadCollections() {
  const tbody = el("collections-table").querySelector("tbody");
  try {
    const body = await getJson("/api/collections");
    tbody.replaceChildren();
    for (const coll of body.collections) {
      const row = document.createElement("tr");
      const actions = document.createElement("td");
      const del = document.createElement("button");
      del.type = "button";
      del.textContent = "Delete";
      del.addEventListener("click", async () => {
        if (!window.confirm("Delete collection " + coll.name + "?")) return;
        try {
          await getJson("/api/collections/" + encodeURIComponent(coll.name), { method: "DELETE" });
          await loadCollections();
          await loadStatus();
        } catch (err) {
          el("collection-summary").textContent = "error: " + err.message;
        }
      });
      actions.append(del);
      const exports = document.createElement("td");
      const base = "/api/collections/" + encodeURIComponent(coll.name) + "/export?dialect=";
      exports.append(
        link("CSV", base + "csv", coll.name + ".csv"),
        document.createTextNode(" · "),
        link("terse", base + "terse", coll.name + ".terse.csv"),
        document.createTextNode(" · "),
        link("XLSX", base + "xlsx", coll.name + ".xlsx")
      );
      row.append(td(coll.name), td(coll.nonfoil), td(coll.foil), exports, actions);
      tbody.append(row);
    }
  } catch (err) {
    el("collection-summary").textContent = "error: " + err.message;
  }
}

async function runDiff(event) {
  event.preventDefault();
  const left = el("left-csv").value;
  const right = el("right-csv").value;
  try {
    const body = await getJson("/api/collection/diff", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ left_csv: left, right_csv: right }),
    });
    el("diff-output").textContent = JSON.stringify(body, null, 2);
  } catch (err) {
    el("diff-output").textContent = "error: " + err.message;
  }
}

async function loadProvenance() {
  try {
    const body = await getJson("/api/provenance");
    el("provenance-output").textContent = JSON.stringify(body, null, 2);
  } catch (err) {
    el("provenance-output").textContent = "error: " + err.message;
  }
}

document.addEventListener("DOMContentLoaded", () => {
  el("search-form").addEventListener("submit", runSearch);
  el("collection-form").addEventListener("submit", saveCollection);
  el("value-btn").addEventListener("click", showValue);
  el("refresh-collections").addEventListener("click", loadCollections);
  el("diff-form").addEventListener("submit", runDiff);
  el("load-provenance").addEventListener("click", loadProvenance);
  loadStatus();
  loadCollections();
});
