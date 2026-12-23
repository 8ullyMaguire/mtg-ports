/* Standalone clean-room tooltip bundle: replaces the upstream external
   deckbox.org tooltip.js + tooltip_extension.js with local fixture lookups. */
(function () {
  "use strict";

  var cache = {};
  var pinned = false;
  var currentAnchor = null;
  var requestSeq = 0;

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

  function isVisible() {
    var tip = document.getElementById("deckboxLocalTooltip");
    return !!(tip && tip.style.display !== "none");
  }

  function hideTip(force) {
    if (pinned && !force) return;
    var tip = document.getElementById("deckboxLocalTooltip");
    if (tip) tip.style.display = "none";
    if (currentAnchor && currentAnchor.removeAttribute) {
      currentAnchor.removeAttribute("aria-describedby");
    }
    pinned = false;
    currentAnchor = null;
    requestSeq += 1;
  }

  function appendLink(tip, data) {
    var linkWrap = document.createElement("div");
    linkWrap.className = "tooltip-link";
    var link = document.createElement("a");
    link.href = data.deckbox_url || "#";
    link.target = "_blank";
    link.rel = "noopener";
    link.textContent = "Deckbox page";
    linkWrap.appendChild(link);
    tip.appendChild(linkWrap);
  }

  function renderTip(tip, data) {
    tip.innerHTML = "";
    data = data || { found: false };
    tip.setAttribute("data-found", data.found ? "true" : "false");
    var name = document.createElement("div");
    name.className = "tooltip-name";
    name.textContent = data.name || data.requested_name || "";
    if (!data.found) {
      tip.appendChild(name);
      var note = document.createElement("div");
      note.className = "tooltip-note";
      note.textContent = data.note || "Not in local card fixture/index; no card data invented.";
      tip.appendChild(note);
      appendLink(tip, data);
      return;
    }
    // Observed deckbox hover preview leads with the card image.
    if (data.image && data.image.uri) {
      var img = document.createElement("img");
      img.className = "tooltip-image";
      img.src = data.image.uri;
      img.alt = (data.name || "card") + " card image";
      tip.appendChild(img);
    }
    tip.appendChild(name);
    if (data.type_line || data.mana_cost) {
      var type = document.createElement("div");
      type.className = "tooltip-type";
      type.textContent = [data.type_line || "", data.mana_cost || ""]
        .filter(function (part) { return part; })
        .join(" ");
      tip.appendChild(type);
    }
    if (data.oracle_text) {
      var oracle = document.createElement("div");
      oracle.className = "tooltip-oracle";
      oracle.textContent = data.oracle_text;
      tip.appendChild(oracle);
    }
    if (!(data.image && data.image.uri)) {
      var noimg = document.createElement("div");
      noimg.className = "tooltip-noimage";
      noimg.textContent = "No image in local fixture.";
      tip.appendChild(noimg);
    }
    appendLink(tip, data);
  }

  function positionTip(tip, anchor) {
    var rect = anchor.getBoundingClientRect();
    tip.style.display = "block";
    var vw = document.documentElement.clientWidth || window.innerWidth;
    var vh = window.innerHeight || document.documentElement.clientHeight;
    var width = tip.offsetWidth || 280;
    var height = tip.offsetHeight || 0;
    var gap = 8;
    var left = rect.left + window.scrollX;
    var maxLeft = window.scrollX + Math.max(8, vw - width - 8);
    if (left > maxLeft) left = maxLeft;
    if (left < window.scrollX + 8) left = window.scrollX + 8;
    var below = rect.bottom + gap;
    var top;
    if (below + height <= vh - 8) {
      top = below + window.scrollY;
    } else if (rect.top - gap - height >= 8) {
      top = rect.top - gap - height + window.scrollY;
    } else {
      top = window.scrollY + Math.max(8, vh - height - 8);
    }
    if (height > vh - 16) top = window.scrollY + 8;
    tip.style.top = top + "px";
    tip.style.left = left + "px";
  }

  function swapEmbeddedImage(anchor, data) {
    if (!data || !data.found || !data.image || !data.image.uri) return;
    var deck = anchor.closest ? anchor.closest(".mtg_deck_embedded") : null;
    if (deck) {
      var onPage = deck.querySelector("img.on_page");
      if (onPage) onPage.src = data.image.uri;
    }
    if (anchor.querySelector && anchor.classList && anchor.classList.contains("deckbox_link")) {
      var inline = anchor.querySelector("img");
      if (inline) {
        inline.src = data.image.uri;
        if (!inline.getAttribute("alt")) inline.setAttribute("alt", data.name || "card image");
      }
    }
  }

  function lookup(href) {
    if (cache[href]) return Promise.resolve(cache[href]);
    return fetch("/api/tooltip?href=" + encodeURIComponent(href)).then(function (res) {
      return res.json().then(function (data) {
        if (res.ok) cache[href] = data;
        return data;
      });
    });
  }

  function showForAnchor(anchor, pin) {
    var href = anchor.getAttribute("href") || "";
    if (!href) return;
    if (!pin && anchor === currentAnchor && isVisible()) return;
    var seq = ++requestSeq;
    var tip = ensureTip();
    lookup(href).then(function (data) {
      if (seq !== requestSeq) return;
      if (!anchor.isConnected) {
        hideTip(true);
        return;
      }
      if (currentAnchor && currentAnchor !== anchor && currentAnchor.removeAttribute) {
        currentAnchor.removeAttribute("aria-describedby");
      }
      currentAnchor = anchor;
      renderTip(tip, data || { found: false });
      anchor.setAttribute("aria-describedby", "deckboxLocalTooltip");
      positionTip(tip, anchor);
      if (pin) pinned = true;
      swapEmbeddedImage(anchor, data);
      // The card preview image loads asynchronously and changes tooltip height;
      // re-run viewport-aware placement once its final size is known.
      var preview = tip.querySelector("img.tooltip-image");
      if (preview) {
        var settle = function () {
          if (currentAnchor === anchor && isVisible()) positionTip(tip, anchor);
        };
        if (!preview.complete) preview.addEventListener("load", settle, { once: true });
        preview.addEventListener("error", settle, { once: true });
      }
    }).catch(function () {
      if (seq !== requestSeq) return;
      currentAnchor = anchor;
      renderTip(tip, {
        found: false,
        name: anchor.textContent || "",
        note: "Tooltip lookup failed; no card data invented.",
        deckbox_url: href
      });
      anchor.setAttribute("aria-describedby", "deckboxLocalTooltip");
      positionTip(tip, anchor);
      if (pin) pinned = true;
    });
  }

  function reposition() {
    if (!currentAnchor || !isVisible()) return;
    var tip = document.getElementById("deckboxLocalTooltip");
    if (tip && currentAnchor) positionTip(tip, currentAnchor);
  }

  document.addEventListener("mouseover", function (event) {
    var anchor = event.target.closest ? event.target.closest("a.deckbox_link") : null;
    if (anchor && !pinned) showForAnchor(anchor, false);
  });
  document.addEventListener("mouseout", function (event) {
    var anchor = event.target.closest ? event.target.closest("a.deckbox_link") : null;
    if (!anchor || pinned) return;
    if (event.relatedTarget && anchor.contains && anchor.contains(event.relatedTarget)) return;
    hideTip(false);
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
      hideTip(true);
      return;
    }
    event.preventDefault();
    showForAnchor(anchor, true);
  });
  document.addEventListener("keydown", function (event) {
    if (event.key === "Escape") hideTip(true);
  });
  window.addEventListener("scroll", reposition, true);
  window.addEventListener("resize", reposition);
  // The playground replaces its rendered HTML on each render; an open tooltip
  // anchored to a removed link must not linger over the new result.
  document.addEventListener("deckbox:rendered", function () {
    if (!currentAnchor || !currentAnchor.isConnected) {
      hideTip(true);
    } else if (isVisible()) {
      reposition();
    }
  });
})();
