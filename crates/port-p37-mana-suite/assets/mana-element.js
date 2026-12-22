/* <mana-symbol> plain custom element — static web-component replacement for
 * the React <Mana> wrapper, with no React or Node runtime. Attributes mirror
 * the @saeris/react-mana props: symbol, size, cost, shadow, half, fixed,
 * loyalty and class-name. */
(function () {
  "use strict";

  const SIZES = new Set(["2x", "3x", "4x", "5x", "6x"]);
  const LOYALTY_SYMBOLS = new Set(["loyalty-up", "loyalty-down", "loyalty-zero", "loyalty-start"]);
  const labels = new Map();

  async function labelFor(symbol) {
    if (labels.has(symbol)) return labels.get(symbol);
    try {
      const resp = await fetch("/api/symbols/mana/" + encodeURIComponent(symbol));
      if (!resp.ok) {
        labels.set(symbol, undefined);
        return undefined;
      }
      const data = await resp.json();
      labels.set(symbol, data.label);
      return data.label;
    } catch (_) {
      return undefined;
    }
  }

  function boolAttr(el, name) {
    return el.hasAttribute(name) && el.getAttribute(name) !== "false" && el.getAttribute(name) !== "0";
  }

  class ManaSymbol extends HTMLElement {
    connectedCallback() {
      this._render();
    }
    static get observedAttributes() {
      return ["symbol", "size", "cost", "shadow", "half", "fixed", "loyalty", "class-name"];
    }
    attributeChangedCallback() {
      if (this.isConnected) this._render();
    }
    async _render() {
      const symbol = this.getAttribute("symbol") || "";
      const size = this.getAttribute("size") || "";
      const cost = boolAttr(this, "cost");
      const shadow = boolAttr(this, "shadow");
      const half = boolAttr(this, "half");
      const fixed = boolAttr(this, "fixed");
      const className = this.getAttribute("class-name") || "";
      const loyaltyRaw = this.getAttribute("loyalty");
      const loyalty = loyaltyRaw !== null && /^\d+$/.test(loyaltyRaw) ? parseInt(loyaltyRaw, 10) : null;

      const label = await labelFor(symbol);
      const classes = [];
      if (className) classes.push(className);
      classes.push("ms");
      if (label !== undefined) classes.push("ms-" + symbol);
      if (SIZES.has(size)) classes.push("ms-" + size);
      if (cost || shadow || half) classes.push("ms-cost");
      if (shadow) classes.push("ms-shadow");
      if (half) classes.push("ms-half");
      if (fixed) classes.push("ms-fw");
      if (LOYALTY_SYMBOLS.has(symbol) && loyalty !== null && loyalty >= 0 && loyalty <= 20) {
        classes.push("ms-loyalty-" + loyalty);
      }

      const i = document.createElement("i");
      i.className = classes.join(" ");
      if (label !== undefined) {
        i.title = label;
        i.setAttribute("alt", label);
      }
      i.setAttribute("aria-hidden", "true");
      this.replaceChildren(i);
    }
  }

  if (!customElements.get("mana-symbol")) {
    customElements.define("mana-symbol", ManaSymbol);
  }
})();
