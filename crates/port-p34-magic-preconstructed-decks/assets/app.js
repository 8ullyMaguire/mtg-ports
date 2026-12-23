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

  function renderGroups(container, data) {
    var decks = data.decks || [];
    if (!decks.length) {
      container.innerHTML = '<p class="empty">No decks match these filters. <a href="/">Clear all filters</a></p>';
      return;
    }
    var groups = [];
    decks.forEach(function (d) {
      var code = d.set_code_upper || "";
      var found = null;
      for (var i = 0; i < groups.length; i++) {
        if (groups[i].code === code) { found = groups[i]; break; }
      }
      if (!found) {
        found = { code: code, name: d.set_name || "", decks: [] };
        groups.push(found);
      }
      found.decks.push(d);
    });
    container.innerHTML = groups.map(function (g) {
      var slug = g.code.toLowerCase();
      var rows = g.decks.map(function (d) {
        var total = (d.main_count || 0) + (d.sideboard_count || 0) + (d.commander_count || 0);
        return "<tr><td data-label=\"ID\">" + d.id + "</td><td data-label=\"Name\"><a href=\"/decks/" + d.id + "\">" +
          esc(d.name) + "</a></td><td data-label=\"Type\">" + esc(d.type) + "</td><td data-label=\"Format\">" +
          esc(d.format || "—") + "</td><td data-label=\"Category\">" + esc(d.category || "—") +
          "</td><td data-label=\"Main/SB/Cmd\">" + d.main_count + "/" + d.sideboard_count + "/" + d.commander_count +
          "</td><td data-label=\"Cards\">" + total + " cards</td><td data-label=\"Export\"><a href=\"/api/decks/" +
          d.id + "/txt\">decklist .txt</a> · <a href=\"/api/decks/" + d.id + "/json\">JSON</a></td></tr>";
      }).join("");
      return "<section class=\"set-group\" aria-labelledby=\"set-" + slug + "\"><h3 id=\"set-" + slug + "\">" +
        esc(g.name) + " <span class=\"badge\">" + esc(g.code) + "</span> <span class=\"muted\">" +
        g.decks.length + (g.decks.length === 1 ? " deck" : " decks") + "</span></h3>" +
        "<table class=\"stack\"><caption class=\"sr-only\">Decks in " + esc(g.name) + " (" + esc(g.code) + ")</caption>" +
        "<thead><tr><th scope=\"col\">ID</th><th scope=\"col\">Name</th><th scope=\"col\">Type</th><th scope=\"col\">Format</th>" +
        "<th scope=\"col\">Category</th><th scope=\"col\">Main/SB/Cmd</th><th scope=\"col\">Cards</th><th scope=\"col\">Export</th></tr></thead>" +
        "<tbody>" + rows + "</tbody></table></section>";
    }).join("");
  }

  async function loadDecks() {
    var container = document.getElementById("deckGroups");
    if (!container) return;
    var params = new URLSearchParams(window.location.search);
    try {
      var res = await fetch("/api/decks?" + params.toString());
      var data = await res.json();
      if (!res.ok) {
        container.textContent = "Error: " + (data.message || data.error);
        return;
      }
      renderGroups(container, data);
    } catch (err) {
      container.textContent = "Could not load decks: " + err;
    }
  }

  function wireImportFile() {
    var file = document.getElementById("importFile");
    var box = document.getElementById("importJson");
    var out = document.getElementById("opResult");
    if (!file || !box) return;
    file.addEventListener("change", function () {
      var f = file.files && file.files[0];
      if (!f) return;
      var reader = new FileReader();
      reader.onload = function () {
        box.value = String(reader.result || "");
        if (out) out.textContent = "Loaded " + f.name + " (" + box.value.length + " chars). Choose Import into local DB to apply.";
      };
      reader.onerror = function () {
        if (out) out.textContent = "Could not read " + f.name + ".";
      };
      reader.readAsText(f);
    });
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
      if (res.ok) {
        if (document.getElementById("deckGroups")) {
          loadDecks();
        } else {
          window.setTimeout(function () { window.location.reload(); }, 600);
        }
      }
    } catch (err) {
      out.textContent = "Import failed: " + err;
    }
  }

  document.addEventListener("DOMContentLoaded", function () {
    loadDecks();
    wireImportFile();
    var importBtn = document.getElementById("importBtn");
    if (importBtn) importBtn.addEventListener("click", importPayload);
  });
})();
