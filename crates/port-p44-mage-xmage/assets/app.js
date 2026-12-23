"use strict";

const $ = (id) => document.getElementById(id);

function el(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined && text !== null) node.textContent = String(text);
  return node;
}

function clear(node) {
  while (node.firstChild) node.removeChild(node.firstChild);
}

async function api(path, options) {
  const res = await fetch(path, options);
  const body = await res.json().catch(() => ({}));
  if (!res.ok) {
    const detail = body.detail || body.error || res.statusText;
    const error = new Error(detail);
    error.code = body.error || "";
    throw error;
  }
  return body;
}

function setMessage(node, text, isError) {
  if (!node) return;
  node.textContent = text || "";
  node.classList.toggle("error", Boolean(isError));
}

function showValue(value) {
  if (typeof value === "string") return value;
  return JSON.stringify(value, null, 2);
}

function badge(text) {
  return el("span", `badge badge-${text}`, text.replace(/_/g, " "));
}

function caseTable(cases, kind) {
  const wrap = el("div", "table-wrap");
  const table = el("table", "case-table");
  const caption = el("caption", "visually-hidden", kind === "compare" ? "Case comparison results" : "Snapshot cases");
  table.appendChild(caption);
  const head = el("tr");
  const columns = kind === "compare"
    ? ["Case", "Surface", "Status", "Difference"]
    : ["Case", "Surface", kind === "oracle" ? "Expected" : "Actual", "Notes"];
  for (const label of columns) {
    const th = el("th", null, label);
    th.scope = "col";
    head.appendChild(th);
  }
  const thead = el("thead");
  thead.appendChild(head);
  table.appendChild(thead);
  const tbody = el("tbody");
  for (const item of cases || []) {
    const row = el("tr");
    const tdId = el("td");
    tdId.appendChild(el("code", null, item.id));
    row.appendChild(tdId);
    row.appendChild(el("td", null, item.surface));
    if (kind === "compare") {
      const tdStatus = el("td");
      tdStatus.appendChild(badge(item.status));
      row.appendChild(tdStatus);
      const tdDiff = el("td");
      const diffs = item.diff || [];
      if (diffs.length) {
        const list = el("ul", "diff");
        for (const d of diffs) list.appendChild(el("li", null, d));
        tdDiff.appendChild(list);
      } else if (item.status === "match") {
        tdDiff.appendChild(el("span", "muted", "No differences."));
      }
      if (item.status !== "match") {
        const detail = el("details");
        detail.appendChild(el("summary", null, "Expected vs actual"));
        detail.appendChild(el("pre", null, `expected: ${item.expected === undefined ? "(none)" : showValue(item.expected)}\nactual:   ${item.actual === undefined ? "(none)" : showValue(item.actual)}`));
        tdDiff.appendChild(detail);
      }
      row.appendChild(tdDiff);
    } else {
      const tdValue = el("td");
      tdValue.appendChild(el("pre", null, showValue(item[kind === "oracle" ? "expected" : "actual"])));
      row.appendChild(tdValue);
      row.appendChild(el("td", null, item.notes || ""));
    }
    tbody.appendChild(row);
  }
  table.appendChild(tbody);
  wrap.appendChild(table);
  return wrap;
}

function renderComparison(container, report) {
  clear(container);
  const head = el("p", "result-head");
  head.appendChild(badge(report.verdict));
  head.appendChild(document.createTextNode(` Comparison #${report.id} — oracle ${report.oracle.id} "${report.oracle.name}" vs engine ${report.engine.id} "${report.engine.name}"`));
  container.appendChild(head);
  const counts = report.counts || {};
  container.appendChild(
    el(
      "p",
      "counts",
      `total=${counts.total ?? 0} match=${counts.match_count ?? 0} mismatch=${counts.mismatch_count ?? 0} missing_engine=${counts.missing_engine_count ?? 0} extra_engine=${counts.extra_engine_count ?? 0} surface=${report.surface}`
    )
  );
  container.appendChild(caseTable(report.cases || [], "compare"));
  const raw = el("details");
  raw.appendChild(el("summary", null, "Raw JSON"));
  raw.appendChild(el("pre", null, JSON.stringify(report, null, 2)));
  container.appendChild(raw);
}

