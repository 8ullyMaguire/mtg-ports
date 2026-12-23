"use strict";

const state = {
  view: "search",
  page: 1,
  pages: 0,
  mode: "grid",
  selected: {},
  only: {},
  openFacets: {},
  facetOpenDefault: true,
  facets: null,
  deals: [],
  alerts: []
};

const FACET_CONFIG = [
  { key: "colors", param: "color", opParam: "color_op", title: "Colours", only: { id: "color-only", label: "Only selected colours" } },
  { key: "color_identity", param: "identity", opParam: "identity_op", title: "Colour Identity", only: { id: "identity-only", label: "Only selected colour identity" } },
  { key: "powers", param: "power", opParam: "power_op", title: "Power" },
  { key: "toughnesses", param: "toughness", opParam: "toughness_op", title: "Toughness" },
  { key: "rarities", param: "rarity", opParam: "rarity_op", title: "Rarity" },
  { key: "sets", param: "set", opParam: "set_op", title: "Set" },
  { key: "formats", param: "format", opParam: "format_op", title: "Formats" },
  { key: "banned_restricted", param: "banned_restricted", opParam: "banned_op", title: "Banned / restricted" },
  { key: "supertypes", param: "supertype", opParam: "supertype_op", title: "Supertype" },
  { key: "types", param: "types", opParam: "types_op", title: "Type" },
  { key: "subtypes", param: "subtype", opParam: "subtype_op", title: "Subtype" },
  { key: "symbols", param: "symbol", opParam: "symbol_op", title: "Symbols" },
  { key: "mana_costs", param: "mana_cost", opParam: "mana_cost_op", title: "Mana Cost" },
  { key: "colour_count", param: "colour_count", opParam: "colour_count_op", title: "Colour Count" },
  { key: "artists", param: "artist", opParam: "artist_op", title: "Artist name" }
];

const $ = (id) => document.getElementById(id);

function esc(value) {
  return String(value ?? "").replace(/[&<>"']/g, (ch) => ({
    "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;"
  }[ch]));
}

async function api(path, options = {}) {
  const res = await fetch(path, options);
  let body;
  try { body = await res.json(); } catch { body = { error: "invalid response" }; }
  if (!res.ok) {
    const details = body && (body.details || body.error || JSON.stringify(body));
    throw new Error(`${res.status}: ${details}`);
  }
  return body;
}

function setView(view) {
  state.view = view;
  document.querySelectorAll(".view").forEach((el) => el.classList.remove("active"));
  document.querySelectorAll(".tab").forEach((el) => el.classList.remove("active"));
  const section = $("view-" + view);
  if (section) section.classList.add("active");
  const tab = $("tab-" + view);
  if (tab) tab.classList.add("active");
  if (view === "search") runSearch();
  if (view === "deals") runDeals();
  if (view === "alerts") loadAlerts();
}

function baseSearchParams() {
  const p = new URLSearchParams();
  const add = (name, value) => { if (value !== "" && value !== null && value !== undefined) p.set(name, value); };
  add("q", $("search-q").value.trim());
  add("oracle", $("search-oracle").value.trim());
  add("type", $("search-type").value.trim());
  add("flavor", $("search-flavor").value.trim());
  add("sort", $("sort").value);
  add("order", $("order").value);
  add("limit", $("limit").value || "12");
  add("cmc_min", $("cmc-min").value);
  add("cmc_max", $("cmc-max").value);
  add("paper_min", $("paper-min").value);
  add("paper_max", $("paper-max").value);
  add("mtgo_min", $("mtgo-min").value);
  add("mtgo_max", $("mtgo-max").value);
  if (state.only.colors) p.set("color_only", "1");
  if (state.only.color_identity) p.set("identity_only", "1");
  for (const cfg of FACET_CONFIG) {
    const chosen = Array.from(state.selected[cfg.key] || []);
    if (chosen.length) p.set(cfg.param, chosen.join(","));
    const op = document.querySelector(`select[data-op="${cfg.key}"]`);
    if (op && op.value) p.set(cfg.opParam, op.value);
  }
  return p;
}

function facetIsOpen(key) {
  if (Object.prototype.hasOwnProperty.call(state.openFacets, key)) return state.openFacets[key];
  return state.facetOpenDefault;
}

