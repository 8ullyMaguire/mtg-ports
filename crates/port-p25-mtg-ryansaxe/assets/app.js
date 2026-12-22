(function () {
  function $(id) { return document.getElementById(id); }

  async function postJson(path, payload) {
    const res = await fetch(path, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(payload)
    });
    const data = await res.json();
    if (!res.ok) throw new Error((data && data.details) || ("HTTP " + res.status));
    return data;
  }

  function show(id, value) {
    $(id).textContent = typeof value === "string" ? value : JSON.stringify(value, null, 2);
  }

  function splitList(text) {
    return text.split(/[\n,;|]/).map(function (s) { return s.trim(); }).filter(Boolean);
  }

  $("recommend-form").addEventListener("submit", async function (ev) {
    ev.preventDefault();
    try {
      const payload = {
        pack: splitList($("pack").value),
        pool: splitList($("pool").value),
        position: Number($("position").value || 0)
      };
      show("recommend-result", await postJson("/api/recommend", payload));
    } catch (err) {
      show("recommend-result", "Error: " + err.message);
    }
  });

  $("sim-form").addEventListener("submit", async function (ev) {
    ev.preventDefault();
    try {
      const payload = {
        seed: Number($("seed").value || 42),
        seats: Number($("seats").value || 8)
      };
      show("sim-result", await postJson("/api/draft-sim", payload));
    } catch (err) {
      show("sim-result", "Error: " + err.message);
    }
  });

  $("deck-form").addEventListener("submit", async function (ev) {
    ev.preventDefault();
    try {
      const payload = { pool: $("deck-pool").value };
      show("deck-result", await postJson("/api/build-deck", payload));
    } catch (err) {
      show("deck-result", "Error: " + err.message);
    }
  });

  $("explore-button").addEventListener("click", async function () {
    try {
      const res = await fetch("/api/explore");
      const data = await res.json();
      if (!res.ok) throw new Error((data && data.details) || ("HTTP " + res.status));
      show("explore-result", data);
    } catch (err) {
      show("explore-result", "Error: " + err.message);
    }
  });

  $("chart-button").addEventListener("click", async function () {
    const host = $("chart-host");
    host.textContent = "Loading chart…";
    try {
      const chart = $("chart-kind").value;
      const res = await fetch("/api/viz?chart=" + encodeURIComponent(chart) + "&format=svg");
      const text = await res.text();
      if (!res.ok) throw new Error(text);
      host.innerHTML = text;
    } catch (err) {
      host.textContent = "Error: " + err.message;
    }
  });
})();
