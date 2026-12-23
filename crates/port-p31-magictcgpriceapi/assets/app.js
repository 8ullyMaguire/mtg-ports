const quoteEndpoints = {
  tcgplayer: "/api/tcgplayer/price.json",
  ebay: "/api/ebay/price.json",
  cfb: "/api/cfb/price.json",
  imageurl: "/api/images/imageurl.json"
};

const $ = (id) => document.getElementById(id);

function showError(targetId, error) {
  const el = $(targetId);
  el.classList.add("error");
  el.textContent = String(error && error.message ? error.message : error);
}

function clearMessage(targetId) {
  const el = $(targetId);
  el.classList.remove("error");
  el.textContent = "";
}

function emptyRow(tbody, cols, text) {
  const tr = document.createElement("tr");
  tr.className = "empty-row";
  const td = document.createElement("td");
  td.colSpan = cols;
  td.textContent = text;
  tr.appendChild(td);
  tbody.appendChild(tr);
  return tr;
}

function renderQuote(data, provider, cache) {
  const out = $("quote-result");
  out.textContent = "";
  const values = Array.isArray(data) ? data : [String(data)];
  const labels = provider === "tcgplayer"
    ? ["Low", "Mid", "High"]
    : provider === "imageurl"
      ? ["Image URL"]
      : ["Lowest buy-it-now"];
  const list = document.createElement("div");
  list.className = "price-list";
  values.forEach((value, index) => {
    const item = document.createElement("div");
    item.className = "price-item";
    const label = document.createElement("span");
    label.className = "price-label";
    label.textContent = labels[index] || "Price";
    const amount = document.createElement("span");
    amount.className = "price-value";
    amount.textContent = value ? value : "—";
    item.appendChild(label);
    item.appendChild(amount);
    list.appendChild(item);
  });
  out.appendChild(list);
  if (cache) {
    const chip = document.createElement("span");
    chip.className = "cache-chip";
    chip.textContent = "cache " + cache;
    out.appendChild(chip);
  }
  const details = document.createElement("details");
  details.className = "raw";
  const summary = document.createElement("summary");
  summary.textContent = "Raw JSON";
  const code = document.createElement("code");
  code.textContent = JSON.stringify(data);
  details.appendChild(summary);
  details.appendChild(code);
  out.appendChild(details);
}

async function requestJson(url, options) {
  const response = await fetch(url, options);
  const text = await response.text();
  let data;
  try {
    data = JSON.parse(text);
  } catch (_err) {
    data = text;
  }
  if (!response.ok) {
    const detail = data && data.detail ? data.detail : text;
    const code = data && data.error ? data.error : String(response.status);
    throw new Error(`${code}: ${detail}`);
  }
  return { data, cache: response.headers.get("x-cache") || "" };
}

async function runQuote(event) {
  event.preventDefault();
  clearMessage("quote-result");
  const cardname = $("cardname").value.trim();
  const cardset = $("cardset").value.trim();
  const provider = $("provider").value;
  const params = new URLSearchParams();
  params.set("cardname", cardname);
  if (cardset) params.set("cardset", cardset);
  const url = quoteEndpoints[provider] + "?" + params.toString();
  try {
    const { data, cache } = await requestJson(url);
    renderQuote(data, provider, cache);
  } catch (error) {
    showError("quote-result", error);
  }
}

async function runHistory(event) {
  event.preventDefault();
  clearMessage("history-result");
  const cardname = $("history-cardname").value.trim();
  const cardset = $("history-cardset").value.trim();
  const params = new URLSearchParams();
  params.set("cardname", cardname);
  if (cardset) params.set("cardset", cardset);
  const tbody = $("history-table").querySelector("tbody");
  tbody.textContent = "";
  try {
    const { data } = await requestJson("/api/history/price.json?" + params.toString());
    $("history-result").textContent = `${data.cardname} — ${data.count} observation(s)`;
    if (!data.series.length) {
      emptyRow(tbody, 7, "No observations for that card and set.");
    }
    for (const row of data.series) {
      const tr = document.createElement("tr");
      const cells = [
        row.provider,
        row.cardset ? `${row.cardset} (${row.set_code})` : row.set_code,
        row.observed_at,
        row.low || "—",
        row.mid || "—",
        row.high || "—",
        row.price || "—"
      ];
      for (const value of cells) {
        const td = document.createElement("td");
        td.textContent = value;
        tr.appendChild(td);
      }
      tbody.appendChild(tr);
    }
  } catch (error) {
    showError("history-result", error);
  }
}

