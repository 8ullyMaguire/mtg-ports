// P09 — clean-room shell interactions: mobile navigation drawer, dark-mode
// preference, dismissible introduction card. Development-free, localStorage only.
(function () {
  var root = document.documentElement;

  function read(key) {
    try { return window.localStorage.getItem(key); } catch (_) { return null; }
  }
  function write(key, value) {
    try { window.localStorage.setItem(key, value); } catch (_) { /* ignore */ }
  }

  // Dark mode toggle (moon control in the sidebar).
  var themeBtn = document.getElementById("theme-toggle");
  function setTheme(theme) {
    if (theme === "dark") {
      root.setAttribute("data-theme", "dark");
    } else {
      root.removeAttribute("data-theme");
    }
    if (themeBtn) themeBtn.setAttribute("aria-pressed", theme === "dark" ? "true" : "false");
  }
  if (read("pd-theme") === "dark") setTheme("dark");
  if (themeBtn) {
    themeBtn.addEventListener("click", function () {
      var next = root.getAttribute("data-theme") === "dark" ? "light" : "dark";
      write("pd-theme", next);
      setTheme(next);
    });
  }

  // Mobile navigation drawer.
  var sidebar = document.getElementById("primary-sidebar");
  var toggle = document.getElementById("nav-toggle");
  var scrim = document.getElementById("nav-scrim");
  var closeBtn = document.getElementById("nav-close");
  function setMenu(open) {
    if (!sidebar || !toggle) return;
    if (open) {
      sidebar.classList.add("open");
      if (scrim) scrim.classList.add("open");
    } else {
      sidebar.classList.remove("open");
      if (scrim) scrim.classList.remove("open");
    }
    toggle.setAttribute("aria-expanded", open ? "true" : "false");
    if (open && closeBtn) closeBtn.focus();
  }
  if (toggle && sidebar) {
    toggle.addEventListener("click", function () {
      setMenu(!sidebar.classList.contains("open"));
    });
  }
  if (closeBtn) closeBtn.addEventListener("click", function () { setMenu(false); });
  if (scrim) scrim.addEventListener("click", function () { setMenu(false); });
  document.addEventListener("keydown", function (event) {
    if (event.key === "Escape" && sidebar && sidebar.classList.contains("open")) {
      setMenu(false);
      if (toggle) toggle.focus();
    }
  });

  // Introduction card dismissal.
  window.dismissIntro = function (event) {
    if (event) event.preventDefault();
    root.classList.add("intro-dismissed");
    write("pd-intro-dismissed", "1");
  };
  if (read("pd-intro-dismissed") === "1") root.classList.add("intro-dismissed");
})();