function renderFacets(facets) {
  const container = $("facet-groups");
  const parts = [];
  for (const cfg of FACET_CONFIG) {
    const buckets = (facets && facets[cfg.key]) || [];
    if (!buckets.length) continue;
    const existingOp = document.querySelector(`select[data-op="${cfg.key}"]`);
    const currentOp = (existingOp && existingOp.value) || "and";
    const open = facetIsOpen(cfg.key) ? " open" : "";
    parts.push(`<details class="facet-group" data-key="${esc(cfg.key)}"${open}>
      <summary><h3>${esc(cfg.title)}</h3></summary>
      <div class="facet-body">
        <div class="facet-op">
          <label for="op-${esc(cfg.key)}">Match</label>
          <select id="op-${esc(cfg.key)}" data-op="${esc(cfg.key)}" aria-label="${esc(cfg.title)} operator">
            <option value="and" ${currentOp === "and" ? "selected" : ""}>And</option>
            <option value="or" ${currentOp === "or" ? "selected" : ""}>Or</option>
          </select>
        </div>
        ${cfg.only ? `<label class="check"><input type="checkbox" data-only="${esc(cfg.key)}" id="${esc(cfg.only.id)}" ${state.only[cfg.key] ? "checked" : ""}> ${esc(cfg.only.label)}</label>` : ""}`);
    for (const bucket of buckets) {
      const val = String(bucket.value);
      const checked = (state.selected[cfg.key] && state.selected[cfg.key].has(val)) ? "checked" : "";
      parts.push(`<label class="facet-item"><input type="checkbox" data-facet="${esc(cfg.key)}" data-value="${esc(val)}" ${checked}> ${esc(val)} <span class="count">${esc(bucket.count)}</span></label>`);
    }
    parts.push("</div></details>");
  }
  container.innerHTML = parts.join("");
  container.querySelectorAll("details.facet-group").forEach((d) => {
    d.addEventListener("toggle", () => { state.openFacets[d.dataset.key] = d.open; });
  });
  container.querySelectorAll("input[data-facet]").forEach((input) => {
    input.addEventListener("change", () => {
      const key = input.dataset.facet;
      const val = input.dataset.value;
      if (!state.selected[key]) state.selected[key] = new Set();
      if (input.checked) state.selected[key].add(val); else state.selected[key].delete(val);
      state.page = 1;
      runSearch();
    });
  });
  container.querySelectorAll("input[data-only]").forEach((input) => {
    input.addEventListener("change", () => {
      state.only[input.dataset.only] = input.checked;
      state.page = 1;
      runSearch();
    });
  });
  container.querySelectorAll("select[data-op]").forEach((sel) => {
    sel.addEventListener("change", () => { state.page = 1; runSearch(); });
  });
}

function cheapestPrice(source) {
  const prices = (source.multiverseids || []).map((p) => p.medPrice).filter((v) => typeof v === "number");
  return prices.length ? Math.min(...prices) : null;
}

function cardTitle(source) {
  return `<button type="button" class="card-title" data-card="${esc(source.id)}">${esc(source.name)}</button>`;
}

function renderResults(payload, tookMs) {
  const results = $("results");
  results.className = "results " + state.mode;
  const hits = payload.hits || [];
  const ms = Math.max(0, Math.round(Number.isFinite(tookMs) ? tookMs : 0));
  $("results-meta").textContent = `${payload.total} result${payload.total === 1 ? "" : "s"} found in ${ms}ms · page ${payload.page}${payload.pages ? " of " + payload.pages : ""} · limit ${payload.limit}`;
  $("page-meta").textContent = `Page ${payload.page}${payload.pages ? " / " + payload.pages : " / 0"}`;
  $("prev-page").disabled = payload.page <= 1;
  $("next-page").disabled = payload.pages === 0 || payload.page >= payload.pages;
  state.page = payload.page;
  state.pages = payload.pages;
  if (!hits.length) {
    results.innerHTML = `<p class="hint">No cards match these filters. Try clearing a facet or broadening the query.</p>`;
    return;
  }
  if (state.mode === "table") {
    const rows = hits.map((hit) => {
      const s = hit._source;
      const price = cheapestPrice(s);
      return `<tr><td><button type="button" class="card-title" data-card="${esc(s.id)}">${esc(s.name)}</button></td>
        <td class="cost">${esc(s.manaCost || "—")}</td><td>${esc(s.type)}</td>
        <td>${esc((s.sets || s.multiverseids.map((p) => p.setCode).join(", ")) || "")}</td>
        <td>${price === null ? "—" : "$" + price.toFixed(2)}</td></tr>`;
    }).join("");
    results.innerHTML = `<div class="table-wrap"><table class="data-table"><thead><tr><th>Name</th><th>Mana cost</th><th>Type</th><th>Sets</th><th>Paper from</th></tr></thead><tbody>${rows}</tbody></table></div>`;
  } else {
    results.innerHTML = hits.map((hit) => {
      const s = hit._source;
      const price = cheapestPrice(s);
      const sets = Array.from(new Set((s.multiverseids || []).map((p) => p.setCode))).join(", ");
      return `<article class="card">
        <div class="art-placeholder" aria-label="Artwork not supplied">artwork not supplied</div>
        <div>${cardTitle(s)}</div>
        <div class="cost">${esc(s.manaCost || "no mana cost")} · CMC ${esc(s.cmc)}</div>
        <div class="meta">${esc(s.type)}</div>
        <div>${(s.colors || []).map((c) => `<span class="pill">${esc(c)}</span>`).join("") || `<span class="pill">Colourless</span>`}</div>
        <div class="meta">Sets: ${esc(sets)}</div>
        <div class="price">${price === null ? "no price" : "$" + price.toFixed(2) + " paper from"}</div>
      </article>`;
    }).join("");
  }
  results.querySelectorAll("[data-card]").forEach((btn) => {
    btn.addEventListener("click", () => openCard(btn.dataset.card));
  });
}

