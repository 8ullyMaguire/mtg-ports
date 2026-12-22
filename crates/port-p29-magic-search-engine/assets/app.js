// Small progressive enhancement for the embedded mtg.wtf port UI.
(function () {
  "use strict";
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

  // Home page quick results: show a few matches under the hero search.
  var quick = document.getElementById("quick-results");
  if (quick && window.fetch) {
    fetch("/api/search?per_page=5&q=t%3Acreature")
      .then(function (r) { return r.ok ? r.json() : null; })
      .then(function (data) {
        if (!data || !data.cards || !data.cards.length) return;
        var html = "<p class='meta'>Sample cards from the local index:</p><ul class='card-list compact'>";
        data.cards.forEach(function (c) {
          html += "<li><a href='" + c.card_path + "'>" + c.name.replace(/</g, "&lt;") + "</a> <span class='mana'>" + (c.mana_cost || "") + "</span></li>";
        });
        html += "</ul>";
        quick.innerHTML = html;
      })
      .catch(function () {});
  }
})();
