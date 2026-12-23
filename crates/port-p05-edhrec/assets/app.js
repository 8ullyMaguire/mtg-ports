/* P05 EDHREC local port — embedded client, no external requests or CDN. */
(function () {
  "use strict";

  const $ = (id) => document.getElementById(id);
  const BASE_TITLE = "EDHREC — Local commander statistics";
  const setTitle = (t) => { document.title = t ? `${t} — EDHREC local statistics` : BASE_TITLE; };
  const esc = (s) => String(s == null ? "" : s).replace(/[&<>"']/g, (c) => (
    { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]
  ));
  const enc = encodeURIComponent;

  const PANELS = [
    ["cards", "Cards"], ["decks", "Decks"], ["tags", "Tags"],
    ["budgets", "Budgets"], ["brackets", "Brackets"], ["savedates", "Savedates"],
    ["similar", "Similar"], ["average-deck", "Average deck"], ["high-synergy", "High synergy"]
  ];

  const SECTION_IDS = [
    "search-section", "overview-section", "directory-section",
    "commander-section", "card-section", "deck-section", "route-section"
  ];

  const BUDGET_LABELS = {
    budget: "Budget (< $100)",
    middle: "Middle ($100–499)",
    expensive: "Expensive ($500+)"
  };

  const state = {
    tagList: null,
    cmd: { slug: "", active: "cards", filters: {}, seq: 0, panelSeq: 0 },
    routeSeq: 0
  };

  function slugify(input) {
    let out = "";
    let pending = false;
    for (const ch of String(input == null ? "" : input)) {
      if (ch === "'" || ch === "\u2019") continue;
      if (/[A-Za-z0-9]/.test(ch)) {
        if (pending && out) out += "-";
        pending = false;
        out += ch.toLowerCase();
      } else if (out) {
        pending = true;
      }
    }
    return out;
  }

  const fmt = (v) => {
    if (v === null || v === undefined) return "—";
    const n = Number(v);
    if (!Number.isFinite(n)) return "—";
    if (Number.isInteger(n)) return String(n);
    return String(Number(n.toFixed(4)));
  };
  const pct = (v) => {
    if (v === null || v === undefined) return "—";
    const n = Number(v);
    if (!Number.isFinite(n)) return "—";
    const p = n * 100;
    return (Math.round(p * 10) / 10) + "%";
  };
  const price = (v) => "$" + Number(v || 0).toFixed(2);
  const pips = (ci) => {
    const list = ci || [];
    if (!list.length) return '<span class="pip pip-none">C</span>';
    return list.map((c) => `<span class="pip pip-${esc(c)}" title="${esc(c)}">${esc(c)}</span>`).join(" ");
  };
  const tagChips = (tags) => (tags || []).map((t) =>
    `<a class="chip" href="/tags/${enc(slugify(t))}">${esc(t)}</a>`
  ).join(" ");

  async function fetchJson(url) {
    const res = await fetch(url, { headers: { Accept: "application/json" } });
    let data = null;
    try { data = await res.json(); } catch (_) { data = null; }
    if (!res.ok) {
      const err = new Error((data && data.details) || `HTTP ${res.status}`);
      err.status = res.status;
      err.details = (data && data.details) || `HTTP ${res.status}`;
      throw err;
    }
    return data;
  }

  function showSections(ids) {
    const visible = new Set(["search-section"].concat(ids));
    for (const id of SECTION_IDS) {
      const node = $(id);
      if (node) node.hidden = !visible.has(id);
    }
  }

  function queryString(filters) {
    const p = new URLSearchParams();
    for (const [k, v] of Object.entries(filters || {})) {
      const s = String(v == null ? "" : v).trim();
      if (s !== "") p.set(k, s);
    }
    return p.toString();
  }

  function formParams(form) {
    const p = new URLSearchParams();
    for (const [k, v] of new FormData(form).entries()) {
      if (String(v).trim() !== "") p.set(k, String(v).trim());
    }
    return p.toString();
  }

  function closeNav() {
    const nav = $("primary-nav");
    const toggle = $("nav-toggle");
    if (nav) nav.classList.remove("open");
    if (toggle) toggle.setAttribute("aria-expanded", "false");
  }

  function barList(entries) {
    if (!entries.length) return "";
    const max = Math.max(1, ...entries.map((e) => e.value));
    return '<ul class="bars">' + entries.map((e) =>
      `<li class="bar-row"><span class="bar-label">${e.html}</span>` +
      `<span class="bar-track" aria-hidden="true"><span class="bar-fill" style="width:${Math.round(e.value / max * 100)}%"></span></span>` +
      `<span class="count">${esc(e.value)}</span></li>`
    ).join("") + "</ul>";
  }

  function rankedRows(items) {
    return items.map((c) => `<li><span class="rank">${esc(c.rank || "")}</span>` +
      `<a href="/commanders/${enc(c.slug)}">${esc(c.name)}</a>` +
      ` <span class="meta">${esc(c.num_decks)} decks · ${pips(c.color_identity)}</span></li>`).join("");
  }

  // ------------------------------------------------------------------ home

  async function loadCommanders() {
    const qs = formParams($("filter-form"));
    const ul = $("commander-list");
    try {
      const data = await fetchJson("/commanders" + (qs ? "?" + qs : ""));
      const rows = data.commanders || [];
      if (!rows.length) {
        ul.innerHTML = "<li>No commanders match these filters.</li>";
        return;
      }
      ul.innerHTML = rows.map((c) =>
        `<li><a href="/commanders/${enc(c.slug)}">${esc(c.name)}</a>` +
        ` <span class="meta">${esc(c.num_decks)} decks · salt ${esc(fmt(c.salt_avg))} · ${pips(c.color_identity)}</span></li>`
      ).join("");
    } catch (err) {
      ul.innerHTML = `<li>Could not load commanders: ${esc(err.details || "error")}.</li>`;
    }
  }

  async function loadOverview() {
    const cmds = $("top-commanders");
    const cards = $("top-cards");
    try {
      const dir = await fetchJson("/commanders?limit=5");
      cmds.innerHTML = rankedRows(dir.commanders || []) || "<li>No commanders yet.</li>";
    } catch (_) {
      cmds.innerHTML = "<li>Unavailable.</li>";
    }
    try {
      const top = await fetchJson("/top/cards?limit=8");
      cards.innerHTML = (top.cards || []).map((c, i) =>
        `<li><span class="rank">${i + 1}</span><a href="/cards/${enc(c.slug)}">${esc(c.name)}</a>` +
        ` <span class="meta">${pct(c.inclusion)} inclusion · ${esc(c.num_decks)}/${esc(c.potential_decks)} decks</span></li>`
      ).join("") || "<li>No cards yet.</li>";
    } catch (_) {
      cards.innerHTML = "<li>Unavailable.</li>";
    }
  }

  // ------------------------------------------------------------- commander

  async function ensureTags() {
    if (state.tagList) return state.tagList;
    try {
      const data = await fetchJson("/tags");
      state.tagList = data.tags || [];
    } catch (_) {
      state.tagList = [];
    }
    return state.tagList;
  }

  function fillThemeSelect(current) {
    const select = $("cf-theme");
    const tags = state.tagList || [];
    const opts = ['<option value="">Any</option>'].concat(tags.map((t) =>
      `<option value="${esc(t.tag)}">${esc(t.tag)}</option>`
    ));
    if (current && !tags.some((t) => t.tag === current)) {
      opts.push(`<option value="${esc(current)}">${esc(current)}</option>`);
    }
    select.innerHTML = opts.join("");
    select.value = current || "";
  }

  function renderCommanderMissing(slug) {
    $("commander-heading").textContent = "Commander not found";
    setTitle("Commander not found");
    $("commander-hero").innerHTML = "";
    $("commander-summary").innerHTML = "";
    $("commander-tabs").innerHTML = "";
    $("commander-panel").removeAttribute("aria-labelledby");
    $("commander-panel").innerHTML =
      `<p>No commander named <strong>${esc(slug)}</strong>. Try the <a href="/commanders">commander directory</a>.</p>`;
  }

  async function showCommander(slug, params) {
    const filters = {
      budget: params.get("budget") || "",
      theme: params.get("theme") || "",
      salt_min: params.get("salt_min") || ""
    };
    const activeKey = (state.cmd.slug === slug && state.cmd.active) ? state.cmd.active : "cards";
    state.cmd = {
      slug,
      active: activeKey,
      filters,
      seq: state.cmd.seq + 1,
      panelSeq: 0
    };
    await ensureTags();
    fillThemeSelect(filters.theme);
    $("cf-budget").value = filters.budget;
    $("cf-salt").value = filters.salt_min;

    const qs = queryString(filters);
    let page;
    try {
      page = await fetchJson(`/commanders/${enc(slug)}${qs ? "?" + qs : ""}`);
    } catch (err) {
      if (err.status === 404) { renderCommanderMissing(slug); return; }
      $("commander-heading").textContent = "Commander";
      $("commander-hero").innerHTML = "";
      $("commander-summary").innerHTML = "";
      $("commander-tabs").innerHTML = "";
      $("commander-panel").removeAttribute("aria-labelledby");
      $("commander-panel").innerHTML = `<p>Could not load this commander: ${esc(err.details || "error")}.</p>`;
      return;
    }

    const card = (page.container && page.container.json_dict && page.container.json_dict.card) || {};
    $("commander-heading").textContent = page.commander.name;
    setTitle(page.commander.name);
    $("commander-hero").innerHTML =
      `<div class="hero">` +
      `<p class="meta">${esc(card.type_line || "Commander")}` +
      (card.mana_cost ? ` · ${esc(card.mana_cost)}` : "") +
      (card.price_usd ? ` · ${price(card.price_usd)}` : "") + `</p>` +
      (card.oracle_text ? `<p class="oracle">${esc(card.oracle_text)}</p>` : "") +
      `<p class="chips">${pips(page.commander.color_identity)} ` +
      `<span class="chip">${esc(page.num_decks)} decks</span> ` +
      `<span class="chip">${esc(card.category || "Commander")}</span>` +
      (card.released_at ? ` <span class="chip">released ${esc(card.released_at)}</span>` : "") +
      `</p></div>`;

    const themes = page.commander.themes || [];
    $("commander-summary").innerHTML =
      `<div class="summary-row">` +
      `<div class="stat"><strong>${esc(page.num_decks)}</strong><span>decks</span></div>` +
      `<div class="stat"><strong>${esc(themes.length)}</strong><span>themes</span></div>` +
      `<div class="stat"><strong>${esc((page.commander.color_identity || []).join("") || "C")}</strong><span>identity</span></div>` +
      `</div>` +
      (themes.length ? `<p class="chips"><span class="meta">Popular tags:</span> ` +
        themes.map((t) => `<a class="chip" href="/tags/${enc(slugify(t.tag))}">${esc(t.tag)} <b>${esc(t.count)}</b></a>`).join(" ") +
        `</p>` : "");

    const tabsHost = $("commander-tabs");
    tabsHost.innerHTML = PANELS.map(([key, label]) => {
      const on = key === activeKey;
      return `<button type="button" role="tab" id="tab-${esc(key)}" data-key="${esc(key)}" ` +
        `aria-controls="commander-panel" aria-selected="${on ? "true" : "false"}" tabindex="${on ? "0" : "-1"}">${esc(label)}</button>`;
    }).join("");

    await loadPanel(slug, activeKey);
  }

  function selectPanel(key, focusTab) {
    const slug = state.cmd.slug;
    if (!slug) return;
    state.cmd.active = key;
    const tabs = [...document.querySelectorAll('#commander-tabs [role="tab"]')];
    for (const tab of tabs) {
      const on = tab.dataset.key === key;
      tab.setAttribute("aria-selected", on ? "true" : "false");
      tab.tabIndex = on ? 0 : -1;
      if (on && focusTab) tab.focus({ preventScroll: true });
    }
    loadPanel(slug, key);
  }

  async function loadPanel(slug, key) {
    const panel = $("commander-panel");
    panel.setAttribute("aria-labelledby", `tab-${key}`);
    const token = ++state.cmd.panelSeq;
    panel.innerHTML = '<p class="meta">Loading…</p>';
    const qs = queryString(state.cmd.filters);
    try {
      const data = await fetchJson(`/commanders/${enc(slug)}/${key}${qs ? "?" + qs : ""}`);
      if (token !== state.cmd.panelSeq || state.cmd.slug !== slug || state.cmd.active !== key) return;
      panel.innerHTML = renderPanel(key, data);
    } catch (err) {
      if (token !== state.cmd.panelSeq) return;
      panel.innerHTML = `<p>Could not load this panel: ${esc(err.details || "error")}.</p>`;
    }
  }

  function renderPanel(key, data) {
    if (key === "cards") return renderCardsPanel(data);
    if (key === "decks") return renderDecksPanel(data);
    if (key === "tags") {
      const entries = Object.entries(data.tag_counts || {})
        .sort((a, b) => b[1] - a[1])
        .map(([tag, n]) => ({ value: n, html: `<a href="/tags/${enc(slugify(tag))}">${esc(tag)}</a>` }));
      return `<p class="panel-lead">${esc(data.num_decks)} decks in this selection</p>` +
        (entries.length ? barList(entries) : "<p>No tags in this selection.</p>");
    }
    if (key === "budgets") {
      const counts = data.budget_counts || {};
      const entries = ["budget", "middle", "expensive"]
        .filter((b) => Object.prototype.hasOwnProperty.call(counts, b))
        .map((b) => ({ value: counts[b], html: esc(BUDGET_LABELS[b] || b) }));
      return `<p class="panel-lead">${esc(data.num_decks)} decks in this selection</p>` + barList(entries);
    }
    if (key === "brackets") {
      const counts = data.bracket_counts || {};
      const entries = Object.keys(counts).sort((a, b) => Number(a) - Number(b))
        .map((b) => ({ value: counts[b], html: `Bracket ${esc(b)}` }));
      return `<p class="panel-lead">${esc(data.num_decks)} decks in this selection</p>` + barList(entries);
    }
    if (key === "savedates") {
      const counts = data.savedate_counts || {};
      const entries = Object.keys(counts).sort().map((m) => ({ value: counts[m], html: esc(m) }));
      return `<p class="panel-lead">${esc(data.num_decks)} decks in this selection</p>` +
        (entries.length ? barList(entries) : "<p>No saved dates in this selection.</p>");
    }
    if (key === "similar") {
      const rows = data.similar || [];
      if (!rows.length) return "<p>No similar commanders in the local corpus.</p>";
      return `<p class="panel-lead">Commanders whose local deck lists overlap most</p><ul class="rows">` +
        rows.map((s) =>
          `<li><a href="/commanders/${enc(s.slug)}">${esc(s.name)}</a>` +
          ` <span class="meta">similarity ${esc(fmt(s.similarity))} · ${esc(s.num_decks)} decks · ${pips(s.color_identity)}</span></li>`
        ).join("") + "</ul>";
    }
    if (key === "average-deck") {
      const cards = data.cards || [];
      const rows = cards.map((c) =>
        `<li><span class="qty">${esc(c.qty)}×</span> <a href="/cards/${enc(c.slug)}">${esc(c.name)}</a>` +
        ` <span class="meta">avg ${esc(fmt(c.average_quantity))} · inclusion ${esc(pct(c.inclusion))} · ${esc(c.num_decks)}/${esc(c.potential_decks)} decks</span></li>`
      ).join("");
      return `<p class="panel-lead">${esc(data.deck_count)} decks · ${esc(data.total_cards)} cards in the average list ` +
        `(inclusion ≥ ${esc(pct(data.inclusion_threshold))})</p>` +
        (rows ? `<ul class="rows">${rows}</ul>` : "<p>No cards reach the inclusion threshold.</p>") +
        (data.decklist ? `<details><summary>Decklist text</summary><pre>${esc(data.decklist)}</pre></details>` : "");
    }
    if (key === "high-synergy") {
      const items = data.items || [];
      if (!items.length) return "<p>No high-synergy cards in this selection.</p>";
      return `<p class="panel-lead">Cards that over-perform their baseline inclusion</p><ul class="rows">` +
        items.map((c) => {
          const cmd = c.commander ? ` for <a href="/commanders/${enc(c.commander.slug)}">${esc(c.commander.name)}</a>` : "";
          return `<li><a href="/cards/${enc(c.slug)}">${esc(c.name)}</a>` +
            `<span class="meta">${cmd} · synergy ${esc(fmt(c.synergy))} · lift ${esc(fmt(c.lift))}× · decks ${esc(c.num_decks)}/${esc(c.potential_decks)}</span></li>`;
        }).join("") + "</ul>";
    }
    return "<p>No data.</p>";
  }

  function renderCardsPanel(data) {
    const lists = data.lists || [];
    if (!lists.length) return "<p>No cards in this selection.</p>";
    return lists.map((list) => {
      const cards = list.cards || [];
      const tiles = cards.map((c) =>
        `<article class="card-tile">` +
        `<a class="card-name" href="/cards/${enc(c.slug)}">${esc(c.name)}</a>` +
        `<div class="meta">${esc(c.type_line || "")}</div>` +
        `<div class="metrics">` +
        `<span>synergy <b>${esc(fmt(c.synergy))}</b></span>` +
        `<span>lift <b>${esc(fmt(c.lift))}×</b></span>` +
        `<span>decks <b>${esc(c.num_decks)}/${esc(c.potential_decks)}</b></span>` +
        `<span>trend <b>${esc(fmt(c.trend))}</b></span>` +
        `</div></article>`
      ).join("");
      return `<section class="list-group" aria-label="${esc(list.name)}">` +
        `<h3>${esc(list.name)} <span class="count">(${esc(list.count)})</span></h3>` +
        `<div class="tile-grid">${tiles || "<p>No cards.</p>"}</div></section>`;
    }).join("");
  }

  function renderDecksPanel(data) {
    const decks = data.decks || [];
    if (!decks.length) return "<p>No decks in this selection.</p>";
    const agg = data.aggregate || {};
    const bands = agg.budget_counts || {};
    return `<p class="panel-lead">${esc(data.total_decks)} decks in this selection</p>` +
      `<p class="chips">` +
      Object.keys(bands).map((b) => `<span class="chip">${esc(BUDGET_LABELS[b] || b)}: <b>${esc(bands[b])}</b></span>`).join(" ") +
      `</p><ul class="rows">` + decks.map((d) =>
        `<li><a href="/decks/${enc(d.id)}">${esc(d.name)}</a>` +
        ` <span class="meta">${esc(d.saved_at)} · bracket ${esc(d.bracket)} · ${esc(d.budget_band)} · salt ${esc(d.salt_score)} · ${esc(d.card_count)} cards</span></li>`
      ).join("") + "</ul>";
  }

  // ------------------------------------------------------------ card/deck

  async function showCard(slug) {
    showSections(["card-section"]);
    const heading = $("card-heading");
    const view = $("card-view");
    heading.textContent = "Card";
    view.innerHTML = '<p class="meta">Loading…</p>';
    let data;
    try {
      data = await fetchJson("/cards/" + enc(slug));
    } catch (err) {
      if (err.status === 404) {
        heading.textContent = "Card not found";
        setTitle("Card not found");
        view.innerHTML = `<p>No card named <strong>${esc(slug)}</strong>. Try <a href="/cards">top cards</a> or the <a href="/">search</a>.</p>`;
        return;
      }
      view.innerHTML = `<p>Could not load card: ${esc(err.details || "error")}.</p>`;
      return;
    }
    const c = data.card || {};
    heading.textContent = c.name || slug;
    setTitle(c.name || "Card");
    const facts = [
      ["Type line", c.type_line || "—"],
      ["Mana cost", c.mana_cost || "—"],
      ["Mana value", fmt(c.cmc)],
      ["Category", data.category || c.category || "—"],
      ["Colour identity", (c.color_identity || []).join("") || "Colourless"],
      ["Salt score", fmt(data.salt_score)],
      ["Price", price(c.price_usd)],
      ["Released", c.released_at || "—"]
    ];
    const cmds = (data.commanders || []).map((x) =>
      `<li><a href="/commanders/${enc(x.slug)}">${esc(x.name)}</a>` +
      ` <span class="meta">${esc(x.num_decks)}/${esc(x.potential_decks)} decks · inclusion ${esc(pct(x.inclusion))} · synergy ${esc(fmt(x.synergy))} · lift ${esc(fmt(x.lift))}×</span></li>`
    ).join("");
    const sims = (data.similar_cards || []).map((x) =>
      `<li><a href="/cards/${enc(x.slug)}">${esc(x.name)}</a>` +
      ` <span class="meta">similarity ${esc(fmt(x.similarity))} · co-occur in ${esc(x.co_decks)} decks</span></li>`
    ).join("");
    const decks = (data.decks || []).map((id) =>
      `<li><a href="/decks/${enc(id)}">${esc(id)}</a></li>`
    ).join("");
    view.innerHTML =
      `<div class="hero">` +
      `<p class="chips">${pips(c.color_identity)} <span class="chip">${esc(data.category || c.category || "Card")}</span></p>` +
      (c.oracle_text ? `<p class="oracle">${esc(c.oracle_text)}</p>` : "") +
      `<dl class="facts">${facts.map(([k, v]) => `<div><dt>${esc(k)}</dt><dd>${esc(v)}</dd></div>`).join("")}</dl>` +
      `<p class="chips"><span class="meta">Tags:</span> ${tagChips(data.tags) || '<span class="meta">none</span>'}</p>` +
      `</div>` +
      `<h3>Commanders playing it</h3>` +
      (cmds ? `<ul class="rows">${cmds}</ul>` : "<p>No commander in the local corpus plays this card.</p>") +
      `<h3>Similar cards</h3>` +
      (sims ? `<ul class="rows">${sims}</ul>` : "<p>No similar cards in the local corpus.</p>") +
      `<h3>Decks containing it</h3>` +
      (decks ? `<ul class="chips plain">${decks}</ul>` : "<p>No local decks contain this card.</p>");
  }

  async function showDeck(id) {
    showSections(["deck-section"]);
    const heading = $("deck-heading");
    const view = $("deck-view");
    heading.textContent = "Deck";
    view.innerHTML = '<p class="meta">Loading…</p>';
    let data;
    try {
      data = await fetchJson("/decks/" + enc(id));
    } catch (err) {
      if (err.status === 404) {
        heading.textContent = "Deck not found";
        setTitle("Deck not found");
        view.innerHTML = `<p>No deck with id <strong>${esc(id)}</strong>. Browse <a href="/decks">all local decks</a>.</p>`;
        return;
      }
      view.innerHTML = `<p>Could not load deck: ${esc(err.details || "error")}.</p>`;
      return;
    }
    const d = data.deck || {};
    heading.textContent = d.name || id;
    setTitle(d.name || "Deck");
    const rows = (data.cards || []).map((c) =>
      `<tr><td>${esc(c.qty)}</td><td><a href="/cards/${enc(c.slug)}">${esc(c.name)}</a></td>` +
      `<td>${esc(c.type_line)}</td><td>${esc(c.mana_cost || "—")}</td><td>${esc(c.salt_score)}</td><td>${esc(price(c.price_usd))}</td></tr>`
    ).join("");
    view.innerHTML =
      `<div class="hero">` +
      `<p class="meta"><a href="${esc(d.commander_url || "/commanders/" + d.commander)}">${esc(d.commander_name || d.commander)}</a>` +
      ` · ${esc(d.saved_at)} · bracket ${esc(d.bracket)} · ${esc(d.budget_band)} (${esc(price(d.budget_usd))}) · salt ${esc(d.salt_score)}` +
      ` · ${esc(d.card_count)} cards (${esc(d.distinct_cards)} distinct) · source ${esc(d.source)}</p>` +
      `<p class="chips"><span class="chip">${esc(d.card_count)} cards</span> <span class="chip">${esc(price(data.total_price_usd))} listed</span> ` +
      tagChips(d.tags) + `</p></div>` +
      `<table><caption>Cards in ${esc(d.name)}</caption>` +
      `<thead><tr><th>Qty</th><th>Card</th><th>Type</th><th>Mana cost</th><th>Salt</th><th>Price</th></tr></thead>` +
      `<tbody>${rows || '<tr><td colspan="6">No cards.</td></tr>'}</tbody></table>`;
  }

  // ----------------------------------------------------------- route views

  async function renderRouteView(title, loader) {
    showSections(["route-section"]);
    const heading = $("route-heading");
    const host = $("route-view");
    heading.textContent = title;
    setTitle(title);
    host.innerHTML = '<p class="meta">Loading…</p>';
    const seq = ++state.routeSeq;
    try {
      const html = await loader();
      if (seq !== state.routeSeq) return;
      host.innerHTML = html;
    } catch (err) {
      if (seq !== state.routeSeq) return;
      host.innerHTML = `<p>Could not load this view: ${esc(err.details || "error")}.</p>`;
    }
  }

  async function cardsIndexHtml() {
    const data = await fetchJson("/top/cards?limit=100");
    const cards = data.cards || [];
    if (!cards.length) return "<p>No cards in the local corpus.</p>";
    return `<p class="panel-lead">${esc(cards.length)} cards ranked by inclusion across local decks</p>` +
      `<ol class="ranked">` + cards.map((c, i) =>
        `<li><span class="rank">${i + 1}</span><a href="/cards/${enc(c.slug)}">${esc(c.name)}</a>` +
        ` <span class="meta">${esc(c.category)} · ${esc(pct(c.inclusion))} inclusion · ${esc(c.num_decks)}/${esc(c.potential_decks)} decks · salt ${esc(c.salt_score)}</span></li>`
      ).join("") + `</ol>`;
  }

  async function decksIndexHtml() {
    const data = await fetchJson("/decks");
    const decks = data.decks || [];
    if (!decks.length) return "<p>No local decks imported.</p>";
    const agg = data.aggregate || {};
    const bands = agg.budget_counts || {};
    return `<p class="panel-lead">${esc(data.total_decks)} decks in the local corpus</p>` +
      `<p class="chips">` + Object.keys(bands).map((b) =>
        `<span class="chip">${esc(BUDGET_LABELS[b] || b)}: <b>${esc(bands[b])}</b></span>`
      ).join(" ") + `</p><div class="stack">` + decks.map((d) =>
        `<article class="list-card"><a class="card-name" href="/decks/${enc(d.id)}">${esc(d.name)}</a>` +
        `<div class="meta"><a href="/commanders/${enc(d.commander)}">${esc(d.commander_name)}</a> · ${esc(d.saved_at)} · bracket ${esc(d.bracket)} · ${esc(d.budget_band)} · salt ${esc(d.salt_score)} · ${esc(d.card_count)} cards</div>` +
        `<div class="chips">${tagChips(d.tags)}</div></article>`
      ).join("") + `</div>`;
  }

  async function tagsIndexHtml() {
    const data = await fetchJson("/tags");
    const tags = data.tags || [];
    if (!tags.length) return "<p>No tags in the local corpus.</p>";
    return `<p class="panel-lead">${esc(data.total_tags)} derived tags across local decks</p>` +
      barList(tags.map((t) => ({
        value: t.num_decks,
        html: `<a href="/tags/${enc(t.slug)}">${esc(t.tag)}</a> <span class="meta">${esc(t.num_cards)} cards</span>`
      })));
  }

  async function tagPageHtml(tag) {
    const data = await fetchJson("/tags/" + enc(tag));
    const cards = (data.cards || []).map((c) =>
      `<li><a href="/cards/${enc(c.slug)}">${esc(c.name)}</a>` +
      ` <span class="meta">${esc(c.type_line)} · ${esc(c.num_decks)}/${esc(c.potential_decks)} decks · salt ${esc(c.salt_score)}</span></li>`
    ).join("");
    const cmds = (data.commanders || []).map((c) =>
      `<li><a href="/commanders/${enc(c.slug)}">${esc(c.name)}</a>` +
      ` <span class="meta">${esc(c.num_decks)}/${esc(c.potential_decks)} decks</span></li>`
    ).join("");
    return `<p class="panel-lead">${esc(data.num_decks)}/${esc(data.potential_decks)} local decks · ${esc(data.num_cards)} tagged cards</p>` +
      `<h3>Cards with this tag</h3>` + (cards ? `<ul class="rows">${cards}</ul>` : "<p>No cards carry this tag.</p>") +
      `<h3>Commanders playing it</h3>` + (cmds ? `<ul class="rows">${cmds}</ul>` : "<p>No local commander decks use this tag.</p>");
  }

  async function topHtml() {
    const data = await fetchJson("/top?limit=10");
    const cmds = (data.commanders || []).map((c) =>
      `<li><span class="rank">${esc(c.rank || "")}</span><a href="/commanders/${enc(c.slug)}">${esc(c.name)}</a>` +
      ` <span class="meta">${esc(c.num_decks)} decks · salt ${esc(fmt(c.salt_avg))} · ${pips(c.color_identity)}</span></li>`
    ).join("");
    const cards = (data.cards || []).map((c, i) =>
      `<li><span class="rank">${i + 1}</span><a href="/cards/${enc(c.slug)}">${esc(c.name)}</a>` +
      ` <span class="meta">${esc(c.category)} · ${esc(pct(c.inclusion))} inclusion · ${esc(c.num_decks)}/${esc(c.potential_decks)} decks · salt ${esc(c.salt_score)}</span></li>`
    ).join("");
    return `<p class="panel-lead">Most played cards and most-built commanders in the local corpus</p>` +
      `<div class="grid-2"><div><h3>Top commanders</h3><ol class="ranked">${cmds || "<li>None</li>"}</ol></div>` +
      `<div><h3>Top cards</h3><ol class="ranked">${cards || "<li>None</li>"}</ol></div></div>`;
  }

  async function highSynergyHtml() {
    const data = await fetchJson("/high-synergy?limit=20");
    const items = data.items || [];
    if (!items.length) return "<p>No high-synergy cards in the local corpus.</p>";
    return `<p class="panel-lead">${esc(data.total_items)} cards ranked by synergy above baseline</p>` +
      `<ol class="ranked">` + items.map((c, i) => {
        const cmd = c.commander ? ` for <a href="/commanders/${enc(c.commander.slug)}">${esc(c.commander.name)}</a>` : "";
        return `<li><span class="rank">${i + 1}</span><a href="/cards/${enc(c.slug)}">${esc(c.name)}</a>` +
          `<span class="meta">${cmd} · synergy ${esc(fmt(c.synergy))} · lift ${esc(fmt(c.lift))}× · decks ${esc(c.num_decks)}/${esc(c.potential_decks)}</span></li>`;
      }).join("") + `</ol>`;
  }

  async function combosHtml() {
    const data = await fetchJson("/combos?limit=20");
    const items = data.items || [];
    if (!items.length) return "<p>No co-occurrence combos in the local corpus.</p>";
    return `<p class="panel-lead">${esc(data.total_items)} card pairs with positive co-occurrence synergy</p>` +
      `<ol class="ranked">` + items.map((c, i) => {
        const pair = (c.cards || []).map((x) => `<a href="/cards/${enc(x.slug)}">${esc(x.name)}</a>`).join(" + ");
        return `<li><span class="rank">${i + 1}</span>${pair}` +
          ` <span class="meta">co-decks ${esc(c.co_decks)} · synergy ${esc(fmt(c.synergy))} · lift ${esc(fmt(c.lift))}×</span></li>`;
      }).join("") + `</ol>`;
  }

  async function provenanceHtml() {
    const data = await fetchJson("/provenance");
    const imports = data.imports || [];
    const rows = imports.map((i) =>
      `<tr><td>${esc(i.source)}</td><td><code>${esc(i.sha256)}</code></td><td>${esc(i.bytes)}</td><td>${esc(i.imported_at)}</td></tr>`
    ).join("");
    return `<div class="hero"><p class="oracle">${esc(data.attribution)}</p></div>` +
      `<dl class="facts">` +
      `<div><dt>Embedded fixture</dt><dd><code>${esc(data.embedded_fixture)}</code></dd></div>` +
      `<div><dt>Fixture sha256</dt><dd><code>${esc(data.embedded_fixture_sha256)}</code></dd></div>` +
      `<div><dt>Notice sha256</dt><dd><code>${esc(data.notice_sha256)}</code></dd></div>` +
      `<div><dt>Provenance file</dt><dd><code>${esc(data.provenance_file)}</code></dd></div>` +
      `</dl><p class="meta">${esc(data.fixture_note || "")}</p>` +
      `<h3>Imported corpora</h3>` +
      (imports.length
        ? `<table><caption>Corpus imports recorded in provenance</caption><thead><tr><th>Source</th><th>sha256</th><th>Bytes</th><th>Imported</th></tr></thead><tbody>${rows}</tbody></table>`
        : "<p>No external corpora imported; the embedded synthetic fixture is in use.</p>");
  }

  async function searchHtml(q) {
    if (!q) return '<p>Enter a query to search local cards and commanders.</p>';
    const data = await fetchJson("/search?q=" + enc(q));
    const cmds = (data.commanders || []).map((c) =>
      `<li><a href="/commanders/${enc(c.slug)}">${esc(c.name)}</a> <span class="meta">commander · ${pips(c.color_identity)}</span></li>`
    ).join("");
    const cards = (data.cards || []).map((c) =>
      `<li><a href="/cards/${enc(c.slug)}">${esc(c.name)}</a>` +
      ` <span class="meta">card · ${esc(c.type_line)}${c.mana_cost ? " · " + esc(c.mana_cost) : ""} · MV ${esc(fmt(c.cmc))}</span></li>`
    ).join("");
    return `<p class="panel-lead">${esc(data.total)} results for “${esc(q)}” in the local corpus</p>` +
      (cmds ? `<h3>Commanders</h3><ul class="rows">${cmds}</ul>` : "") +
      (cards ? `<h3>Cards</h3><ul class="rows">${cards}</ul>` : "") +
      (!cmds && !cards ? "<p>No local cards or commanders match that query.</p>" : "");
  }

  // --------------------------------------------------------------- routing

  function parseRoute() {
    const path = location.pathname.replace(/\/+$/, "") || "/";
    const params = new URLSearchParams(location.search);
    let m;
    if (path === "/") return { view: "home" };
    if (path === "/commanders") return { view: "commanders" };
    if ((m = path.match(/^\/commanders\/([^/]+)$/))) return { view: "commander", slug: decodeURIComponent(m[1]), params };
    if (path === "/cards") return { view: "cards" };
    if ((m = path.match(/^\/cards\/([^/]+)$/))) return { view: "card", slug: decodeURIComponent(m[1]) };
    if (path === "/decks") return { view: "decks" };
    if ((m = path.match(/^\/decks\/([^/]+)$/))) return { view: "deck", id: decodeURIComponent(m[1]) };
    if (path === "/tags") return { view: "tags" };
    if ((m = path.match(/^\/tags\/([^/]+)$/))) return { view: "tag", tag: decodeURIComponent(m[1]) };
    if (path === "/top") return { view: "top" };
    if (path === "/high-synergy") return { view: "high-synergy" };
    if (path === "/combos") return { view: "combos" };
    if (path === "/provenance") return { view: "provenance" };
    if (path === "/search") return { view: "search", q: (params.get("q") || "").trim() };
    return { view: "notfound", path };
  }

  async function renderRoute() {
    closeNav();
    const r = parseRoute();
    if (r.view === "home") {
      setTitle("");
      $("directory-heading").textContent = "Commander directory";
      showSections(["overview-section", "directory-section"]);
      await Promise.all([loadCommanders(), loadOverview()]);
      return;
    }
    if (r.view === "commanders") {
      setTitle("Commanders");
      $("directory-heading").textContent = "Commanders";
      showSections(["directory-section"]);
      await loadCommanders();
      return;
    }
    if (r.view === "commander") { showSections(["commander-section"]); await showCommander(r.slug, r.params); return; }
    if (r.view === "card") { await showCard(r.slug); return; }
    if (r.view === "deck") { await showDeck(r.id); return; }
    if (r.view === "cards") { await renderRouteView("Cards", cardsIndexHtml); return; }
    if (r.view === "decks") { await renderRouteView("Decks", decksIndexHtml); return; }
    if (r.view === "tags") { await renderRouteView("Tags", tagsIndexHtml); return; }
    if (r.view === "tag") { await renderRouteView("Tag: " + r.tag, () => tagPageHtml(r.tag)); return; }
    if (r.view === "top") { await renderRouteView("Top", topHtml); return; }
    if (r.view === "high-synergy") { await renderRouteView("High synergy", highSynergyHtml); return; }
    if (r.view === "combos") { await renderRouteView("Combos", combosHtml); return; }
    if (r.view === "provenance") { await renderRouteView("Provenance", provenanceHtml); return; }
    if (r.view === "search") {
      $("search-q").value = r.q;
      await renderRouteView("Search results", () => searchHtml(r.q));
      return;
    }
    await renderRouteView("Not found", () =>
      Promise.resolve(`<p>No local page at <code>${esc(r.path)}</code>. <a href="/">Return to search</a>.</p>`));
  }

  function navigate(url) {
    history.pushState(null, "", url);
    renderRoute();
  }

  // ---------------------------------------------------------------- events

  $("nav-toggle").addEventListener("click", () => {
    const nav = $("primary-nav");
    const open = nav.classList.toggle("open");
    $("nav-toggle").setAttribute("aria-expanded", open ? "true" : "false");
  });

  $("search-form").addEventListener("submit", (e) => {
    e.preventDefault();
    const q = $("search-q").value.trim();
    if (!q) { $("search-status").textContent = "Enter a query."; return; }
    $("search-status").textContent = "";
    navigate("/search?q=" + enc(q));
  });

  let acTimer = null;
  $("search-q").addEventListener("input", () => {
    clearTimeout(acTimer);
    const q = $("search-q").value.trim();
    const list = $("search-suggestions");
    if (!q) { list.innerHTML = ""; return; }
    acTimer = setTimeout(async () => {
      try {
        const data = await fetchJson("/autocomplete?q=" + enc(q));
        list.innerHTML = (data.data || []).map((n) => `<option value="${esc(n)}"></option>`).join("");
      } catch (_) { list.innerHTML = ""; }
    }, 180);
  });

  const clearSearch = () => {
    $("search-q").value = "";
    $("search-suggestions").innerHTML = "";
    $("search-status").textContent = "";
    if (location.pathname === "/search") navigate("/");
  };
  $("clear-link").addEventListener("click", (e) => { e.preventDefault(); clearSearch(); });
  $("clear-link").addEventListener("keydown", (e) => {
    if (e.key === "Enter" || e.key === " ") { e.preventDefault(); clearSearch(); }
  });

  $("filter-form").addEventListener("submit", (e) => { e.preventDefault(); loadCommanders(); });

  $("commander-filter-form").addEventListener("submit", (e) => {
    e.preventDefault();
    const slug = state.cmd.slug;
    if (!slug) return;
    const qs = formParams($("commander-filter-form"));
    navigate(`/commanders/${enc(slug)}${qs ? "?" + qs : ""}`);
  });

  const resetCommanderFilters = (e) => {
    if (e) e.preventDefault();
    if (state.cmd.slug) navigate(`/commanders/${enc(state.cmd.slug)}`);
  };
  $("cf-reset").addEventListener("click", resetCommanderFilters);
  $("cf-reset").addEventListener("keydown", (e) => {
    if (e.key === "Enter" || e.key === " ") resetCommanderFilters(e);
  });

  $("commander-tabs").addEventListener("click", (e) => {
    const tab = e.target.closest('[role="tab"]');
    if (!tab || !tab.dataset.key) return;
    selectPanel(tab.dataset.key, true);
  });

  $("commander-tabs").addEventListener("keydown", (e) => {
    const tab = e.target.closest('[role="tab"]');
    if (!tab || !tab.dataset.key) return;
    const keys = PANELS.map((p) => p[0]);
    const idx = keys.indexOf(tab.dataset.key);
    if (idx < 0) return;
    let next = null;
    if (e.key === "ArrowRight") next = (idx + 1) % keys.length;
    else if (e.key === "ArrowLeft") next = (idx - 1 + keys.length) % keys.length;
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = keys.length - 1;
    if (next === null) return;
    e.preventDefault();
    selectPanel(keys[next], true);
  });

  document.addEventListener("click", (e) => {
    if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
    const a = e.target.closest("a[href]");
    if (!a) return;
    if (a.id === "clear-link" || a.id === "cf-reset" || a.classList.contains("skip-link")) return;
    const href = a.getAttribute("href");
    if (!href || href.charAt(0) !== "/" || href.startsWith("//")) return;
    if (a.target && a.target !== "_self") return;
    e.preventDefault();
    navigate(href);
  });

  window.addEventListener("popstate", renderRoute);

  renderRoute();
})();
