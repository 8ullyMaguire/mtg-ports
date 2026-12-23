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
    let message = "HTTP " + response.status;
    if (typeof body.error === "string") message = body.error;
    else if (body.error && typeof body.error.message === "string") message = body.error.message;
    else if (body.message) message = String(body.message);
    throw new Error(message);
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

function make(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined && text !== null) node.textContent = String(text);
  return node;
}

function usd(value) {
  if (value === null || value === undefined || value === "") return "—";
  const number = Number(value);
  if (!Number.isFinite(number)) return String(value);
  return "$" + number.toFixed(2);
}

function plural(count, singular, pluralForm) {
  return Number(count) + " " + (Number(count) === 1 ? singular : pluralForm);
}

function setBusy(form, busy) {
  if (!form) return;
  form.setAttribute("aria-busy", busy ? "true" : "false");
  for (const button of form.querySelectorAll("button")) {
    button.disabled = busy;
  }
}

function emptyRow(tbody, colspan, message) {
  tbody.replaceChildren();
  const row = document.createElement("tr");
  row.className = "empty-row";
  const cell = make("td", null, message);
  cell.colSpan = colspan;
  row.append(cell);
  tbody.append(row);
}

function buildTable(captionText, headers, rows) {
  const wrap = make("div", "table-wrap");
  const table = document.createElement("table");
  const caption = make("caption", "sr-only", captionText);
  table.append(caption);
  const thead = document.createElement("thead");
  const headRow = document.createElement("tr");
  for (const header of headers) {
    const th = document.createElement("th");
    th.scope = "col";
    if (typeof header === "string") {
      th.textContent = header;
    } else {
      th.textContent = header.label;
      if (header.num) th.className = "num";
    }
    headRow.append(th);
  }
  thead.append(headRow);
  table.append(thead);
  const tbody = document.createElement("tbody");
  for (const row of rows) {
    const tr = document.createElement("tr");
    for (const cell of row) {
      if (cell instanceof Node) {
        const holder = document.createElement("td");
        holder.append(cell);
        tr.append(holder);
      } else if (cell && typeof cell === "object") {
        tr.append(make("td", cell.className || null, cell.text === undefined ? "" : cell.text));
      } else {
        tr.append(make("td", null, cell === null || cell === undefined ? "" : cell));
      }
    }
    tbody.append(tr);
  }
  table.append(tbody);
  wrap.append(table);
  return wrap;
}

async function loadStatus() {
  try {
    const status = await getJson("/api/status");
    setText("stat-sets", status.sets);
    setText("stat-cards", status.cards);
    setText("stat-migrations", status.migrations);
    setText("stat-collections", status.collections);
    setText("stat-provenance", status.provenance_records);
    setText("status-error", "");
  } catch (err) {
    setText("stat-sets", "—");
    setText("stat-cards", "—");
    setText("stat-migrations", "—");
    setText("stat-collections", "—");
    setText("stat-provenance", "—");
    setText("status-error", "Could not load catalog status: " + err.message);
  }
}

async function loadSets() {
  const tbody = el("sets-table").querySelector("tbody");
  try {
    const body = await getJson("/api/sets");
    const sets = body.sets || [];
    setText("sets-count", "(" + body.count + " sets / " + body.cards + " cards after default filters)");
    const datalist = el("set-codes");
    datalist.replaceChildren();
    for (const set of sets) {
      const option = document.createElement("option");
      option.value = String(set.set_code || set.code || "").toLowerCase();
      option.label = set.name + " (" + String(set.code || "") + ")";
      datalist.append(option);
    }
    const typeSelect = el("search-type");
    const previousType = typeSelect.value;
    const types = [...new Set(sets.map((set) => set.set_type).filter(Boolean))].sort();
    typeSelect.replaceChildren(make("option", null, "Any set type"));
    typeSelect.firstChild.value = "";
    for (const type of types) {
      const option = make("option", null, type);
      option.value = type;
      typeSelect.append(option);
    }
    if ([...typeSelect.options].some((option) => option.value === previousType)) {
      typeSelect.value = previousType;
    }
    if (!sets.length) {
      emptyRow(tbody, 5, "No sets match the current catalog filter.");
      return;
    }
    tbody.replaceChildren();
    for (const set of sets) {
      const row = document.createElement("tr");
      row.append(
        make("td", "code", set.code),
        make("td", null, set.name),
        make("td", null, set.set_type),
        make("td", null, set.released_at || "—"),
        make("td", "num", set.cards !== undefined ? set.cards : (set.card_count || 0))
      );
      tbody.append(row);
    }
  } catch (err) {
    setText("sets-count", "(unavailable)");
    emptyRow(tbody, 5, "Could not load catalog sets: " + err.message);
  }
}

