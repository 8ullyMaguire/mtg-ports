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

  function emptyRow(colspan, message) {
    return '<tr><td data-label="Status" colspan="' + colspan + '" class="muted">' + esc(message) + "</td></tr>";
  }

  async function loadDecks() {
    var rows = document.getElementById("deckRows");
    var summary = document.getElementById("deckSummary");
    if (!rows || !summary) return;
    var params = new URLSearchParams(window.location.search);
    try {
      var res = await fetch("/api/decks?" + params.toString());
      var data = await res.json();
      if (!res.ok) {
        summary.textContent = "Error: " + (data.message || data.error || res.status);
        rows.innerHTML = emptyRow(8, "Could not load precon decks.");
        return;
      }
      summary.textContent = "Showing " + data.count + " of " + data.total +
        " precon decks (committed fixtures + user imports only).";
      var decks = data.decks || [];
      if (!decks.length) {
        rows.innerHTML = emptyRow(8, "No precon decks match the current filters.");
        return;
      }
      rows.innerHTML = decks.map(function (d) {
        return '<tr><td data-label="ID">' + esc(d.id) + '</td><td data-label="Name"><a href="/decks/' + esc(d.id) + '">' + esc(d.name) +
          '</a></td><td data-label="Type">' + esc(d.type) + '</td><td data-label="Set">' + esc(d.set_name) + " (" + esc(d.set_code_upper) +
          ')</td><td data-label="Format">' + esc(d.format || "—") + '</td><td data-label="Category">' + esc(d.category || "—") +
          '</td><td data-label="Main/SB/Cmd">' + esc(d.main_count) + "/" + esc(d.sideboard_count) + "/" + esc(d.commander_count) +
          '</td><td data-label="Export"><a href="/api/decks/' + esc(d.id) + '/dck">.dck</a> · <a href="/api/decks/' + esc(d.id) +
          '/json">JSON</a></td></tr>';
      }).join("");
    } catch (err) {
      summary.textContent = "Error loading precon decks";
      rows.innerHTML = emptyRow(8, "Could not load precon decks.");
    }
  }

  async function postPayload(path, label) {
    var box = document.getElementById("importJson");
    var out = document.getElementById("opResult");
    if (!box || !out) return;
    out.textContent = "Working…";
    try {
      var res = await fetch(path, { method: "POST", headers: { "Content-Type": "application/json" }, body: box.value });
      var data = await res.json();
      out.textContent = label + " (HTTP " + res.status + "):\n" + JSON.stringify(data, null, 2);
      if (res.ok && path.indexOf("import") >= 0) loadDecks();
    } catch (err) {
      out.textContent = label + " failed: " + err;
    }
  }

  document.addEventListener("DOMContentLoaded", function () {
    loadDecks();
    var importBtn = document.getElementById("importBtn");
    var migrateBtn = document.getElementById("migrateBtn");
    if (importBtn) importBtn.addEventListener("click", function () { postPayload("/api/import?source=ui:import", "Import"); });
    if (migrateBtn) migrateBtn.addEventListener("click", function () { postPayload("/api/migrate", "Migration preview"); });
  });
})();
