// Progressive enhancement for the embedded clean-room mtg.wtf port UI.
(function () {
  "use strict";

  // Card name autocomplete via the local /api/autocomplete endpoint.
  var datalist = document.getElementById("card-names");
  var inputs = Array.prototype.slice.call(document.querySelectorAll("input[list='card-names']"));
  var timer = null;
  var lastQuery = "";

  function loadNames(q) {
    if (!q || q.length < 2 || q === lastQuery) return;
    lastQuery = q;
    fetch("/api/autocomplete?limit=12&q=" + encodeURIComponent(q))
      .then(function (r) { return r.ok ? r.json() : null; })
      .then(function (data) {
        if (!data || !datalist) return;
        datalist.innerHTML = "";
        (data.suggestions || []).forEach(function (s) {
          var opt = document.createElement("option");
          opt.value = s.name;
          opt.label = (s.mana_cost ? s.mana_cost + " " : "") + (s.type_line || "");
          datalist.appendChild(opt);
        });
      })
      .catch(function () {});
  }

  inputs.forEach(function (input) {
    input.addEventListener("input", function () {
      clearTimeout(timer);
      var v = input.value.trim();
      timer = setTimeout(function () { loadNames(v); }, 180);
    });
  });

  // Deck visualizer: read uploaded deck text into the textarea, then build
  // plain-text exports client-side from the parsed deck entries.
  var upload = document.getElementById("deck_upload");
  var deckArea = document.getElementById("deck");
  if (upload && deckArea) {
    upload.addEventListener("change", function () {
      var file = upload.files && upload.files[0];
      if (!file) return;
      var reader = new FileReader();
      reader.onload = function () {
        deckArea.value = String(reader.result || "");
        var status = document.getElementById("deck-export-status");
        if (status) status.textContent = "Loaded " + file.name + " into the decklist box.";
      };
      reader.readAsText(file);
    });
  }

  var exportSelect = document.getElementById("deck-export-format");
  var exportOutput = document.getElementById("deck-export-output");
  var entries = Array.prototype.slice.call(document.querySelectorAll(".deck-entry"));

  function exportText(format) {
    var main = entries.filter(function (e) { return e.dataset.sideboard !== "true"; });
    function line(e, fmt) {
      var count = e.dataset.count || "1";
      var name = e.dataset.name || "";
      var set = (e.dataset.set || "").toUpperCase();
      var num = e.dataset.number || "";
      if (fmt === "names") return name;
      if (fmt === "arena") return count + " " + name + (set ? " (" + set + ")" : "") + (num ? " " + num : "");
      if (fmt === "csv") return count + "," + name + "," + (e.dataset.set || "") + "," + num;
      return count + " " + name + (set ? " (" + set + ")" : "") + (num ? " " + num : "");
    }
    if (format === "csv") {
      var rows = ["count,name,set,collector_number"];
      entries.forEach(function (e) {
        rows.push(line(e, "csv") + (e.dataset.sideboard === "true" ? ",sideboard" : ""));
      });
      return rows.join("\n") + "\n";
    }
    var out = main.map(function (e) { return line(e, format); }).join("\n");
    var side = entries.filter(function (e) { return e.dataset.sideboard === "true"; });
    if (side.length) {
      out += (out ? "\n\n" : "") + "Sideboard\n" + side.map(function (e) { return line(e, format); }).join("\n");
    }
    return out ? out + "\n" : "";
  }

  function refreshExport() {
    if (!exportOutput || !exportSelect) return;
    exportOutput.value = exportText(exportSelect.value);
  }

  if (exportSelect && exportOutput && entries.length) {
    exportSelect.addEventListener("change", refreshExport);
    refreshExport();
    var status = document.getElementById("deck-export-status");
    var copyBtn = document.getElementById("deck-copy");
    var downloadBtn = document.getElementById("deck-download");
    if (copyBtn) {
      copyBtn.addEventListener("click", function () {
        refreshExport();
        if (navigator.clipboard && navigator.clipboard.writeText) {
          navigator.clipboard.writeText(exportOutput.value).then(function () {
            if (status) status.textContent = "Copied export to clipboard.";
          }).catch(function () {
            exportOutput.select();
            if (status) status.textContent = "Select the export box and copy manually.";
          });
        } else {
          exportOutput.select();
          if (status) status.textContent = "Select the export box and copy manually.";
        }
      });
    }
    if (downloadBtn) {
      downloadBtn.addEventListener("click", function () {
        refreshExport();
        var fmt = exportSelect.value;
        var ext = fmt === "csv" ? "csv" : "txt";
        var blob = new Blob([exportOutput.value], { type: "text/plain" });
        var url = URL.createObjectURL(blob);
        var a = document.createElement("a");
        a.href = url;
        a.download = "deck." + ext;
        document.body.appendChild(a);
        a.click();
        a.remove();
        URL.revokeObjectURL(url);
        if (status) status.textContent = "Downloaded deck." + ext + ".";
      });
    }
  }
})();