function renderSearchResults(body, collection) {
  const tbody = el("search-results").querySelector("tbody");
  const summary = el("search-summary");
  const cards = body.cards || [];
  const suffix = collection ? " in " + collection : "";
  summary.className = "muted";
  summary.textContent = plural(body.count, "matching printing", "matching printings") + suffix;
  if (!cards.length) {
    emptyRow(tbody, 8, "No printings matched. Try a shorter keyword, clear a filter, or leave the collection filter on All catalog cards.");
    return;
  }
  tbody.replaceChildren();
  for (const card of cards) {
    const row = document.createElement("tr");
    const ownedCount = card.have !== undefined ? card.have : "—";
    const ownedValue = card.have !== undefined ? usd(card.value_usd) : "—";
    row.append(
      make("td", "code", card.set_code || card.set),
      make("td", null, card.name),
      make("td", "code", card.collector_number),
      make("td", null, card.layout),
      make("td", "num", usd(card.prices && card.prices.usd)),
      make("td", "num", usd(card.prices && card.prices.usd_foil)),
      make("td", "num", ownedCount),
      make("td", "num", ownedValue)
    );
    tbody.append(row);
  }
}

async function runSearch(event) {
  event.preventDefault();
  const form = el("search-form");
  const params = new URLSearchParams();
  for (const key of ["q", "set", "set_type", "layout", "collection"]) {
    const field = form.elements[key];
    if (!field) continue;
    const value = field.value.trim();
    if (value) params.set(key, value);
  }
  const collection = params.get("collection") || "";
  const summary = el("search-summary");
  summary.className = "muted";
  summary.textContent = "Searching…";
  setBusy(form, true);
  try {
    const body = await getJson("/api/query?" + params.toString());
    renderSearchResults(body, collection);
  } catch (err) {
    emptyRow(
      el("search-results").querySelector("tbody"),
      8,
      "Search failed: " + err.message
    );
    summary.className = "error";
    summary.textContent = "Error: " + err.message;
  } finally {
    setBusy(form, false);
  }
}

function clearSearchState() {
  emptyRow(
    el("search-results").querySelector("tbody"),
    8,
    "Run a search to see matching printings."
  );
  const summary = el("search-summary");
  summary.className = "muted";
  summary.textContent = "";
}

function renderCollectionMessage(message, isError) {
  const box = el("collection-summary");
  box.replaceChildren(make("p", isError ? "error" : "good", message));
}

function showCollectionError(message) {
  renderCollectionMessage("Error: " + message, true);
}

