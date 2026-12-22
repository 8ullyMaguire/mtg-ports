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

  function showResult(label, status, data) {
    var out = document.getElementById("opResult");
    if (!out) return;
    out.textContent = label + " (HTTP " + status + "):\n" + JSON.stringify(data, null, 2);
  }

  async function loadDecks() {
    var rows = document.getElementById("deckRows");
    var summary = document.getElementById("deckSummary");
    if (!rows) return;
    var params = new URLSearchParams(window.location.search);
    var res = await fetch("/api/decks?" + params.toString());
    var data = await res.json();
    if (!res.ok) {
      if (summary) summary.textContent = "Error: " + (data.message || data.error);
      return;
    }
    if (summary) {
      summary.textContent = "Showing " + data.count + " of " + data.total +
        " local decks (committed fixtures + user imports only).";
    }
    rows.innerHTML = (data.decks || []).map(function (d) {
      return "<tr><td>" + d.id + "</td><td><a href=\"/decks/" + d.id + "\">" + esc(d.name) +
        "</a></td><td>" + esc(d.game) + "</td><td>" + d.total_cards + " (" + d.distinct_cards +
        ")</td><td>" + esc(d.source_name) + "</td><td><a href=\"/api/decks/" + d.id +
        "/tts\">TTS JSON</a> · <a href=\"/api/decks/" + d.id + "/json\">deck .json</a></td></tr>";
    }).join("");
  }

  async function createDeck() {
    var name = document.getElementById("newName");
    var header = document.getElementById("newHeader");
    if (!name) return;
    try {
      var res = await fetch("/api/decks", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ name: name.value, header: header ? header.value : "" })
      });
      var data = await res.json();
      showResult("Create deck", res.status, data);
      if (res.ok) loadDecks();
    } catch (err) {
      showResult("Create deck failed", 0, String(err));
    }
  }

  async function importPayload() {
    var box = document.getElementById("importJson");
    if (!box) return;
    try {
      var res = await fetch("/api/import?source=ui:import", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: box.value
      });
      var data = await res.json();
      showResult("Import", res.status, data);
      if (res.ok) loadDecks();
    } catch (err) {
      showResult("Import failed", 0, String(err));
    }
  }

  async function addCard(deckId) {
    var name = document.getElementById("addCardName");
    var copies = document.getElementById("addCardCopies");
    if (!name) return;
    try {
      var res = await fetch("/api/decks/" + encodeURIComponent(deckId) + "/cards", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ name: name.value, copies: Number(copies ? copies.value : 1) })
      });
      var data = await res.json();
      showResult("Add card", res.status, data);
      if (res.ok) window.location.reload();
    } catch (err) {
      showResult("Add card failed", 0, String(err));
    }
  }

  async function removeCard(deckId, cardName) {
    try {
      var res = await fetch("/api/decks/" + encodeURIComponent(deckId) + "/cards/" +
        encodeURIComponent(cardName), { method: "DELETE" });
      var data = await res.json();
      showResult("Remove card", res.status, data);
      if (res.ok) window.location.reload();
    } catch (err) {
      showResult("Remove card failed", 0, String(err));
    }
  }

  document.addEventListener("DOMContentLoaded", function () {
    loadDecks();
    var createBtn = document.getElementById("createBtn");
    if (createBtn) {
      createBtn.addEventListener("click", function (ev) {
        ev.preventDefault();
        createDeck();
      });
    }
    var importBtn = document.getElementById("importBtn");
    if (importBtn) importBtn.addEventListener("click", importPayload);
    var addForm = document.getElementById("addCardForm");
    if (addForm) {
      addForm.addEventListener("submit", function (ev) {
        ev.preventDefault();
        addCard(addForm.getAttribute("data-deck"));
      });
    }
    document.querySelectorAll(".removeCardBtn").forEach(function (btn) {
      btn.addEventListener("click", function () {
        removeCard(btn.getAttribute("data-deck"), btn.getAttribute("data-card"));
      });
    });
  });
})();
