// Apply theme and sidebar state before first paint. CSP-safe: external local script.
(function () {
  try {
    var theme = localStorage.getItem("js-theme") || localStorage.getItem("theme") || "light";
    document.documentElement.setAttribute("data-theme", theme === "light" ? "light" : "dark");
    if (localStorage.getItem("js-sidebar") === "1") {
      document.documentElement.classList.add("sidebar-collapsed");
    }
  } catch (error) {
    document.documentElement.setAttribute("data-theme", "light");
  }
})();