function renderSummary(summary) {
  const box = el("collection-summary");
  box.replaceChildren();
  const name = summary.name || summary.collection || "Draft collection";
  const line = document.createElement("p");
  line.className = "summary-line";
  const strong = document.createElement("strong");
  strong.textContent = name;
  line.append(
    strong,
    document.createTextNode(
      " — " + plural(summary.total_cards || 0, "card", "cards") + ", " +
      Number(summary.unique || 0) + " unique, " + usd(summary.value_usd)
    )
  );
  box.append(line);

  const chips = document.createElement("ul");
  chips.className = "summary-chips";
  for (const chip of [
    ["Cards", summary.total_cards || 0],
    ["Unique", summary.unique || 0],
    ["Nonfoil", summary.nonfoil || 0],
    ["Foil", summary.foil || 0],
    ["Value USD", usd(summary.value_usd)],
    ["Sets with cards", summary.sets_with_cards || 0]
  ]) {
    const li = document.createElement("li");
    li.textContent = chip[0] + ": " + chip[1];
    chips.append(li);
  }
  box.append(chips);

  const bySet = (summary.by_set || []).filter((row) => Number(row.have || 0) > 0);
  if (bySet.length) {
    box.append(make("p", "subhead", "Per-set breakdown"));
    const rows = bySet.map((row) => [
      { text: row.code, className: "code" },
      row.name,
      { text: row.have, className: "num" },
      { text: row.nonfoil, className: "num" },
      { text: row.foil, className: "num" },
      { text: row.playsets, className: "num" },
      { text: row.extras, className: "num" },
      { text: usd(row.value_usd), className: "num" }
    ]);
    box.append(
      buildTable(
        "Owned cards grouped by set",
        ["Set", "Name", "Have", "Nonfoil", "Foil", "Playsets", "Extras", { label: "Value USD", num: true }],
        rows
      )
    );
  } else {
    box.append(make("p", "muted", "No owned cards in this collection yet."));
  }

  const items = summary.items || [];
  if (items.length) {
    const details = document.createElement("details");
    const summaryNode = make("summary", null, "Card values (" + items.length + ")");
    details.append(summaryNode);
    const rows = items.map((item) => [
      { text: item.set, className: "code" },
      item.name,
      { text: item.collector_number, className: "code" },
      { text: item.nonfoil, className: "num" },
      { text: item.foil, className: "num" },
      { text: usd(item.value_usd), className: "num" }
    ]);
    details.append(
      buildTable(
        "Value of each owned printing",
        ["Set", "Name", "Number", "Nonfoil", "Foil", { label: "Value USD", num: true }],
        rows
      )
    );
    box.append(details);
  }
}

async function saveCollection(event) {
  event.preventDefault();
  const form = el("collection-form");
  const nameInput = el("collection-name");
  const name = nameInput.value.trim();
  const csv = el("collection-csv").value;
  if (!name) {
    nameInput.setAttribute("aria-invalid", "true");
    showCollectionError("collection name is required");
    nameInput.focus();
    return;
  }
  nameInput.removeAttribute("aria-invalid");
  setBusy(form, true);
  try {
    const payload = { name: name };
    if (csv.trim()) payload.csv = csv;
    const body = await getJson("/api/collections", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(payload)
    });
    renderSummary(body);
    await Promise.all([loadCollections(), loadStatus()]);
  } catch (err) {
    showCollectionError(err.message);
  } finally {
    setBusy(form, false);
  }
}

async function showValue() {
  const csv = el("collection-csv").value;
  const name = el("collection-name").value.trim();
  const button = el("value-btn");
  if (!csv.trim() && !name) {
    showCollectionError("paste a collection CSV or enter a saved collection name");
    el("collection-csv").focus();
    return;
  }
  button.disabled = true;
  try {
    const payload = csv.trim() ? { csv: csv } : { name: name };
    if (name) payload.name = name;
    const summary = await getJson("/api/collection/value", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(payload)
    });
    renderSummary(summary);
  } catch (err) {
    showCollectionError(err.message);
  } finally {
    button.disabled = false;
  }
}

function fillCollectionSelect(select, collections, placeholder, keep) {
  if (!select) return;
  const current = keep !== undefined ? keep : select.value;
  select.replaceChildren();
  const first = document.createElement("option");
  first.value = "";
  first.textContent = placeholder;
  select.append(first);
  for (const item of collections) {
    const option = document.createElement("option");
    option.value = item.name;
    option.textContent = item.name + " (" + (Number(item.nonfoil || 0) + Number(item.foil || 0)) + " cards)";
    select.append(option);
  }
  if ([...select.options].some((option) => option.value === current)) {
    select.value = current;
  } else {
    select.value = "";
  }
}

async function deleteCollection(name) {
  if (!window.confirm("Delete collection " + name + "?")) return;
  try {
    await getJson("/api/collections/" + encodeURIComponent(name), { method: "DELETE" });
    renderCollectionMessage("Deleted collection " + name + ".", false);
    if (el("search-collection").value === name) {
      el("search-collection").value = "";
    }
    await Promise.all([loadCollections(), loadStatus()]);
  } catch (err) {
    showCollectionError(err.message);
  }
}

