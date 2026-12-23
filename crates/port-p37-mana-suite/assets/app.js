/* Vanilla JS UI for port-p37-mana-suite; no Node/React/npm/CDN at runtime.
 *
 * Glyph rendering: the clean-room port ships original SVG glyphs instead of
 * the upstream font binaries, so the generated parity CSS (mana.css and
 * mtg-font.css, whose ::before rules hold the upstream codepoints) is paired
 * with a small generated override that paints each class with its local SVG.
 * The generated CSS files stay byte-identical to the CLI output. */
(function () {
  "use strict";

  const $ = (id) => document.getElementById(id);
  const VIEWS = ["home", "icons", "attributes", "cheatsheet"];
  const VIEW_TITLES = {
    home: "🐴 Mana Suite — P37 clean-room mana symbols, fonts and component",
    icons: "🐴 Mana Icons | Mana Suite",
    attributes: "🐴 Attributes and Examples | Mana Suite",
    cheatsheet: "🐴 Icon Cheatsheet | Mana Suite",
  };
  const MANA_CATEGORY_ORDER = [
    "Mana & Resource Symbols",
    "Mana & Card Symbols",
    "Card Symbols",
    "Loyalty Symbols",
    "Double-Faced Cards",
    "Card Types",
    "Color Indicators",
    "Magic Online Counters",
    "Arena Exclusive Counters",
    "Print/Punch-out Counters",
    "Arena Ability Symbols",
    "Magic Duels Ability Symbols",
    "Guild, Clan, Family, Poleis, and Party Watermarks",
    "Strixhaven School Symbols",
    "Other Card Watermarks",
  ];

  let categories = [];
  let manaPromise = null;
  let cheatsheetBuilt = false;

  function escIdent(value) {
    if (window.CSS && typeof window.CSS.escape === "function") return window.CSS.escape(value);
    return String(value).replace(/[^a-zA-Z0-9_-]/g, (ch) => "\\" + ch);
  }

  function categoryRank(name) {
    const i = MANA_CATEGORY_ORDER.indexOf(name);
    return i === -1 ? MANA_CATEGORY_ORDER.length : i;
  }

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
    try {
      const resp = await fetch(url);
      const html = await resp.text();
      if (!resp.ok) {
        $("preview").textContent = `Render failed (HTTP ${resp.status})`;
        $("preview-markup").textContent = html;
        return;
      }
      $("preview").innerHTML = html;
      $("preview-markup").textContent = html;
    } catch (_) {
      $("preview").textContent = "Render request failed.";
    }
  }

  async function runCost() {
    const cost = $("cost-input").value;
    const q = new URLSearchParams({ cost });
    try {
      const [htmlResp, jsonResp] = await Promise.all([
        fetch("/api/cost?" + q.toString()),
        fetch("/api/parse-cost?" + q.toString()),
      ]);
      const html = await htmlResp.text();
      const json = await jsonResp.text();
      if (!htmlResp.ok) {
        $("cost-preview").textContent = `Cost not rendered (HTTP ${htmlResp.status})`;
        $("cost-json").textContent = json;
        $("cost-status").textContent = "Invalid mana cost";
        return;
      }
      $("cost-preview").innerHTML = html;
      $("cost-json").textContent = json;
      $("cost-status").textContent = "";
    } catch (_) {
      $("cost-status").textContent = "Cost request failed.";
    }
  }

  function fetchSymbols(source, extra) {
    const q = new URLSearchParams({ source, limit: "1000" });
    if (extra) for (const [k, v] of Object.entries(extra)) if (v) q.set(k, v);
    return fetch("/api/symbols?" + q.toString()).then((r) => {
      if (!r.ok) throw new Error("symbols_http_" + r.status);
      return r.json();
    });
  }

  function manaSymbols() {
    if (!manaPromise) manaPromise = fetchSymbols("mana", {});
    return manaPromise;
  }

  function glyphRule(prefix, sym) {
    const selector = prefix === "ms"
      ? `.ms-${escIdent(sym.class)}::before`
      : `.mi-${escIdent(sym.class)}:before`;
    const url = encodeURI(sym.svg_url);
    return `${selector}{content:"";background-image:url("${url}");background-position:center;background-repeat:no-repeat;background-size:contain;width:1em;height:1em;}`;
  }

  /* Paint parity class names with the clean-room SVG glyphs. */
  async function installGlyphCss() {
    if ($("glyph-css")) return;
    const [mana, mtg] = await Promise.all([manaSymbols(), fetchSymbols("mtg-font", {})]);
    const rules = [];
    for (const sym of mana.symbols) rules.push(glyphRule("ms", sym));
    for (const sym of mtg.symbols) rules.push(glyphRule("mi", sym));
    const style = document.createElement("style");
    style.id = "glyph-css";
    style.textContent = rules.join("\n");
    document.head.appendChild(style);
  }

  function populateCategorySelect(source) {
    const sel = $("symbol-category");
    const prev = sel.value;
    sel.replaceChildren();
    const all = document.createElement("option");
    all.value = "";
    all.textContent = "All categories";
    sel.appendChild(all);
    for (const cat of categories.filter((c) => c.source === source)) {
      const opt = document.createElement("option");
      opt.value = cat.category;
      opt.textContent = `${cat.category} (${cat.count})`;
      sel.appendChild(opt);
    }
    if ([...sel.options].some((o) => o.value === prev)) sel.value = prev;
  }

  async function loadCategories() {
    try {
      const r = await fetch("/api/categories");
      if (!r.ok) return;
      const data = await r.json();
      categories = data.categories || [];
      populateCategorySelect($("symbol-source").value);
    } catch (_) {
      /* the category filter stays at "All categories" */
    }
  }

  function cardFor(sym, source) {
    const card = document.createElement("button");
    card.type = "button";
    card.className = "sym-card";
    card.title = `${sym.label} (${sym.class})`;
    const img = document.createElement("img");
    img.width = 28;
    img.height = 28;
    img.loading = "lazy";
    img.alt = "";
    img.src = sym.svg_url;
    const label = document.createElement("span");
    label.className = "sym-label";
    label.textContent = sym.label;
    const code = document.createElement("code");
    code.textContent = `(${sym.class})`;
    card.append(img, label, code);
    card.addEventListener("click", () => {
      if (source === "mtg-font") {
        showMtgPreview(sym);
        return;
      }
      $("preview-symbol").value = sym.class;
      setView("home");
      runPreview();
    });
    return card;
  }

  function showMtgPreview(sym) {
    const box = $("catalog-preview");
    box.hidden = false;
    box.replaceChildren();
    const glyph = document.createElement("i");
    glyph.className = `mi mi-${sym.class}`;
    glyph.setAttribute("aria-hidden", "true");
    const name = document.createElement("strong");
    name.textContent = sym.label;
    const markup = document.createElement("code");
    markup.textContent = `<i class="mi mi-${sym.class}"></i>`;
    box.append(glyph, name, markup);
  }

  function renderCatalog(symbols, source) {
    const root = $("symbol-grid");
    root.replaceChildren();
    if (!symbols.length) {
      const empty = document.createElement("p");
      empty.className = "sym-empty";
      empty.textContent = "No symbols match this filter.";
      root.appendChild(empty);
      return;
    }
    const groups = new Map();
    for (const sym of symbols) {
      if (!groups.has(sym.category)) groups.set(sym.category, []);
      groups.get(sym.category).push(sym);
    }
    const names = [...groups.keys()].sort((a, b) =>
      source === "mana"
        ? categoryRank(a) - categoryRank(b) || a.localeCompare(b)
        : a.localeCompare(b)
    );
    for (const name of names) {
      const group = document.createElement("section");
      group.className = "cat-group";
      const heading = document.createElement("h3");
      heading.className = "cat-heading";
      heading.textContent = name;
      const count = document.createElement("span");
      count.className = "cat-count";
      count.textContent = ` (${groups.get(name).length})`;
      heading.appendChild(count);
      const grid = document.createElement("div");
      grid.className = "grid";
      for (const sym of groups.get(name)) grid.appendChild(cardFor(sym, source));
      group.append(heading, grid);
      root.appendChild(group);
    }
  }

  async function loadSymbols() {
    const source = $("symbol-source").value;
    const search = $("symbol-search").value.trim();
    const category = $("symbol-category").value;
    const preview = $("catalog-preview");
    if (preview && source !== "mtg-font") {
      preview.hidden = true;
      preview.replaceChildren();
    }
    let data;
    try {
      data = await fetchSymbols(source, { search, category });
    } catch (_) {
      $("symbol-count").textContent = "Could not load symbols.";
      return;
    }
    $("symbol-count").textContent = data.count === data.total
      ? `${data.count} symbols`
      : `${data.count} of ${data.total} symbols`;
    renderCatalog(data.symbols, source);
  }

  async function renderCheatsheet() {
    if (cheatsheetBuilt) return;
    const body = $("cheat-body");
    try {
      const data = await manaSymbols();
      const ordered = [...data.symbols].sort(
        (a, b) => categoryRank(a.category) - categoryRank(b.category) || a.class.localeCompare(b.class)
      );
      const rows = document.createDocumentFragment();
      for (const sym of ordered) {
        const tr = document.createElement("tr");
        const glyphCell = document.createElement("td");
        const img = document.createElement("img");
        img.src = sym.svg_url;
        img.width = 26;
        img.height = 26;
        img.loading = "lazy";
        img.alt = "";
        glyphCell.appendChild(img);
        const nameCell = document.createElement("td");
        nameCell.textContent = sym.label;
        const classCell = document.createElement("td");
        const cls = document.createElement("code");
        cls.textContent = "ms-" + sym.class;
        classCell.appendChild(cls);
        const uniCell = document.createElement("td");
        const uni = document.createElement("code");
        uni.textContent = "&#x" + sym.codepoint + ";";
        uniCell.appendChild(uni);
        tr.append(glyphCell, nameCell, classCell, uniCell);
        rows.appendChild(tr);
      }
      body.appendChild(rows);
      $("cheat-count").textContent = `${data.count} classes`;
      cheatsheetBuilt = true;
    } catch (_) {
      $("cheat-count").textContent = "Could not load the cheatsheet.";
    }
  }

  function setView(name) {
    if (!VIEWS.includes(name)) name = "home";
    for (const view of VIEWS) {
      const el = $("view-" + view);
      if (el) el.hidden = view !== name;
    }
    for (const link of document.querySelectorAll("[data-view-link]")) {
      if (link.getAttribute("data-view-link") === name) link.setAttribute("aria-current", "page");
      else link.removeAttribute("aria-current");
    }
    document.title = VIEW_TITLES[name];
    if (location.hash !== "#" + name) history.replaceState(null, "", "#" + name);
    if (name === "cheatsheet") renderCheatsheet();
  }

  function viewFromHash() {
    const name = location.hash.replace(/^#/, "");
    return VIEWS.includes(name) ? name : "home";
  }

  document.addEventListener("DOMContentLoaded", () => {
    $("preview-run").addEventListener("click", runPreview);
    $("cost-run").addEventListener("click", runCost);
    $("symbol-source").addEventListener("change", () => {
      populateCategorySelect($("symbol-source").value);
      $("symbol-category").value = "";
      loadSymbols();
    });
    $("symbol-category").addEventListener("change", loadSymbols);
    $("symbol-search").addEventListener("input", () => {
      clearTimeout(loadSymbols._t);
      loadSymbols._t = setTimeout(loadSymbols, 180);
    });
    $("preview-symbol").addEventListener("keydown", (ev) => {
      if (ev.key === "Enter") runPreview();
    });
    $("cost-input").addEventListener("keydown", (ev) => {
      if (ev.key === "Enter") runCost();
    });
    window.addEventListener("hashchange", () => setView(viewFromHash()));
    setView(viewFromHash());
    installGlyphCss().catch(() => {
      /* catalog <img> glyphs still render; parity CSS remains served */
    });
    loadCategories().then(loadSymbols);
    runPreview();
    runCost();
  });
})();
