/* Embedded UI for port-p21-mtgtools. No external requests. */
(function () {
  "use strict";

  function el(tag, text, className) {
    var node = document.createElement(tag);
    if (text !== undefined && text !== null) node.textContent = String(text);
    if (className) node.className = className;
    return node;
  }

  function setStatus(id, text) {
    document.getElementById(id).textContent = text;
  }

  function table(headers, rows) {
    var t = el("table");
    var thead = el("thead");
    var hr = el("tr");
    headers.forEach(function (h) { hr.appendChild(el("th", h)); });
    thead.appendChild(hr);
    t.appendChild(thead);
    var tbody = el("tbody");
    rows.forEach(function (cells) {
      var tr = el("tr");
      cells.forEach(function (c) { tr.appendChild(el("td", c)); });
      tbody.appendChild(tr);
    });
    t.appendChild(tbody);
    return t;
  }

  function renderCards(payload, out, grouped) {
    out.textContent = "";
    if (grouped && payload.groups) {
      Object.keys(payload.groups).forEach(function (key) {
        var section = el("article", null, "group");
        section.appendChild(el("h3", key + " (" + payload.groups[key].length + ")"));
        section.appendChild(table(
          ["Name", "Set", "Rarity", "Type"],
          payload.groups[key].map(function (c) { return [c.name, c.set, c.rarity, c.type_line]; })
        ));
        out.appendChild(section);
      });
    } else {
      var cards = payload.cards || [];
      out.appendChild(el("p", "Cards: " + cards.length + (payload.group_by ? " | group by " + payload.group_by : "")));
      if (!cards.length) {
        out.appendChild(el("p", "No cards matched.", "empty"));
        return;
      }
      out.appendChild(table(
        ["Name", "Set", "Rarity", "Mana value", "Type", "Power/Toughness"],
        cards.map(function (c) {
          return [c.name, c.set, c.rarity, c.cmc === null || c.cmc === undefined ? "" : c.cmc, c.type_line,
            (c.power === null || c.power === undefined ? "" : c.power + "/" + c.toughness)];
        })
      ));
    }
  }

  function fetchJson(url, options) {
    return fetch(url, options).then(function (resp) {
      return resp.json().then(function (data) { return { ok: resp.ok, data: data }; });
    });
  }

  document.getElementById("query-form").addEventListener("submit", function (ev) {
    ev.preventDefault();
    var params = new URLSearchParams();
    [["name", "query-name"], ["oracle_text", "query-text"], ["set", "query-set"], ["rarity", "query-rarity"]].forEach(function (pair) {
      var val = document.getElementById(pair[1]).value.trim();
      if (val) params.set(pair[0], val);
    });
    params.set("mode", document.getElementById("query-mode").value);
    var group = document.getElementById("query-group").value;
    if (group) params.set("group", group);
    var sort = document.getElementById("query-sort").value;
    if (sort) params.set("sort", sort);
    if (document.getElementById("query-invert").checked) params.set("invert", "true");
    if (document.getElementById("query-all-faces").checked) params.set("all_faces", "true");
    setStatus("query-status", "Querying cards…");
    fetchJson("/api/cards?" + params.toString()).then(function (result) {
      if (!result.ok) {
        setStatus("query-status", (result.data.code || "error") + ": " + (result.data.details || "request failed"));
        return;
      }
      setStatus("query-status", "Cards returned: " + result.data.total);
      renderCards(result.data, document.getElementById("query-output"), !!group);
    }).catch(function (err) { setStatus("query-status", "Request failed: " + err); });
  });

  document.getElementById("query-sets").addEventListener("click", function () {
    setStatus("query-status", "Loading sets…");
    fetchJson("/api/sets").then(function (result) {
      if (!result.ok) {
        setStatus("query-status", (result.data.code || "error") + ": " + (result.data.details || "request failed"));
        return;
      }
      setStatus("query-status", "Sets returned: " + result.data.total);
      var out = document.getElementById("query-output");
      out.textContent = "";
      out.appendChild(table(
        ["Code", "Name", "Type", "Block", "Cards", "Released"],
        (result.data.sets || []).map(function (s) { return [s.code, s.name, s.set_type, s.block, s.card_count, s.released_at]; })
      ));
    }).catch(function (err) { setStatus("query-status", "Request failed: " + err); });
  });

  function currentDeck() {
    return document.getElementById("deck-text").value;
  }

  document.getElementById("load-deck").addEventListener("click", function () {
    fetch("/api/sample-deck").then(function (resp) { return resp.text(); }).then(function (text) {
      document.getElementById("deck-text").value = text;
      setStatus("deck-status", "Sample deck loaded");
    }).catch(function (err) { setStatus("deck-status", "Could not load sample: " + err); });
  });

  document.getElementById("deck-form").addEventListener("submit", function (ev) {
    ev.preventDefault();
    var groupBy = document.getElementById("deck-group").value;
    var addSetCodes = document.getElementById("deck-set-codes").checked;
    setStatus("deck-status", "Parsing and rendering…");
    Promise.all([
      fetchJson("/api/deck/parse", { method: "POST", headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ text: currentDeck() }) }),
      fetchJson("/api/deck/export", { method: "POST", headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ text: currentDeck(), group_by: groupBy, add_set_codes: addSetCodes }) })
    ]).then(function (results) {
      var parsed = results[0], exported = results[1];
      if (!parsed.ok) {
        setStatus("deck-status", (parsed.data.code || "error") + ": " + (parsed.data.details || "parse failed"));
        return;
      }
      if (!exported.ok) {
        setStatus("deck-status", (exported.data.code || "error") + ": " + (exported.data.details || "render failed"));
        return;
      }
      setStatus("deck-status", "Parsed " + parsed.data.card_count + " main cards, " + parsed.data.sideboard_count +
        " sideboard cards; warnings: " + (parsed.data.warnings || []).length);
      var pre = document.getElementById("deck-output");
      pre.textContent = (exported.data.deck_str || "") +
        (parsed.data.warnings && parsed.data.warnings.length ? "\nWarnings:\n" + parsed.data.warnings.join("\n") : "");
    }).catch(function (err) { setStatus("deck-status", "Request failed: " + err); });
  });

  document.getElementById("save-deck").addEventListener("click", function () {
    var name = document.getElementById("deck-save-name").value.trim();
    if (!name) { setStatus("deck-status", "Enter a deck name before saving."); return; }
    setStatus("deck-status", "Saving deck…");
    fetchJson("/api/decks", { method: "POST", headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name: name, text: currentDeck() }) }).then(function (result) {
      if (!result.ok) {
        setStatus("deck-status", (result.data.code || "error") + ": " + (result.data.details || "save failed"));
        return;
      }
      setStatus("deck-status", "Saved deck " + result.data.name + " (" + result.data.card_count + " cards)");
      loadSaved("decks", "saved-output", "saved-status");
    }).catch(function (err) { setStatus("deck-status", "Request failed: " + err); });
  });

  function randomSeed() {
    var raw = document.getElementById("random-seed").value.trim();
    return raw === "" ? undefined : Number(raw);
  }

  document.getElementById("sample-btn").addEventListener("click", function () {
    var num = Number(document.getElementById("random-num").value) || 0;
    setStatus("random-status", "Sampling…");
    fetchJson("/api/random/sample", { method: "POST", headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ num: num, seed: randomSeed() }) }).then(function (result) {
      if (!result.ok) { setStatus("random-status", (result.data.code || "error") + ": " + (result.data.details || "failed")); return; }
      setStatus("random-status", "Sampled " + result.data.count + " cards (seed " + result.data.seed + ")");
      var out = document.getElementById("random-output");
      out.textContent = "";
      out.appendChild(table(["Name", "Set", "Rarity"], result.data.cards.map(function (c) { return [c.name, c.set, c.rarity]; })));
    }).catch(function (err) { setStatus("random-status", "Request failed: " + err); });
  });

  document.getElementById("card-btn").addEventListener("click", function () {
    var seed = randomSeed();
    var url = "/api/random/card" + (seed === undefined ? "" : "?seed=" + encodeURIComponent(seed));
    setStatus("random-status", "Drawing a random card…");
    fetchJson(url).then(function (result) {
      if (!result.ok) { setStatus("random-status", (result.data.code || "error") + ": " + (result.data.details || "failed")); return; }
      setStatus("random-status", "Random card (seed " + result.data.seed + ")");
      var out = document.getElementById("random-output");
      out.textContent = "";
      var c = result.data.card;
      out.appendChild(table(["Name", "Set", "Rarity", "Type"], [[c.name, c.set, c.rarity, c.type_line]]));
    }).catch(function (err) { setStatus("random-status", "Request failed: " + err); });
  });

  document.getElementById("pack-btn").addEventListener("click", function () {
    var body = {
      commons: Number(document.getElementById("random-commons").value) || 0,
      uncommons: Number(document.getElementById("random-uncommons").value) || 0,
      rares: Number(document.getElementById("random-rares").value) || 0,
      seed: randomSeed()
    };
    setStatus("random-status", "Opening booster pack…");
    fetchJson("/api/random/pack", { method: "POST", headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body) }).then(function (result) {
      if (!result.ok) { setStatus("random-status", (result.data.code || "error") + ": " + (result.data.details || "failed")); return; }
      setStatus("random-status", "Pack of " + result.data.cards.length + " cards (seed " + result.data.seed + ")");
      var out = document.getElementById("random-output");
      out.textContent = "";
      out.appendChild(table(["Name", "Set", "Rarity"], result.data.cards.map(function (c) { return [c.name, c.set, c.rarity]; })));
    }).catch(function (err) { setStatus("random-status", "Request failed: " + err); });
  });

  function loadSaved(kind, outId, statusId) {
    setStatus(statusId, "Loading " + kind + "…");
    fetchJson("/api/" + kind).then(function (result) {
      if (!result.ok) { setStatus(statusId, (result.data.code || "error") + ": " + (result.data.details || "failed")); return; }
      setStatus(statusId, "Saved " + kind + ": " + result.data.total);
      var out = document.getElementById(outId);
      out.textContent = "";
      var items = result.data.items || [];
      if (!items.length) { out.appendChild(el("p", "No saved " + kind + " yet.", "empty")); return; }
      out.appendChild(table(
        ["ID", "Name", "Cards", "Unique", "Updated"],
        items.map(function (item) { return [item.id, item.name, item.card_count, item.unique_cards, item.updated_at]; })
      ));
    }).catch(function (err) { setStatus(statusId, "Request failed: " + err); });
  }

  document.getElementById("lists-btn").addEventListener("click", function () { loadSaved("lists", "saved-output", "saved-status"); });
  document.getElementById("decks-btn").addEventListener("click", function () { loadSaved("decks", "saved-output", "saved-status"); });

  function pretty(outId, payload) {
    var out = document.getElementById(outId);
    out.textContent = "";
    out.appendChild(el("pre", JSON.stringify(payload, null, 2)));
  }

  document.getElementById("stats-btn").addEventListener("click", function () {
    setStatus("saved-status", "Loading stats…");
    fetchJson("/api/stats").then(function (result) {
      if (!result.ok) { setStatus("saved-status", "error: " + (result.data.details || "failed")); return; }
      setStatus("saved-status", "Stats loaded");
      pretty("storage-output", result.data);
    }).catch(function (err) { setStatus("saved-status", "Request failed: " + err); });
  });

  document.getElementById("provenance-btn").addEventListener("click", function () {
    setStatus("saved-status", "Loading provenance…");
    fetchJson("/provenance").then(function (result) {
      if (!result.ok) { setStatus("saved-status", "error: " + (result.data.details || "failed")); return; }
      setStatus("saved-status", "Provenance loaded");
      pretty("storage-output", result.data);
    }).catch(function (err) { setStatus("saved-status", "Request failed: " + err); });
  });
})();
