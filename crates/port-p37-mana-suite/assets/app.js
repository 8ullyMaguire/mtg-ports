/* Vanilla JS UI for port-p37-mana-suite; no Node/React/npm/CDN at runtime. */
(function () {
  "use strict";

  const $ = (id) => document.getElementById(id);

  function paramsFromPreview() {
    const params = new URLSearchParams();
    params.set("symbol", $("preview-symbol").value);
    const size = $("preview-size").value;
    if (size) params.set("size", size);
    if ($("preview-cost").checked) params.set("cost", "1");
    if ($("preview-shadow").checked) params.set("shadow", "1");
    if ($("preview-half").checked) params.set("half", "1");
    if ($("preview-fixed").checked) params.set("fixed", "1");
    if ($("preview-loyalty").value !== "") params.set("loyalty", $("preview-loyalty").value);
    const cls = $("preview-class").value;
    if (cls) params.set("className", cls);
    return params;
  }

  async function runPreview() {
    const url = "/api/render?" + paramsFromPreview().toString();
    const html = await (await fetch(url)).text();
    $("preview").innerHTML = html;
    $("preview-markup").textContent = html;
  }

  async function runCost() {
    const cost = $("cost-input").value;
    const q = new URLSearchParams({ cost });
    const [htmlResp, jsonResp] = await Promise.all([
      fetch("/api/cost?" + q.toString()),
      fetch("/api/parse-cost?" + q.toString()),
    ]);
    $("cost-preview").innerHTML = await htmlResp.text();
    $("cost-json").textContent = await jsonResp.text();
  }

  async function loadSymbols() {
    const source = $("symbol-source").value;
    const search = $("symbol-search").value.trim();
    const q = new URLSearchParams({ source, limit: "96" });
    if (search) q.set("search", search);
    const data = await (await fetch("/api/symbols?" + q.toString())).json();
    $("symbol-count").textContent = `${data.count} matching symbols (of ${data.total})`;
    const grid = $("symbol-grid");
    grid.innerHTML = "";
    for (const sym of data.symbols) {
      const card = document.createElement("div");
      card.className = "sym-card";
      const img = document.createElement("img");
      img.loading = "lazy";
      img.alt = sym.label;
      img.src = sym.svg_url;
      const label = document.createElement("div");
      label.textContent = sym.label;
      const code = document.createElement("code");
      code.textContent = sym.class;
      card.append(img, label, code);
      card.title = `${sym.label} (${sym.class})`;
      card.addEventListener("click", () => {
        $("preview-symbol").value = sym.class;
        runPreview();
      });
      grid.append(card);
    }
  }

  document.addEventListener("DOMContentLoaded", () => {
    $("preview-run").addEventListener("click", runPreview);
    $("cost-run").addEventListener("click", runCost);
    $("symbol-source").addEventListener("change", loadSymbols);
    $("symbol-search").addEventListener("input", () => {
      clearTimeout(loadSymbols._t);
      loadSymbols._t = setTimeout(loadSymbols, 180);
    });
    runPreview();
    runCost();
    loadSymbols();
  });
})();
