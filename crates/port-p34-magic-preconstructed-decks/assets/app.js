(function () {
  "use strict";

  function esc(value) {
    return String(value == null ? "" : value)
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;")
      .replace(/'/g, "&#39;");
  }

  async function loadDecks() {
    var rows = document.getElementById("deckRows");
    var summary = document.getElementById("deckSummary");
    if (!rows) return;
    var params = new URLSearchParams(window.location.search);
    var res = await fetch("/api/decks?" + params.toString());
    var data = await res.json();
    if (!res.ok) {
      summary.textContent = "Error: " + (data.message || data.error);
      return;
    }
    summary.textContent = "Showing " + data.count + " of " + data.total + " precon decks (committed clean-room fixtures + user imports only).";
    rows.innerHTML = (data.decks || []).map(function (d) {
      return "<tr><td>" + d.id + "</td><td><a href=\"/decks/" + d.id + "\">" + esc(d.name) +
        "</a></td><td>" + esc(d.type) + "</td><td>" + esc(d.set_name) + " (" + esc(d.set_code_upper) +
        ")</td><td>" + esc(d.format || "—") + "</td><td>" + d.main_count + "/" + d.sideboard_count + "/" +
        d.commander_count + "</td><td><a href=\"/api/decks/" + d.id + "/txt\">decklist .txt</a> · <a href=\"/api/decks/" +
        d.id + "/json\">JSON</a></td></tr>";
    }).join("");
  }

  async function importPayload() {
    var box = document.getElementById("importJson");
    var out = document.getElementById("opResult");
    if (!box || !out) return;
    out.textContent = "Working…";
    try {
      var res = await fetch("/api/import?source=ui:import", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: box.value
      });
      var data = await res.json();
      out.textContent = "Import (HTTP " + res.status + "):\n" + JSON.stringify(data, null, 2);
      if (res.ok) loadDecks();
    } catch (err) {
      out.textContent = "Import failed: " + err;
    }
  }

  document.addEventListener("DOMContentLoaded", function () {
    loadDecks();
    var importBtn = document.getElementById("importBtn");
    if (importBtn) importBtn.addEventListener("click", importPayload);
  });
})();
