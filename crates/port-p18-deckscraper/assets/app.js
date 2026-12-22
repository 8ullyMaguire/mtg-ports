/* Embedded UI for port-p18-deckscraper. No external requests. */
(function () {
  "use strict";

  var form = document.getElementById("search-form");
  var statusEl = document.getElementById("status");
  var summaryEl = document.getElementById("summary");
  var groupsEl = document.getElementById("groups");
  var avgBody = document.querySelector("#average-table tbody");
  var cubeBody = document.querySelector("#cube-table tbody");
  var ownField = document.getElementById("own");

  function el(tag, text, className) {
    var node = document.createElement(tag);
    if (text !== undefined && text !== null) node.textContent = String(text);
    if (className) node.className = className;
    return node;
  }

  function costLabel(row) {
    if (row.total_usd) return "$" + row.total_usd;
    return row.priced ? "$0.00" : "unpriced";
  }

  function deckTable(rows) {
    var table = el("table");
    var head = el("thead");
    var hr = el("tr");
    ["Deck", "Owned %", "Required", "Missing", "Basics excluded", "Cost", "Complete"].forEach(function (label) {
      hr.appendChild(el("th", label));
    });
    head.appendChild(hr);
    table.appendChild(head);
    var body = el("tbody");
    rows.forEach(function (row) {
      var tr = el("tr");
      tr.appendChild(el("td", row.name));
      tr.appendChild(el("td", row.owned_pct.toFixed(1) + "%"));
      tr.appendChild(el("td", row.owned_required + "/" + row.required));
      tr.appendChild(el("td", row.missing));
      tr.appendChild(el("td", row.basics_excluded));
      tr.appendChild(el("td", costLabel(row)));
      tr.appendChild(el("td", row.complete ? "yes" : "no"));
      body.appendChild(tr);
    });
    table.appendChild(body);
    return table;
  }

  function render(payload) {
    summaryEl.textContent = "";
    summaryEl.appendChild(el("p",
      "Collection format: " + payload.collection.format +
      " | unique cards: " + payload.collection.unique_cards +
      " | copies: " + payload.collection.total_copies +
      " | matched decks: " + payload.matched.decks +
      " | matched cubes: " + payload.matched.cubes +
      " | _average outputs: " + payload.matched.average));
    summaryEl.appendChild(el("p", payload.attribution, "note"));

    groupsEl.textContent = "";
    var groups = payload.groups || {};
    Object.keys(groups).forEach(function (commander) {
      var section = el("article", null, "group");
      section.appendChild(el("h3", commander));
      var rows = (payload.decks || []).filter(function (hit) {
        return (hit.commander || "(no commander)") === commander;
      });
      section.appendChild(deckTable(rows));
      groupsEl.appendChild(section);
    });
    if (!Object.keys(groups).length) {
      groupsEl.appendChild(el("p", "No decks matched these filters.", "empty"));
    }

    avgBody.textContent = "";
    (payload._average || []).forEach(function (row) {
      var tr = el("tr");
      tr.appendChild(el("td", row.commander));
      tr.appendChild(el("td", row.owned_pct.toFixed(1) + "%"));
      tr.appendChild(el("td", row.owned_required + "/" + row.required));
      tr.appendChild(el("td", row.missing));
      tr.appendChild(el("td", row.basics_excluded));
      tr.appendChild(el("td", costLabel(row)));
      tr.appendChild(el("td", row.deck_count));
      avgBody.appendChild(tr);
    });

    cubeBody.textContent = "";
    (payload._cube || []).forEach(function (row) {
      var tr = el("tr");
      tr.appendChild(el("td", row.name));
      tr.appendChild(el("td", row.visibility || "public"));
      tr.appendChild(el("td", row.owned_pct.toFixed(1) + "%"));
      tr.appendChild(el("td", row.owned_required + "/" + row.required));
      tr.appendChild(el("td", row.missing));
      tr.appendChild(el("td", row.basics_excluded));
      tr.appendChild(el("td", costLabel(row)));
      cubeBody.appendChild(tr);
    });
  }

  function numberOrNull(id) {
    var raw = document.getElementById(id).value.trim();
    if (raw === "") return null;
    var value = Number(raw);
    return Number.isFinite(value) ? value : null;
  }

  form.addEventListener("submit", function (event) {
    event.preventDefault();
    statusEl.textContent = "Searching…";
    var body = {
      own: ownField.value,
      format: document.getElementById("format").value,
      min_owned_pct: numberOrNull("min-owned-pct") || 0,
      max_missing: numberOrNull("max-missing"),
      budget_cents: numberOrNull("budget-cents"),
      commander: document.getElementById("commander").value.trim() || null,
      kind: document.getElementById("kind").value,
      cube_visibility: document.getElementById("cube-visibility").value,
      include_average: document.getElementById("include-average").checked
    };
    fetch("/api/reverse", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body)
    }).then(function (resp) {
      return resp.json().then(function (data) { return { ok: resp.ok, data: data }; });
    }).then(function (result) {
      if (!result.ok) {
        statusEl.textContent = (result.data.code || "error") + ": " + (result.data.details || "request failed");
        return;
      }
      statusEl.textContent = "Done";
      render(result.data);
    }).catch(function (err) {
      statusEl.textContent = "Request failed: " + err;
    });
  });

  document.getElementById("load-sample").addEventListener("click", function () {
    fetch("/api/sample-collection").then(function (resp) { return resp.text(); })
      .then(function (text) { ownField.value = text; statusEl.textContent = "Sample collection loaded"; })
      .catch(function (err) { statusEl.textContent = "Could not load sample: " + err; });
  });
})();