async function runSearch() {
  try {
    const params = baseSearchParams();
    params.set("page", String(state.page));
    const started = (typeof performance !== "undefined" && performance.now) ? performance.now() : Date.now();
    const [payload, facetPayload] = await Promise.all([
      api("/api/search?" + params.toString()),
      api("/api/facets?" + params.toString())
    ]);
    const finished = (typeof performance !== "undefined" && performance.now) ? performance.now() : Date.now();
    state.facets = facetPayload.facets;
    renderFacets(facetPayload.facets);
    renderResults(payload, finished - started);
  } catch (err) {
    $("results-meta").textContent = "Search error: " + err.message;
    $("results").innerHTML = `<p class="error">${esc(err.message)}</p>`;
  }
}

function resetFilters() {
  state.selected = {};
  state.only = {};
  state.openFacets = {};
  $("search-form").reset();
  ["search-oracle", "search-type", "search-flavor", "cmc-min", "cmc-max", "paper-min", "paper-max", "mtgo-min", "mtgo-max"].forEach((id) => {
    const el = $(id);
    if (el) el.value = "";
  });
  ["sort", "order"].forEach((id) => { $(id).value = ""; });
  $("limit").value = "12";
  state.page = 1;
  runSearch();
}

async function openCard(id) {
  try {
    const card = await api("/api/cards/" + encodeURIComponent(id));
    const printings = card.printings || [];
    const printingRows = printings.map((p) => `<tr>
      <td>${esc(p.set_name)} (${esc(p.set_code)})</td><td>${esc(p.rarity)}</td><td>${esc(p.number)}</td>
      <td>${esc(p.artist || "—")}</td><td>${p.med_price === null ? "—" : "$" + Number(p.med_price).toFixed(2)}</td>
      <td>${p.mtgo_price === null ? "—" : Number(p.mtgo_price).toFixed(2) + " TIX"}</td></tr>`).join("");
    const legalityRows = Object.entries(card.legalities || {}).map(([fmt, status]) => `<span class="pill">${esc(fmt)}: ${esc(status)}</span>`).join("");
    const rulingItems = (card.rulings || []).map((r) => `<li>${r.date ? esc(r.date) + " — " : ""}${esc(r.text)}</li>`).join("");
    $("card-detail-body").innerHTML = `
      <h2 id="detail-title">${esc(card.name)}</h2>
      <div class="art-placeholder">Artwork/art assets are not supplied. Image reference field: ${esc(card.multiverseids && card.multiverseids[0] && card.multiverseids[0].imageUri || "null")}</div>
      <dl class="kv">
        <dt>Mana cost</dt><dd class="cost">${esc(card.manaCost || "—")} (CMC ${esc(card.cmc)})</dd>
        <dt>Type</dt><dd>${esc(card.type)}</dd>
        <dt>Rules text</dt><dd>${esc(card.text || "—")}</dd>
        <dt>Flavour text</dt><dd>${esc(card.flavor || "—")}</dd>
        <dt>Power / toughness</dt><dd>${esc(card.power || "—")} / ${esc(card.toughness || "—")}</dd>
        <dt>Colours / identity</dt><dd>${esc((card.colors || []).join(", ") || "Colourless")} / ${esc((card.colorIdentity || []).join(", ") || "Colourless")}</dd>
        <dt>Formats</dt><dd>${esc((card.formats || []).join(", ") || "—")}</dd>
        <dt>Banned / restricted</dt><dd>${esc((card.bannedRestricted || []).join(", ") || "—")}</dd>
        <dt>Rating</dt><dd>${card.rating === null ? "—" : esc(card.rating)}</dd>
      </dl>
      <h3>Printings</h3>
      <div class="table-wrap"><table class="data-table"><thead><tr><th>Set</th><th>Rarity</th><th>Number</th><th>Artist</th><th>Paper</th><th>MTGO</th></tr></thead><tbody>${printingRows}</tbody></table></div>
      <h3>Legalities</h3><div>${legalityRows || "—"}</div>
      <h3>Rulings</h3><ul>${rulingItems || "<li>No rulings in fixture.</li>"}</ul>`;
    const modal = $("card-detail");
    modal.hidden = false;
    $("detail-close").focus();
  } catch (err) {
    $("results-meta").textContent = "Card detail error: " + err.message;
  }
}