function historyReport(comparison) {
  const report = comparison.report || {};
  const box = el("div");
  const counts = el(
    "p",
    "counts",
    `total=${comparison.total_count} match=${comparison.match_count} mismatch=${comparison.mismatch_count} missing_engine=${comparison.missing_count} extra_engine=${comparison.extra_count}${comparison.created_at ? ` · ${comparison.created_at}` : ""}`
  );
  box.appendChild(counts);
  if (Array.isArray(report.cases)) {
    box.appendChild(caseTable(report.cases, "compare"));
  } else {
    box.appendChild(el("p", "muted", "No case report stored for this comparison."));
  }
  return box;
}

function renderSnapshots(listId, snapshots, kind, emptyText) {
  const list = $(listId);
  clear(list);
  if (!snapshots || snapshots.length === 0) {
    const li = el("li", "muted", emptyText);
    list.appendChild(li);
    return;
  }
  for (const snapshot of snapshots) {
    const li = el("li");
    const details = el("details");
    const summary = el("summary");
    summary.appendChild(el("span", null, `#${snapshot.id} ${snapshot.name}`));
    summary.appendChild(el("span", "muted", ` — ${snapshot.case_count} cases, ${snapshot.sha256.slice(0, 12)}…`));
    details.appendChild(summary);
    const body = el("div");
    body.appendChild(el("p", "muted", "Expand to load the stored cases."));
    details.appendChild(body);
    details.addEventListener("toggle", async () => {
      if (!details.open || details.dataset.loaded === "1") return;
      details.dataset.loaded = "1";
      clear(body);
      body.appendChild(el("p", "muted", "Loading cases…"));
      try {
        const full = await api(`/api/${kind}/${snapshot.id}`);
        clear(body);
        body.appendChild(caseTable(full.cases || [], kind));
        const raw = el("details");
        raw.appendChild(el("summary", null, "Raw snapshot"));
        raw.appendChild(el("pre", null, showValue(full)));
        body.appendChild(raw);
      } catch (err) {
        details.dataset.loaded = "";
        clear(body);
        body.appendChild(el("p", "error", `Could not load snapshot: ${err.message}`));
      }
    });
    li.appendChild(details);
    list.appendChild(li);
  }
}

function renderComparisons(comparisons) {
  const list = $("comparison-list");
  clear(list);
  if (!comparisons || comparisons.length === 0) {
    list.appendChild(el("li", "muted", "No comparisons yet."));
    return;
  }
  for (const comparison of comparisons) {
    const li = el("li");
    const details = el("details");
    details.appendChild(
      el(
        "summary",
        null,
        `#${comparison.id} oracle=${comparison.oracle_id} engine=${comparison.engine_id} ${comparison.surface}: ${comparison.verdict} (match=${comparison.match_count} mismatch=${comparison.mismatch_count} missing=${comparison.missing_count} extra=${comparison.extra_count})`
      )
    );
    const body = el("div");
    let rendered = false;
    details.addEventListener("toggle", () => {
      if (details.open && !rendered) {
        body.appendChild(historyReport(comparison));
        rendered = true;
      }
    });
    details.appendChild(body);
    li.appendChild(details);
    list.appendChild(li);
  }
}

function renderStatus(status) {
  const box = $("status");
  clear(box);
  const dl = el("dl", "stats");
  const rows = [
    ["Port", status.port],
    ["Runtime", status.runtime],
    ["Version", status.version],
    ["Oracle snapshots", status.counts.oracle_snapshots],
    ["Engine snapshots", status.counts.engine_snapshots],
    ["Comparisons", status.counts.comparisons],
    ["Reference only", String(status.reference_only)],
  ];
  for (const [label, value] of rows) {
    const item = el("div");
    item.appendChild(el("dt", null, label));
    item.appendChild(el("dd", null, value));
    dl.appendChild(item);
  }
  box.appendChild(dl);
}

function renderProvenance(entries) {
  const list = $("provenance-list");
  clear(list);
  if (!entries || entries.length === 0) {
    list.appendChild(el("li", "muted", "No provenance entries yet."));
    return;
  }
  for (const entry of entries) {
    const li = el("li");
    li.appendChild(el("span", null, entry.source));
    li.appendChild(el("span", "sha", entry.sha256));
    li.appendChild(el("span", "muted", `${entry.bytes} bytes`));
    list.appendChild(li);
  }
}

