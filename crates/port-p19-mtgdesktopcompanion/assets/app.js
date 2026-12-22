// P19 MTG Desktop Companion embedded UI controller. No external URLs.
(function () {
  "use strict";

  const $ = (id) => document.getElementById(id);
  const statusEl = $("status");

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

  function table(caption, headers, rows) {
    if (!rows || !rows.length) {
      return '<p class="empty">No rows for ' + esc(caption) + ".</p>";
    }
    let html = "<table><caption>" + esc(caption) + "</caption><thead><tr>";
    headers.forEach((h) => { html += "<th scope=\"col\">" + esc(h) + "</th>"; });
    html += "</tr></thead><tbody>";
    rows.forEach((row) => {
      html += "<tr>";
      row.forEach((cell) => { html += "<td>" + esc(cell) + "</td>"; });
      html += "</tr>";
    });
    html += "</tbody></table>";
    return html;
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

  // ---- Collection ------------------------------------------------------
  async function refreshCollection() {
    try {
      const data = await api("/api/collection");
      $("collection-summary").innerHTML =
        "<p>" + data.total_rows + " collection rows, " + data.total_copies + " copies; finishes normal " +
        data.finishes.normal + ", foil " + data.finishes.foil + ", etched " + data.finishes.etched + ".</p>";
      const rows = data.items.map((i) => [i.id, i.name, i.set_code, i.collector_number, i.condition, i.foil ? "yes" : "no", i.etched ? "yes" : "no", i.quantity]);
      $("collection-table").innerHTML = table("Collection", ["ID", "Name", "Set", "Collector", "Condition", "Foil", "Etched", "Qty"], rows);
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
        '<button type="button" data-deck-action="standard" data-deck-id="' + deck.id + '">Check sample Standard</button>' +
        '<button type="button" data-deck-action="export" data-deck-id="' + deck.id + '">Export MTGA</button></div>' +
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

  // ---- Keyboard workflow ----------------------------------------------
  let pendingG = false;
  document.addEventListener("keydown", function (event) {
    const target = event.target;
    const typing = target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.tagName === "SELECT");
    if (event.key === "Escape") {
      pendingG = false;
      const results = $("search-results");
      if (results) results.innerHTML = "";
      setStatus("Cleared search output.", false);
      return;
    }
    if (typing) return;
    if (event.key === "/") {
      event.preventDefault();
      const input = $("search-input");
      if (input) input.focus();
      return;
    }
    if (event.key === "n") {
      event.preventDefault();
      const name = $("deck-name");
      if (name) name.focus();
      return;
    }
    if (event.key === "g") {
      pendingG = true;
      setStatus("Goto mode: press c collection, d decks, p prices, w wishlist, s stock, t trades, h shop, a admin, k search.", false);
      return;
    }
    if (pendingG) {
      pendingG = false;
      const map = { c: "collection", d: "decks", p: "prices", w: "wishlist", s: "stock", t: "trades", h: "trades", a: "admin", k: "search" };
      const section = map[event.key.toLowerCase()];
      if (section) {
        const el = document.getElementById(section);
        if (el) {
          el.scrollIntoView({ behavior: "smooth", block: "start" });
          setStatus("Jumped to " + section + " section.", false);
        }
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
    refreshCollection();
    refreshWishlist();
    refreshStock();
    refreshDecks();
    refreshAlerts();
    refreshProviders();
  });
})();
