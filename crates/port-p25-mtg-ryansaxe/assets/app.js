(function () {
  "use strict";

  var currentDeckText = "";
  var exportUrl = null;

  function $(id) { return document.getElementById(id); }

  function esc(value) {
    return String(value == null ? "" : value).replace(/[&<>"']/g, function (ch) {
      return { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[ch];
    });
  }

  function fmt(value, digits) {
    var n = Number(value);
    if (!isFinite(n)) return "—";
    return n.toFixed(digits == null ? 4 : digits);
  }

  function fmtInt(value) {
    var n = Number(value);
    if (!isFinite(n)) return "—";
    return Math.round(n).toLocaleString("en-US");
  }

  function pct(value, digits) {
    var n = Number(value);
    if (!isFinite(n)) return "—";
    return (n * 100).toFixed(digits == null ? 1 : digits) + "%";
  }

  function announce(message) {
    var el = $("app-status");
    if (el) el.textContent = "";
    if (el) el.textContent = message;
  }

  async function readBody(res) {
    var ct = res.headers.get("content-type") || "";
    if (ct.indexOf("json") !== -1) {
      return await res.json().catch(function () { return null; });
    }
    return await res.text().catch(function () { return ""; });
  }

  async function api(path, options) {
    var res = await fetch(path, options);
    var body = await readBody(res);
    if (!res.ok) {
      var message = "";
      if (body && typeof body === "object") {
        message = body.details || body.error || body.code || "";
      } else {
        message = String(body || "");
      }
      throw new Error(message || ("HTTP " + res.status));
    }
    return body;
  }

  function postJson(path, payload) {
    return api(path, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(payload)
    });
  }

  function setBusy(el, message) {
    el.innerHTML = '<p class="empty">' + esc(message) + "</p>";
  }

  function setError(el, err) {
    var message = err && err.message ? err.message : String(err);
    el.innerHTML = '<p class="result-error">Error: ' + esc(message) + "</p>";
    announce("Error: " + message);
  }

  function table(cols, rows, opts) {
    opts = opts || {};
    var html = '<div class="table-wrap"><table class="data-table">';
    if (opts.caption) {
      html += '<caption class="sr-only">' + esc(opts.caption) + "</caption>";
    }
    html += "<thead><tr>";
    cols.forEach(function (col) {
      var label = typeof col === "string" ? col : col.label;
      var num = typeof col === "object" && col.num;
      html += '<th scope="col"' + (num ? ' class="num"' : "") + ">" + esc(label) + "</th>";
    });
    html += "</tr></thead><tbody>";
    rows.forEach(function (row) {
      var cells = row.cells || row;
      html += "<tr" + (row.cls ? ' class="' + esc(row.cls) + '"' : "") + ">";
      cells.forEach(function (cell, i) {
        var num = cols[i] && typeof cols[i] === "object" && cols[i].num;
        html += "<td" + (num ? ' class="num"' : "") + ">" + cell + "</td>";
      });
      html += "</tr>";
    });
    html += "</tbody></table></div>";
    return html;
  }

  function chips(items) {
    return '<div class="chips">' + items.map(function (item) {
      return '<span class="chip-stat"><strong>' + esc(item[1]) + "</strong><span>" + esc(item[0]) + "</span></span>";
    }).join("") + "</div>";
  }

  function stats(items) {
    return '<div class="stat-grid">' + items.map(function (item) {
      return '<div class="stat"><strong>' + esc(item[1]) + "</strong><span>" + esc(item[0]) + "</span></div>";
    }).join("") + "</div>";
  }

  function list(items) {
    return "<ul>" + items.map(function (item) { return "<li>" + esc(item) + "</li>"; }).join("") + "</ul>";
  }

  function splitList(text) {
    return String(text || "").split(/[\n,;|]/).map(function (s) { return s.trim(); }).filter(Boolean);
  }

  async function runAction(button, el, busyMessage, work, renderResult, okMessage) {
    if (button) button.disabled = true;
    setBusy(el, busyMessage);
    try {
      var data = await work();
      el.innerHTML = renderResult(data);
      if (okMessage) announce(okMessage);
    } catch (err) {
      setError(el, err);
    } finally {
      if (button) button.disabled = false;
    }
  }

  // ------------------------------------------------------------------ tabs
  var tabs = Array.prototype.slice.call(document.querySelectorAll('[role="tab"]'));
  function activateTab(tab, focus) {
    tabs.forEach(function (t) {
      var selected = t === tab;
      t.setAttribute("aria-selected", selected ? "true" : "false");
      t.setAttribute("tabindex", selected ? "0" : "-1");
      var panel = $(t.getAttribute("aria-controls"));
      if (panel) panel.hidden = !selected;
    });
    if (focus) tab.focus();
  }
  tabs.forEach(function (tab, index) {
    tab.addEventListener("click", function () { activateTab(tab, false); });
    tab.addEventListener("keydown", function (ev) {
      var target = null;
      if (ev.key === "ArrowRight") target = tabs[(index + 1) % tabs.length];
      else if (ev.key === "ArrowLeft") target = tabs[(index - 1 + tabs.length) % tabs.length];
      else if (ev.key === "Home") target = tabs[0];
      else if (ev.key === "End") target = tabs[tabs.length - 1];
      if (target) {
        ev.preventDefault();
        activateTab(target, true);
      }
    });
  });
  if (tabs.length && location.hash) {
    var wanted = tabs.filter(function (t) {
      var panel = t.getAttribute("aria-controls");
      return location.hash === "#" + panel || location.hash === "#" + t.id;
    })[0];
    if (wanted) activateTab(wanted, false);
  }

  // ------------------------------------------------------------- rendering
  function renderRecommendation(r) {
    var rows = (r.ranked || []).map(function (item) {
      var isRec = item.name === r.recommended;
      return {
        cls: isRec ? "recommended" : "",
        cells: [
          esc(item.rank),
          esc(item.name) + (isRec ? ' <span class="tag ok">Recommended</span>' : ""),
          esc(fmt(item.score, 4))
        ]
      };
    });
    return '<p class="lead">Recommended: <strong>' + esc(r.recommended) + "</strong></p>" +
      '<p class="meta-line">Pack ' + esc(r.pack_size) + " cards · pool " + esc(r.pool_size) +
      " cards · position " + esc(r.position) + " · model " + esc(r.model_kind) + "</p>" +
      table([{ label: "Rank", num: true }, "Card", { label: "Score", num: true }], rows, { caption: "Ranked picks" });
  }

  function renderSimulation(s) {
    var seats = s.seats != null ? s.seats : (s.final_pools || []).length;
    var total = s.total_picks != null ? s.total_picks : (s.picks || []).length;
    var html = stats([
      ["Total picks", fmtInt(total)],
      ["Seats", fmtInt(seats)],
      ["Packs", fmtInt(s.packs)],
      ["Picks / pack", fmtInt(s.picks_per_pack)],
      ["Seed", fmtInt(s.seed)]
    ]);
    html += "<h4>Seat pools</h4>";
    (s.final_pools || []).forEach(function (pool) {
      var cards = (pool.cards || []).map(function (card) {
        return esc(card.count) + " × " + esc(card.name);
      });
      html += '<details class="seat"><summary>Seat ' + esc(pool.seat) + " — " + esc(pool.size) +
        ' cards</summary><ul class="seat-cards">' +
        cards.map(function (c) { return "<li>" + c + "</li>"; }).join("") + "</ul></details>";
    });
    html += '<p class="meta-line">Pick log entries: ' + fmtInt((s.picks || []).length) + " · model " + esc(s.model_kind) + ".</p>";
    return html;
  }

  function renderDeck(d) {
    var total = d.total != null ? d.total : (d.spells || 0) + (d.basics || 0);
    var sideboard = d.sideboard || [];
    var html = chips([
      ["Total", fmtInt(total)],
      ["Spells", fmtInt(d.spells)],
      ["Basics", fmtInt(d.basics)],
      ["Sideboard", fmtInt(sideboard.length)]
    ]);
    html += "<h4>Deck list</h4><pre>" + esc(d.text || "") + "</pre>";
    html += '<div class="explore-grid">';
    html += '<div class="subcard"><h4>Mana curve</h4>';
    var curveRows = Object.keys(d.curve || {}).sort(function (a, b) { return Number(a) - Number(b); }).map(function (k) {
      return [esc(k), esc(fmtInt(d.curve[k]))];
    });
    html += table([{ label: "Mana value", num: true }, { label: "Cards", num: true }], curveRows, { caption: "Mana curve" });
    html += "</div>";
    html += '<div class="subcard"><h4>Colored pips</h4>';
    var pipKeys = Object.keys(d.pips || {});
    var pipRows = pipKeys.map(function (k) { return [esc(k), esc(fmtInt(d.pips[k]))]; });
    html += table(["Color", { label: "Pips", num: true }], pipRows, { caption: "Colored pips" });
    html += "</div></div>";
    if (sideboard.length) {
      html += "<h4>Sideboard</h4>";
      html += table([{ label: "Count", num: true }, "Card"], sideboard.map(function (c) {
        return [esc(c.count), esc(c.name)];
      }), { caption: "Sideboard" });
    }
    html += '<p class="meta-line">Model: ' + esc(d.model_kind || "builder") + " · deterministic offline build.</p>";
    return html;
  }

  function renderExplore(e) {
    var draft = e.draft || {};
    var html = stats([
      ["Draft picks", fmtInt(draft.pick_count)],
      ["Drafts", fmtInt(draft.draft_count)],
      ["Mean importance", fmt(draft.importance_mean, 3)],
      ["Rated cards", fmtInt((e.ratings || []).length)]
    ]);
    html += '<div class="explore-grid">';
    html += '<div class="subcard"><h4>Color averages</h4>';
    html += table(["Color", { label: "Cards", num: true }, { label: "Avg GIH WR", num: true }],
      (e.colors || []).map(function (c) {
        return [esc(c.color), esc(fmtInt(c.card_count)), esc(pct(c.avg_gih_wr))];
      }), { caption: "Average GIH WR by color" });
    html += "</div>";
    html += '<div class="subcard"><h4>Mana curve</h4>';
    html += table(["Mana value", { label: "Cards", num: true }, { label: "Avg GIH WR", num: true }],
      (e.cmc_curve || []).map(function (c) {
        return [esc(c.cmc), esc(fmtInt(c.card_count)), esc(pct(c.avg_gih_wr))];
      }), { caption: "Mana curve" });
    html += "</div></div>";
    html += "<h4>Top rated cards</h4>";
    html += table(["Card", { label: "GIH WR", num: true }, { label: "ALSA", num: true }, { label: "IWD", num: true }, { label: "Games", num: true }],
      (e.ratings || []).slice(0, 10).map(function (r) {
        return [esc(r.name), esc(pct(r.gih_wr)), esc(fmt(r.alsa, 2)), esc(fmt(r.iwd, 3)), esc(fmtInt(r.game_count))];
      }), { caption: "Top rated cards" });
    html += "<h4>Most important picks</h4>";
    html += table(["Draft", { label: "P", num: true }, { label: "Pick", num: true }, "Card", "Rank", { label: "Won", num: true }, { label: "Importance", num: true }],
      (draft.importance_top || []).slice(0, 8).map(function (p) {
        return [esc(p.draft_id), esc(p.pack_number), esc(p.pick_number), esc(p.picked), esc(p.rank), esc(pct(p.won)), esc(fmt(p.importance, 3))];
      }), { caption: "Most important picks" });
    html += '<p class="meta-line">' + esc(e.attribution || "") + "</p>";
    return html;
  }

  function renderImport(r) {
    return '<p class="result-ok">Imported ' + esc(r.rows) + " row" + (Number(r.rows) === 1 ? "" : "s") +
      " as " + esc(r.kind) + ".</p>" +
      chips([["Kind", r.kind], ["Rows", fmtInt(r.rows)], ["Source", r.source]]) +
      '<p class="meta-line">Payload SHA-256</p><p class="mono">' + esc(r.sha256) + "</p>" +
      '<p class="meta-line">Recorded in provenance. Stats and export snapshot now include this import.</p>';
  }

  function renderExport(d) {
    var rows = [
      ["Cards", (d.cards || []).length],
      ["Ratings", (d.ratings || []).length],
      ["Picks", (d.picks || []).length],
      ["Decks", (d.decks || []).length],
      ["Models", (d.models || []).length]
    ].map(function (pair) { return [pair[0], esc(fmtInt(pair[1]))]; });
    return chips([["Schema", d.schema || "—"], ["Expansion", d.expansion || "—"]]) +
      table(["Entity", { label: "Rows", num: true }], rows, { caption: "Snapshot row counts" }) +
      '<p class="meta-line">' + esc(d.attribution || "") + "</p>" +
      '<p class="meta-line">Use “Download JSON” above to save this snapshot locally.</p>';
  }

  function renderFeatures(d) {
    var cols = d.columns || [];
    var rows = d.rows || [];
    var previewCols = cols.slice(0, 8);
    var previewRows = rows.slice(0, 6).map(function (row) {
      var cells = [esc(row.name)];
      for (var i = 0; i < previewCols.length; i++) {
        var v = row.values ? row.values[i] : "";
        cells.push(esc(typeof v === "number" ? fmt(v, 3) : v));
      }
      return cells;
    });
    var html = stats([
      ["Feature dim", fmtInt(d.dim)],
      ["Rows", fmtInt(d.count)],
      ["Columns", fmtInt(cols.length)],
      ["Bias row", rows.some(function (r) { return r.is_bias; }) ? "present" : "absent"]
    ]);
    html += "<h4>First rows preview</h4>";
    html += table(["Name"].concat(previewCols.map(function (c) { return { label: c, num: true }; })), previewRows, { caption: "Feature matrix preview" });
    html += '<details><summary>All ' + esc(cols.length) + " feature columns</summary><p class=\"mono\">" + esc(cols.join(", ")) + "</p></details>";
    html += '<p class="meta-line">Matrix is deterministic and finite; download the CSV for all ' + esc(rows.length) + " rows.</p>";
    return html;
  }

  function metricRows(obj) {
    return Object.keys(obj || {}).filter(function (k) {
      return typeof obj[k] === "number" || typeof obj[k] === "string" || typeof obj[k] === "boolean";
    }).map(function (k) {
      var value = obj[k];
      var shown;
      if (typeof value === "number") {
        shown = Number.isInteger(value) ? fmtInt(value) : fmt(value, 4);
      } else {
        shown = String(value);
      }
      return [esc(k), esc(shown)];
    });
  }

  function renderEval(d) {
    var html = chips([
      ["Runtime", d.runtime || "rust-inference-only"],
      ["Deterministic", d.deterministic ? "yes" : "no"]
    ]);
    html += "<h4>Drafter metrics</h4>";
    html += table(["Metric", { label: "Value", num: true }], metricRows(d.drafter), { caption: "Drafter metrics" });
    html += "<h4>Builder metrics</h4>";
    html += table(["Metric", { label: "Value", num: true }], metricRows(d.builder), { caption: "Builder metrics" });
    if (d.builder && Array.isArray(d.builder.decks)) {
      html += "<h4>Per-deck builder comparison</h4>";
      html += table(["Draft", { label: "Spells off", num: true }, { label: "Basics off", num: true }],
        d.builder.decks.map(function (x) {
          return [esc(x.draft_id), esc(fmt(x.spells_off, 2)), esc(fmt(x.basics_off, 2))];
        }), { caption: "Per-deck builder comparison" });
    }
    return html;
  }

  function renderTrain(d) {
    var html = '<p class="result-ok">' + esc(d.object === "train_builder" ? "Builder model trained." : "Draft model trained.") + "</p>";
    html += chips([
      ["Weights", fmtInt(d.weights)],
      ["Bytes", fmtInt(d.bytes)],
      ["Runtime", d.runtime || "rust-inference-only"],
      ["Offline", d.offline ? "yes" : "no"]
    ]);
    html += '<p class="meta-line">Model SHA-256</p><p class="mono">' + esc(d.sha256) + "</p>";
    if (d.metrics) {
      html += "<h4>Training metrics</h4>";
      html += table(["Metric", { label: "Value", num: true }], metricRows(d.metrics), { caption: "Training metrics" });
    }
    if (d.metadata) {
      html += "<details><summary>Training metadata</summary><pre>" + esc(JSON.stringify(d.metadata, null, 2)) + "</pre></details>";
    }
    return html;
  }

  function renderPreprocess(d) {
    return stats([
      ["Expansion", d.expansion || "—"],
      ["Cards", fmtInt(d.cards)],
      ["Picks", fmtInt(d.picks)],
      ["Decks", fmtInt(d.decks)],
      ["Feature dim", fmtInt(d.feature_dim)],
      ["Feature rows", fmtInt(d.feature_rows)]
    ]) +
      chips([
        ["Draft data imported", d.draft_data_imported ? "yes" : "no"],
        ["Game data imported", d.game_data_imported ? "yes" : "no"],
        ["Runtime", d.runtime || "rust-single-binary"]
      ]) +
      '<p class="meta-line">' + esc((d.columns || []).length) + " named feature columns available for inspection under Data.</p>";
  }

  function renderModels(d) {
    var rows = (d.models || []).map(function (m) {
      return [esc(m.kind), esc(m.name), esc(fmtInt(m.weights_count)), esc(m.trained_at || "—"), esc((m.metadata && m.metadata.source) || "—")];
    });
    return chips([["Models", fmtInt(d.total)]]) +
      table(["Kind", "Name", { label: "Weights", num: true }, "Trained at", "Source"], rows, { caption: "Stored models" });
  }

  function renderStatus(payload) {
    var statsData = payload[0] || {};
    var sources = payload[1] || {};
    var prov = payload[2] || {};
    var models = payload[3] || {};
    var html = stats([
      ["Cards", fmtInt(statsData.cards)],
      ["Ratings", fmtInt(statsData.ratings)],
      ["Picks", fmtInt(statsData.picks)],
      ["Decks", fmtInt(statsData.decks)],
      ["Models", fmtInt(statsData.models)],
      ["Imports", fmtInt(statsData.imports)]
    ]);
    html += chips([
      ["Runtime", statsData.offline ? "offline" : "online"],
      ["Scraping", statsData.scraping || "—"],
      ["Python runtime", statsData.python_runtime ? "yes" : "no"],
      ["Network", sources.network ? "yes" : "no"],
      ["Feature dim", fmtInt(statsData.feature_dim)]
    ]);
    html += "<h4>Source permissions</h4>";
    html += table(["Source", "Mode", "Enabled", "Network"], (sources.sources || []).map(function (s) {
      return [esc(s.name), esc(s.permission_mode), '<span class="tag ' + (s.enabled ? "ok" : "off") + '">' + (s.enabled ? "enabled" : "disabled") + "</span>", esc(s.scrapes_network ? "yes" : "no")];
    }), { caption: "Source permissions" });
    html += "<h4>Embedded fixture SHA-256</h4>";
    var fixtureRows = Object.keys(prov.fixtures || {}).map(function (name) {
      return [esc(name), '<span class="mono">' + esc(prov.fixtures[name]) + "</span>"];
    });
    html += table(["Fixture", "SHA-256"], fixtureRows, { caption: "Fixture hashes" });
    if (prov.embedded_fixture_sha256) {
      html += '<p class="meta-line">Embedded fixture: <span class="mono">' + esc(prov.embedded_fixture || "fixtures/expansion.json") +
        "</span> · SHA-256 <span class=\"mono\">" + esc(prov.embedded_fixture_sha256) + "</span></p>";
    }
    html += '<p class="meta-line">' + esc(prov.attribution || "") + "</p>";
    html += '<p class="meta-line">Provenance records: ' + fmtInt((prov.records || []).length) + " · imports: " + fmtInt(prov.imports) + ".</p>";
    if (prov.notice) {
      html += "<details><summary>Attribution and licence notice</summary><pre>" + esc(prov.notice) + "</pre></details>";
    }
    html += "<details><summary>Stored models (" + fmtInt(models.total) + ")</summary>" +
      table(["Kind", "Name", { label: "Weights", num: true }, "Trained at"], (models.models || []).map(function (m) {
        return [esc(m.kind), esc(m.name), esc(fmtInt(m.weights_count)), esc(m.trained_at || "—")];
      }), { caption: "Stored models" }) + "</details>";
    return html;
  }

  // --------------------------------------------------------------- events
  $("recommend-form").addEventListener("submit", function (ev) {
    ev.preventDefault();
    var button = ev.target.querySelector("button[type=submit]");
    runAction(button, $("recommend-result"), "Scoring offered cards…", function () {
      return postJson("/api/recommend", {
        pack: splitList($("pack").value),
        pool: splitList($("pool").value),
        position: Number($("position").value || 0)
      });
    }, renderRecommendation, "Recommendation ready");
  });

  $("sim-form").addEventListener("submit", function (ev) {
    ev.preventDefault();
    var button = ev.target.querySelector("button[type=submit]");
    runAction(button, $("sim-result"), "Running seeded draft simulation…", function () {
      return postJson("/api/draft-sim", {
        seed: Number($("seed").value || 42),
        seats: Number($("seats").value || 8),
        packs: Number($("packs").value || 3),
        picks_per_pack: Number($("picks-per-pack").value || 14)
      });
    }, renderSimulation, "Simulation complete");
  });

  function syncDeckSource() {
    var isPool = $("deck-source").value === "pool";
    var pool = $("deck-pool");
    pool.disabled = !isPool;
    pool.required = isPool;
  }
  $("deck-source").addEventListener("change", syncDeckSource);
  syncDeckSource();

  $("deck-form").addEventListener("submit", function (ev) {
    ev.preventDefault();
    var button = ev.target.querySelector("button[type=submit]");
    var source = $("deck-source").value;
    var payload = source === "pool" ? { pool: $("deck-pool").value } : { draft_id: source };
    runAction(button, $("deck-result"), "Building a 40-card deck…", function () {
      return postJson("/api/build-deck", payload);
    }, function (d) {
      currentDeckText = d.text || "";
      $("deck-copy").hidden = !currentDeckText;
      return renderDeck(d);
    }, "Deck built");
  });

  $("deck-copy").addEventListener("click", async function () {
    if (!currentDeckText) return;
    var button = $("deck-copy");
    var original = button.textContent;
    try {
      if (navigator.clipboard && navigator.clipboard.writeText) {
        await navigator.clipboard.writeText(currentDeckText);
      } else {
        var ta = document.createElement("textarea");
        ta.value = currentDeckText;
        ta.setAttribute("readonly", "");
        ta.style.position = "fixed";
        ta.style.opacity = "0";
        document.body.appendChild(ta);
        ta.select();
        var ok = document.execCommand("copy");
        document.body.removeChild(ta);
        if (!ok) throw new Error("Clipboard unavailable");
      }
      button.textContent = "Copied";
      announce("Deck list copied to clipboard");
      setTimeout(function () { button.textContent = original; }, 1600);
    } catch (err) {
      button.textContent = "Copy failed";
      announce("Copy failed: " + err.message);
      setTimeout(function () { button.textContent = original; }, 2200);
    }
  });

  $("explore-button").addEventListener("click", function () {
    var button = $("explore-button");
    runAction(button, $("explore-result"), "Summarising permitted corpus…", function () {
      return api("/api/explore");
    }, renderExplore, "Exploration summary loaded");
  });

  $("chart-button").addEventListener("click", async function () {
    var host = $("chart-host");
    var button = $("chart-button");
    button.disabled = true;
    host.innerHTML = '<p class="empty">Rendering chart…</p>';
    try {
      var chart = $("chart-kind").value;
      var res = await fetch("/api/viz?chart=" + encodeURIComponent(chart) + "&format=svg");
      var text = await res.text();
      if (!res.ok) {
        var message = text;
        try {
          var parsed = JSON.parse(text);
          message = parsed.details || parsed.error || text;
        } catch (_) { /* keep raw text */ }
        throw new Error(message);
      }
      host.innerHTML = text;
      announce("Chart rendered");
    } catch (err) {
      host.innerHTML = '<p class="result-error">Error: ' + esc(err.message) + "</p>";
      announce("Error: " + err.message);
    } finally {
      button.disabled = false;
    }
  });

  $("import-form").addEventListener("submit", function (ev) {
    ev.preventDefault();
    var button = ev.target.querySelector("button[type=submit]");
    runAction(button, $("import-result"), "Validating and importing payload…", function () {
      return postJson("/api/import", {
        content: $("import-content").value,
        kind: $("import-kind").value,
        source: $("import-source").value
      });
    }, renderImport, "Import complete");
  });

  async function loadSample(path, kind, label) {
    var el = $("import-result");
    try {
      var res = await fetch(path);
      var text = await res.text();
      if (!res.ok) throw new Error(text || ("HTTP " + res.status));
      $("import-content").value = text;
      $("import-kind").value = kind;
      $("import-source").value = "user_import";
      el.innerHTML = '<p class="result-ok">Loaded ' + esc(label) + " (" + fmtInt(text.length) +
        ' bytes) into the editor.</p><p class="meta-line">Choose “Import data” to validate, fingerprint and record it.</p>';
      announce("Loaded " + label);
    } catch (err) {
      setError(el, err);
    }
  }
  $("load-sample-draft").addEventListener("click", function () {
    loadSample("/api/sample/draft-data", "auto", "sample draft CSV");
  });
  $("load-sample-expansion").addEventListener("click", function () {
    loadSample("/api/sample/expansion", "auto", "sample expansion JSON");
  });

  $("export-button").addEventListener("click", function () {
    var button = $("export-button");
    runAction(button, $("export-result"), "Collecting snapshot…", async function () {
      var data = await api("/api/export");
      if (exportUrl) URL.revokeObjectURL(exportUrl);
      exportUrl = URL.createObjectURL(new Blob([JSON.stringify(data, null, 2)], { type: "application/json" }));
      $("export-download").href = exportUrl;
      $("export-download").hidden = false;
      return data;
    }, renderExport, "Snapshot preview ready");
  });

  $("features-button").addEventListener("click", function () {
    var button = $("features-button");
    runAction(button, $("features-result"), "Building feature summary…", function () {
      return api("/api/features?format=json");
    }, renderFeatures, "Feature summary loaded");
  });

  $("tools-form").addEventListener("submit", function (ev) {
    ev.preventDefault();
    trainDrafter();
  });

  function trainDrafter() {
    var button = $("tools-form").querySelector("button[type=submit]");
    runAction(button, $("tools-result"), "Training deterministic draft model…", function () {
      return postJson("/api/train-drafter", { epochs: Number($("epochs").value || 1) });
    }, renderTrain, "Draft model trained");
  }

  $("eval-button").addEventListener("click", function () {
    runAction($("eval-button"), $("tools-result"), "Evaluating models against fixtures…", function () {
      return postJson("/api/eval", {});
    }, renderEval, "Evaluation complete");
  });

  $("train-builder-button").addEventListener("click", function () {
    runAction($("train-builder-button"), $("tools-result"), "Training deterministic builder model…", function () {
      return postJson("/api/train-builder", { epochs: Number($("epochs").value || 1) });
    }, renderTrain, "Builder model trained");
  });

  $("preprocess-button").addEventListener("click", function () {
    runAction($("preprocess-button"), $("tools-result"), "Preprocessing expansion…", function () {
      return postJson("/api/preprocess", {});
    }, renderPreprocess, "Preprocess complete");
  });

  $("models-button").addEventListener("click", function () {
    runAction($("models-button"), $("tools-result"), "Listing stored models…", function () {
      return api("/api/models");
    }, renderModels, "Models listed");
  });

  $("sources-button").addEventListener("click", function () {
    runAction($("sources-button"), $("provenance-result"), "Collecting status and provenance…", function () {
      return Promise.all([api("/api/stats"), api("/api/sources"), api("/provenance"), api("/api/models")]);
    }, renderStatus, "Status refreshed");
  });
})();
