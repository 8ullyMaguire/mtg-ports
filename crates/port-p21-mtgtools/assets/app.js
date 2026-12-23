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
    var node = document.getElementById(id);
    if (node) node.textContent = text;
  }

  function apiError(data, fallback) {
    var code = (data && data.code) || "error";
    var detail = (data && data.details) || fallback || "request failed";
    if (detail.indexOf(code + ": ") === 0) detail = detail.slice(code.length + 2);
    return code + ": " + detail;
  }

  function countOf(value) {
    if (Array.isArray(value)) return value.length;
    if (typeof value === "number") return value;
    return 0;
  }

  function table(headers, rows, caption) {
    var wrap = el("div", null, "table-wrap");
    wrap.tabIndex = 0;
    wrap.setAttribute("role", "region");
    wrap.setAttribute("aria-label", caption || "Results table");
    var t = el("table");
    if (caption) t.appendChild(el("caption", caption));
    var thead = el("thead");
    var hr = el("tr");
    headers.forEach(function (h) {
      var th = el("th", h);
      th.setAttribute("scope", "col");
      hr.appendChild(th);
    });
    thead.appendChild(hr);
    t.appendChild(thead);
    var tbody = el("tbody");
    rows.forEach(function (cells) {
      var tr = el("tr");
      cells.forEach(function (c) {
        var td = el("td");
        if (c instanceof Node) td.appendChild(c);
        else td.textContent = c === null || c === undefined ? "" : String(c);
        tr.appendChild(td);
      });
      tbody.appendChild(tr);
    });
    t.appendChild(tbody);
    wrap.appendChild(t);
    return wrap;
  }

  function renderCards(payload, out, grouped) {
    out.textContent = "";
    if (grouped && payload.groups) {
      var keys = Object.keys(payload.groups);
      if (!keys.length) {
        out.appendChild(el("p", "No cards matched.", "empty"));
        return;
      }
      keys.forEach(function (key) {
        var section = el("article", null, "group");
        var cards = payload.groups[key];
        section.appendChild(el("h3", key + " (" + cards.length + ")"));
        section.appendChild(table(
          ["Name", "Set", "Rarity", "Mana value", "Type"],
          cards.map(function (c) {
            return [c.name, c.set, c.rarity, c.cmc === null || c.cmc === undefined ? "" : c.cmc, c.type_line];
          }),
          "Group: " + key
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
        }),
        "Card results"
      ));
    }
  }

  function fetchJson(url, options) {
    return fetch(url, options).then(function (resp) {
      return resp.json().then(function (data) { return { ok: resp.ok, data: data }; });
    });
  }

  function postJson(url, body, method) {
    return fetchJson(url, {
      method: method || "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body)
    });
  }

  function parseIds(raw) {
    return raw.split(/[\s,]+/).map(function (s) { return s.trim(); }).filter(function (s) { return s !== ""; });
  }

  function updateChips() {
    fetchJson("/healthz").then(function (result) {
      var out = document.getElementById("hero-stats");
      out.textContent = "";
      if (!result.ok) {
        out.appendChild(el("span", "Catalog unavailable", "chip"));
        return;
      }
      var d = result.data;
      var chips = [
        ["Cards", d.cards],
        ["Sets", d.sets],
        ["Decks", d.decks],
        ["Lists", d.lists],
        ["Network", d.network]
      ];
      chips.forEach(function (pair) {
        var chip = el("span", null, "chip");
        chip.appendChild(el("strong", pair[0] + ": "));
        chip.appendChild(document.createTextNode(String(pair[1])));
        out.appendChild(chip);
      });
    }).catch(function () {
      var out = document.getElementById("hero-stats");
      out.textContent = "";
      out.appendChild(el("span", "Catalog unavailable", "chip"));
    });
  }

  // Query cards
  var queryFields = [
    ["name", "query-name"],
    ["oracle_text", "query-text"],
    ["type_line", "query-type"],
    ["set", "query-set"],
    ["rarity", "query-rarity"],
    ["collector_number", "query-collector"],
    ["cmc", "query-cmc"],
    ["power_num", "query-power"],
    ["toughness_num", "query-toughness"],
    ["loyalty_num", "query-loyalty"]
  ];

  document.getElementById("query-form").addEventListener("submit", function (ev) {
    ev.preventDefault();
    var params = new URLSearchParams();
    queryFields.forEach(function (pair) {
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
        setStatus("query-status", apiError(result.data, "request failed"));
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
        setStatus("query-status", apiError(result.data, "request failed"));
        return;
      }
      setStatus("query-status", "Sets returned: " + result.data.total);
      var out = document.getElementById("query-output");
      out.textContent = "";
      out.appendChild(table(
        ["Code", "Name", "Type", "Block", "Cards", "Released"],
        (result.data.sets || []).map(function (s) { return [s.code, s.name, s.set_type, s.block, s.card_count, s.released_at]; }),
        "Card sets"
      ));
    }).catch(function (err) { setStatus("query-status", "Request failed: " + err); });
  });

  // Deck parse / render / save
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
      postJson("/api/deck/parse", { text: currentDeck() }),
      postJson("/api/deck/export", { text: currentDeck(), group_by: groupBy, add_set_codes: addSetCodes })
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
    postJson("/api/decks", { name: name, text: currentDeck() }).then(function (result) {
      if (!result.ok) {
        setStatus("deck-status", apiError(result.data, "save failed"));
        return;
      }
      setStatus("deck-status", "Saved deck " + result.data.name + " (" + result.data.card_count + " cards)");
      loadSaved("decks");
      updateChips();
    }).catch(function (err) { setStatus("deck-status", "Request failed: " + err); });
  });

  // Random tools
  function randomSeed() {
    var raw = document.getElementById("random-seed").value.trim();
    return raw === "" ? undefined : Number(raw);
  }

  document.getElementById("sample-btn").addEventListener("click", function () {
    var num = Number(document.getElementById("random-num").value) || 0;
    setStatus("random-status", "Sampling…");
    postJson("/api/random/sample", { num: num, seed: randomSeed() }).then(function (result) {
      if (!result.ok) { setStatus("random-status", apiError(result.data, "failed")); return; }
      setStatus("random-status", "Sampled " + result.data.count + " cards (seed " + result.data.seed + ")");
      var out = document.getElementById("random-output");
      out.textContent = "";
      out.appendChild(table(
        ["Name", "Set", "Rarity"],
        result.data.cards.map(function (c) { return [c.name, c.set, c.rarity]; }),
        "Random sample"
      ));
    }).catch(function (err) { setStatus("random-status", "Request failed: " + err); });
  });

  document.getElementById("card-btn").addEventListener("click", function () {
    var seed = randomSeed();
    var url = "/api/random/card" + (seed === undefined ? "" : "?seed=" + encodeURIComponent(seed));
    setStatus("random-status", "Drawing a random card…");
    fetchJson(url).then(function (result) {
      if (!result.ok) { setStatus("random-status", apiError(result.data, "failed")); return; }
      setStatus("random-status", "Random card (seed " + result.data.seed + ")");
      var out = document.getElementById("random-output");
      out.textContent = "";
      var c = result.data.card;
      out.appendChild(table(
        ["Name", "Set", "Rarity", "Type"],
        [[c.name, c.set, c.rarity, c.type_line]],
        "Random card"
      ));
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
    postJson("/api/random/pack", body).then(function (result) {
      if (!result.ok) { setStatus("random-status", apiError(result.data, "failed")); return; }
      setStatus("random-status", "Pack of " + result.data.cards.length + " cards (seed " + result.data.seed + ")");
      var out = document.getElementById("random-output");
      out.textContent = "";
      out.appendChild(table(
        ["Name", "Set", "Rarity"],
        result.data.cards.map(function (c) { return [c.name, c.set, c.rarity]; }),
        "Booster pack"
      ));
    }).catch(function (err) { setStatus("random-status", "Request failed: " + err); });
  });

  // Images download
  document.getElementById("images-form").addEventListener("submit", function (ev) {
    ev.preventDefault();
    var imageType = document.getElementById("image-type").value;
    var ids = parseIds(document.getElementById("image-card-ids").value);
    var body = {
      image_type: imageType,
      overwrite: document.getElementById("image-overwrite").checked
    };
    if (ids.length) body.card_ids = ids;
    setStatus("images-status", "Materializing " + imageType + " images…");
    postJson("/api/images/download", body).then(function (result) {
      if (!result.ok) {
        setStatus("images-status", apiError(result.data, "download failed"));
        return;
      }
      var d = result.data;
      var missing = (d.missing || []).length;
      setStatus("images-status", "Wrote " + d.file_count + " " + d.image_type + " file(s)" +
        (missing ? " · missing image data: " + missing : "") + " · output: " + d.out);
      var out = document.getElementById("images-output");
      out.textContent = "";
      out.appendChild(table(
        ["File", "Card", "Type", "Bytes", "SHA-256"],
        (d.files || []).map(function (f) { return [f.file, f.card, f.face, f.bytes, f.sha256]; }),
        "Downloaded image files (" + d.file_count + ")"
      ));
    }).catch(function (err) { setStatus("images-status", "Request failed: " + err); });
  });

  // Proxy sheets
  document.getElementById("copy-deck").addEventListener("click", function () {
    document.getElementById("proxy-text").value = currentDeck();
    setStatus("proxy-status", "Copied deck text from the deck editor.");
  });

  document.getElementById("proxy-form").addEventListener("submit", function (ev) {
    ev.preventDefault();
    var text = document.getElementById("proxy-text").value;
    if (!text.trim()) { setStatus("proxy-status", "Enter a proxy deck list or use the deck text above."); return; }
    var scaling = Number(document.getElementById("proxy-scaling").value);
    if (!(scaling > 0)) { setStatus("proxy-status", "Scaling factor must be a positive number."); return; }
    var rawMargins = document.getElementById("proxy-margins").value.split(/[\s,]+/).filter(function (s) { return s !== ""; });
    var margins = rawMargins.map(Number);
    if (margins.length !== 2 || margins.some(function (n) { return !isFinite(n); })) {
      setStatus("proxy-status", "Margins must be two integers like 60,60.");
      return;
    }
    var body = {
      text: text,
      scaling_factor: scaling,
      margins: [Math.round(margins[0]), Math.round(margins[1])],
      cut_space: document.getElementById("proxy-cut").checked,
      file_names: document.getElementById("proxy-names").value.trim() || "proxies",
      image_format: document.getElementById("proxy-format").value
    };
    setStatus("proxy-status", "Building proxy sheets…");
    postJson("/api/proxies", body).then(function (result) {
      if (!result.ok) {
        setStatus("proxy-status", apiError(result.data, "proxy build failed"));
        return;
      }
      var d = result.data;
      setStatus("proxy-status", "Created " + d.page_count + " page(s) for " + d.cards + " card(s) · output: " + d.out);
      var out = document.getElementById("proxy-output");
      out.textContent = "";
      out.appendChild(table(
        ["File", "Bytes", "SHA-256", "Path"],
        (d.pages || []).map(function (p) { return [p.file, p.bytes, p.sha256, p.path]; }),
        "Proxy sheets (" + d.page_count + " page(s))"
      ));
    }).catch(function (err) { setStatus("proxy-status", "Request failed: " + err); });
  });

  // Saved lists and decks
  var currentSavedKind = "decks";

  function actionCell(kind, item) {
    var wrap = document.createElement("div");
    var view = el("button", "View", "secondary small");
    view.type = "button";
    view.setAttribute("aria-label", "View " + kind.slice(0, -1) + " " + item.name);
    view.addEventListener("click", function () { loadSavedDetail(kind, item); });
    var del = el("button", "Delete", "danger small");
    del.type = "button";
    del.setAttribute("aria-label", "Delete " + kind.slice(0, -1) + " " + item.name);
    del.addEventListener("click", function () { deleteSaved(kind, item); });
    wrap.appendChild(view);
    wrap.appendChild(del);
    return wrap;
  }

  function loadSaved(kind) {
    currentSavedKind = kind;
    setStatus("saved-status", "Loading " + kind + "…");
    fetchJson("/api/" + kind).then(function (result) {
      if (!result.ok) { setStatus("saved-status", apiError(result.data, "failed")); return; }
      setStatus("saved-status", "Saved " + kind + ": " + result.data.total);
      var out = document.getElementById("saved-output");
      out.textContent = "";
      var items = result.data.items || [];
      if (!items.length) { out.appendChild(el("p", "No saved " + kind + " yet.", "empty")); return; }
      out.appendChild(table(
        ["ID", "Name", "Cards", "Unique", "Updated", "Actions"],
        items.map(function (item) {
          return [item.id, item.name, item.card_count, item.unique_cards, item.updated_at, actionCell(kind, item)];
        }),
        "Saved " + kind
      ));
    }).catch(function (err) { setStatus("saved-status", "Request failed: " + err); });
  }

  function loadSavedDetail(kind, item) {
    setStatus("saved-status", "Loading " + item.name + "…");
    fetchJson("/api/" + kind + "/" + encodeURIComponent(item.id)).then(function (result) {
      if (!result.ok) { setStatus("saved-status", apiError(result.data, "failed")); return; }
      var d = result.data;
      setStatus("saved-status", "Loaded " + kind.slice(0, -1) + " " + d.name);
      var detail = document.getElementById("saved-detail");
      detail.textContent = "";
      detail.appendChild(el("h3", kind.slice(0, -1).replace(/^./, function (c) { return c.toUpperCase(); }) + ": " + d.name));
      detail.appendChild(el("p", "Main: " + (d.cards || []).length + " card(s) · Sideboard: " + (d.sideboard || []).length + " card(s)"));
      var rows = function (cards) {
        return (cards || []).map(function (c) { return [c.name, c.set, c.rarity, c.type_line]; });
      };
      detail.appendChild(table(["Name", "Set", "Rarity", "Type"], rows(d.cards), "Main deck cards"));
      if ((d.sideboard || []).length) {
        detail.appendChild(table(["Name", "Set", "Rarity", "Type"], rows(d.sideboard), "Sideboard cards"));
      }
    }).catch(function (err) { setStatus("saved-status", "Request failed: " + err); });
  }

  function deleteSaved(kind, item) {
    if (typeof window.confirm === "function" && !window.confirm("Delete " + kind.slice(0, -1) + " \"" + item.name + "\" from local storage?")) {
      return;
    }
    setStatus("saved-status", "Deleting " + item.name + "…");
    fetchJson("/api/" + kind + "/" + encodeURIComponent(item.id), { method: "DELETE" }).then(function (result) {
      if (!result.ok) { setStatus("saved-status", apiError(result.data, "delete failed")); return; }
      setStatus("saved-status", "Deleted " + kind.slice(0, -1) + " " + item.name);
      var detail = document.getElementById("saved-detail");
      detail.textContent = "";
      loadSaved(kind);
      updateChips();
    }).catch(function (err) { setStatus("saved-status", "Request failed: " + err); });
  }

  document.getElementById("lists-btn").addEventListener("click", function () { loadSaved("lists"); });
  document.getElementById("decks-btn").addEventListener("click", function () { loadSaved("decks"); });

  document.getElementById("list-form").addEventListener("submit", function (ev) {
    ev.preventDefault();
    var name = document.getElementById("list-name").value.trim();
    if (!name) { setStatus("list-status", "Enter a list name before saving."); return; }
    var body = {
      name: name,
      cards: parseIds(document.getElementById("list-cards").value),
      sideboard: parseIds(document.getElementById("list-sideboard").value)
    };
    setStatus("list-status", "Saving list…");
    postJson("/api/lists", body).then(function (result) {
      if (!result.ok) { setStatus("list-status", apiError(result.data, "save failed")); return; }
      setStatus("list-status", "Saved list " + result.data.name + " (" + result.data.card_count + " main, " +
        result.data.sideboard_count + " sideboard)");
      loadSaved("lists");
      updateChips();
    }).catch(function (err) { setStatus("list-status", "Request failed: " + err); });
  });

  // Storage / provenance / import-export
  function pretty(outId, payload) {
    var out = document.getElementById(outId);
    out.textContent = "";
    out.appendChild(el("pre", JSON.stringify(payload, null, 2)));
  }

  document.getElementById("stats-btn").addEventListener("click", function () {
    setStatus("storage-status", "Loading stats…");
    fetchJson("/api/stats").then(function (result) {
      if (!result.ok) { setStatus("storage-status", "error: " + (result.data.details || "failed")); return; }
      setStatus("storage-status", "Stats loaded");
      pretty("storage-output", result.data);
    }).catch(function (err) { setStatus("storage-status", "Request failed: " + err); });
  });

  document.getElementById("provenance-btn").addEventListener("click", function () {
    setStatus("storage-status", "Loading provenance…");
    fetchJson("/provenance").then(function (result) {
      if (!result.ok) { setStatus("storage-status", "error: " + (result.data.details || "failed")); return; }
      setStatus("storage-status", "Provenance loaded");
      pretty("storage-output", result.data);
    }).catch(function (err) { setStatus("storage-status", "Request failed: " + err); });
  });

  document.getElementById("export-btn").addEventListener("click", function () {
    setStatus("storage-status", "Exporting backup…");
    fetchJson("/api/export").then(function (result) {
      if (!result.ok) { setStatus("storage-status", "error: " + (result.data.details || "failed")); return; }
      pretty("storage-output", result.data);
      setStatus("storage-status", "Backup exported (" + countOf(result.data.cards) + " cards, " + countOf(result.data.sets) +
        " sets, " + countOf(result.data.saved_lists) + " saved record(s))");
      try {
        var blob = new Blob([JSON.stringify(result.data, null, 2)], { type: "application/json" });
        var url = URL.createObjectURL(blob);
        var a = document.createElement("a");
        a.href = url;
        a.download = "port-p21-mtgtools-backup.json";
        document.body.appendChild(a);
        a.click();
        document.body.removeChild(a);
        setTimeout(function () { URL.revokeObjectURL(url); }, 1000);
      } catch (e) { /* download is best effort */ }
    }).catch(function (err) { setStatus("storage-status", "Request failed: " + err); });
  });

  document.getElementById("import-form").addEventListener("submit", function (ev) {
    ev.preventDefault();
    var raw = document.getElementById("import-text").value.trim();
    if (!raw) { setStatus("storage-status", "Paste snapshot or backup JSON first."); return; }
    var payload;
    try {
      payload = JSON.parse(raw);
    } catch (err) {
      setStatus("storage-status", "Invalid JSON: " + err.message);
      return;
    }
    setStatus("storage-status", "Importing JSON…");
    postJson("/api/import", payload).then(function (result) {
      if (!result.ok) {
        setStatus("storage-status", apiError(result.data, "import failed"));
        return;
      }
      var d = result.data;
      setStatus("storage-status", "Imported " + d.cards + " cards, " + d.sets + " sets, restored " +
        d.saved_lists_restored + " saved record(s)");
      pretty("storage-output", d);
      updateChips();
    }).catch(function (err) { setStatus("storage-status", "Request failed: " + err); });
  });

  updateChips();
})();