async function inspectCollection(name) {
  try {
    const summary = await getJson("/api/collections/" + encodeURIComponent(name));
    renderSummary(summary);
    el("collection-summary").scrollIntoView({ block: "nearest" });
  } catch (err) {
    showCollectionError(err.message);
  }
}

function exportLinks(name) {
  const holder = document.createElement("div");
  holder.className = "action-links";
  const base = "/api/collections/" + encodeURIComponent(name) + "/export?dialect=";
  for (const [label, dialect, filename] of [
    ["CSV", "csv", name + ".csv"],
    ["terse", "terse", name + ".terse.csv"],
    ["XLSX", "xlsx", name + ".xlsx"]
  ]) {
    const a = document.createElement("a");
    a.textContent = label;
    a.href = base + dialect;
    a.download = filename;
    a.setAttribute("aria-label", "Export " + name + " as " + label);
    holder.append(a);
  }
  return holder;
}

async function loadCollections() {
  const tbody = el("collections-table").querySelector("tbody");
  const searchSelect = el("search-collection");
  const mergeSelect = el("merge-target");
  const searchKeep = searchSelect.value;
  const mergeKeep = mergeSelect.value;
  try {
    const body = await getJson("/api/collections");
    const collections = body.collections || [];
    fillCollectionSelect(searchSelect, collections, "All catalog cards", searchKeep);
    fillCollectionSelect(mergeSelect, collections, "Save a collection first", mergeKeep);
    const noCollections = collections.length === 0;
    mergeSelect.disabled = noCollections;
    const mergeButton = el("merge-form").querySelector("button[type=submit]");
    if (mergeButton) mergeButton.disabled = noCollections;
    if (noCollections) {
      emptyRow(tbody, 6, "No saved collections yet. Paste a CSV above and save one.");
      return;
    }
    tbody.replaceChildren();
    for (const coll of collections) {
      const row = document.createElement("tr");
      const total = Number(coll.nonfoil || 0) + Number(coll.foil || 0);
      const actions = document.createElement("div");
      actions.className = "action-row";
      const inspect = make("button", "btn-secondary", "Inspect");
      inspect.type = "button";
      inspect.setAttribute("aria-label", "Inspect collection " + coll.name);
      inspect.addEventListener("click", () => inspectCollection(coll.name));
      const del = make("button", "btn-danger", "Delete");
      del.type = "button";
      del.setAttribute("aria-label", "Delete collection " + coll.name);
      del.addEventListener("click", () => deleteCollection(coll.name));
      actions.append(inspect, del);
      row.append(
        make("td", null, coll.name),
        make("td", "num", total),
        make("td", "num", coll.nonfoil),
        make("td", "num", coll.foil)
      );
      const exportsCell = document.createElement("td");
      exportsCell.append(exportLinks(coll.name));
      const actionsCell = document.createElement("td");
      actionsCell.append(actions);
      row.append(exportsCell, actionsCell);
      tbody.append(row);
    }
  } catch (err) {
    emptyRow(tbody, 6, "Could not load saved collections: " + err.message);
  }
}

async function mergeCollection(event) {
  event.preventDefault();
  const form = el("merge-form");
  const target = el("merge-target").value;
  const csv = el("merge-csv").value;
  if (!target) {
    showCollectionError("save a collection before merging into it");
    el("merge-target").focus();
    return;
  }
  if (!csv.trim()) {
    showCollectionError("paste a CSV to merge");
    el("merge-csv").focus();
    return;
  }
  setBusy(form, true);
  try {
    const summary = await getJson(
      "/api/collections/" + encodeURIComponent(target) + "/merge",
      {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ csv: csv })
      }
    );
    renderSummary(summary);
    el("merge-csv").value = "";
    await Promise.all([loadCollections(), loadStatus()]);
  } catch (err) {
    showCollectionError(err.message);
  } finally {
    setBusy(form, false);
  }
}