async function runCards(event) {
  if (event) event.preventDefault();
  clearMessage("cards-result");
  const query = $("cards-query").value.trim();
  const params = new URLSearchParams();
  if (query) params.set("query", query);
  const suffix = params.toString();
  const tbody = $("cards-table").querySelector("tbody");
  tbody.textContent = "";
  try {
    const { data } = await requestJson("/api/cards" + (suffix ? "?" + suffix : ""));
    $("cards-result").textContent = `${data.count} printing(s)`;
    if (!data.cards.length) {
      emptyRow(tbody, 7, "No printings match that filter.");
    }
    for (const card of data.cards) {
      const tr = document.createElement("tr");
      const latest = card.latest || {};
      const tcg = latest.tcgplayer || {};
      const ebay = latest.ebay || {};
      const cfb = latest.cfb || {};
      const cells = [
        card.name,
        card.set || "—",
        card.set_code || "—",
        tcg.low || "—",
        ebay.price || "—",
        cfb.price || "—",
        card.image_url || "—"
      ];
      for (const value of cells) {
        const td = document.createElement("td");
        td.textContent = value;
        tr.appendChild(td);
      }
      tbody.appendChild(tr);
    }
  } catch (error) {
    showError("cards-result", error);
  }
}

async function loadSampleBook() {
  clearMessage("import-result");
  try {
    const { data } = await requestJson("/api/sample-book");
    $("book-json").value = data.code;
    $("import-result").textContent = "Sample book loaded into the textarea.";
  } catch (error) {
    showError("import-result", error);
  }
}

async function importBook() {
  clearMessage("import-result");
  const body = $("book-json").value.trim();
  if (!body) {
    showError("import-result", "Paste a price book JSON document first.");
    return;
  }
  try {
    const { data } = await requestJson("/api/import", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body
    });
    $("import-result").textContent =
      `Imported snapshot #${data.snapshot_id} (${data.version}): ` +
      `${data.cards} card(s), ${data.observations} observation(s), sha256 ${data.sha256}`;
    await refreshStatus();
    await runCards(null);
  } catch (error) {
    showError("import-result", error);
  }
}

async function refreshStatus() {
  clearMessage("status-panel");
  try {
    const { data } = await requestJson("/api/status");
    const active = data.active_snapshot
      ? `snapshot #${data.active_snapshot.id} ${data.active_snapshot.version}`
      : "none";
    $("status-panel").textContent =
      `Cards: ${data.cards} | Printings: ${data.printings} | Observations: ${data.observations} | ` +
      `Price books: ${data.price_books}\nActive: ${active}\n` +
      `Cache TTL: ${data.cache_ttl_seconds}s | Routes: ${data.routes}\n` +
      `Attribution: ${data.attribution}`;
    $("attribution").textContent = data.attribution;
    const snaps = await requestJson("/api/snapshots");
    const tbody = $("snapshots-table").querySelector("tbody");
    tbody.textContent = "";
    if (!snaps.data.snapshots.length) {
      emptyRow(tbody, 6, "No snapshots loaded yet.");
    }
    for (const snap of snaps.data.snapshots) {
      const tr = document.createElement("tr");
      const cells = [
        String(snap.id),
        snap.version,
        snap.source,
        String(snap.card_count),
        String(snap.observation_count),
        snap.active ? "yes" : "no"
      ];
      for (const value of cells) {
        const td = document.createElement("td");
        td.textContent = value;
        tr.appendChild(td);
      }
      tbody.appendChild(tr);
    }
  } catch (error) {
    showError("status-panel", error);
  }
}

document.addEventListener("DOMContentLoaded", () => {
  $("quote-form").addEventListener("submit", runQuote);
  $("history-form").addEventListener("submit", runHistory);
  $("cards-form").addEventListener("submit", runCards);
  $("import-button").addEventListener("click", importBook);
  $("load-sample").addEventListener("click", loadSampleBook);
  $("refresh-status").addEventListener("click", refreshStatus);
  refreshStatus();
  runCards(null);
});
