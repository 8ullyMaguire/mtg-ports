// P19 MTG Desktop Companion embedded UI controller. No external URLs.
(function () {
  "use strict";

  const $ = (id) => document.getElementById(id);
  const statusEl = $("status");
  const PAGE = (document.body && document.body.getAttribute("data-page")) || "collection";

  function setStatus(msg, isError) {
    if (!statusEl) return;
    statusEl.textContent = msg;
    statusEl.classList.toggle("error", !!isError);
  }

  function esc(value) {
    return String(value === undefined || value === null ? "" : value)
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;")
      .replace(/'/g, "&#39;");
  }

  async function api(path, options) {
    const opts = Object.assign({ headers: { "Content-Type": "application/json" } }, options || {});
    const resp = await fetch(path, opts);
    const text = await resp.text();
    let data;
    try {
      data = text ? JSON.parse(text) : {};
    } catch (err) {
      data = { object: "raw", text: text };
    }
    if (!resp.ok) {
      const code = data && data.code ? data.code : "http_" + resp.status;
      const details = data && data.details ? data.details : text;
      throw new Error(code + ": " + details);
    }
    return data;
  }

  // ---- Data tables (filter, page length, pagination) -------------------
  const dtState = Object.create(null);
  let dtSeq = 0;

  function dtMatching(id) {
    const st = dtState[id];
    const q = st.filter.trim().toLowerCase();
    if (!q) return st.rows;
    return st.rows.filter((row) => row.join(" ").toLowerCase().indexOf(q) !== -1);
  }

  function dtShell(id) {
    const st = dtState[id];
    const all = dtMatching(id);
    const pages = Math.max(1, Math.ceil(all.length / st.length));
    if (st.page > pages - 1) st.page = pages - 1;
    if (st.page < 0) st.page = 0;
    const start = st.page * st.length;
    const pageRows = all.slice(start, start + st.length);
    let html = '<div class="dt" data-dt="' + id + '">';
    html += '<div class="dt-controls">';
    html += '<label class="dt-length-label" for="' + id + '-len">Show <select id="' + id + '-len" class="dt-length" data-dt="' + id + '" aria-label="Rows per page for ' + esc(st.caption) + '">';
    [10, 25, 50, 100].forEach((n) => {
      html += '<option value="' + n + '"' + (n === st.length ? " selected" : "") + ">" + n + "</option>";
    });
    html += "</select> entries</label>";
    html += '<label class="dt-filter-label" for="' + id + '-filter">Filter <input id="' + id + '-filter" class="dt-filter" data-dt="' + id + '" type="search" value="' + esc(st.filter) + '" aria-label="Filter rows in ' + esc(st.caption) + '"></label>';
    html += "</div>";
    html += "<table><caption>" + esc(st.caption) + "</caption><thead><tr>";
    st.headers.forEach((h) => { html += '<th scope="col">' + esc(h) + "</th>"; });
    html += "</tr></thead><tbody>";
    if (!all.length) {
      html += '<tr><td class="empty" colspan="' + st.headers.length + '">No data available in ' + esc(st.caption) + ".</td></tr>";
    } else {
      pageRows.forEach((row) => {
        html += "<tr>";
        row.forEach((cell) => { html += "<td>" + esc(cell) + "</td>"; });
        html += "</tr>";
      });
    }
    html += "</tbody></table>";
    html += '<div class="dt-footer"><span class="dt-info">Showing ' + (all.length ? start + 1 : 0) + " to " + Math.min(start + st.length, all.length) + " of " + all.length + " entries</span>";
    html += '<span class="dt-pager"><button type="button" class="dt-prev" data-dt="' + id + '"' + (st.page === 0 ? " disabled" : "") + ' aria-label="Previous page of ' + esc(st.caption) + '">Previous</button>' +
      '<span class="dt-page">' + (st.page + 1) + " / " + pages + "</span>" +
      '<button type="button" class="dt-next" data-dt="' + id + '"' + (st.page >= pages - 1 ? " disabled" : "") + ' aria-label="Next page of ' + esc(st.caption) + '">Next</button></span></div>';
    html += "</div>";
    return html;
  }

  function dtRerender(id, focusFilter) {
    const el = document.querySelector('.dt[data-dt="' + id + '"]');
    if (!el) return;
    const holder = document.createElement("div");
    holder.innerHTML = dtShell(id);
    el.replaceWith(holder.firstElementChild);
    if (focusFilter) {
      const input = $(id + "-filter");
      if (input) {
        input.focus();
        const v = input.value;
        input.value = "";
        input.value = v;
      }
    }
  }

  function table(caption, headers, rows) {
    const id = "dt" + (++dtSeq);
    dtState[id] = { caption: caption, headers: headers, rows: rows || [], length: 10, page: 0, filter: "" };
    return dtShell(id);
  }

  function setStat(id, value) {
    const el = $(id);
    if (el) el.textContent = String(value);
  }

  function money(cents) {
    if (cents === null || cents === undefined) return "—";
    return "$" + (Number(cents) / 100).toFixed(2);
  }

  function renderJson(targetId, value) {
    const el = $(targetId);
    if (el) el.innerHTML = "<pre>" + esc(JSON.stringify(value, null, 2)) + "</pre>";
  }

  // ---- Search -----------------------------------------------------------
  async function searchCards(event) {
    if (event) event.preventDefault();
    const q = $("search-input").value;
    try {
      const data = await api("/api/search", { method: "POST", body: JSON.stringify({ q: q, limit: 50, offset: 0 }) });
      const rows = data.cards.map((c) => [c.name, c.set_code + " " + c.collector_number, c.rarity, c.mana_cost || "-", c.cmc, c.type_line]);
      $("search-results").innerHTML =
        "<p>" + data.total + " catalogue matches for <strong>" + esc(q) + "</strong></p>" +
        table("Catalogue search results", ["Name", "Set", "Rarity", "Mana cost", "CMC", "Type"], rows);
      setStatus("Search returned " + data.total + " matches.", false);
    } catch (err) {
      setStatus(err.message, true);
      $("search-results").innerHTML = '<p class="error">' + esc(err.message) + "</p>";
    }
  }

  function runGlobalSearch(event) {
    if (event) event.preventDefault();
    const input = $("global-search");
    const q = input ? input.value.trim() : "";
    if (!q) return;
    if (PAGE === "search") {
      $("search-input").value = q;
      searchCards();
    } else {
      window.location.href = "/search?q=" + encodeURIComponent(q);
    }
  }

  // ---- Collection ------------------------------------------------------
  async function refreshCollection() {
    try {
      const data = await api("/api/collection");
      $("collection-summary").innerHTML =
        "<p>" + data.total_rows + " collection rows, " + data.total_copies + " copies; finishes normal " +
        data.finishes.normal + ", foil " + data.finishes.foil + ", etched " + data.finishes.etched + ".</p>";
      const rows = data.items.map((i) => [i.id, i.name, i.set_code, i.collector_number, i.condition, i.foil ? "yes" : "no", i.etched ? "yes" : "no", i.quantity]);
      $("collection-table").innerHTML = table("Collection", ["ID", "Name", "Set", "Collector", "Condition", "Foil", "Etched", "Qty"], rows);
      setStat("stat-rows", data.total_rows);
      setStat("stat-copies", data.total_copies);
      setStat("stat-foil", (data.finishes.foil || 0) + (data.finishes.etched || 0));
      setStatus("Collection refreshed.", false);
    } catch (err) {
      setStatus(err.message, true);
    }
  }

  async function addCollection(event) {
    event.preventDefault();
    const body = {
      name: $("collection-name").value,
      set_code: $("collection-set").value,
      collector_number: $("collection-collector").value,
      condition: $("collection-condition").value,
      quantity: Number($("collection-quantity").value || 1),
      foil: $("collection-foil").checked,
      etched: $("collection-etched").checked
    };
    try {
      await api("/api/collection", { method: "POST", body: JSON.stringify(body) });
      setStatus("Collection item added.", false);
      await refreshCollection();
    } catch (err) {
      setStatus(err.message, true);
    }
  }

  async function importCollection(event) {
    event.preventDefault();
    try {
      const data = await api("/api/collection/import", { method: "POST", body: JSON.stringify({ csv: $("collection-csv").value, source: "ui:collection_import" }) });
      setStatus("Imported " + data.rows + " rows (" + data.total_copies + " copies).", false);
      await refreshCollection();
    } catch (err) {
      setStatus(err.message, true);
    }
  }

  async function loadSampleCollection() {
    const resp = await fetch("/api/sample-collection");
    $("collection-csv").value = await resp.text();
    setStatus("Sample collection fixture loaded into the import box.", false);
  }

  async function clearCollection() {
    try {
      const data = await api("/api/collection");
      for (const item of data.items) {
        await api("/api/collection/" + item.id, { method: "DELETE" });
      }
      setStatus("Cleared " + data.items.length + " collection rows.", false);
      await refreshCollection();
    } catch (err) {
      setStatus(err.message, true);
    }
  }

  // ---- Wishlist / stock ------------------------------------------------
  async function refreshWishlist() {
    try {
      const data = await api("/api/wishlist");
      const rows = data.items.map((i) => [i.id, i.name, i.set_code, i.condition, i.foil ? "yes" : "no", i.etched ? "yes" : "no", i.quantity, i.target_cents === null ? "-" : i.target_cents, i.notes]);
      $("wishlist-table").innerHTML = table("Wishlist", ["ID", "Name", "Set", "Condition", "Foil", "Etched", "Qty", "Target cents", "Notes"], rows);
      setStatus("Wishlist refreshed.", false);
    } catch (err) {
      setStatus(err.message, true);
    }
  }

  async function addWishlist(event) {
    event.preventDefault();
    const body = {
      name: $("wishlist-name").value,
      set_code: $("wishlist-set").value,
      quantity: Number($("wishlist-quantity").value || 1),
      target_cents: $("wishlist-target").value === "" ? null : Number($("wishlist-target").value),
      notes: $("wishlist-notes").value,
      foil: $("wishlist-foil").checked,
      etched: $("wishlist-etched").checked
    };
    try {
      await api("/api/wishlist", { method: "POST", body: JSON.stringify(body) });
      setStatus("Wishlist item added.", false);
      await refreshWishlist();
    } catch (err) {
      setStatus(err.message, true);
    }
  }

  async function refreshStock() {
    try {
      const data = await api("/api/stock");
      const rows = data.items.map((i) => [i.id, i.name, i.set_code, i.condition, i.foil ? "yes" : "no", i.etched ? "yes" : "no", i.quantity, i.ask_cents === null ? "-" : i.ask_cents]);
      $("stock-table").innerHTML = table("Stock", ["ID", "Name", "Set", "Condition", "Foil", "Etched", "Qty", "Ask cents"], rows);
      setStat("stock-stat-cards", data.items.length);
      setStat("stock-stat-foil", data.items.filter((i) => i.foil || i.etched).reduce((a, i) => a + (i.quantity || 0), 0));
      setStat("stock-stat-value", money(data.items.reduce((a, i) => a + (i.ask_cents === null ? 0 : i.ask_cents * (i.quantity || 0)), 0)));
      setStatus("Stock refreshed.", false);
    } catch (err) {
      setStatus(err.message, true);
    }
  }

  async function addStock(event) {
    event.preventDefault();
    const body = {
      name: $("stock-name").value,
      set_code: $("stock-set").value,
      quantity: Number($("stock-quantity").value || 1),
      ask_cents: $("stock-ask").value === "" ? null : Number($("stock-ask").value),
      condition: $("stock-condition").value
    };
    try {
      await api("/api/stock", { method: "POST", body: JSON.stringify(body) });
      setStatus("Stock item added.", false);
      await refreshStock();
    } catch (err) {
      setStatus(err.message, true);
    }
  }

  // ---- Decks -----------------------------------------------------------
  async function refreshDecks() {
    try {
      const data = await api("/api/decks");
      const rows = data.decks.map((d) => [d.id, d.name, d.mode, d.format, d.commander || "-", d.total_cards, d.main_count]);
      $("decks-table").innerHTML = table("Decks", ["ID", "Name", "Mode", "Format", "Commander", "Total", "Main"], rows);
      setStatus("Decks refreshed.", false);
    } catch (err) {
      setStatus(err.message, true);
    }
  }

  async function createDeck(event) {
    event.preventDefault();
    const body = {
      name: $("deck-name").value,
      mode: $("deck-mode").value,
      format: $("deck-format").value,
      commander: $("deck-commander").value || null
    };
    try {
      const data = await api("/api/decks", { method: "POST", body: JSON.stringify(body) });
      setStatus("Created deck #" + data.id + " " + data.name, false);
      await refreshDecks();
      await showDeck(data.id);
    } catch (err) {
      setStatus(err.message, true);
    }
  }

  async function importDeck(event) {
    event.preventDefault();
    try {
      const data = await api("/api/decks/import", {
        method: "POST",
        body: JSON.stringify({
          name: $("deck-import-name").value,
          format: $("deck-import-format").value,
          text: $("deck-import-text").value,
          source: "ui:deck_import"
        })
      });
      setStatus("Imported deck #" + data.deck_id + " (" + data.total_cards + " cards, " + data.detected_format + ").", false);
      await refreshDecks();
      await showDeck(data.deck_id);
    } catch (err) {
      setStatus(err.message, true);
    }
  }

  async function loadSampleDeck() {
    const resp = await fetch("/api/sample-deck");
    $("deck-import-text").value = await resp.text();
    setStatus("Sample MTGA deck fixture loaded.", false);
  }

  async function showDeck(id) {
    try {
      const deck = await api("/api/decks/" + id);
      const rows = deck.cards.map((c) => [c.board, c.qty, c.name, c.set_code + " " + c.collector_number, c.condition]);
      const curve = deck.stats.curve.join(",");
      $("deck-detail").innerHTML =
        "<h3>Deck #" + esc(deck.id) + " — " + esc(deck.name) + "</h3>" +
        "<p>Mode " + esc(deck.mode) + " | format " + esc(deck.format) + " | total " + deck.stats.total_cards +
        " | main " + deck.stats.main_count + " | sideboard " + deck.stats.sideboard_count +
        " | average cmc " + deck.stats.average_cmc + " | curve [" + esc(curve) + "]</p>" +
        table("Deck cards", ["Board", "Qty", "Name", "Set", "Condition"], rows) +
        '<div class="row"><button type="button" data-deck-action="stats" data-deck-id="' + deck.id + '">Load stats</button>' +
        '<button type="button" data-deck-action="standard" data-deck-id="' + deck.id + '" class="btn-ghost">Check sample Standard</button>' +
        '<button type="button" data-deck-action="export" data-deck-id="' + deck.id + '" class="btn-ghost">Export MTGA</button></div>' +
        '<pre id="deck-action-output"></pre>';
      setStatus("Deck #" + deck.id + " loaded.", false);
    } catch (err) {
      setStatus(err.message, true);
    }
  }

  async function deckAction(action, id) {
    try {
      let data;
      if (action === "stats") data = await api("/api/decks/" + id + "/stats");
      else if (action === "export") data = await api("/api/decks/" + id + "/export?format=mtga");
      else data = await api("/api/decks/" + id + "/legality?format=" + encodeURIComponent(action));
      const out = $("deck-action-output");
      if (out) out.textContent = JSON.stringify(data, null, 2);
      setStatus("Deck action " + action + " completed.", false);
    } catch (err) {
      setStatus(err.message, true);
    }
  }

  // ---- Prices / dashboard / alerts ------------------------------------
  async function refreshPrices() {
    try {
      const data = await api("/api/prices");
      const rows = data.entries.slice(0, 80).map((p) => [p.card_name, p.set_code, p.vendor, p.finish, p.price_cents, p.currency]);
      $("prices-table").innerHTML = table("Prices (" + data.total + " rows, first 80 shown)", ["Card", "Set", "Vendor", "Finish", "Cents", "Currency"], rows);
      setStatus("Prices refreshed.", false);
    } catch (err) {
      setStatus(err.message, true);
    }
  }

  function valuationRows(valuation) {
    const rows = [];
    (valuation.by_vendor || []).forEach((v) => {
      rows.push([v.vendor, v.currency, v.total_cents === null ? "n/a" : v.total_cents, v.missing.length, v.priced_lines]);
    });
    return rows;
  }

  async function refreshDashboard() {
    try {
      const data = await api("/api/dashboard");
      $("dashboard-view").innerHTML =
        "<h3>Collection valuation</h3>" +
        table("Collection by vendor", ["Vendor", "Currency", "Total cents", "Missing", "Priced lines"], valuationRows(data.collection)) +
        "<h3>Stock valuation</h3>" +
        table("Stock by vendor", ["Vendor", "Currency", "Total cents", "Missing", "Priced lines"], valuationRows(data.stock)) +
        "<h3>Wishlist valuation</h3>" +
        table("Wishlist by vendor", ["Vendor", "Currency", "Total cents", "Missing", "Priced lines"], valuationRows(data.wishlist)) +
        "<h3>Deck valuations</h3>" +
        table("Decks", ["Deck", "Vendor", "Currency", "Total cents", "Missing"],
          (data.decks || []).flatMap((d) => valuationRows(d.valuation).map((r) => [d.name].concat(r.slice(0, 4)))));
      const tcg = (data.collection.by_vendor || []).filter((v) => v.vendor === "tcgplayer")[0];
      if (tcg) setStat("stat-value", money(tcg.total_cents));
      setStatus("Price dashboard refreshed.", false);
    } catch (err) {
      setStatus(err.message, true);
    }
  }

  async function refreshAlerts() {
    try {
      const data = await api("/api/alerts");
      const rows = data.alerts.map((a) => [a.id, a.card_name, a.set_code, a.vendor, a.direction, a.threshold_cents, a.last_price_cents === null ? "-" : a.last_price_cents, a.triggered ? "triggered" : "armed"]);
      $("alerts-table").innerHTML = table("Price alerts", ["ID", "Card", "Set", "Vendor", "Direction", "Threshold", "Last price", "State"], rows);
      setStatus("Alerts refreshed.", false);
    } catch (err) {
      setStatus(err.message, true);
    }
  }

  async function createAlert(event) {
    event.preventDefault();
    try {
      await api("/api/alerts", {
        method: "POST",
        body: JSON.stringify({
          card_name: $("alert-card").value,
          vendor: $("alert-vendor").value,
          direction: $("alert-direction").value,
          threshold_cents: Number($("alert-threshold").value)
        })
      });
      setStatus("Alert created.", false);
      await refreshAlerts();
    } catch (err) {
      setStatus(err.message, true);
    }
  }

  async function evaluateAlerts() {
    try {
      const data = await api("/api/alerts/evaluate", { method: "POST", body: "{}" });
      setStatus("Evaluated " + data.evaluated + " alerts, fired " + data.fired.length + ", missing prices " + data.missing.length + ".", false);
      await refreshAlerts();
    } catch (err) {
      setStatus(err.message, true);
    }
  }

  // ---- Sealed ----------------------------------------------------------
  async function sealedGenerate() {
    try {
      const data = await api("/api/sealed/generate", {
        method: "POST",
        body: JSON.stringify({
          seed: $("sealed-seed").value,
          set_code: $("sealed-set").value,
          boosters: Number($("sealed-boosters").value || 6)
        })
      });
      const rows = data.cards.map((c) => [c.name, c.set_code, c.rarity, c.qty]);
      $("sealed-output").innerHTML =
        "<p>Sealed pool for " + esc(data.set_code) + " seed " + esc(data.seed_input) + ": " + data.total_cards + " cards.</p>" +
        table("Sealed pool cards", ["Name", "Set", "Rarity", "Qty"], rows);
      setStatus("Generated sealed pool.", false);
    } catch (err) {
      setStatus(err.message, true);
    }
  }

  async function sealedBuild() {
    try {
      const data = await api("/api/sealed/build", {
        method: "POST",
        body: JSON.stringify({
          seed: $("sealed-seed").value,
          set_code: $("sealed-set").value,
          boosters: Number($("sealed-boosters").value || 6),
          name: $("sealed-deck-name").value
        })
      });
      const main = data.plan.main || [];
      const rows = main.map((c) => [c.name, c.set_code, c.rarity, c.qty]);
      $("sealed-output").innerHTML =
        "<p>Built sealed deck #" + data.deck_id + " with " + data.plan.total_cards + " cards from the generated pool.</p>" +
        table("Sealed deck mainboard", ["Name", "Set", "Rarity", "Qty"], rows);
      setStatus("Built sealed deck #" + data.deck_id + ".", false);
      await refreshDecks();
    } catch (err) {
      setStatus(err.message, true);
    }
  }

  // ---- Accounts / trades / store --------------------------------------
  async function refreshAccounts() {
    try {
      const data = await api("/api/accounts");
      const rows = data.accounts.map((a) => [a.id, a.username, a.display_name, a.token.slice(0, 12) + "…", a.created_at]);
      $("accounts-table").innerHTML = table("Local accounts", ["ID", "Username", "Display", "Token prefix", "Created"], rows);
    } catch (err) {
      setStatus(err.message, true);
    }
  }

  async function createAccount(event) {
    event.preventDefault();
    try {
      const data = await api("/api/accounts", {
        method: "POST",
        body: JSON.stringify({ username: $("account-username").value, display_name: $("account-display").value || null })
      });
      setStatus("Created account #" + data.account.id + " " + data.account.username + ".", false);
      await refreshAccounts();
    } catch (err) {
      setStatus(err.message, true);
    }
  }

  async function refreshTrades() {
    try {
      const data = await api("/api/trades");
      const rows = data.trades.map((t) => [
        t.id, t.from_account_id, t.to_account_id,
        (t.offer || []).map((o) => o.quantity + "x " + o.name).join(", "),
        (t.request || []).map((o) => o.quantity + "x " + o.name).join(", "),
        t.status
      ]);
      $("trades-table").innerHTML = table("Trade proposals", ["ID", "From", "To", "Offer", "Request", "Status"], rows);
    } catch (err) {
      setStatus(err.message, true);
    }
  }

  async function createTrade(event) {
    event.preventDefault();
    try {
      const data = await api("/api/trades", {
        method: "POST",
        body: JSON.stringify({
          from_account_id: Number($("trade-from").value),
          to_account_id: Number($("trade-to").value),
          offer: $("trade-offer").value,
          request: $("trade-request").value
        })
      });
      setStatus("Trade #" + data.id + " proposed.", false);
      await refreshTrades();
    } catch (err) {
      setStatus(err.message, true);
    }
  }

  async function refreshStore() {
    try {
      const data = await api("/api/store");
      const rows = data.listings.map((l) => [l.stock_id, l.name, l.set_code, l.condition, l.quantity, l.price_cents === null ? "unpriced" : l.price_cents, l.price_source]);
      $("store-table").innerHTML = table("Store listings", ["Stock ID", "Name", "Set", "Condition", "Qty", "Price cents", "Source"], rows);
    } catch (err) {
      setStatus(err.message, true);
    }
  }

  async function refreshOrders() {
    try {
      const data = await api("/api/store/orders");
      const rows = data.orders.map((o) => [o.id, o.account_id, o.total_cents, o.currency, o.created_at]);
      $("orders-table").innerHTML = table("Store orders", ["ID", "Account", "Total cents", "Currency", "Created"], rows);
    } catch (err) {
      setStatus(err.message, true);
    }
  }

  // ---- Admin/providers -------------------------------------------------
  async function refreshProviders() {
    try {
      const data = await api("/api/providers");
      const rows = data.providers.map((p) => [p.id, p.kind, p.name, p.enabled ? "enabled" : "disabled", p.permission_mode]);
      $("providers-table").innerHTML = table("Provider plugins", ["ID", "Kind", "Name", "State", "Permission"], rows);
      setStatus("Providers refreshed.", false);
    } catch (err) {
      setStatus(err.message, true);
    }
  }

  async function queueNotification(event) {
    event.preventDefault();
    try {
      const data = await api("/api/providers/local-notifications/run", {
        method: "POST",
        body: JSON.stringify({ message: $("provider-message").value })
      });
      setStatus("Notification recorded as #" + data.recorded_id + ".", false);
    } catch (err) {
      setStatus(err.message, true);
    }
  }

  async function refreshStats() {
    try {
      const data = await api("/api/stats");
      renderJson("stats-view", data);
      setStatus("Stats refreshed.", false);
    } catch (err) {
      setStatus(err.message, true);
    }
  }

  async function refreshProvenance() {
    try {
      const data = await api("/provenance");
      renderJson("provenance-view", data);
      setStatus("Provenance refreshed.", false);
    } catch (err) {
      setStatus(err.message, true);
    }
  }

  // ---- Sidebar drawer --------------------------------------------------
  function setNavOpen(open) {
    document.body.classList.toggle("nav-open", !!open);
    const toggle = $("sidenav-toggle");
    if (toggle) toggle.setAttribute("aria-expanded", open ? "true" : "false");
  }

  // ---- Keyboard workflow ----------------------------------------------
  let pendingG = false;
  const GOTO = { c: "/", s: "/search", w: "/wishlist", k: "/stock", p: "/prices", d: "/decks", t: "/trades", h: "/shop", a: "/admin" };
  document.addEventListener("keydown", function (event) {
    const target = event.target;
    const typing = target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.tagName === "SELECT");
    if (event.key === "Escape") {
      pendingG = false;
      if (document.body.classList.contains("nav-open")) {
        setNavOpen(false);
        return;
      }
      const results = $("search-results");
      if (results) results.innerHTML = "";
      setStatus("Cleared search output.", false);
      return;
    }
    if (typing) return;
    if (event.key === "/") {
      event.preventDefault();
      const input = $("global-search");
      if (input) input.focus();
      return;
    }
    if (event.key === "n") {
      event.preventDefault();
      if (PAGE === "decks") {
        const name = $("deck-name");
        if (name) name.focus();
      } else {
        window.location.href = "/decks";
      }
      return;
    }
    if (event.key === "g") {
      pendingG = true;
      setStatus("Goto mode: press c collection, s search, w wishlist, k cards/stock, p prices, d decks, t trades, h shop, a admin.", false);
      return;
    }
    if (pendingG) {
      pendingG = false;
      const path = GOTO[event.key.toLowerCase()];
      if (path) {
        setStatus("Opening " + path + ".", false);
        window.location.href = path;
      }
    }
  });

  // ---- Wiring ----------------------------------------------------------
  document.addEventListener("DOMContentLoaded", function () {
    $("search-form").addEventListener("submit", searchCards);
    $("search-reset").addEventListener("click", function () { $("search-input").value = ""; $("search-results").innerHTML = ""; });
    $("collection-form").addEventListener("submit", addCollection);
    $("collection-import-form").addEventListener("submit", importCollection);
    $("collection-refresh").addEventListener("click", refreshCollection);
    $("collection-load-sample").addEventListener("click", loadSampleCollection);
    $("collection-clear").addEventListener("click", clearCollection);
    $("wishlist-form").addEventListener("submit", addWishlist);
    $("wishlist-refresh").addEventListener("click", refreshWishlist);
    $("stock-form").addEventListener("submit", addStock);
    $("stock-refresh").addEventListener("click", refreshStock);
    $("deck-create-form").addEventListener("submit", createDeck);
    $("deck-import-form").addEventListener("submit", importDeck);
    $("decks-refresh").addEventListener("click", refreshDecks);
    $("deck-load-sample").addEventListener("click", loadSampleDeck);
    $("dashboard-refresh").addEventListener("click", refreshDashboard);
    $("prices-refresh").addEventListener("click", refreshPrices);
    $("alert-form").addEventListener("submit", createAlert);
    $("alerts-refresh").addEventListener("click", refreshAlerts);
    $("alerts-evaluate").addEventListener("click", evaluateAlerts);
    $("sealed-generate").addEventListener("click", sealedGenerate);
    $("sealed-build").addEventListener("click", sealedBuild);
    $("account-form").addEventListener("submit", createAccount);
    $("accounts-refresh").addEventListener("click", refreshAccounts);
    $("trade-form").addEventListener("submit", createTrade);
    $("trades-refresh").addEventListener("click", refreshTrades);
    $("store-refresh").addEventListener("click", refreshStore);
    $("orders-refresh").addEventListener("click", refreshOrders);
    $("providers-refresh").addEventListener("click", refreshProviders);
    $("provider-notify-form").addEventListener("submit", queueNotification);
    $("stats-refresh").addEventListener("click", refreshStats);
    $("provenance-refresh").addEventListener("click", refreshProvenance);
    $("deck-detail").addEventListener("click", function (event) {
      const btn = event.target.closest("button[data-deck-action]");
      if (btn) deckAction(btn.getAttribute("data-deck-action"), btn.getAttribute("data-deck-id"));
    });

    const globalForm = $("global-search-form");
    if (globalForm) globalForm.addEventListener("submit", runGlobalSearch);

    const toggle = $("sidenav-toggle");
    if (toggle) toggle.addEventListener("click", function () { setNavOpen(!document.body.classList.contains("nav-open")); });
    const scrim = $("sidenav-scrim");
    if (scrim) scrim.addEventListener("click", function () { setNavOpen(false); });

    // Data-table controls delegate to the registered row state.
    document.addEventListener("input", function (event) {
      const target = event.target;
      if (!target || !target.classList || !target.classList.contains("dt-filter")) return;
      const id = target.getAttribute("data-dt");
      if (dtState[id]) {
        dtState[id].filter = target.value;
        dtState[id].page = 0;
        dtRerender(id, true);
      }
    });
    document.addEventListener("change", function (event) {
      const target = event.target;
      if (!target || !target.classList || !target.classList.contains("dt-length")) return;
      const id = target.getAttribute("data-dt");
      if (dtState[id]) {
        dtState[id].length = Number(target.value) || 10;
        dtState[id].page = 0;
        dtRerender(id, false);
      }
    });
    document.addEventListener("click", function (event) {
      const btn = event.target.closest ? event.target.closest(".dt-prev, .dt-next") : null;
      if (!btn) return;
      const id = btn.getAttribute("data-dt");
      if (!dtState[id]) return;
      dtState[id].page += btn.classList.contains("dt-next") ? 1 : -1;
      dtRerender(id, false);
    });

    // Deep link: /search?q=... prefills and runs the catalogue search.
    if (PAGE === "search" && window.location.search) {
      const q = new URLSearchParams(window.location.search).get("q");
      if (q) {
        $("search-input").value = q;
        const g = $("global-search");
        if (g) g.value = q;
      }
    }

    refreshCollection();
    refreshWishlist();
    refreshStock();
    refreshDecks();
    refreshDashboard();
    refreshAlerts();
    refreshProviders();
    refreshAccounts();
    refreshTrades();
    refreshStore();
    refreshOrders();
    if (PAGE === "prices") refreshPrices();
    if (PAGE === "admin") refreshStats();
    if (PAGE === "search" && $("search-input").value) searchCards();
  });
})();
