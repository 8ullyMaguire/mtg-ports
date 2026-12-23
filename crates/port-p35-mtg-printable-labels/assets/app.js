(function () {
  "use strict";

  function formParams(form) {
    return new URLSearchParams(new FormData(form)).toString();
  }

  function updateDownloads(form) {
    var params = formParams(form);
    for (var fmt of ["pdf", "svg", "png"]) {
      var link = document.querySelector('[data-dl="' + fmt + '"]');
      if (link) link.setAttribute("href", "/api/sheet?" + params + "&format=" + fmt);
    }
  }

  async function previewLayout() {
    var form = document.getElementById("labelForm");
    var summary = document.getElementById("formSummary");
    if (!form || !summary) return;
    updateDownloads(form);
    try {
      var res = await fetch("/api/layout?" + formParams(form));
      var data = await res.json();
      if (!res.ok) {
        summary.textContent = "Error: " + (data.message || data.error);
        return;
      }
      summary.textContent = data.layout + " layout, " + data.page_width_pt + "x" + data.page_height_pt +
        " pt, " + data.pages + " page(s), " + data.labels_count + " label(s), variant " + data.variant +
        ". Symbol glyphs are not bundled (" + (data.symbol_source && data.symbol_source.available ? "available" : "null asset") + ").";
    } catch (err) {
      summary.textContent = "Preview failed: " + err;
    }
  }

  async function generateSheet() {
    var form = document.getElementById("labelForm");
    var out = document.getElementById("generateResult");
    var fmtSelect = document.getElementById("generateFormat");
    if (!form || !out) return;
    var format = fmtSelect ? fmtSelect.value : "pdf";
    out.textContent = "Generating…";
    try {
      var res = await fetch("/api/generate?" + formParams(form) + "&format=" + encodeURIComponent(format), {
        method: "POST"
      });
      var data = await res.json();
      if (!res.ok) {
        out.textContent = "Generate failed (HTTP " + res.status + "): " + (data.message || data.error);
        return;
      }
      out.textContent = "";
      var link = document.createElement("a");
      var id = data.id;
      link.href = "/sheets/" + id;
      link.textContent = "Open saved sheet #" + id;
      out.appendChild(link);
      out.appendChild(document.createTextNode(" — " + data.format + ", " + data.pages + " page(s), " +
        data.labels + " label(s), " + data.bytes + " bytes."));
    } catch (err) {
      out.textContent = "Generate failed: " + err;
    }
  }

  async function importSets() {
    var box = document.getElementById("importSets");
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
    } catch (err) {
      out.textContent = "Import failed: " + err;
    }
  }

  document.addEventListener("DOMContentLoaded", function () {
    var form = document.getElementById("labelForm");
    if (form) {
      form.addEventListener("change", previewLayout);
      updateDownloads(form);
    }
    var btn = document.getElementById("importSetsBtn");
    if (btn) btn.addEventListener("click", importSets);
    var gen = document.getElementById("generateBtn");
    if (gen) gen.addEventListener("click", generateSheet);
  });
})();