async function runDiff(event) {
  event.preventDefault();
  const form = el("diff-form");
  const left = el("left-csv").value;
  const right = el("right-csv").value;
  const output = el("diff-output");
  const summary = el("diff-summary");
  summary.className = "muted";
  summary.textContent = "Diffing…";
  setBusy(form, true);
  try {
    const body = await getJson("/api/collection/diff", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ left_csv: left, right_csv: right })
    });
    output.replaceChildren();
    const ids = Object.keys(body.counts || {});
    summary.textContent = plural(body.count, "card differs", "cards differ");
    if (!ids.length) {
      output.append(make("p", "muted", "No count differences between the two collections."));
    } else {
      const details = ids.length <= 50
        ? await Promise.all(ids.map((id) => getJson("/api/cards/" + encodeURIComponent(id)).catch(() => null)))
        : ids.map(() => null);
      const rows = ids.map((id, index) => {
        const delta = body.counts[id];
        const card = details[index];
        const holder = document.createElement("div");
        if (card) {
          holder.append(document.createTextNode(card.name));
          holder.append(make("span", "raw-id", card.set_code + " " + card.collector_number + " · " + id));
        } else {
          holder.append(make("span", "raw-id", id));
        }
        return [
          holder,
          { text: delta.nonfoil, className: "num" },
          { text: delta.foil, className: "num" }
        ];
      });
      output.append(
        buildTable(
          "Cards with differing counts",
          ["Card", { label: "Nonfoil Δ", num: true }, { label: "Foil Δ", num: true }],
          rows
        )
      );
    }
    const raw = document.createElement("details");
    raw.append(make("summary", null, "Raw diff JSON"));
    const pre = document.createElement("pre");
    pre.textContent = JSON.stringify(body, null, 2);
    raw.append(pre);
    output.append(raw);
  } catch (err) {
    output.replaceChildren(make("p", "error", "Error: " + err.message));
    summary.className = "error";
    summary.textContent = "Error: " + err.message;
  } finally {
    setBusy(form, false);
  }
}

async function loadProvenance() {
  const output = el("provenance-output");
  const button = el("load-provenance");
  button.disabled = true;
  output.replaceChildren(make("p", "muted", "Loading provenance…"));
  try {
    const body = await getJson("/api/provenance");
    output.replaceChildren();
    const imports = body.imports || [];
    output.append(
      make(
        "p",
        null,
        plural(body.count, "provenance record", "provenance records") + ", " +
        plural(imports.length, "import", "imports") + " in " + (body.file || "provenance.jsonl")
      )
    );
    const rows = imports.map((item) => {
      const sha = String(item.sha256 || "");
      const short = sha ? sha.slice(0, 16) + "…" : "—";
      const code = make("code", null, short);
      code.title = sha;
      return [
        item.kind,
        item.source,
        code,
        { text: item.bytes, className: "num" },
        item.created_at
      ];
    });
    if (rows.length) {
      output.append(
        buildTable(
          "Recorded imports with SHA-256 digests",
          ["Kind", "Source", "SHA-256", { label: "Bytes", num: true }, "Created"],
          rows
        )
      );
    } else {
      output.append(make("p", "muted", "No imports recorded yet."));
    }
    const raw = document.createElement("details");
    raw.append(make("summary", null, "Raw provenance records"));
    const pre = document.createElement("pre");
    pre.textContent = JSON.stringify(body.records || [], null, 2);
    raw.append(pre);
    output.append(raw);
  } catch (err) {
    output.replaceChildren(make("p", "error", "Error: " + err.message));
  } finally {
    button.disabled = false;
  }
}

document.addEventListener("DOMContentLoaded", () => {
  el("search-form").addEventListener("submit", runSearch);
  el("search-form").addEventListener("reset", () => window.setTimeout(clearSearchState, 0));
  el("collection-form").addEventListener("submit", saveCollection);
  el("value-btn").addEventListener("click", showValue);
  el("refresh-collections").addEventListener("click", () => Promise.all([loadCollections(), loadStatus()]));
  el("merge-form").addEventListener("submit", mergeCollection);
  el("diff-form").addEventListener("submit", runDiff);
  el("load-provenance").addEventListener("click", loadProvenance);
  loadStatus();
  loadSets();
  loadCollections();
});
