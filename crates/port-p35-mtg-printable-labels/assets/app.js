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

  async function previewLayout() {
    var form = document.getElementById("labelForm");
    var summary = document.getElementById("formSummary");
    if (!form || !summary) return;
    var params = new URLSearchParams(new FormData(form)).toString();
    try {
      var res = await fetch("/api/layout?" + params);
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
    if (form) form.addEventListener("change", previewLayout);
    var btn = document.getElementById("importSetsBtn");
    if (btn) btn.addEventListener("click", importSets);
  });
})();
