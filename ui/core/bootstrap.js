(function () {
  // bootstrap — общая палитра акцентов; светлые темы получают затемнённый вариант (контраст ≥ 4,5:1)
  var ACCENTS = {
    white:  ["#ffffff", "#1e293b"],
    red:    ["#ff5252", "#dc2626"],
    orange: ["#ff8c42", "#c2410c"],
    amber:  ["#ffc83b", "#b45309"],
    gold:   ["#e5c158", "#a16207"],
    lime:   ["#b4f043", "#4d7c0f"],
    mint:   ["#52ebb5", "#047857"],
    cyan:   ["#38d9f5", "#0e7490"],
    blue:   ["#4d9fff", "#2563eb"],
    violet: ["#a77bfe", "#7c3aed"],
    pink:   ["#f768b7", "#db2777"],
    rose:   ["#ff6987", "#e11d48"]
  };
  function normalize(name) {
    if (name === "ice") name = "white";
    return Object.prototype.hasOwnProperty.call(ACCENTS, name) ? name : "white";
  }
  function rgb(hex) {
    var n = parseInt(hex.slice(1), 16);
    return [(n >> 16) & 255, (n >> 8) & 255, n & 255].join(", ");
  }
  function resolve(name, theme) {
    var key = normalize(name);
    var light = theme === "light";
    var color = ACCENTS[key][light ? 1 : 0];
    return { name: key, color: color, rgb: rgb(color), contrast: light ? "#ffffff" : "#07110e", light: light };
  }
  function apply(name, theme) {
    var root = document.documentElement;
    var value = resolve(name || root.dataset.accent, theme || root.dataset.theme);
    root.style.setProperty("--accent", value.color);
    root.style.setProperty("--accent-rgb", value.rgb);
    root.style.setProperty("--accent-2", value.color);
    root.style.setProperty("--accent-contrast", value.contrast);
    root.dataset.accent = value.name;
    // Образцы в настройках показывают цвет, реально применяемый в текущей теме
    var swatches = document.querySelectorAll(".accent[data-accent]");
    for (var i = 0; i < swatches.length; i++) {
      var key = normalize(swatches[i].dataset.accent);
      swatches[i].style.setProperty("--swatch", ACCENTS[key][value.light ? 1 : 0]);
    }
    return value;
  }
  window.cgsAccent = { names: Object.keys(ACCENTS), normalize: normalize, resolve: resolve, apply: apply };
})();

(function () {
      // Применение сохранённой темы и вида до первой отрисовки — без мигания
      try {
        var root = document.documentElement;
        var theme = window.cgsStorage.getItem("cgs-theme") || "graphite";
        root.dataset.theme = theme;
        var themeBgMap = {
          graphite: "#090a0d",
          midnight: "#060a16",
          oled: "#000000",
          light: "#f8fafc",
          forest: "#050c09",
          cosmos: "#09061a",
          wine: "#0e0508",
          coffee: "#0c0a04",
          steel: "#11141a",
          ruby: "#0e0508",
          amber: "#0e0804",
          gold: "#0c0a04",
          cyan: "#040c10",
          rose: "#0e050c"
        };
        var bg = themeBgMap[theme] || "#090a0d";
        root.style.setProperty("--theme-bg", bg);
        root.style.backgroundColor = bg;
        var meta = document.querySelector('meta[name="theme-color"]');
        if (meta) meta.setAttribute("content", bg);
        if (window.cgsStorage.getItem("cgs-compact") !== "0") root.classList.add("compact");
        var motion = window.cgsStorage.getItem("cgs-motion");
        if (motion === "0" || (motion === null && window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches)) root.classList.add("no-motion");
        var fontFamily = window.cgsStorage.getItem("cgs-font-family") || "manrope";
        var FONTS = {
          manrope: '"Manrope", "Segoe UI Variable", "Segoe UI", system-ui, sans-serif',
          system: '"Segoe UI Variable", "Segoe UI", system-ui, sans-serif',
          jetbrains: '"JetBrains Mono", "Cascadia Code", Consolas, monospace',
          minecraft: '"Minecraft", "Minecraftia", "Monocraft", monospace',
          bahnschrift: 'Bahnschrift, "Segoe UI", system-ui, sans-serif',
          verdana: 'Verdana, "Segoe UI", sans-serif',
          tahoma: 'Tahoma, "Segoe UI", sans-serif',
          consolas: 'Consolas, "Cascadia Mono", monospace'
        };
        root.style.setProperty("--font", FONTS[fontFamily] || FONTS.manrope);
        var font = parseInt(window.cgsStorage.getItem("cgs-font-scale") || "120", 10);
        if (font >= 85 && font <= 140) root.style.setProperty("--fs", String(font / 100));
        var side = parseInt(window.cgsStorage.getItem("cgs-sidebar-width") || "", 10);
        if (side >= 84 && side <= 380) { root.style.setProperty("--sidebar-w", side + "px"); root.classList.add("sidebar-sized"); }
        // Положение рейки и поиска — до первой отрисовки, чтобы раскладка не прыгала
        var dock = window.cgsStorage.getItem("cgs-sidebar-dock");
        if (dock === "right" || dock === "top" || dock === "bottom") root.classList.add("sidebar-dock-" + dock);
        if (dock === "top" || dock === "bottom") root.classList.add("sidebar-horizontal");
        var searchDock = window.cgsStorage.getItem("cgs-search-dock");
        if (searchDock === "left" || searchDock === "right") root.classList.add("search-dock-" + searchDock);
        var searchSize = window.cgsStorage.getItem("cgs-search-width");
        if (searchSize === "compact" || searchSize === "wide") root.classList.add("search-size-" + searchSize);
        if (window.cgsStorage.getItem("cgs-splash") === "0") root.classList.add("no-splash");
        window.cgsAccent.apply(window.cgsStorage.getItem("accent") || "white", theme);
        // Предзагрузка логотипа заставки — исключает чёрный экран
        window.__splashLogo = new Image();
        window.__splashLogo.src = "./assets/images/icon-loader.png";
      } catch (_) {}
    })();
