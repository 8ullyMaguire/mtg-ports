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
  var fileInput = document.getElementById("csv-file");
  var fileNameEl = document.getElementById("file-name");
  var searchButton = document.getElementById("search-button");
  var decksCount = document.getElementById("decks-count");
  var avgCount = document.getElementById("average-count");
  var cubeCount = document.getElementById("cube-count");
  var avgWrap = document.getElementById("average-wrap");
  var cubeWrap = document.getElementById("cube-wrap");
  var avgEmpty = document.getElementById("average-empty");
  var cubeEmpty = document.getElementById("cube-empty");

  function el(tag, text, className) {
    var node = document.createElement(tag);
    if (text !== undefined && text !== null) node.textContent = String(text);
    if (className) node.className = className;
    return node;
  }

  function clear(node) {
    while (node.firstChild) node.removeChild(node.firstChild);
  }

  function costLabel(row) {
    if (row.total_usd) return "$" + row.total_usd;
    return row.priced ? "$0.00" : "unpriced";
  }

  function missingText(row) {
    var lines = row.lines || [];
    var parts = lines.filter(function (line) { return line.missing > 0; }).map(function (line) {
      var cost = line.unpriced ? " (unpriced)" : "";
      return line.missing + "\u00d7 " + line.name + cost;
    });
    return parts.length ? parts.join(", ") : "\u2014";
  }

  function statusBadge(complete) {
    var span = el("span", complete ? "complete" : "partial", complete ? "badge ok" : "badge warn");
    return span;
  }

  function thCell(label, numeric) {
    var th = el("th", label, numeric ? "num" : null);
    th.setAttribute("scope", "col");
    return th;
  }

  function tdCell(text, numeric) {
    return el("td", text, numeric ? "num" : null);
  }

  function deckTable(rows, commander) {
    var table = el("table");
    var caption = el("caption", "Decks commanded by " + commander, "sr-only");
    table.appendChild(caption);
    var head = el("thead");
    var hr = el("tr");
    [
      ["Deck", false], ["Owned %", true], ["Required", true], ["Missing", true],
      ["Basics excluded", true], ["Cost", false], ["Complete", false], ["Missing cards", false]
    ].forEach(function (spec) { hr.appendChild(thCell(spec[0], spec[1])); });
    head.appendChild(hr);
    table.appendChild(head);
    var body = el("tbody");
    rows.forEach(function (row) {
      var tr = el("tr");
      tr.appendChild(tdCell(row.name));
      tr.appendChild(tdCell(row.owned_pct.toFixed(1) + "%", true));
      tr.appendChild(tdCell(row.owned_required + "/" + row.required, true));
      tr.appendChild(tdCell(row.missing, true));
      tr.appendChild(tdCell(row.basics_excluded, true));
      tr.appendChild(tdCell(costLabel(row)));
      var completeCell = el("td");
      completeCell.appendChild(statusBadge(!!row.complete));
      tr.appendChild(completeCell);
      tr.appendChild(tdCell(missingText(row)));
      body.appendChild(tr);
    });
    table.appendChild(body);
    return table;
  }

  function statCard(label, value) {
    var card = el("div", null, "stat");
    card.appendChild(el("span", label, "stat-label"));
    card.appendChild(el("span", value, "stat-value"));
    return card;
  }

  function render(payload) {
    clear(summaryEl);
    var stats = el("div", null, "stats");
    stats.appendChild(statCard("Collection format", payload.collection.format));
    stats.appendChild(statCard("Unique cards", payload.collection.unique_cards));
    stats.appendChild(statCard("Total copies", payload.collection.total_copies));
    stats.appendChild(statCard("Matched decks", payload.matched.decks));
    stats.appendChild(statCard("Average outputs", payload.matched.average));
    stats.appendChild(statCard("Matched cubes", payload.matched.cubes));
    summaryEl.appendChild(stats);
    summaryEl.appendChild(el("p", payload.attribution, "note"));

    clear(groupsEl);
    var groups = payload.groups || {};
    var groupNames = Object.keys(groups);
    decksCount.textContent = (payload.decks || []).length + " matched";
    groupNames.forEach(function (commander) {
      var rows = (payload.decks || []).filter(function (hit) {
        return (hit.commander || "(no commander)") === commander;
      });
      var section = el("article", null, "group");
      var head = el("div", null, "group-head");
      head.appendChild(el("h3", commander));
      head.appendChild(el("span", rows.length + " deck" + (rows.length === 1 ? "" : "s"), "count"));
      section.appendChild(head);
      var wrap = el("div", null, "table-wrap");
      wrap.setAttribute("tabindex", "0");
      wrap.setAttribute("role", "region");
      wrap.setAttribute("aria-label", "Deck table for " + commander);
      wrap.appendChild(deckTable(rows, commander));
      section.appendChild(wrap);
      groupsEl.appendChild(section);
    });
    if (!groupNames.length) {
      groupsEl.appendChild(el("p", "No decks matched these filters.", "empty"));
    }

    clear(avgBody);
    var averages = payload._average || [];
    avgCount.textContent = averages.length + " matched";
    averages.forEach(function (row) {
      var tr = el("tr");
      tr.appendChild(tdCell(row.commander));
      tr.appendChild(tdCell(row.owned_pct.toFixed(1) + "%", true));
      tr.appendChild(tdCell(row.owned_required + "/" + row.required, true));
      tr.appendChild(tdCell(row.missing, true));
      tr.appendChild(tdCell(row.basics_excluded, true));
      tr.appendChild(tdCell(costLabel(row)));
      tr.appendChild(tdCell(row.deck_count, true));
      avgBody.appendChild(tr);
    });
    avgWrap.hidden = averages.length === 0;
    avgEmpty.hidden = averages.length !== 0;
    if (!averages.length) avgEmpty.textContent = "No average deck outputs for these filters.";

    clear(cubeBody);
    var cubes = payload._cube || [];
    cubeCount.textContent = cubes.length + " matched";
    cubes.forEach(function (row) {
      var tr = el("tr");
      tr.appendChild(tdCell(row.name));
      tr.appendChild(tdCell(row.visibility || "public"));
      tr.appendChild(tdCell(row.owned_pct.toFixed(1) + "%", true));
      tr.appendChild(tdCell(row.owned_required + "/" + row.required, true));
      tr.appendChild(tdCell(row.missing, true));
      tr.appendChild(tdCell(row.basics_excluded, true));
      tr.appendChild(tdCell(costLabel(row)));
      tr.appendChild(tdCell(missingText(row)));
      cubeBody.appendChild(tr);
    });
    cubeWrap.hidden = cubes.length === 0;
    cubeEmpty.hidden = cubes.length !== 0;
    if (!cubes.length) cubeEmpty.textContent = "No cubes matched these filters.";
  }

  function resetResults() {
    clear(summaryEl);
    summaryEl.appendChild(el("p", "Run a search to see ownership totals and matches.", "empty"));
    clear(groupsEl);
    groupsEl.appendChild(el("p", "No search run yet.", "empty"));
    clear(avgBody);
    avgWrap.hidden = true;
    avgEmpty.hidden = false;
    avgEmpty.textContent = "Run a search with average outputs enabled.";
    clear(cubeBody);
    cubeWrap.hidden = true;
    cubeEmpty.hidden = false;
    cubeEmpty.textContent = "Run a search to see cube matches.";
    decksCount.textContent = "";
    avgCount.textContent = "";
    cubeCount.textContent = "";
  }

  function numberOrNull(id) {
    var raw = document.getElementById(id).value.trim();
    if (raw === "") return null;
    var value = Number(raw);
    return Number.isFinite(value) ? value : null;
  }

  function showError(message) {
    statusEl.textContent = message;
    statusEl.className = "status error";
    var notice = el("p", message, "notice error");
    notice.setAttribute("role", "alert");
    clear(summaryEl);
    summaryEl.appendChild(notice);
    clear(groupsEl);
    groupsEl.appendChild(el("p", "No results shown because the search failed.", "empty"));
    avgWrap.hidden = true;
    cubeWrap.hidden = true;
    avgEmpty.hidden = false;
    cubeEmpty.hidden = false;
    avgEmpty.textContent = "No average outputs.";
    cubeEmpty.textContent = "No cube outputs.";
    decksCount.textContent = "";
    avgCount.textContent = "";
    cubeCount.textContent = "";
  }

  form.addEventListener("submit", function (event) {
    event.preventDefault();
    statusEl.className = "status";
    statusEl.textContent = "Searching\u2026";
    searchButton.disabled = true;
    form.setAttribute("aria-busy", "true");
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
      searchButton.disabled = false;
      form.removeAttribute("aria-busy");
      if (!result.ok) {
        showError((result.data.code || "error") + ": " + (result.data.details || "request failed"));
        return;
      }
      statusEl.className = "status ok";
      statusEl.textContent = "Search complete";
      render(result.data);
    }).catch(function (err) {
      searchButton.disabled = false;
      form.removeAttribute("aria-busy");
      showError("Request failed: " + err);
    });
  });

  document.getElementById("load-sample").addEventListener("click", function () {
    fetch("/api/sample-collection").then(function (resp) { return resp.text(); })
      .then(function (text) {
        ownField.value = text;
        fileInput.value = "";
        fileNameEl.textContent = "Sample collection loaded";
        statusEl.className = "status ok";
        statusEl.textContent = "Sample collection loaded";
      })
      .catch(function (err) {
        statusEl.className = "status error";
        statusEl.textContent = "Could not load sample: " + err;
      });
  });

  document.getElementById("clear-form").addEventListener("click", function () {
    form.reset();
    ownField.value = "";
    fileInput.value = "";
    fileNameEl.textContent = "No file selected";
    statusEl.className = "status";
    statusEl.textContent = "Cleared";
    resetResults();
  });

  fileInput.addEventListener("change", function () {
    var file = fileInput.files && fileInput.files[0];
    if (!file) {
      fileNameEl.textContent = "No file selected";
      return;
    }
    file.text().then(function (text) {
      ownField.value = text;
      fileNameEl.textContent = file.name + " (" + text.length.toLocaleString() + " chars)";
      statusEl.className = "status ok";
      statusEl.textContent = "Loaded " + file.name;
    }).catch(function (err) {
      statusEl.className = "status error";
      statusEl.textContent = "Could not read file: " + err;
    });
  });
})();