function closeDetail() {
  $("card-detail").hidden = true;
}

function openAbout() {
  $("about-dialog").hidden = false;
  $("about-close").focus();
}

function closeAbout() {
  $("about-dialog").hidden = true;
}

async function runDeals() {
  const p = new URLSearchParams();
  const add = (k, v) => { if (v !== "") p.set(k, v); };
  add("max_price", $("deals-max").value);
  add("min_savings", $("deals-min-savings").value);
  add("mode", $("deals-mode").value);
  add("set", $("deals-set").value.trim());
  add("rarity", $("deals-rarity").value.trim());
  add("limit", $("deals-limit").value || "20");
  if ($("deals-foil").checked) p.set("foil", "1");
  try {
    const data = await api("/api/deals?" + p.toString());
    state.deals = data.deals || [];
    $("deals-results").innerHTML = `<p class="hint">${data.count} of ${data.total} printing quote(s), mode ${esc(data.mode)}${data.foil ? " foil" : ""}.</p>` +
      `<div class="table-wrap"><table class="data-table"><thead><tr><th>Card</th><th>Set</th><th>Rarity</th><th>Price</th><th>Median</th><th>High</th><th>Savings</th></tr></thead><tbody>` +
      state.deals.map((d) => `<tr><td>${esc(d.name)}</td><td>${esc(d.set_code)}</td><td>${esc(d.rarity)}</td>
        <td>$${Number(d.price).toFixed(2)}</td><td>${d.med_price === null ? "—" : "$" + Number(d.med_price).toFixed(2)}</td>
        <td>${d.hi_price === null ? "—" : "$" + Number(d.hi_price).toFixed(2)}</td><td>${Number(d.savings_pct).toFixed(1)}%</td></tr>`).join("") +
      `</tbody></table></div>`;
  } catch (err) {
    $("deals-results").innerHTML = `<p class="error">${esc(err.message)}</p>`;
  }
}

function renderAlerts(data) {
  const alerts = data.alerts || [];
  $("alerts-results").innerHTML = alerts.length ? alerts.map((a) => `<article class="card">
    <div><strong>${esc(a.name)}</strong> <span class="meta">#${a.id} · ${a.match_count} saved match(es)</span></div>
    <div class="meta">Query: ${esc(a.query.q || "(any)")} · colour ${esc((a.query.colors || []).join(",") || "any")} · rarity ${esc((a.query.rarities || []).join(",") || "any")} · max paper price ${a.max_price === null ? "any" : "$" + Number(a.max_price).toFixed(2)}</div>
    <div class="meta">Last checked: ${esc(a.last_checked_at || "never")}</div>
    <div><button type="button" data-alert-check="${a.id}">Check</button>
      <button type="button" class="secondary" data-alert-delete="${a.id}">Delete</button></div>
  </article>`).join("") : `<p class="hint">No hunter alerts yet. Create one above with a name, optional query/colour/rarity and max price.</p>`;
  $("alerts-results").querySelectorAll("[data-alert-check]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const res = await api(`/api/alerts/${btn.dataset.alertCheck}/check`, { method: "POST" });
      $("alerts-results").insertAdjacentHTML("afterbegin", `<p class="hint">Alert #${res.alert_id} checked: ${res.total_matches} match(es), ${res.new_count} new.</p>`);
      loadAlerts();
    });
  });
  $("alerts-results").querySelectorAll("[data-alert-delete]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      await api(`/api/alerts/${btn.dataset.alertDelete}`, { method: "DELETE" });
      loadAlerts();
    });
  });
}

