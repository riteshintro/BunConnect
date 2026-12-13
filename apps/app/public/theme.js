// Theme before the first paint, so dark mode never flashes white. src/lib/theme.ts keeps it in sync.
(function () {
  try {
    var t = localStorage.getItem("bunc.theme");
    if (t === "dark" || (t !== "light" && matchMedia("(prefers-color-scheme: dark)").matches))
      document.documentElement.classList.add("dark");
  } catch (e) {}
})();
