"use strict";

async function api(path, options) {
  const res = await fetch(path, options);
  const body = await res.json().catch(() => ({}));
  if (!res.ok) {
    const detail = body.detail || body.error || res.statusText;
    throw new Error(detail);
  }
  return body;
}

function setText(id, text) {
  const el = document.getElementById(id);
  if (el) el.textContent = text;
}

function renderList(id, items, render, emptyText) {
  const el = document.getElementById(id);
  if (!el) return;
  el.innerHTML = "";
  if (!items || items.length === 0) {
    const li = document.createElement("li");
    li.textContent = emptyText;
    el.appendChild(li);
    return;
  }
  for (const item of items) {
    const li = document.createElement("li");
    li.textContent = render(item);
    el.appendChild(li);
  }
}

async function refresh() {
  try {
    const status = await api("/api/status");
    setText(
      "status",
      `port=${status.port} runtime=${status.runtime} oracle=${status.counts.oracle_snapshots} engine=${status.counts.engine_snapshots} comparisons=${status.counts.comparisons} reference_only=${status.reference_only}`
    );
    const fixtures = await api("/api/fixtures");
    const blockedEl = document.getElementById("blocked");
    blockedEl.innerHTML = "";
    for (const b of fixtures.contracts.blocked_inputs || []) {
      const li = document.createElement("li");
      li.textContent = `${b.row}: ${b.missing}`;
      blockedEl.appendChild(li);
    }
    const [oracle, engine, comparisons] = await Promise.all([
      api("/api/oracle"),
      api("/api/engine"),
      api("/api/comparisons"),
    ]);
    renderList(
      "oracle-list",
      oracle.snapshots,
      (s) => `#${s.id} ${s.name} (${s.case_count} cases, ${s.sha256.slice(0, 12)}…)`,
      "No oracle snapshots imported."
    );
    renderList(
      "engine-list",
      engine.snapshots,
      (s) => `#${s.id} ${s.name} (${s.case_count} cases, ${s.sha256.slice(0, 12)}…)`,
      "No engine snapshots imported."
    );
    renderList(
      "comparison-list",
      comparisons.comparisons,
      (c) => `#${c.id} oracle=${c.oracle_id} engine=${c.engine_id} ${c.surface}: ${c.verdict} (match=${c.match_count} mismatch=${c.mismatch_count} missing=${c.missing_count} extra=${c.extra_count})`,
      "No comparisons yet."
    );
  } catch (err) {
    setText("status", `Error: ${err.message}`);
  }
}

document.getElementById("refresh").addEventListener("click", refresh);

document.getElementById("oracle-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  try {
    const raw = document.getElementById("oracle-json").value;
    const doc = JSON.parse(raw);
    const res = await api("/api/oracle", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(doc),
    });
    setText("compare-result", `Imported oracle snapshot #${res.id} (${res.name})`);
    await refresh();
  } catch (err) {
    setText("compare-result", `Import error: ${err.message}`);
  }
});

document.getElementById("engine-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  try {
    const raw = document.getElementById("engine-json").value;
    const doc = JSON.parse(raw);
    const res = await api("/api/engine", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(doc),
    });
    setText("compare-result", `Imported engine snapshot #${res.id} (${res.name})`);
    await refresh();
  } catch (err) {
    setText("compare-result", `Import error: ${err.message}`);
  }
});

document.getElementById("compare-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  try {
    const payload = {
      oracle_id: Number(document.getElementById("oracle-id").value),
      engine_id: Number(document.getElementById("engine-id").value),
    };
    const surface = document.getElementById("surface").value;
    if (surface) payload.surface = surface;
    const res = await api("/api/compare", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(payload),
    });
    setText("compare-result", JSON.stringify(res, null, 2));
    await refresh();
  } catch (err) {
    setText("compare-result", `Compare error: ${err.message}`);
  }
});

refresh();