async function loadAlerts() {
  try { renderAlerts(await api("/api/alerts")); }
  catch (err) { $("alerts-results").innerHTML = `<p class="error">${esc(err.message)}</p>`; }
}

function init() {
  state.facetOpenDefault = window.innerWidth >= 900;
  if ($("filters-disclosure")) $("filters-disclosure").open = state.facetOpenDefault;
  if (!state.facetOpenDefault && $("facets")) {
    $("facets").querySelectorAll("details.panel").forEach((d) => { d.open = false; });
  }
  document.querySelectorAll(".tab").forEach((tab) => tab.addEventListener("click", () => setView(tab.dataset.view)));
  $("search-form").addEventListener("submit", (e) => { e.preventDefault(); state.page = 1; runSearch(); });
  $("reset-filters").addEventListener("click", resetFilters);
  document.querySelectorAll("#facets input").forEach((input) => {
    input.addEventListener("keydown", (e) => {
      if (e.key === "Enter") { e.preventDefault(); state.page = 1; runSearch(); }
    });
  });
  ["sort", "order", "limit"].forEach((id) => {
    const el = $(id);
    if (el) el.addEventListener("change", () => { state.page = 1; runSearch(); });
  });
  document.querySelectorAll(".mode").forEach((btn) => btn.addEventListener("click", () => {
    state.mode = btn.dataset.mode;
    document.querySelectorAll(".mode").forEach((b) => b.classList.toggle("active", b === btn));
    if (state.facets) runSearch();
  }));
  $("prev-page").addEventListener("click", () => { if (state.page > 1) { state.page -= 1; runSearch(); } });
  $("next-page").addEventListener("click", () => { if (state.page < state.pages) { state.page += 1; runSearch(); } });
  $("detail-close").addEventListener("click", closeDetail);
  $("card-detail").addEventListener("click", (e) => { if (e.target === $("card-detail")) closeDetail(); });
  $("about-btn").addEventListener("click", openAbout);
  $("about-close").addEventListener("click", closeAbout);
  $("about-dialog").addEventListener("click", (e) => { if (e.target === $("about-dialog")) closeAbout(); });
  document.addEventListener("keydown", (e) => {
    if (e.key !== "Escape") return;
    if (!$("card-detail").hidden) closeDetail();
    if (!$("about-dialog").hidden) closeAbout();
  });
  $("deals-form").addEventListener("submit", (e) => { e.preventDefault(); runDeals(); });
  $("alert-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    const query = {};
    const q = $("alert-query").value.trim();
    if (q) query.q = q;
    const color = $("alert-color").value.trim();
    if (color) query.colors = color.split(",").map((x) => x.trim()).filter(Boolean);
    const rarity = $("alert-rarity").value.trim();
    if (rarity) query.rarities = rarity.split(",").map((x) => x.trim()).filter(Boolean);
    const payload = { name: $("alert-name").value.trim(), query };
    const max = $("alert-max-price").value;
    if (max !== "") payload.max_price = Number(max);
    try {
      await api("/api/alerts", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(payload) });
      e.target.reset();
      await loadAlerts();
    } catch (err) {
      $("alerts-results").insertAdjacentHTML("afterbegin", `<p class="error">${esc(err.message)}</p>`);
    }
  });
  $("alerts-check-all").addEventListener("click", async () => {
    const res = await api("/api/alerts/check", { method: "POST" });
    $("alerts-results").insertAdjacentHTML("afterbegin", `<p class="hint">Checked ${res.checked} alert(s): ${res.total_new} new match(es).</p>`);
    loadAlerts();
  });
  $("alerts-refresh").addEventListener("click", loadAlerts);
  $("import-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    const body = $("import-body").value.trim();
    const src = $("import-source").value.trim() || "http:import";
    try {
      const res = await api("/api/import?source=" + encodeURIComponent(src), {
        method: "POST", headers: { "content-type": "application/json" }, body
      });
      $("import-result").textContent = JSON.stringify(res, null, 2);
      runSearch();
    } catch (err) {
      $("import-result").textContent = "Import error: " + err.message;
    }
  });
  runSearch();
}

document.addEventListener("DOMContentLoaded", init);
