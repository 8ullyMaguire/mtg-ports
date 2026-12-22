/* Standalone clean-room tooltip bundle: replaces the upstream external
   deckbox.org tooltip.js + tooltip_extension.js with local fixture lookups. */
(function () {
  "use strict";

  var cache = {};
  var pinned = false;
  var currentAnchor = null;

  function escapeText(value) {
    return value == null ? "" : String(value);
  }

  function ensureTip() {
    var tip = document.getElementById("deckboxLocalTooltip");
    if (tip) return tip;
    tip = document.createElement("div");
    tip.id = "deckboxLocalTooltip";
    tip.className = "deckbox_local_tooltip";
    tip.setAttribute("role", "tooltip");
    tip.style.display = "none";
    document.body.appendChild(tip);
    return tip;
  }

  function hideTip(force) {
    if (pinned && !force) return;
    var tip = document.getElementById("deckboxLocalTooltip");
    if (tip) tip.style.display = "none";
    pinned = false;
    currentAnchor = null;
  }

  function renderTip(tip, data) {
    tip.innerHTML = "";
    tip.setAttribute("data-found", data.found ? "true" : "false");
    var name = document.createElement("div");
    name.className = "tooltip-name";
    name.textContent = escapeText(data.name || data.requested_name || "");
    tip.appendChild(name);
    if (!data.found) {
      var note = document.createElement("div");
      note.className = "tooltip-note";
      note.textContent = data.note || "Not in local card fixture/index; no card data invented.";
      tip.appendChild(note);
      var linkWrap = document.createElement("div");
      linkWrap.className = "tooltip-link";
      var link = document.createElement("a");
      link.href = data.deckbox_url || "#";
      link.target = "_blank";
      link.rel = "noopener";
      link.textContent = "Deckbox page";
      linkWrap.appendChild(link);
      tip.appendChild(linkWrap);
      return;
    }
    if (data.type_line || data.mana_cost) {
      var type = document.createElement("div");
      type.className = "tooltip-type";
      type.textContent = (data.type_line || "") + " " + (data.mana_cost || "");
      tip.appendChild(type);
    }
    if (data.oracle_text) {
      var oracle = document.createElement("div");
      oracle.className = "tooltip-oracle";
      oracle.textContent = data.oracle_text;
      tip.appendChild(oracle);
    }
    if (data.image && data.image.uri) {
      var img = document.createElement("img");
      img.className = "tooltip-image";
      img.src = data.image.uri;
      img.alt = data.name || "card image";
      tip.appendChild(img);
    } else {
      var noimg = document.createElement("div");
      noimg.className = "tooltip-noimage";
      noimg.textContent = "No image in local fixture.";
      tip.appendChild(noimg);
    }
    var linkWrap2 = document.createElement("div");
    linkWrap2.className = "tooltip-link";
    var link2 = document.createElement("a");
    link2.href = data.deckbox_url || "#";
    link2.target = "_blank";
    link2.rel = "noopener";
    link2.textContent = "Deckbox page";
    linkWrap2.appendChild(link2);
    tip.appendChild(linkWrap2);
  }

  function positionTip(tip, anchor) {
    var rect = anchor.getBoundingClientRect();
    tip.style.display = "block";
    var top = rect.bottom + window.scrollY + 8;
    var left = rect.left + window.scrollX;
    var maxLeft = window.scrollX + document.documentElement.clientWidth - 340;
    if (left > maxLeft) left = Math.max(window.scrollX + 8, maxLeft);
    tip.style.top = top + "px";
    tip.style.left = left + "px";
  }

  async function lookup(href) {
    if (cache[href]) return cache[href];
    var res = await fetch("/api/tooltip?href=" + encodeURIComponent(href));
    var data = await res.json();
    if (res.ok) cache[href] = data;
    return data;
  }

  async function showForAnchor(anchor, pin) {
    var href = anchor.getAttribute("href") || "";
    if (!href) return;
    var tip = ensureTip();
    var data = await lookup(href);
    renderTip(tip, data || { found: false });
    positionTip(tip, anchor);
    currentAnchor = anchor;
    if (pin) pinned = true;
    // Embedded deck view: swap the .on_page placeholder to the local fixture image.
    var deck = anchor.closest ? anchor.closest(".mtg_deck_embedded") : null;
    if (deck && data && data.found && data.image && data.image.uri) {
      var onPage = deck.querySelector("img.on_page");
      if (onPage) onPage.src = data.image.uri;
    }
  }

  document.addEventListener("mouseover", function (event) {
    var anchor = event.target.closest ? event.target.closest("a.deckbox_link") : null;
    if (anchor && !pinned) showForAnchor(anchor, false);
  });
  document.addEventListener("mouseout", function (event) {
    var anchor = event.target.closest ? event.target.closest("a.deckbox_link") : null;
    if (anchor && !pinned) hideTip(false);
  });
  document.addEventListener("focusin", function (event) {
    var anchor = event.target.closest ? event.target.closest("a.deckbox_link") : null;
    if (anchor) showForAnchor(anchor, false);
  });
  document.addEventListener("focusout", function (event) {
    var anchor = event.target.closest ? event.target.closest("a.deckbox_link") : null;
    if (anchor && !pinned) hideTip(false);
  });
  document.addEventListener("click", function (event) {
    var anchor = event.target.closest ? event.target.closest("a.deckbox_link") : null;
    if (!anchor) {
      if (pinned) hideTip(true);
      return;
    }
    if (anchor === currentAnchor && pinned) {
      // Second click follows the link (normal upstream navigation).
      pinned = false;
      return;
    }
    event.preventDefault();
    showForAnchor(anchor, true);
  });
  document.addEventListener("keydown", function (event) {
    if (event.key === "Escape") hideTip(true);
  });
})();
