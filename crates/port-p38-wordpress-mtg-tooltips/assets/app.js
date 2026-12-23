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

  function loadExamples() {
    var list = document.getElementById("exampleList");
    var raw = document.getElementById("examplesData");
    if (!list || !raw) return;
    var examples = [];
    try {
      examples = JSON.parse(raw.textContent || "[]");
    } catch (err) {
      list.innerHTML = "<li class=\"example-card\">Could not parse examples fixture.</li>";
      return;
    }
    list.innerHTML = examples.map(function (ex) {
      return (
        "<li class=\"example-card\">" +
        "<div class=\"example-head\"><strong>" + esc(ex.label) + "</strong>" +
        "<button type=\"button\" class=\"exampleBtn secondary\" data-example-id=\"" + esc(ex.id) + "\">Use example</button></div>" +
        "<pre class=\"example-code\">" + esc(ex.shortcode) + "</pre></li>"
      );
    }).join("");
    Array.prototype.forEach.call(list.querySelectorAll(".exampleBtn"), function (btn) {
      btn.addEventListener("click", function () {
        var id = btn.getAttribute("data-example-id");
        var found = examples.filter(function (e) { return e.id === id; })[0];
        var box = document.getElementById("shortcodeInput");
        if (found && box) {
          box.value = found.shortcode;
          render();
        }
      });
    });
  }

  function announceRendered() {
    document.dispatchEvent(new Event("deckbox:rendered"));
  }

  async function render() {
    var box = document.getElementById("shortcodeInput");
    var out = document.getElementById("renderResult");
    var src = document.getElementById("renderSource");
    if (!box || !out) return;
    var content = box.value || "";
    if (!content.trim()) {
      out.innerHTML = "<p class=\"muted\">Nothing to render yet.</p>";
      if (src) src.textContent = "";
      announceRendered();
      return;
    }
    out.textContent = "Rendering…";
    try {
      var res = await fetch("/api/render?format=json", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ content: content })
      });
      var data = await res.json();
      if (!res.ok) {
        out.textContent = "Error (HTTP " + res.status + "): " + (data.message || data.error);
        if (src) src.textContent = "";
        announceRendered();
        return;
      }
      out.innerHTML = data.html;
      if (src) src.textContent = data.html;
    } catch (err) {
      out.textContent = "Render failed: " + err;
    }
    announceRendered();
  }

  document.addEventListener("DOMContentLoaded", function () {
    loadExamples();
    var btn = document.getElementById("renderBtn");
    var form = document.getElementById("renderForm");
    var box = document.getElementById("shortcodeInput");
    if (btn) {
      btn.addEventListener("click", function (event) {
        event.preventDefault();
        render();
      });
    }
    if (form) {
      form.addEventListener("submit", function (event) {
        event.preventDefault();
        render();
      });
    }
    if (box) {
      box.addEventListener("keydown", function (event) {
        if ((event.ctrlKey || event.metaKey) && event.key === "Enter") {
          event.preventDefault();
          render();
        }
      });
    }
  });
})();
