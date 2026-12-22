/* P05 EDHREC local port — embedded client, no external requests or CDN. */
(function () {
  const $ = (id) => document.getElementById(id);
  const esc = (s) => String(s == null ? "" : s).replace(/[&<>"']/g, (c) => (
    { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]
  ));
  const params = () => {
    const p = new URLSearchParams();
    const form = $("filter-form");
    for (const [k, v] of new FormData(form).entries()) {
      if (String(v).trim() !== "") p.set(k, String(v).trim());
    }
    return p.toString();
  };

  async function loadCommanders() {
    const qs = params();
    const res = await fetch("/commanders" + (qs ? "?" + qs : ""));
    const data = await res.json();
    const ul = $("commander-list");
    ul.innerHTML = "";
    for (const c of data.commanders || []) {
      const li = document.createElement("li");
      li.innerHTML = `<a href="/commanders/${encodeURIComponent(c.slug)}" data-slug="${esc(c.slug)}">${esc(c.name)}</a>` +
        ` <span class="metrics">decks ${esc(c.num_decks)} · salt ${esc(c.salt_avg)} · ${esc((c.color_identity || []).join(""))}</span>`;
      ul.appendChild(li);
    }
    if (!(data.commanders || []).length) ul.innerHTML = "<li>No commanders match these filters.</li>";
  }

  const panels = [
    ["cards", "Cards"], ["decks", "Decks"], ["tags", "Tags"],
    ["budgets", "Budgets"], ["brackets", "Brackets"], ["savedates", "Savedates"],
    ["similar", "Similar"], ["average-deck", "Average deck"], ["high-synergy", "High synergy"]
  ];

  async function showCommander(slug) {
    const res = await fetch("/commanders/" + encodeURIComponent(slug));
    if (!res.ok) { $("commander-panels").innerHTML = "<p>Commander not found.</p>"; return; }
    const c = await res.json();
    $("commander-heading").textContent = `${c.commander.name} — ${(c.commander.color_identity || []).join("")} — ${c.num_decks} decks`;
    const tabs = $("commander-tabs");
    tabs.innerHTML = "";
    for (const [key, label] of panels) {
      const a = document.createElement("a");
      a.href = `#${key}`;
      a.setAttribute("role", "tab");
      a.setAttribute("aria-selected", key === "cards" ? "true" : "false");
      a.textContent = label;
      a.onclick = (ev) => { ev.preventDefault(); loadPanel(slug, key, a); };
      tabs.appendChild(a);
      tabs.appendChild(document.createTextNode(" "));
    }
    await loadPanel(slug, "cards", tabs.querySelector('[role="tab"]'));
    $("commander-panels").insertAdjacentHTML("afterbegin", "<p id=\"commander-summary\"></p>");
    const jd = c.container.json_dict;
    $("commander-summary").innerHTML =
      `<div class="card"><strong>Tags:</strong> ${esc(JSON.stringify(jd.tag_counts))}<br>` +
      `<strong>Budgets:</strong> ${esc(JSON.stringify(jd.budget_counts))}<br>` +
      `<strong>Brackets:</strong> ${esc(JSON.stringify(jd.bracket_counts))}<br>` +
      `<strong>Savedates:</strong> ${esc(JSON.stringify(jd.savedate_counts))}</div>`;
  }

  async function loadPanel(slug, key, clickedTab) {
    if (clickedTab) {
      document.querySelectorAll('#commander-tabs [role="tab"]').forEach((el) => el.setAttribute("aria-selected", "false"));
      clickedTab.setAttribute("aria-selected", "true");
    }
    const res = await fetch(`/commanders/${encodeURIComponent(slug)}/${key}`);
    const data = await res.json();
    const host = $("commander-panels");
    let old = $("panel-body");
    if (old) old.remove();
    const div = document.createElement("div");
    div.id = "panel-body";
    div.innerHTML = renderPanel(key, data);
    host.appendChild(div);
  }

  function renderPanel(key, data) {
    if (key === "cards") {
      return (data.lists || []).map((list) => {
        const rows = (list.cards || []).map((c) =>
          `<div class="card"><a href="/cards/${encodeURIComponent(c.slug)}" data-card="${esc(c.slug)}">${esc(c.name)}</a>` +
          `<div class="metrics">synergy ${esc(c.synergy)} · lift ${esc(c.lift)} · decks ${esc(c.num_decks)}/${esc(c.potential_decks)} · trend ${esc(c.trend)} (z ${esc(c.trend_zscore)})</div></div>`
        ).join("");
        return `<h3>${esc(list.name)} (${list.count})</h3>${rows || "<p>No cards.</p>"}`;
      }).join("");
    }
    if (key === "average-deck") {
      const rows = (data.cards || []).map((c) =>
        `<li>${esc(c.qty)}x <a href="/cards/${encodeURIComponent(c.slug)}">${esc(c.name)}</a> <span class="metrics">avg ${esc(c.average_quantity)} · inclusion ${esc(c.inclusion)}</span></li>`
      ).join("");
      return `<p>${esc(data.deck_count)} decks · ${esc(data.total_cards)} cards</p><ul>${rows}</ul>`;
    }
    if (key === "decks") {
      return (data.decks || []).map((d) =>
        `<div class="card"><a href="/decks/${encodeURIComponent(d.id)}" data-deck="${esc(d.id)}">${esc(d.name)}</a>` +
        `<div class="metrics">${esc(d.saved_at)} · bracket ${esc(d.bracket)} · ${esc(d.budget_band)} · salt ${esc(d.salt_score)}</div></div>`
      ).join("") || "<p>No decks.</p>";
    }
    return `<pre>${esc(JSON.stringify(data, null, 2))}</pre>`;
  }

  async function showCard(slug) {
    const res = await fetch("/cards/" + encodeURIComponent(slug));
    if (!res.ok) { $("card-view").innerHTML = "<p>Card not found.</p>"; return; }
    const c = await res.json();
    const cmds = (c.commanders || []).map((x) =>
      `<li><a href="/commanders/${encodeURIComponent(x.slug)}">${esc(x.name)}</a> — ${esc(x.num_decks)}/${esc(x.potential_decks)} decks (synergy ${esc(x.synergy)})</li>`
    ).join("");
    const sims = (c.similar_cards || []).map((x) =>
      `<li><a href="/cards/${encodeURIComponent(x.slug)}">${esc(x.name)}</a> — similarity ${esc(x.similarity)}</li>`
    ).join("");
    $("card-view").innerHTML = `<div class="card"><h3>${esc(c.card.name)}</h3>` +
      `<div>${esc(c.card.type_line)} · salt ${esc(c.salt_score)} · tags ${esc((c.tags || []).join(", "))}</div>` +
      `<h4>Commanders playing it</h4><ul>${cmds || "<li>None</li>"}</ul>` +
      `<h4>Similar cards</h4><ul>${sims || "<li>None</li>"}</ul></div>`;
  }

  async function showDeck(id) {
    const res = await fetch("/decks/" + encodeURIComponent(id));
    if (!res.ok) { $("deck-view").innerHTML = "<p>Deck not found.</p>"; return; }
    const d = await res.json();
    const rows = (d.cards || []).map((c) =>
      `<tr><td>${esc(c.qty)}</td><td><a href="/cards/${encodeURIComponent(c.slug)}">${esc(c.name)}</a></td><td>${esc(c.type_line)}</td><td>${esc(c.salt_score)}</td></tr>`
    ).join("");
    $("deck-view").innerHTML = `<div class="card"><h3>${esc(d.deck.name)}</h3>` +
      `<div class="metrics">${esc(d.deck.commander_name)} · ${esc(d.deck.saved_at)} · bracket ${esc(d.deck.bracket)} · ${esc(d.deck.budget_band)} · salt ${esc(d.deck.salt_score)}</div>` +
      `<table><thead><tr><th>Qty</th><th>Card</th><th>Type</th><th>Salt</th></tr></thead><tbody>${rows}</tbody></table></div>`;
  }

  async function route() {
    const hash = location.hash.replace(/^#/, "");
    const path = location.pathname;
    if (path.startsWith("/cards/")) await showCard(decodeURIComponent(path.slice("/cards/".length)));
    else if (path.startsWith("/decks/")) await showDeck(decodeURIComponent(path.slice("/decks/".length)));
    else if (path.startsWith("/commanders/")) await showCommander(decodeURIComponent(path.slice("/commanders/".length)));
    else if (hash.startsWith("/commanders/")) await showCommander(decodeURIComponent(hash.slice("/commanders/".length)));
  }

  $("search-form").onsubmit = async (e) => {
    e.preventDefault();
    const q = $("search-q").value.trim();
    if (!q) { $("search-out").textContent = "Enter a query."; return; }
    const res = await fetch("/search?q=" + encodeURIComponent(q));
    $("search-out").textContent = JSON.stringify(await res.json(), null, 2);
  };
  $("clear-link").onclick = (e) => { e.preventDefault(); $("search-q").value = ""; $("search-out").textContent = ""; };
  $("filter-form").onsubmit = (e) => { e.preventDefault(); loadCommanders(); };
  document.addEventListener("click", (e) => {
    const card = e.target.closest("a[data-card]");
    if (card) { e.preventDefault(); history.pushState(null, "", "/cards/" + encodeURIComponent(card.dataset.card)); showCard(card.dataset.card); }
    const deck = e.target.closest("a[data-deck]");
    if (deck) { e.preventDefault(); history.pushState(null, "", "/decks/" + encodeURIComponent(deck.dataset.deck)); showDeck(deck.dataset.deck); }
    const cmd = e.target.closest("a[data-slug]");
    if (cmd) { e.preventDefault(); history.pushState(null, "", "/commanders/" + encodeURIComponent(cmd.dataset.slug)); showCommander(cmd.dataset.slug); }
  });
  window.addEventListener("popstate", route);
  loadCommanders();
  route();
})();