function renderBlocked(contracts) {
  const blocked = $("blocked");
  clear(blocked);
  for (const b of contracts.blocked_inputs || []) {
    const li = el("li");
    li.appendChild(el("strong", null, b.row));
    li.appendChild(document.createTextNode(`: ${b.missing}`));
    blocked.appendChild(li);
  }
}

function markLoadFailure() {
  for (const id of ["oracle-list", "engine-list", "comparison-list", "provenance-list"]) {
    const node = $(id);
    if (node && node.textContent.includes("Loading")) {
      clear(node);
      node.appendChild(el("li", "error", "Could not load this list. Use Refresh to retry."));
    }
  }
}

async function refresh() {
  try {
    const [status, fixtures, oracle, engine, comparisons, provenance] = await Promise.all([
      api("/api/status"),
      api("/api/fixtures"),
      api("/api/oracle"),
      api("/api/engine"),
      api("/api/comparisons"),
      api("/api/provenance"),
    ]);
    renderStatus(status);
    renderBlocked(fixtures.contracts || {});
    renderSnapshots("oracle-list", oracle.snapshots, "oracle", "No oracle snapshots imported.");
    renderSnapshots("engine-list", engine.snapshots, "engine", "No engine snapshots imported.");
    renderComparisons(comparisons.comparisons || []);
    renderProvenance(provenance.entries || []);
  } catch (err) {
    const box = $("status");
    clear(box);
    box.appendChild(el("p", "error", `Could not refresh status: ${err.message}`));
    markLoadFailure();
  }
}

async function withBusy(button, work) {
  button.disabled = true;
  button.setAttribute("aria-busy", "true");
  try {
    await work();
  } finally {
    button.disabled = false;
    button.removeAttribute("aria-busy");
  }
}

async function submitSnapshot(kind, event) {
  event.preventDefault();
  const form = event.currentTarget;
  const button = form.querySelector("button[type=submit]");
  const statusNode = $(`${kind}-status`);
  const label = kind === "oracle" ? "Oracle" : "Engine";
  const raw = $(`${kind}-json`).value;
  setMessage(statusNode, "", false);
  let doc;
  try {
    doc = JSON.parse(raw);
  } catch (err) {
    setMessage(statusNode, `${label} snapshot JSON is not valid JSON: ${err.message}`, true);
    return;
  }
  await withBusy(button, async () => {
    setMessage(statusNode, `Importing ${label.toLowerCase()} snapshot…`, false);
    try {
      const res = await api(`/api/${kind}`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(doc),
      });
      setMessage(statusNode, `Imported ${label.toLowerCase()} snapshot #${res.id} (${res.name}) — ${res.case_count} cases.`, false);
      await refresh();
    } catch (err) {
      setMessage(statusNode, `Import error: ${err.message}`, true);
    }
  });
}

document.getElementById("refresh").addEventListener("click", async (event) => {
  await withBusy(event.currentTarget, refresh);
});

document.getElementById("oracle-form").addEventListener("submit", (e) => submitSnapshot("oracle", e));
document.getElementById("engine-form").addEventListener("submit", (e) => submitSnapshot("engine", e));

document.getElementById("compare-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const button = e.currentTarget.querySelector("button[type=submit]");
  const statusNode = $("compare-status");
  setMessage(statusNode, "", false);
  const oracleId = Number($("oracle-id").value);
  const engineId = Number($("engine-id").value);
  if (!Number.isInteger(oracleId) || oracleId < 1 || !Number.isInteger(engineId) || engineId < 1) {
    setMessage(statusNode, "Enter a positive oracle and engine snapshot ID.", true);
    return;
  }
  const payload = { oracle_id: oracleId, engine_id: engineId };
  const surface = $("surface").value;
  if (surface) payload.surface = surface;
  await withBusy(button, async () => {
    setMessage(statusNode, "Running comparison…", false);
    try {
      const res = await api("/api/compare", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(payload),
      });
      const c = res.counts;
      setMessage(
        statusNode,
        `Comparison #${res.id}: ${res.verdict} — total=${c.total} match=${c.match_count} mismatch=${c.mismatch_count} missing_engine=${c.missing_engine_count} extra_engine=${c.extra_engine_count}.`,
        res.verdict !== "parity"
      );
      renderComparison($("compare-result"), res);
      await refresh();
    } catch (err) {
      setMessage(statusNode, `Compare error: ${err.message}`, true);
    }
  });
});

refresh();
