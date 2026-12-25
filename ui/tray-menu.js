// Современное минималистичное меню системного трея: следует теме, акценту и конструктору настроек студии.
(async () => {
  "use strict";

  if (window.cgsStorage?.ready) {
    try { await window.cgsStorage.ready; } catch (_) {}
  }

  const invoke = window.__TAURI__?.core?.invoke;
  const listen = window.__TAURI__?.event?.listen;
  const $ = (id) => document.getElementById(id);

  const ICONS = {
    show: '<path d="M15 3h6v6M9 21H3v-6M21 3l-7 7M3 21l7-7"/>',
    home: '<path d="m3 10 9-7 9 7v10a1 1 0 0 1-1 1h-5v-6H9v6H4a1 1 0 0 1-1-1z"/>',
    fix: '<path d="M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76z"/>',
    saves: '<path d="M19 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h11l5 5v11a2 2 0 0 1-2 2z"/><polyline points="17 21 17 13 7 13 7 21"/><polyline points="7 3 7 8 15 8"/>',
    dlc: '<rect width="18" height="11" x="3" y="11" rx="2"/><path d="M7 11V7a5 5 0 0 1 9.9-1"/>',
    lua: '<path d="m18 16 4-4-4-4"/><path d="m6 8-4 4 4 4"/><path d="m14.5 4-5 16"/>',
    hypervisor: '<rect width="16" height="16" x="4" y="4" rx="2"/><rect width="6" height="6" x="9" y="9" rx="1"/>',
    files: '<path d="m7.5 4.27 9 5.15"/><path d="M21 8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16Z"/><path d="m3.3 7 8.7 5 8.7-5"/><path d="M12 22V12"/>',
    utilities: '<rect width="20" height="14" x="2" y="6" rx="2"/><path d="M16 6V4a2 2 0 0 0-2-2h-4a2 2 0 0 0-2 2v2"/>',
    optiscaler: '<rect x="3" y="4" width="18" height="14" rx="2"/><path d="M8 21h8M12 18v3M7 13l3-3 2.5 2.5L17 8"/>',
    settings: '<circle cx="12" cy="12" r="3"/><path d="M12 2v3m0 14v3M4.93 4.93l2.12 2.12m9.9 9.9 2.12 2.12M2 12h3m14 0h3M4.93 19.07l2.12-2.12m9.9-9.9 2.12-2.12"/>',
    restartSteam: '<path d="M21 12a9 9 0 1 1-2.6-6.4L21 8"/><path d="M21 3v5h-5"/>',
    closeSteam: '<circle cx="12" cy="12" r="9"/><path d="m15 9-6 6m0-6 6 6"/>',
    checkUpdates: '<path d="M12 3v12m-5-5 5 5 5-5"/><path d="M5 21h14"/>',
    openDataDir: '<path d="M2 6a2 2 0 0 1 2-2h5l2 2h9a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2z"/>',
    quit: '<path d="M12 2v10"/><path d="M18.4 6.6a9 9 0 1 1-12.77.04"/>',
  };

  const GROUP = (id) => {
    if (id === "show") return 0;
    if (["home", "fix", "saves", "dlc", "lua", "hypervisor", "files", "utilities", "optiscaler", "settings"].includes(id)) return 1;
    if (["restartSteam", "closeSteam", "checkUpdates", "openDataDir"].includes(id)) return 2;
    return 3;
  };

  function getLabels(en) {
    return {
      show: en ? "Open Eclipse Studio" : "Открыть Eclipse Studio",
      home: en ? "Home" : "Главная",
      fix: "Online Fix",
      saves: en ? "Saves" : "Сохранения",
      dlc: "DLC Unlocker",
      lua: "Eclipse Manifest",
      hypervisor: en ? "Hypervisor" : "Гипервизор",
      files: en ? "Cracks" : "Кряки",
      utilities: en ? "Utilities" : "Утилиты",
      optiscaler: "OptiScaler",
      settings: en ? "Settings" : "Настройки",
      restartSteam: en ? "Restart Steam" : "Перезапустить Steam",
      closeSteam: en ? "Close Steam" : "Закрыть Steam",
      checkUpdates: en ? "Check for updates" : "Проверить обновления",
      openDataDir: en ? "Open data folder" : "Открыть папку данных",
      quit: en ? "Exit" : "Выйти",
    };
  }

  // Читаем параметры темы прямо из URL, чтобы нулевой кадр сразу открывался в нужной палитре
  const params = new URLSearchParams(window.location.search);
  let lastAppearance = params.get("theme")
    ? {
        theme: params.get("theme"),
        accent: params.get("accent") || "white",
        language: params.get("lang") || "ru",
        motion: params.get("motion") !== "0",
      }
    : null;
  let initialShow = params.get("show") === "1";

  function applyAppearance(appearance) {
    if (appearance?.theme) lastAppearance = { ...lastAppearance, ...appearance };
    const src = appearance || lastAppearance;
    const theme = src?.theme || window.cgsStorage?.getItem("cgs-theme") || "graphite";
    const accent = src?.accent || window.cgsStorage?.getItem("accent") || "white";
    const motionPref = typeof src?.motion === "boolean"
      ? src.motion
      : window.cgsStorage?.getItem("cgs-motion") !== "0";
    const motion = motionPref && !matchMedia("(prefers-reduced-motion: reduce)").matches;
    document.documentElement.dataset.theme = theme;
    document.documentElement.classList.toggle("still", !motion);
    window.cgsAccent?.apply(accent, theme);
  }

  // Применяем тему синхронно ещё до ожидания storage.ready и IPC
  if (lastAppearance) applyAppearance(lastAppearance);

  function hide() {
    invoke?.("tray_popup_hide").catch(() => {});
  }

  let renderSeq = 0;
  let lastRenderAt = 0;
  async function render(payload) {
    if (!invoke) return;
    const seq = ++renderSeq;
    lastRenderAt = Date.now();
    const shouldShow = Boolean(payload?.show ?? initialShow);
    initialShow = false;
    // Мгновенно применяем тему из события или последнего известного снимка (без вспышки чёрного)
    applyAppearance(payload?.appearance || null);

    let data;
    try {
      data = await invoke("tray_popup_info");
    } catch (_) {
      if (shouldShow) invoke("tray_popup_height", { height: 240, show: true }).catch(() => {});
      return;
    }
    if (seq !== renderSeq) return;

    // Свежие значения темы, акцента, языка и анимации всегда приходят из защищённого хранилища
    applyAppearance(data.appearance);
    const en = (data.appearance?.language || lastAppearance?.language || window.cgsStorage?.getItem("cgs-language")) === "en";
    document.documentElement.lang = en ? "en" : "ru";
    const labels = getLabels(en);

    $("tm-version").textContent = `v${data.version || ""}`;
    const dot = $("tm-steam-dot");
    dot.classList.toggle("online", Boolean(data.steamRunning));
    dot.title = data.steamRunning
      ? (en ? "Steam is running" : "Steam запущен")
      : (en ? "Steam is offline" : "Steam не запущен");
    $("tm-steam-text").textContent = dot.title;
    $("tm-admin-badge").classList.toggle("hidden", !data.isAdmin);

    const cfg = data.settings || {};
    const order = Array.isArray(cfg.menuOrder) ? cfg.menuOrder : [];
    const items = cfg.menuItems || {};
    const separators = cfg.separators !== false;
    const list = $("tm-items");
    list.replaceChildren();

    let prevGroup = null;
    for (const id of order) {
      if (!items[id] || !labels[id]) continue;
      const g = GROUP(id);
      if (separators && prevGroup !== null && prevGroup !== g) {
        const sep = document.createElement("div");
        sep.className = "tm-sep";
        sep.setAttribute("role", "separator");
        list.append(sep);
      }
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "tm-item" + (id === "show" ? " primary" : id === "quit" ? " danger" : "");
      btn.setAttribute("role", "menuitem");
      btn.innerHTML = `<svg viewBox="0 0 24 24" aria-hidden="true">${ICONS[id] || ICONS.show}</svg>`;
      const span = document.createElement("span");
      span.textContent = labels[id];
      btn.append(span);
      btn.addEventListener("click", () => {
        invoke("tray_popup_action", { id }).catch(() => {});
      });
      list.append(btn);
      prevGroup = g;
    }

    const shell = document.querySelector(".tm-shell");
    const height = Math.ceil(shell.getBoundingClientRect().height);
    if (height > 0) {
      // Дожидаемся одного кадра отрисовки перед показом, чтобы WebView гарантированно отрендерил тему
      if (shouldShow) {
        await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
      }
      if (seq !== renderSeq) return;
      invoke("tray_popup_height", { height, show: shouldShow }).catch(() => {});
    }
  }

  window.addEventListener("focus", () => {
    if (Date.now() - lastRenderAt > 250) render({ show: false });
  });
  window.addEventListener("blur", hide);
  window.addEventListener("keydown", (e) => {
    if (e.key === "Escape") { hide(); return; }
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const btns = [...document.querySelectorAll(".tm-item")];
      if (!btns.length) return;
      const idx = btns.indexOf(document.activeElement);
      const next = e.key === "ArrowDown"
        ? (idx + 1) % btns.length
        : (idx <= 0 ? btns.length - 1 : idx - 1);
      btns[next].focus();
    }
  });

  if (listen) {
    listen("cgs-tray-popup-refresh", (event) => { render(event?.payload || null); }).catch(() => {});
  }
  await render();
})();
