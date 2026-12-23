/* P36 cardconjurer embedded UI controller (no runtime dependency, no CDN). */
(function () {
  "use strict";

  function byId(id) { return document.getElementById(id); }
  function val(id) { var el = byId(id); return el ? el.value : ""; }
  function checked(id) { var el = byId(id); return !!(el && el.checked); }
  function emptyToNull(s) { s = (s || "").trim(); return s === "" ? null : s; }
  function numOrNull(s) { s = (s || "").trim(); if (s === "") return null; return Number(s); }
  function floatOr(s, d) { var n = parseFloat(s); return isNaN(n) ? d : n; }

  function setText(id, text) { var el = byId(id); if (el) el.textContent = text; }

  function readFileAsDataUrl(file) {
    return new Promise(function (resolve, reject) {
      var reader = new FileReader();
      reader.onload = function () { resolve(reader.result); };
      reader.onerror = function () { reject(reader.error || new Error("file read failed")); };
      reader.readAsDataURL(file);
    });
  }

  var artDataUrl = "";
  var watermarkDataUrl = "";

  function collectArtPlacement(prefix, defX, defY) {
    return {
      x: floatOr(val(prefix + "X"), defX),
      y: floatOr(val(prefix + "Y"), defY),
      scale: floatOr(val(prefix + "Scale"), 1.0)
    };
  }

  function collectCardSpec() {
    var artInput = byId("artFile");
    var wmInput = byId("watermarkFile");
    if (artInput && artInput.files && artInput.files.length > 0) {
      artDataUrl = artInput.dataset.dataUrl || artDataUrl;
    }
    if (wmInput && wmInput.files && wmInput.files.length > 0) {
      watermarkDataUrl = wmInput.dataset.dataUrl || watermarkDataUrl;
    }
    var backName = val("backName");
    var backType = val("backTypeLine");
    var back = null;
    if (backName || backType) {
      back = {
        name: backName,
        mana_cost: "",
        type_line: backType,
        rules_text: val("backRules"),
        power: emptyToNull(val("backPower")),
        toughness: emptyToNull(val("backToughness")),
        loyalty: null,
        defense: null
      };
    }
    return {
      name: val("name"),
      mana_cost: val("manaCost"),
      type_line: val("typeLine"),
      rules_text: val("rulesText"),
      power: emptyToNull(val("power")),
      toughness: emptyToNull(val("toughness")),
      loyalty: emptyToNull(val("loyalty")),
      defense: emptyToNull(val("defense")),
      rarity: val("rarity") || "common",
      set_code: val("setCode"),
      collector_number: val("collectorNumber"),
      artist: val("artist"),
      set_symbol: emptyToNull(val("setSymbol")),
      frame: val("frame") || "creature",
      frame_style: val("frameStyle") || "classic",
      border: val("border") || "black",
      watermark: emptyToNull(val("watermark")),
      art_color: emptyToNull(val("artColor")),
      art_seed: numOrNull(val("artSeed")),
      art_data_url: emptyToNull(val("artDataUrl")) || emptyToNull(artDataUrl),
      art_placement: collectArtPlacement("art", 0.5, 0.4),
      watermark_data_url: emptyToNull(val("wmDataUrl")) || emptyToNull(watermarkDataUrl),
      watermark_placement: collectArtPlacement("wm", 0.5, 0.78),
      template: emptyToNull(val("template")),
      font: emptyToNull(val("font")),
      foil: checked("foil"),
      nyx: checked("nyx"),
      miracle: checked("miracle"),
      rare_stamp: byId("rareStamp") ? checked("rareStamp") : true,
      back: back,
      token_of: emptyToNull(val("tokenOf"))
    };
  }

  function updateRenderLinks(cardId) {
    ["svg", "png", "pdf"].forEach(function (fmt) {
      var el = byId(fmt + "Link");
      if (!el) return;
      if (!cardId) {
        el.hidden = true;
        el.removeAttribute("href");
        return;
      }
      el.hidden = false;
      el.href = "/api/cards/" + cardId + "/render?format=" + fmt;
    });
    var del = byId("deleteBtn");
    if (del) del.disabled = !cardId;
  }

  var previewTimer = 0;
  var lastPreviewUrl = "";

  async function renderPreview(quiet) {
    var spec = collectCardSpec();
    if (!spec.name || !spec.type_line) {
      setText("saveResult", "Name and type line are required before preview.");
      return;
    }
    try {
      var resp = await fetch("/api/render?format=png", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(spec)
      });
      if (!resp.ok) {
        var err = await resp.text();
        setText("saveResult", "render failed: " + err);
        return;
      }
      var blob = await resp.blob();
      var url = URL.createObjectURL(blob);
      var box = byId("previewBox");
      if (box) {
        box.innerHTML = "";
        var img = document.createElement("img");
        img.alt = "Rendered card preview: " + spec.name;
        img.src = url;
        box.appendChild(img);
      }
      if (lastPreviewUrl) URL.revokeObjectURL(lastPreviewUrl);
      lastPreviewUrl = url;
      setText("previewStatus", "Preview updated (" + blob.size + " bytes).");
      if (!quiet) setText("saveResult", "");
    } catch (err) {
      setText("saveResult", "render error: " + err);
    }
  }

  function schedulePreview() {
    if (previewTimer) clearTimeout(previewTimer);
    previewTimer = setTimeout(function () {
      if (val("name") && val("typeLine")) renderPreview();
    }, 450);
  }

  async function saveCard(ev) {
    if (ev) ev.preventDefault();
    var form = byId("cardForm");
    if (!form) return;
    var spec = collectCardSpec();
    var cardId = form.dataset.cardId || "";
    var url = cardId ? "/api/cards/" + encodeURIComponent(cardId) : "/api/cards";
    var method = cardId ? "PUT" : "POST";
    try {
      var resp = await fetch(url, {
        method: method,
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(spec)
      });
      var text = await resp.text();
      if (!resp.ok) {
        setText("saveResult", "save failed (" + resp.status + "): " + text);
        return;
      }
      var card = JSON.parse(text);
      form.dataset.cardId = String(card.id);
      form.dataset.cardSlug = card.slug || "";
      updateRenderLinks(card.id);
      setText("saveResult", "saved card #" + card.id + " slug=" + card.slug + "\n" + JSON.stringify(card.render || {}, null, 2));
      await renderPreview(true);
    } catch (err) {
      setText("saveResult", "save error: " + err);
    }
  }

  async function deleteCard() {
    var form = byId("cardForm");
    if (!form) return;
    var cardId = form.dataset.cardId || "";
    if (!cardId) { setText("saveResult", "Save the card before deleting."); return; }
    if (!window.confirm("Delete card #" + cardId + "?")) return;
    var resp = await fetch("/api/cards/" + encodeURIComponent(cardId), { method: "DELETE" });
    if (resp.ok) {
      window.location.href = "/cards";
    } else {
      setText("saveResult", "delete failed: " + await resp.text());
    }
  }

  function wireCardEditor() {
    var form = byId("cardForm");
    if (!form) return;
    form.addEventListener("submit", saveCard);
    form.addEventListener("input", schedulePreview);
    form.addEventListener("change", schedulePreview);
    var previewBtn = byId("previewBtn");
    if (previewBtn) previewBtn.addEventListener("click", renderPreview);
    var deleteBtn = byId("deleteBtn");
    if (deleteBtn) deleteBtn.addEventListener("click", deleteCard);
    var artInput = byId("artFile");
    if (artInput) {
      artInput.addEventListener("change", async function () {
        if (!artInput.files || !artInput.files.length) return;
        artDataUrl = await readFileAsDataUrl(artInput.files[0]);
        artInput.dataset.dataUrl = artDataUrl;
        var hidden = byId("artDataUrl");
        if (hidden) hidden.value = artDataUrl;
        renderPreview();
      });
    }
    var wmInput = byId("watermarkFile");
    if (wmInput) {
      wmInput.addEventListener("change", async function () {
        if (!wmInput.files || !wmInput.files.length) return;
        watermarkDataUrl = await readFileAsDataUrl(wmInput.files[0]);
        wmInput.dataset.dataUrl = watermarkDataUrl;
        var hidden = byId("wmDataUrl");
        if (hidden) hidden.value = watermarkDataUrl;
        renderPreview();
      });
    }
    var existingArt = byId("artDataUrl");
    if (existingArt) artDataUrl = existingArt.value || "";
    var existingWm = byId("wmDataUrl");
    if (existingWm) watermarkDataUrl = existingWm.value || "";
    updateRenderLinks(form.dataset.cardId);
  }

  function collectTemplate() {
    var form = byId("templateForm");
    var id = (form && form.dataset.templateId) || "";
    var titleY = numOrNull(val("tplTitleY"));
    function box(prefix) {
      return {
        x: Number(val("tpl_" + prefix + "_x") || 0),
        y: Number(val("tpl_" + prefix + "_y") || 0),
        w: Number(val("tpl_" + prefix + "_w") || 0),
        h: Number(val("tpl_" + prefix + "_h") || 0)
      };
    }
    return {
      id: id || emptyToNull(val("tplId")) || "",
      name: val("tplName"),
      frame_style: val("tplStyle") || "classic",
      border: val("tplBorder") || "black",
      description: val("tplDescription"),
      frame: emptyToNull(val("tplFrame")),
      title_y: titleY,
      art_box: box("art"),
      text_box: box("text"),
      accent: emptyToNull(val("tplAccent")),
      font: emptyToNull(val("tplFont")),
      built_in: false
    };
  }

  async function saveTemplate(ev) {
    if (ev) ev.preventDefault();
    var form = byId("templateForm");
    if (!form) return;
    if (form.dataset.readOnly === "true") {
      setText("templateResult", "Built-in templates are read-only.");
      return;
    }
    var tpl = collectTemplate();
    var existing = form.dataset.templateId || "";
    var url = existing ? "/api/templates/" + encodeURIComponent(existing) : "/api/templates";
    var method = existing ? "PUT" : "POST";
    try {
      var resp = await fetch(url, {
        method: method,
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(tpl)
      });
      var text = await resp.text();
      if (!resp.ok) {
        setText("templateResult", "template save failed (" + resp.status + "): " + text);
        return;
      }
      var data = JSON.parse(text);
      if (data.template) {
        form.dataset.templateId = data.template.id;
        setText("templateResult", "saved template " + data.template.id);
        window.setTimeout(function () { window.location.href = "/templates/" + encodeURIComponent(data.template.id) + "/edit"; }, 300);
      }
    } catch (err) {
      setText("templateResult", "template save error: " + err);
    }
  }

  function wireTemplateEditor() {
    var form = byId("templateForm");
    if (!form) return;
    form.addEventListener("submit", saveTemplate);
  }

  function selectedSheetIds() {
    return Array.prototype.slice.call(document.querySelectorAll("#sheetForm input[name=ids]:checked"))
      .map(function (el) { return el.value; });
  }

  function updateSheetLinks() {
    var ids = selectedSheetIds();
    var link = byId("sheetPdfLink");
    if (link) link.href = "/api/sheet?ids=" + encodeURIComponent(ids.join(","));
    var btn = byId("sheetPdfBtn");
    if (btn) btn.disabled = ids.length === 0;
  }

  function wireSheet() {
    var form = byId("sheetForm");
    if (!form) return;
    form.addEventListener("change", updateSheetLinks);
    var btn = byId("sheetPdfBtn");
    if (btn) {
      btn.addEventListener("click", function () {
        var ids = selectedSheetIds();
        if (ids.length === 0) {
          setText("sheetResult", "Select at least one card.");
          return;
        }
        var link = byId("sheetPdfLink");
        if (link) window.location.href = link.href;
      });
    }
    updateSheetLinks();
  }

  document.addEventListener("DOMContentLoaded", function () {
    wireCardEditor();
    wireTemplateEditor();
    wireSheet();
  });
})();
