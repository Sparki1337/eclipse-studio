(() => {
  "use strict";

  // app — координатор интерфейса: навигация, тосты, IPC-события, обновление
  const tauri = window.__TAURI__;
  const invoke = window.cgsApi?.invoke;
  const $ = (selector, root = document) => root.querySelector(selector);
  const $$ = (selector, root = document) => [...root.querySelectorAll(selector)];

  // Версия берётся из DOM (её обновляет bump_version.py), запасная — для раннего запуска
  function domVersion() {
    return $(".titlebar-version")?.textContent?.trim()
      || $("#update-current-version")?.textContent?.trim()
      || "";
  }

  // Текущие операции разделов: обновление программы не начинается, пока они не завершены
  // id → источник: "button" (кнопка с setBusy) или "module" (сообщение раздела через cgsReportBusy)
  const activeOperations = new Map();
  // Кнопки самого обновления не считаются посторонней операцией
  const UPDATE_OWN_BUSY_IDS = new Set(["check-update-button", "update-install-button", "app-update-install", "app-update-cancel", "app-update-defer", "app-update-close"]);
  function reportOperation(id, busy, source) {
    if (!id || UPDATE_OWN_BUSY_IDS.has(id)) return;
    if (busy) activeOperations.set(id, source); else activeOperations.delete(id);
  }
  window.cgsReportBusy = (id, busy) => reportOperation(id, busy, "module");
  window.addEventListener("cgs:busy-changed", ({ detail }) => reportOperation(detail?.id, detail?.busy, "button"));

  const state = {
    version: "12.0.0",
    gameDir: "",
    appid: null,
    gameName: "",
    banner: "",
    engine: "—",
    exes: [],
    steamApis: [],
    dlcs: {},
    status: "clean",
    hasEos: false,
    hasEosBackup: false,
    hasEpicfix: false,
    scanning: false,
    saveLocations: [],
    savesScanned: false,
    dlc: {
      gameDir: "",
      appid: null,
      name: "",
      banner: "",
      source: "",
      targets: [],
      installed: false,
      catalog: [],
      loaded: false,
      scanning: false,
      games: [],
      libraryScanned: false,
      libraryScanning: false,
      extraLibrary: window.cgsStorage.getItem("dlcExtraLibrary") || "",
      detail: false,
      method: "cream",
      exes: [],
      exePath: "",
      proxy: "version.dll",
      requestId: 0,
      catalogLoading: false,
      catalogError: "",
      catalogStatus: "",
      operating: false,
      configuredDlcs: [],
      configUnlockAll: true,
      coverObjectUrls: [],
    },
    lua: {
      steamPath: "",
      luaFolder: "",
      loaderStatus: "unknown",
      loaderName: "",
      loaderIssue: "",
      games: [],
      // Галочка «Сторонние добавления»: игры, добавленные LuaTools и другими
      // Сторонние добавления включены по умолчанию, выключение запоминается
      showExternal: window.cgsStorage.getItem("cgs-lua-external") !== "0",
      externalCount: 0,
      names: {},
      headers: {},
      loaded: false,
      service: "ryuu",
      hubcapKey: "",
      ryuuKey: "",
      ryuuKeySource: "crocodile",
      hubcapUsage: { dailyUsage: 0, dailyLimit: 25, remaining: 25 },
      hubcapUsageError: "",
      hubcapUsageLoading: false,
      millennium: {
        status: "checking",
        message: "Проверяем Millennium и установленную версию плагина.",
        millenniumInstalled: false,
        pluginInstalled: false,
        pluginCurrent: false,
        pluginVersion: "",
        bundledVersion: "0.5.2",
        pluginPath: "",
      },
      millenniumPrompted: false,
      crocluaPrompted: false,
      // Источник загрузчика манифестов: "v1" (базовый) или "v2" (с десктопа)
      loaderSource: (window.cgsStorage.getItem("manifestLoaderSource") === "v2" || window.cgsStorage.getItem("manifestLoaderSource") === "desktop") ? "v2" : "v1",
      // Подробные сведения о файлах загрузчика OpenSteamTool и статусе в Steam
      loaderInfo: null,
      // Сведения о доступности обновлений библиотек OpenSteamTool с GitHub
      loaderUpdate: null,
      loaderChecking: false,
    },
    updates: {
      checking: false,
      promptedVersion: "",
      latest: null,
      // Ход установки обновления внутри программы
      installing: false,
      cancelling: false,
      committing: false,
      downloadSamples: [],
      // Отложено пользователем на этот запуск или подавлено после неудачной установки
      snoozedThisLaunch: false,
      suppressAuto: false,
      ready: null,
    },
  };

  const viewMeta = {
    home: ["", "Главная"],
    fix: ["", "Online Fix"],
    dlc: ["", "DLC Unlocker"],
    lua: ["", "Eclipse Manifest"],
    hypervisor: ["", "Гипервизор"],
    files: ["", "Кряки"],
    utilities: ["", "Утилиты"],
    optiscaler: ["", "OptiScaler"],
    saves: ["", "Менеджер сохранений"],
    settings: ["", "Настройки"],
  };

  function now() {
    return new Date().toLocaleTimeString(window.cgsI18n?.locale?.() || "ru-RU", { hour: "2-digit", minute: "2-digit", second: "2-digit" });
  }

  function log(message, type = "info") {
    const container = $("#activity-log");
    if (!container) return;
    const entry = document.createElement("div");
    entry.className = `log-entry ${type}`;

    const time = document.createElement("time");
    time.textContent = now();

    const msg = document.createElement("div");
    msg.className = "log-msg";

    const icon = document.createElement("span");
    icon.className = "log-icon";
    const glyphs = {
      success: "✓",
      error: "✕",
      system: "›",
      info: "•",
    };
    icon.textContent = glyphs[type] || "•";

    const text = document.createElement("span");
    text.className = "log-text";
    text.textContent = String(message);

    msg.append(icon, text);
    entry.append(time, msg);
    container.appendChild(entry);
    while (container.childElementCount > 500) container.firstElementChild.remove();
    container.scrollTop = container.scrollHeight;
  }

  function toast(message, type = "success") {
    if (type === "success") {
      try {
        window.cgsAudio?.playSuccess();
      } catch (_) {}
    }
    const item = document.createElement("div");
    item.className = `toast ${type}`;
    const TOAST_ICONS = {
      success: '<path d="M20 6 9 17l-5-5"/>',
      error: '<path d="M18 6 6 18M6 6l12 12"/>',
      warning: '<path d="M12 8v5m0 3.5h.01"/>',
      info: '<path d="M12 11v6m0-9.5h.01"/>'
    };
    const icon = document.createElement("span");
    icon.className = "toast-icon";
    icon.setAttribute("aria-hidden", "true");
    icon.innerHTML = `<svg viewBox="0 0 24 24">${TOAST_ICONS[type] || TOAST_ICONS.info}</svg>`;
    const text = document.createElement("span");
    text.className = "toast-text";
    text.textContent = message;
    const bar = document.createElement("span");
    bar.className = "toast-bar";
    bar.setAttribute("aria-hidden", "true");
    item.append(icon, text, bar);
    $("#toast-stack").appendChild(item);
    setTimeout(() => {
      item.style.opacity = "0";
      item.style.transform = "translateX(15px)";
      setTimeout(() => item.remove(), 250);
    }, 3600);
  }

  function errorText(error) {
    if (typeof error === "string") return error;
    return error?.message || "Неизвестная ошибка";
  }

  async function call(command, args = {}) {
    if (!invoke) throw new Error("Системный модуль недоступен. Перезапустите приложение.");
    return invoke(command, args);
  }

  const busyLabels = new WeakMap();
  function setBusy(button, busy, label) {
    if (!button) return;
    if (busy) {
      if (!button.classList.contains("busy")) {
        // Запоминаем исходную подпись один раз, не трогая вложенные узлы и их обработчики
        const span = [...button.children].find((node) => node.tagName === "SPAN");
        const textNode = [...button.childNodes].find((node) => node.nodeType === Node.TEXT_NODE && node.nodeValue.trim());
        if (span) busyLabels.set(button, { node: span, text: span.textContent });
        else if (textNode) busyLabels.set(button, { node: textNode, text: textNode.nodeValue });
        else busyLabels.set(button, { node: null, text: button.textContent, ariaLabel: button.getAttribute("aria-label") });
      }
      button.classList.add("busy");
      button.disabled = true;
      if (label) {
        const saved = busyLabels.get(button);
        if (saved?.node) {
          if (saved.node.nodeType === Node.TEXT_NODE) saved.node.nodeValue = label;
          else saved.node.textContent = label;
        } else if (saved) {
          // Иконочная кнопка без текста: не стираем SVG, меняем только доступное имя
          button.setAttribute("aria-label", label);
        }
      }
    } else {
      button.classList.remove("busy");
      button.disabled = false;
      const saved = busyLabels.get(button);
      if (saved) {
        if (saved.node?.isConnected) {
          if (saved.node.nodeType === Node.TEXT_NODE) saved.node.nodeValue = saved.text;
          else saved.node.textContent = saved.text;
        } else if (!saved.node) {
          if (saved.ariaLabel === null) button.removeAttribute("aria-label");
          else button.setAttribute("aria-label", saved.ariaLabel);
        }
        busyLabels.delete(button);
      }
    }
    window.dispatchEvent(new CustomEvent("cgs:busy-changed", { detail: { id: button.id, busy } }));
  }

  function switchView(name) {
    window.cgsPerf?.setPhase("вкладка " + name);
    // Во время обновления доступен только раздел настроек с ходом установки
    if (state.updates.installing && name !== "settings") return;
    if (!viewMeta[name]) return;
    $$("[data-view-panel]").forEach((panel) => panel.classList.toggle("active", panel.dataset.viewPanel === name));
    $$(".nav-item").forEach((item) => {
      const active = item.dataset.view === name;
      item.classList.toggle("active", active);
      if (active) item.setAttribute("aria-current", "page");
      else item.removeAttribute("aria-current");
    });
    $("#page-eyebrow").textContent = viewMeta[name][0];
    $("#page-title").textContent = viewMeta[name][1];
    if (name === "lua" || name === "settings") {
      if (name === "lua") {
        window.cgsPerf?.mark("lua-open");
        primeLuaFromCache();
      }
      // Автоматический переход не сканирует диск, если данные свежие
      luaRefresh({ force: false });
      updateAboutInfo();
    }
    window.dispatchEvent(new CustomEvent("cgs:view-changed", { detail: name }));
    const mainArea = $(".main-area");
    if (mainArea) mainArea.scrollTop = 0;
  }

  const showModal = (...args) => window.cgsDialogs.show(...args);

  window.cgsShowModal = showModal;
  window.cgsToast = toast;

  // Общая доступность модалок: фон inert, фокус внутри, возврат фокуса при закрытии
  const modalInertStates = new Map();
  function modalDialog(backdrop) {
    return backdrop?.querySelector('[role="dialog"]') || backdrop;
  }
  function modalFocusables(backdrop) {
    const dialog = modalDialog(backdrop);
    if (!dialog) return [];
    return [...dialog.querySelectorAll('button:not(:disabled), a[href], input:not(:disabled), select:not(:disabled), textarea:not(:disabled), summary, [tabindex]:not([tabindex="-1"])')]
      .filter((node) => node.getClientRects().length);
  }
  function openModalA11y(backdrop, preferred) {
    if (!backdrop) return;
    if (!modalInertStates.has(backdrop)) {
      const states = [...document.body.children]
        .filter((node) => node !== backdrop && !["SCRIPT", "STYLE"].includes(node.tagName))
        .map((node) => [node, node.inert]);
      states.forEach(([node]) => { node.inert = true; });
      modalInertStates.set(backdrop, { states, previous: document.activeElement });
    }
    const dialog = modalDialog(backdrop);
    if (dialog && !dialog.hasAttribute("tabindex")) dialog.tabIndex = -1;
    const target = preferred || modalFocusables(backdrop)[0] || dialog;
    target?.focus?.({ preventScroll: true });
  }
  function closeModalA11y(backdrop) {
    const entry = modalInertStates.get(backdrop);
    if (!entry) return;
    entry.states.forEach(([node, previous]) => { node.inert = previous; });
    modalInertStates.delete(backdrop);
    if (entry.previous?.isConnected && !entry.previous.closest("[inert]")) entry.previous.focus?.({ preventScroll: true });
  }
  function trapModalTab(event, backdrop) {
    const controls = modalFocusables(backdrop);
    if (!controls.length) {
      event.preventDefault();
      modalDialog(backdrop)?.focus?.({ preventScroll: true });
      return;
    }
    const first = controls[0];
    const last = controls.at(-1);
    if (event.shiftKey && (document.activeElement === first || !controls.includes(document.activeElement))) {
      event.preventDefault();
      last.focus();
    } else if (!event.shiftKey && (document.activeElement === last || !controls.includes(document.activeElement))) {
      event.preventDefault();
      first.focus();
    }
  }
  window.cgsModalA11y = { open: openModalA11y, close: closeModalA11y, focusables: modalFocusables };

  function basename(path) {
    return String(path || "").split(/[\\/]/).filter(Boolean).pop() || "Неизвестная игра";
  }

  function pluralPackages(count) {
    const mod10 = count % 10;
    const mod100 = count % 100;
    if (mod10 === 1 && mod100 !== 11) return `${count} пакет`;
    if (mod10 >= 2 && mod10 <= 4 && !(mod100 >= 12 && mod100 <= 14)) return `${count} пакета`;
    return `${count} пакетов`;
  }

  function formatBytes(bytes) {
    const value = Number(bytes) || 0;
    if (value < 1024) return `${value} Б`;
    const units = ["КБ", "МБ", "ГБ", "ТБ"];
    let amount = value / 1024;
    let unit = 0;
    while (amount >= 1024 && unit < units.length - 1) {
      amount /= 1024;
      unit += 1;
    }
    return `${amount >= 10 ? amount.toFixed(1) : amount.toFixed(2)} ${units[unit]}`;
  }

  const { updateSaveSelection, renderSaveLocations, scanSaveLocations, createSaveArchive, restoreSaveArchive } = window.cgsSaves.create({ state, $, $$, call, setBusy, log, toast, errorText, consumeResult, showModal, formatBytes });

  let luaSearchTimer = null;
  // Отложенный ввод в поиске по добавленным играм
  let luaLibraryTimer = null;
  let dlcLibraryTimer = null;
  let dlcSearchTimer = null;
  const secretSaveTimers = {};
  let hubcapKeyTimer = null;
  let hubcapStatusTimer = null;
  let hubcapUsageTimer = null;

  const {
    dlcExe, dlcInstalled, dlcShowDetail, renderDlcLibrary, scanDlcLibrary,
    renderDlcMethod, restoreDlcSelection, updateDlcSelection, renderDlcCatalog,
    renderDlcGame, loadDlcCatalog, scanDlcDirectory, chooseDlcDirectory,
    dlcManualSearch, installDlcUnlocker, uninstallDlcUnlocker,
  } = window.cgsDlc.create({ state, $, $$, call, setBusy, log, toast, errorText, consumeResult, showModal, basename });

  const {
    primeLuaFromCache, luaRefresh, refreshMillenniumStatus, renderLoaderInfo,
    applyManifestService, updateHubcapKeyStatus, hasRyuuKey, applyRyuuKeySource,
    updateRyuuKeyStatus, renderHubcapUsage, refreshHubcapUsage,
    luaOpenDetail, luaBrowseFiles, luaRestartSteam, luaToggle, luaRemove,
    luaLibrarySearch, luaLibraryReset, applyLuaViewMode, setLuaViewMode,
    downloadMillenniumInstaller, offerMillenniumInstall, migrateCrocluaToEclipseManifest,
    installMillenniumPlugin, removeMillenniumPlugin, luaInstall, luaSearch,
    applyLoaderSource, applyLoaderToSteam, checkLoaderDllUpdates, testLoaderUpdate,
    promptLoaderUpdateModal, closeLoaderUpdateModal, performLoaderUpdate,
    shouldPromptLoaderStartupUpdate, saveApiSecret,
  } = window.cgsManifest.create({ state, $, $$, invoke, call, setBusy, log, toast, errorText, consumeResult, showModal, updateAboutInfo, secretSaveTimers });

  const {
    extractChangelog, renderUpdateNotes, updateText, setUpdateStatus,
    renderUpdateStatus, renderUpdateDownloads, updateDialogOpen,
    renderUpdateDialog, showUpdateDialog, hideUpdateDialog, closeUpdateDialog,
    deferUpdate, cancelAppUpdate, installAppUpdate, updateProgress,
    initUpdates, openUpdateDownload, checkForUpdates,
  } = window.cgsUpdates.create({
    state, $, $$, tauri, invoke, call, setBusy, log, toast, errorText, showModal,
    activeOperations, checkLoaderDllUpdates, performLoaderUpdate,
    shouldPromptLoaderStartupUpdate, promptLoaderUpdateModal,
  });

  function renderDlcs(filter = "") {
    const container = $("#dlc-list");
    const entries = Object.entries(state.dlcs || {});
    $("#dlc-count").textContent = pluralPackages(entries.length);
    container.replaceChildren();
    const normalized = filter.trim().toLowerCase();
    const visible = entries.filter(([id, name]) => !normalized || id.includes(normalized) || String(name).toLowerCase().includes(normalized));
    if (!visible.length) {
      const empty = document.createElement("div");
      empty.className = "empty-inline";
      empty.textContent = entries.length ? "Ничего не найдено" : "У этой игры DLC не обнаружены";
      container.appendChild(empty);
      return;
    }
    visible.forEach(([id, name]) => {
      const chip = document.createElement("div");
      chip.className = "dlc-chip";
      const code = document.createElement("b");
      code.textContent = id;
      chip.append(code, document.createTextNode(name));
      chip.title = `${id} · ${name}`;
      container.appendChild(chip);
    });
  }

  function renderGame() {
    $("#game-workspace").classList.remove("hidden");
    $("#game-title").textContent = state.gameName || basename(state.gameDir);
    $("#game-appid").textContent = state.appid || "Нужно определить";
    $("#game-engine").textContent = state.engine || "Другой";
    $("#game-exe").textContent = state.exes.length > 1 ? `${state.exes.length} файлов` : (state.exes[0] || "Не найден");
    $("#game-exe").title = state.exes.join("\n");
    $("#game-steam").textContent = state.steamApis.length > 1 ? `${state.steamApis.length} библиотек` : (state.steamApis[0] || "Не найден");
    $("#game-steam").title = state.steamApis.join("\n");

    const status = $("#game-status");
    status.classList.toggle("installed", state.status !== "clean");
    status.textContent = state.status === "installed" ? "FIX INSTALLED" : state.status === "backup_exists" ? "BACKUP READY" : "CLEAN BUILD";
    $("#uninstall-button").classList.toggle("hidden", state.status === "clean");

    const image = $("#game-banner");
    const fallback = $("#cover-fallback");
    image.classList.remove("loaded");
    fallback.classList.remove("hidden");
    if (state.banner) {
      image.onload = () => { image.classList.add("loaded"); fallback.classList.add("hidden"); };
      image.onerror = () => { image.classList.remove("loaded"); fallback.classList.remove("hidden"); };
      image.src = state.banner;
    } else {
      image.removeAttribute("src");
    }

    const eosAvailable = state.hasEos || state.hasEpicfix;
    const canInstallEpicfix = state.hasEos && !state.hasEpicfix;
    const canRestoreEos = state.hasEpicfix && state.hasEosBackup;
    const eosStatus = $("#eos-status");
    eosStatus.textContent = !eosAvailable
      ? "EOS не обнаружен"
      : canRestoreEos
        ? "EpicFix установлен · можно восстановить EOS"
        : state.hasEpicfix
          ? "Оригинальный EOS активен"
          : "EOS обнаружен";
    eosStatus.classList.toggle("offline", !eosAvailable);
    $("#epicfix-button").disabled = !canInstallEpicfix;
    $("#restore-eos-button").disabled = !canRestoreEos;
    renderDlcs();
  }

  let chooseDirectoryBusy = false;
  async function chooseDirectory() {
    if (chooseDirectoryBusy) return;
    chooseDirectoryBusy = true;
    const button = $("#browse-button");
    setBusy(button, true, "Открываем…");
    try {
      const path = await call("pick_game_directory");
      if (path) {
        $("#game-path").value = path;
        window.cgsStorage.setItem("lastGamePath", path);
        window.cgsHome?.recordGame(path);
        await scanDirectory(path);
      }
    } catch (error) {
      log(`Ошибка выбора папки: ${errorText(error)}`, "error");
      toast(errorText(error), "error");
    } finally {
      chooseDirectoryBusy = false;
      setBusy(button, false);
    }
  }

  async function scanDirectory(rawPath) {
    const path = String(rawPath || "").trim().replace(/^"|"$/g, "");
    if (!path || state.scanning) {
      if (!path) toast("Сначала укажите папку игры", "error");
      return;
    }
    state.scanning = true;
    window.cgsStorage.setItem("lastGamePath", path);
    window.cgsHome?.recordGame(path);
    $("#game-path").value = path;
    $("#scan-progress").classList.remove("hidden");
    $("#game-workspace").classList.add("hidden");
    const scanButton = $("#scan-button");
    setBusy(scanButton, true, "Анализ…");
    log(`Запущено сканирование: ${path}`, "system");
    const messages = ["Ищем исполняемые файлы и сетевые библиотеки…", "Определяем игровой движок…", "Запрашиваем метаданные Steam и DLC…"];
    let index = 0;
    const ticker = setInterval(() => { index = (index + 1) % messages.length; $("#scan-progress-text").textContent = messages[index]; }, 1800);

    try {
      const result = await call("scan_game_directory", { path });
      state.gameDir = result.gameDir;
      state.exes = result.exes || [];
      state.steamApis = result.steamApiPaths || [];
      state.engine = result.engine;
      state.status = result.status;
      state.hasEos = Boolean(result.hasEos);
      state.hasEosBackup = Boolean(result.hasEosBackup);
      state.hasEpicfix = Boolean(result.hasEpicfix);
      const detected = result.detectedGame || {};
      state.appid = detected.detected ? detected.appid : null;
      state.gameName = detected.detected ? detected.name : basename(path);
      state.banner = detected.headerImage || "";
      state.dlcs = detected.dlcs || {};
      renderGame();
      log(`Найдено EXE: ${state.exes.length}; Steam API: ${state.steamApis.length}`, "info");
      if (detected.detected) log(`Игра определена: ${state.gameName} · AppID ${state.appid}`, "success");
      else log("Steam AppID не определён. Используйте ручной поиск.", "error");
      if (state.hasEos) log("Обнаружена библиотека Epic Online Services", "info");
      toast("Сканирование завершено");
    } catch (error) {
      const message = errorText(error);
      log(`Сканирование не выполнено: ${message}`, "error");
      toast(message, "error");
    } finally {
      clearInterval(ticker);
      $("#scan-progress").classList.add("hidden");
      setBusy(scanButton, false);
      state.scanning = false;
    }
  }

  let manualSearchBusy = false;
  async function manualSearch() {
    if (manualSearchBusy) return;
    const query = $("#manual-query").value.trim();
    if (!query) return toast("Введите название игры", "error");
    manualSearchBusy = true;
    const button = $("#manual-search-button");
    setBusy(button, true, "Поиск…");
    log(`Ручной поиск в Steam: «${query}»`, "system");
    try {
      const game = await call("search_game", { query });
      if (!game) throw new Error("Игра не найдена в Steam Store");
      const details = await call("get_app_details", { appid: game.appid });
      state.appid = game.appid;
      state.gameName = game.name;
      state.banner = details?.headerImage || game.headerImage || "";
      state.dlcs = details?.dlcs || {};
      renderGame();
      log(`Выбрана игра: ${game.name} · AppID ${game.appid}`, "success");
      toast("Метаданные игры обновлены");
    } catch (error) {
      log(`Ошибка поиска: ${errorText(error)}`, "error");
      toast(errorText(error), "error");
    } finally {
      manualSearchBusy = false;
      setBusy(button, false);
    }
  }

  function consumeResult(result) {
    (result.logs || []).forEach((message) => log(message, String(message).startsWith("⚠") ? "error" : "info"));
    const skipped = [...new Set([...(result.skipped || []), ...(result.failed || [])])];
    skipped.forEach(message => log("Пропущено: " + message, "error"));
    const complete = result.success === true && result.status !== "partial" && !skipped.length;
    const raw = result.message ?? "";
    const message = result.status === "partial" && !String(raw).includes("частично")
      ? "Выполнено частично. " + (raw || "Проверьте список пропусков.")
      : raw;
    log(message, complete ? "success" : "error");
    toast(message, complete ? "success" : "error");
    return complete;
  }

  async function installFix() {
    if (!state.gameDir) return toast("Сначала просканируйте папку игры", "error");
    if (!state.appid) return toast("Сначала определите Steam AppID через ручной поиск", "error");
    const button = $("#install-button");
    setBusy(button, true, "Устанавливаем…");
    log(`Установка Online Fix для AppID ${state.appid}`, "system");
    try {
      const request = {
        gameDir: state.gameDir,
        realAppid: Number(state.appid),
        fakeAppid: Number($("#fake-appid").value) || 480,
        dlcs: state.dlcs,
        installEpicfix: false,
        unlockAllDlcs: $("#unlock-dlc").checked,
      };
      const result = await call("install_fix", { request });
      if (consumeResult(result)) {
        state.status = "installed";
        if (state.hasEos) state.hasEosBackup = true;
        renderGame();
        await showModal("Установка завершена", "Компоненты размещены рядом с исполняемым файлом игры. Оригинальные файлы сохранены автоматически.", { symbol: "✓" });
      }
    } catch (error) {
      log(`Ошибка установки: ${errorText(error)}`, "error");
      toast(errorText(error), "error");
    } finally {
      setBusy(button, false);
    }
  }

  async function uninstallFix() {
    if (!state.gameDir) return;
    const accepted = await showModal("Удалить Online Fix?", "Будет применён весь общий журнал .backup_orig в папке игры, включая файлы архивного установщика и других операций. Это не выборочный откат одного модуля. Изменённые после установки и неизвестные файлы не перезаписываются и не удаляются; при конфликте журнал сохраняется.", { confirm: true, confirmText: "Удалить и восстановить", symbol: "↺" });
    if (!accepted) return;
    const button = $("#uninstall-button");
    setBusy(button, true, "Восстановление…");
    log("Запущено удаление фикса и восстановление оригиналов", "system");
    try {
      const result = await call("uninstall_fix", { gameDir: state.gameDir });
      if (consumeResult(result)) {
        state.status = "clean";
        state.hasEosBackup = false;
        state.hasEpicfix = false;
        renderGame();
      }
    } catch (error) {
      log(`Ошибка удаления: ${errorText(error)}`, "error");
      toast(errorText(error), "error");
    } finally {
      setBusy(button, false);
    }
  }

  async function installEpicfix() {
    if (!state.gameDir || !state.hasEos || state.hasEpicfix) return;
    const accepted = await showModal(
      "Установить EpicFix?",
      "Используйте этот шаг, если сразу после установки Online Fix игра не запускается или не создаётся лобби. После установки EpicFix запустите игру и снова проверьте подключение. Если проблема останется, нажмите восстановление оригинального EOS - обычно это решает проблему.",
      { confirm: true, confirmText: "Установить", cancelText: "Не устанавливать", symbol: "!" },
    );
    if (!accepted) return;
    const button = $("#epicfix-button");
    setBusy(button, true, "Установка…");
    log("Отдельная установка компонентов EpicFix", "system");
    try {
      const result = await call("install_epicfix_only", { gameDir: state.gameDir });
      if (consumeResult(result)) {
        state.hasEpicfix = true;
        renderGame();
      }
    } catch (error) {
      log(`Ошибка EpicFix: ${errorText(error)}`, "error");
      toast(errorText(error), "error");
    } finally {
      setBusy(button, false);
    }
  }

  async function restoreEos() {
    if (!state.gameDir || !state.hasEpicfix || !state.hasEosBackup) return;
    const accepted = await showModal("Восстановить оригинальный EOS?", "Если после установки EpicFix игра всё ещё не запускается или лобби не создаётся, восстановите оригинальную библиотеку EOS. В большинстве случаев после этого игра начинает работать корректно.", { confirm: true, confirmText: "Восстановить", cancelText: "Не восстанавливать", symbol: "↺" });
    if (!accepted) return;
    const button = $("#restore-eos-button");
    setBusy(button, true, "Восстановление…");
    try {
      const result = await call("restore_eos_only", { gameDir: state.gameDir });
      if (consumeResult(result)) {
        state.hasEosBackup = false;
        renderGame();
      }
    } catch (error) {
      log(`Ошибка восстановления EOS: ${errorText(error)}`, "error");
      toast(errorText(error), "error");
    } finally {
      setBusy(button, false);
    }
  }

  function applyAccent(name) {
    const accent = window.cgsAccent.apply(name);
    $$(".accent").forEach((button) => {
      const active = button.dataset.accent === accent.name;
      button.classList.toggle("active", active);
      button.setAttribute("aria-pressed", String(active));
    });
    window.cgsStorage.setItem("accent", accent.name);
    const flush = window.cgsStorage?.flush?.();
    if (flush && typeof flush.then === "function") {
      flush.catch(() => {}).finally(() => window.cgsApi?.invoke?.("tray_refresh")?.catch?.(() => {}));
    } else {
      window.cgsApi?.invoke?.("tray_refresh")?.catch?.(() => {});
    }
  }

  async function updateAboutInfo() {
    const appVerEl = $("#about-app-version");
    if (appVerEl) {
      const currentVer = domVersion() || state.version || "12.0.0";
      state.version = currentVer;
      appVerEl.textContent = currentVer;
    }

    const hvVerEl = $("#about-hv-version");
    if (hvVerEl) {
      if (invoke) {
        try {
          const hvStatus = await call("eclipse_hv_status");
          if (hvStatus && hvStatus.installed) {
            const rawVer = hvStatus.version || domVersion() || state.version || "12.0.0";
            hvVerEl.textContent = rawVer.replace(/^v/i, "");
          } else {
            hvVerEl.textContent = "Не установлен";
          }
        } catch (_) {
          hvVerEl.textContent = "Не установлен";
        }
      } else {
        hvVerEl.textContent = "1.1.0";
      }
    }

    const adminEl = $("#about-admin-rights");
    if (adminEl) {
      if (invoke) {
        try {
          const isElevated = await call("process_is_elevated");
          adminEl.textContent = isElevated ? "Администратор (UAC ✓)" : "Обычный пользователь";
        } catch (_) {
          adminEl.textContent = "Обычный пользователь";
        }
      } else {
        adminEl.textContent = "Администратор (UAC ✓)";
      }
    }

    const steamEl = $("#about-steam-path");
    if (steamEl) {
      const path = state.lua.steamPath || window.cgsStorage.getItem("luaSteamPath") || "";
      if (path) {
        steamEl.textContent = path;
        steamEl.title = path;
      } else {
        steamEl.textContent = "Не обнаружен";
        steamEl.title = "";
      }
    }
  }

  function bindEvents() {
    // Смена языка обновляет карточку обновления
    window.addEventListener("cgs:language-changed", () => {
      if (updateDialogOpen()) renderUpdateDialog();
      renderUpdateStatus();
      if (state.updates.latest) renderUpdateDownloads(state.updates.latest);
      // Карточки исключены из глобального перевода — обновляем их отдельно
      window.cgsI18n?.translate($("#lua-games"));
    });

    document.addEventListener("contextmenu", (event) => {
      const target = event.target;
      if (target instanceof Element) {
        const field = target.closest("input, textarea");
        if (field && !["checkbox", "radio", "range", "button", "submit", "file", "color"].includes(field.type)) return;
        if (target.isContentEditable) return;
      }
      event.preventDefault();
    }, { capture: true });
    document.addEventListener("auxclick", (event) => {
      if (event.button === 2) event.preventDefault();
    }, { capture: true });

    const titlebar = $(".titlebar");
    titlebar.addEventListener("mousedown", (event) => {
      if (event.button !== 0 || event.target.closest(".window-actions")) return;
      call("start_dragging_window").catch(() => {});
    });
    titlebar.addEventListener("dblclick", (event) => {
      if (event.target.closest(".window-actions")) return;
      call("toggle_maximize_window").catch(() => {});
    });

    $$(".nav-item").forEach((item) => item.addEventListener("click", () => switchView(item.dataset.view)));
    // Делегирование: карточки модулей главная пересобирает и прячет, обработчик не должен теряться
    document.addEventListener("click", (event) => {
      const item = event.target.closest?.("[data-open-view]");
      if (item) switchView(item.dataset.openView);
    });
    $("#browse-button").addEventListener("click", chooseDirectory);
    $("#drop-zone").addEventListener("dblclick", chooseDirectory);
    $("#scan-button").addEventListener("click", () => scanDirectory($("#game-path").value));
    $("#rescan-button").addEventListener("click", () => scanDirectory(state.gameDir));
    $("#game-path").addEventListener("keydown", (event) => { if (event.key === "Enter") scanDirectory(event.currentTarget.value); });
    $("#manual-query").addEventListener("keydown", (event) => { if (event.key === "Enter") manualSearch(); });
    $("#manual-search-button").addEventListener("click", manualSearch);
    $("#dlc-filter").addEventListener("input", (event) => renderDlcs(event.currentTarget.value));
    $("#install-button").addEventListener("click", installFix);
    $("#uninstall-button").addEventListener("click", uninstallFix);
    $("#epicfix-button").addEventListener("click", installEpicfix);
    $("#restore-eos-button").addEventListener("click", restoreEos);
    $("#scan-saves-button").addEventListener("click", scanSaveLocations);
    $("#save-toggle-selection").addEventListener("click", () => {
      const checkboxes = $$("#save-list input[type='checkbox']");
      const shouldSelect = checkboxes.some((item) => !item.checked);
      checkboxes.forEach((item) => { item.checked = shouldSelect; });
      updateSaveSelection();
    });
    $("#create-save-archive").addEventListener("click", createSaveArchive);
    $("#restore-save-archive").addEventListener("click", restoreSaveArchive);

    $("#dlc-browse-button").addEventListener("click", chooseDlcDirectory);
    $("#dlc-library-scan").addEventListener("click", scanDlcLibrary);
    $("#dlc-library-search").addEventListener("input", () => {
      clearTimeout(dlcLibraryTimer);
      dlcLibraryTimer = setTimeout(renderDlcLibrary, 160);
    });
    $("#dlc-library-folder").addEventListener("click", async () => {
      if (state.dlc.libraryScanning || state.dlc.operating) return;
      try {
        const path = await call("pick_game_directory");
        if (!path) return;
        state.dlc.extraLibrary = path;
        const result = await call("scan_installed_steam_games", { steamPath: state.lua.steamPath || null, libraryPath: path });
        state.dlc.games = result.games || []; state.dlc.libraryScanned = true;
        window.cgsStorage.setItem("dlcExtraLibrary", path);
        $("#dlc-library-status").textContent = `Установлено игр: ${state.dlc.games.length} · Библиотек: ${result.libraries.length}`;
        renderDlcLibrary();
      } catch (error) { state.dlc.extraLibrary = window.cgsStorage.getItem("dlcExtraLibrary") || ""; toast(errorText(error), "error"); }
    });
    $("#dlc-back").addEventListener("click", () => {
      if (state.dlc.operating) return;
      ++state.dlc.requestId;
      state.dlc.scanning = false; state.dlc.catalogLoading = false;
      setBusy($("#dlc-scan-button"), false);
      dlcShowDetail(false); renderDlcLibrary();
      $("#dlc-library-status").textContent = `Установлено игр: ${state.dlc.games.length}`;
    });
    $$("[data-dlc-method]").forEach((button) => button.addEventListener("click", () => {
      if (state.dlc.operating) return;
      state.dlc.method = button.dataset.dlcMethod;
      restoreDlcSelection(); renderDlcMethod(); renderDlcCatalog($("#dlc-search").value);
    }));
    $$("[data-dlc-proxy]").forEach((button) => button.addEventListener("click", () => {
      if (state.dlc.operating) return;
      state.dlc.proxy = button.dataset.dlcProxy; renderDlcMethod();
    }));
    $("#dlc-exe-select").addEventListener("change", (event) => {
      if (state.dlc.operating) return;
      state.dlc.exePath = event.currentTarget.value;
      if (dlcExe()?.proxy) state.dlc.proxy = dlcExe().proxy;
      restoreDlcSelection(); renderDlcMethod(); renderDlcCatalog($("#dlc-search").value);
    });
    $("#dlc-catalog-retry").addEventListener("click", () => {
      if (!state.dlc.operating && !state.dlc.scanning && !state.dlc.catalogLoading) loadDlcCatalog(state.dlc.appid);
    });
    $("#dlc-drop-zone").addEventListener("dblclick", chooseDlcDirectory);
    $("#dlc-scan-button").addEventListener("click", () => scanDlcDirectory($("#dlc-path").value));
    $("#dlc-rescan-button").addEventListener("click", () => scanDlcDirectory(state.dlc.gameDir));
    $("#dlc-path").addEventListener("keydown", (event) => { if (event.key === "Enter") scanDlcDirectory(event.currentTarget.value); });
    $("#dlc-manual-query").addEventListener("keydown", (event) => { if (event.key === "Enter") dlcManualSearch(); });
    $("#dlc-manual-button").addEventListener("click", dlcManualSearch);
    $("#dlc-search").addEventListener("input", () => {
      clearTimeout(dlcSearchTimer);
      dlcSearchTimer = setTimeout(() => renderDlcCatalog($("#dlc-search").value), 160);
    });
    $("#dlc-unlock-all").addEventListener("change", updateDlcSelection);
    $("#dlc-toggle-selection").addEventListener("click", () => {
      const shouldSelect = state.dlc.catalog.some((item) => !item.enabled);
      state.dlc.catalog.forEach((item) => { item.enabled = shouldSelect; });
      renderDlcCatalog($("#dlc-search").value);
    });
    $("#dlc-install-button").addEventListener("click", installDlcUnlocker);
    $("#dlc-uninstall-button").addEventListener("click", uninstallDlcUnlocker);

    $("#lua-browse-button").addEventListener("click", luaBrowseFiles);
    // Переключение подвкладок «Игры» / «Настройки Steam» внутри Eclipse Manifest
    const selectLuaTab = (id) => {
      $$("#view-lua [role=tab]").forEach((tab) => {
        const active = tab.id === id;
        tab.classList.toggle("active", active);
        tab.setAttribute("aria-selected", String(active));
        tab.tabIndex = active ? 0 : -1;
        const panel = document.getElementById(tab.getAttribute("aria-controls"));
        if (panel) panel.hidden = !active;
      });
      $("#lua-search-dropdown")?.classList.add("hidden");
    };
    $$("#view-lua [role=tab]").forEach((tab, index, tabs) => {
      tab.addEventListener("click", () => selectLuaTab(tab.id));
      tab.addEventListener("keydown", (event) => {
        const next = { ArrowRight: index + 1, ArrowLeft: index - 1, Home: 0, End: tabs.length - 1 }[event.key];
        if (next === undefined) return;
        event.preventDefault();
        const target = tabs[(next + tabs.length) % tabs.length];
        selectLuaTab(target.id);
        target.focus();
      });
    });
    // Галочка «Сторонние добавления»: показывать игры, добавленные другими инструментами
    const luaExternalToggle = $("#lua-show-external");
    if (luaExternalToggle) {
      luaExternalToggle.checked = Boolean(state.lua.showExternal);
      luaExternalToggle.addEventListener("change", () => {
        state.lua.showExternal = luaExternalToggle.checked;
        window.cgsStorage.setItem("cgs-lua-external", luaExternalToggle.checked ? "1" : "0");
        luaRefresh();
      });
    }
    $("#lua-refresh-button").addEventListener("click", luaRefresh);
    applyLuaViewMode();
    $$(".lua-view-btn").forEach((btn) => {
      btn.addEventListener("click", () => setLuaViewMode(btn.dataset.luaMode));
    });
    // Поиск по уже добавленным играм: фильтрует карточки по названию или AppID
    const luaLibraryInput = $("#lua-library-search");
    if (luaLibraryInput) {
      luaLibraryInput.addEventListener("input", (event) => {
        clearTimeout(luaLibraryTimer);
        const value = event.currentTarget.value;
        luaLibraryTimer = setTimeout(() => luaLibrarySearch(value), 120);
      });
      // Esc очищает запрос и не закрывает при этом модальные окна
      luaLibraryInput.addEventListener("keydown", (event) => {
        if (event.key !== "Escape" || !event.currentTarget.value) return;
        event.stopPropagation();
        luaLibraryReset();
      });
      $("#lua-library-search-clear")?.addEventListener("click", () => {
        luaLibraryReset();
        luaLibraryInput.focus();
      });
      $("#lua-filter-reset")?.addEventListener("click", () => {
        luaLibraryReset();
        luaLibraryInput.focus();
      });
    }
    $("#lua-restart-button").addEventListener("click", luaRestartSteam);
    $("#millennium-site-button").addEventListener("click", downloadMillenniumInstaller);
    $("#millennium-migrate-button")?.addEventListener("click", migrateCrocluaToEclipseManifest);
    $("#millennium-install-button").addEventListener("click", installMillenniumPlugin);
    $("#millennium-remove-button").addEventListener("click", removeMillenniumPlugin);
    $("#lua-steam-browse").addEventListener("click", async () => {
      try {
        const path = await call("pick_game_directory");
        if (path) { state.lua.steamPath = path; window.cgsStorage.setItem("luaSteamPath", path); await luaRefresh(); window.cgsLocalCloud?.refresh(); }
      } catch (error) { toast(errorText(error), "error"); }
    });
    $("#lua-steam-path").addEventListener("change", (event) => {
      state.lua.steamPath = event.currentTarget.value.trim();
      window.cgsStorage.setItem("luaSteamPath", state.lua.steamPath);
      luaRefresh();
    });
    // Глобальная область перетаскивания для раздела Eclipse Manifest на весь экран окна
    const luaDrop = $("#lua-drop-zone");
    if (luaDrop) {
      let luaDragDepth = 0;
      const hasFiles = (event) => Array.from(event.dataTransfer?.types || []).includes("Files");
      document.addEventListener("dragenter", (event) => {
        if (!$("#view-lua")?.classList.contains("active") || !hasFiles(event)) return;
        event.preventDefault();
        luaDragDepth += 1;
        luaDrop.classList.add("dragover");
      });
      document.addEventListener("dragover", (event) => {
        if (!$("#view-lua")?.classList.contains("active") || !hasFiles(event)) return;
        event.preventDefault();
        luaDrop.classList.add("dragover");
      });
      document.addEventListener("dragleave", () => {
        if (!luaDrop.classList.contains("dragover")) return;
        luaDragDepth = Math.max(0, luaDragDepth - 1);
        if (luaDragDepth === 0) luaDrop.classList.remove("dragover");
      });
      document.addEventListener("drop", (event) => {
        luaDragDepth = 0;
        const wasOpen = luaDrop.classList.contains("dragover");
        luaDrop.classList.remove("dragover");
        if (!$("#view-lua")?.classList.contains("active") && !wasOpen) return;
        const files = [...(event.dataTransfer?.files || [])].map((file) => file.path).filter(Boolean);
        if (files.length) {
          event.preventDefault();
          luaInstall(files);
        }
      });
    }
    const luaDetail = $("#lua-detail-backdrop");
    const closeLuaDetail = () => {
      if (!luaDetail || luaDetail.classList.contains("hidden")) return;
      luaDetail.classList.add("closing");
      setTimeout(() => {
        luaDetail.classList.add("hidden");
        luaDetail.classList.remove("closing");
        closeModalA11y(luaDetail);
      }, 190);
    };
    $("#lua-detail-close")?.addEventListener("click", closeLuaDetail);
    luaDetail?.addEventListener("click", (event) => { if (event.target === luaDetail) closeLuaDetail(); });

    const luaSearchInput = $("#lua-search-input");
    luaSearchInput.addEventListener("input", (event) => {
      clearTimeout(luaSearchTimer);
      const value = event.currentTarget.value;
      if (!value.trim()) {
        luaSearch("");
        return;
      }
      luaSearchTimer = setTimeout(() => luaSearch(value), 280);
    });
    luaSearchInput.addEventListener("focus", () => {
      if ($("#lua-search-dropdown").childElementCount) $("#lua-search-dropdown").classList.remove("hidden");
    });
    document.addEventListener("click", (event) => {
      if (!event.target.closest(".lua-search-wrap")) $("#lua-search-dropdown").classList.add("hidden");
    });
    const dlcDrop = $("#dlc-drop-zone");
    ["dragenter", "dragover"].forEach((name) => dlcDrop.addEventListener(name, (event) => { event.preventDefault(); dlcDrop.classList.add("dragover"); }));
    ["dragleave", "drop"].forEach((name) => dlcDrop.addEventListener(name, (event) => { event.preventDefault(); dlcDrop.classList.remove("dragover"); }));
    dlcDrop.addEventListener("drop", (event) => {
      const path = event.dataTransfer?.files?.[0]?.path;
      if (path) scanDlcDirectory(path);
    });

    $("#clear-log").addEventListener("click", () => { $("#activity-log").replaceChildren(); log("Журнал очищен", "system"); });
    const telegramModal = $("#telegram-hub-backdrop");
    let telegramClosing = false;
    const openTelegramHub = () => {
      if (!telegramModal) return;
      telegramModal.classList.remove("hidden", "closing");
      telegramClosing = false;
      openModalA11y(telegramModal, $("#telegram-hub-close"));
    };
    const closeTelegramHub = () => {
      if (!telegramModal || telegramClosing || telegramModal.classList.contains("hidden")) return;
      telegramClosing = true;
      telegramModal.classList.add("closing");
      setTimeout(() => {
        telegramModal.classList.add("hidden");
        telegramModal.classList.remove("closing");
        telegramClosing = false;
        closeModalA11y(telegramModal);
      }, 190);
    };

    $("#open-telegram-hub")?.addEventListener("click", openTelegramHub);
    $("#telegram-hub-close")?.addEventListener("click", closeTelegramHub);
    telegramModal?.addEventListener("click", (event) => {
      if (event.target === telegramModal) closeTelegramHub();
    });
    const appUpdateModal = $("#app-update-backdrop");
    // Щелчок мимо окна закрывает его, но не отменяет идущую установку
    appUpdateModal?.addEventListener("click", (event) => {
      if (event.target === appUpdateModal && !state.updates.installing) hideUpdateDialog();
    });

    const loaderModalBackdrop = $("#loader-update-backdrop");

    document.addEventListener("keydown", (event) => {
      if (event.key === "Tab" && updateDialogOpen()) {
        const controls = [...appUpdateModal.querySelectorAll("button:not(:disabled), summary, input:not(:disabled)")].filter((node) => node.getClientRects().length);
        const first = controls[0];
        const last = controls.at(-1);
        if (event.shiftKey && (document.activeElement === first || !controls.includes(document.activeElement))) { event.preventDefault(); last?.focus(); }
        else if (!event.shiftKey && (document.activeElement === last || !controls.includes(document.activeElement))) { event.preventDefault(); first?.focus(); }
        return;
      }
      if (event.key === "Tab") {
        const activeModal = [loaderModalBackdrop, telegramModal, luaDetail].find((node) => node && !node.classList.contains("hidden") && !node.classList.contains("closing"));
        if (activeModal) {
          trapModalTab(event, activeModal);
          return;
        }
      }
      if (event.key === "Escape") {
        if (window.cgsLocalCloud?.updateOpen?.()) {
          event.preventDefault();
          window.cgsLocalCloud.closeUpdate();
        } else if (updateDialogOpen()) {
          event.preventDefault();
          closeUpdateDialog();
        } else if (loaderModalBackdrop && !loaderModalBackdrop.classList.contains("hidden")) {
          closeLoaderUpdateModal();
        } else if (telegramModal && !telegramModal.classList.contains("hidden")) {
          closeTelegramHub();
        } else if (luaDetail && !luaDetail.classList.contains("hidden")) {
          closeLuaDetail();
        }
      }
    });

    const openChannelUrl = async (url) => {
      try { await call("open_external", { url }); }
      catch (error) { toast(errorText(error), "error"); }
    };

    $("#hub-channel-personal")?.addEventListener("click", () => openChannelUrl("https://t.me/crocodilehub2"));
    $("#hub-channel-fork")?.addEventListener("click", () => openChannelUrl("https://t.me/gde_sparki"));
    $("#hub-channel-community")?.addEventListener("click", () => openChannelUrl("https://t.me/piratestationn"));
    $("#hub-channel-discord")?.addEventListener("click", () => openChannelUrl("https://discord.gg/Vwp5DAnFG"));

    $("#open-personal-channel")?.addEventListener("click", () => openChannelUrl("https://t.me/crocodilehub2"));
    $("#open-fork-channel")?.addEventListener("click", () => openChannelUrl("https://t.me/gde_sparki"));
    $("#open-community-channel")?.addEventListener("click", () => openChannelUrl("https://t.me/piratestationn"));
    $("#window-minimize").addEventListener("click", () => call("minimize_window").catch(() => {}));
    $("#window-maximize").addEventListener("click", () => call("toggle_maximize_window").catch(() => {}));
    $("#window-close").addEventListener("click", () => call("close_window").catch(() => {}));
    $$(".accent").forEach((button) => button.addEventListener("click", () => applyAccent(button.dataset.accent)));

    $$(".svc-option").forEach((button) => {
      button.addEventListener("click", () => {
        applyManifestService(button.dataset.service);
        updateHubcapKeyStatus();
      });
      button.addEventListener("keydown", (event) => {
        if (event.key === "Enter" || event.key === " ") {
          event.preventDefault();
          applyManifestService(button.dataset.service);
          updateHubcapKeyStatus();
        }
      });
    });

    $$(".loader-option").forEach((button) => {
      button.addEventListener("click", () => applyLoaderSource(button.dataset.loaderSource));
      button.addEventListener("keydown", (event) => {
        if (event.key === "Enter" || event.key === " ") {
          event.preventDefault();
          applyLoaderSource(button.dataset.loaderSource);
        }
      });
    });

    $("#manifest-loader-apply-btn")?.addEventListener("click", (e) => applyLoaderToSteam(e.currentTarget));
    $("#settings-loader-apply-btn")?.addEventListener("click", (e) => applyLoaderToSteam(e.currentTarget));

    $("#manifest-loader-sync-btn")?.addEventListener("click", () => checkLoaderDllUpdates(true, true));
    $("#settings-loader-sync-btn")?.addEventListener("click", () => checkLoaderDllUpdates(true, true));

    $("#manifest-loader-test-btn")?.addEventListener("click", (e) => testLoaderUpdate(e.currentTarget));
    $("#settings-loader-test-btn")?.addEventListener("click", (e) => testLoaderUpdate(e.currentTarget));
    $("#test-loader-update-button")?.addEventListener("click", (e) => testLoaderUpdate(e.currentTarget));
    $("#loader-update-action")?.addEventListener("click", () => {
      if (state.lua.loaderUpdate?.updateAvailable) {
        promptLoaderUpdateModal(state.lua.loaderUpdate);
      } else {
        checkLoaderDllUpdates(true, true);
      }
    });

    $("#loader-modal-cancel")?.addEventListener("click", closeLoaderUpdateModal);
    loaderModalBackdrop?.addEventListener("click", (event) => {
      if (event.target === loaderModalBackdrop) closeLoaderUpdateModal();
    });

    $$("input[name='app-update-scope']").forEach((radio) => {
      radio.addEventListener("change", () => {
        $$(".loader-choice").forEach((choice) => {
          const input = choice.querySelector("input[name='app-update-scope']");
          choice.classList.toggle("active", Boolean(input?.checked));
        });
      });
    });
    $("#hubcap-key").addEventListener("input", (event) => {
      const input = event.currentTarget;
      state.lua.hubcapKey = input.value.trim();
      clearTimeout(secretSaveTimers.hubcap);
      secretSaveTimers.hubcap = setTimeout(() => saveApiSecret("hubcap", input).catch(() => {}), 500);
      clearTimeout(hubcapStatusTimer);
      hubcapStatusTimer = setTimeout(() => {
        hubcapStatusTimer = null;
        updateHubcapKeyStatus();
      }, 200);
      clearTimeout(hubcapKeyTimer);
      hubcapKeyTimer = setTimeout(() => {
        hubcapKeyTimer = null;
        refreshHubcapUsage();
      }, 650);
    });
    $("#hubcap-key-visibility")?.addEventListener("click", () => {
      const input = $("#hubcap-key");
      if (!input) return;
      const isPassword = input.type === "password";
      input.type = isPassword ? "text" : "password";
      $(".eye-show", "#hubcap-key-visibility")?.classList.toggle("hidden", isPassword);
      $(".eye-hide", "#hubcap-key-visibility")?.classList.toggle("hidden", !isPassword);
    });
    $("#hubcap-key-paste")?.addEventListener("click", async () => {
      try {
        const text = await navigator.clipboard.readText();
        if (text) {
          const input = $("#hubcap-key");
          input.value = text.trim();
          input.dispatchEvent(new Event("input", { bubbles: true }));
        }
      } catch (_) {}
    });
    $$('input[name="ryuu-key-source"]').forEach((input) => {
      input.addEventListener("change", () => {
        if (input.checked) applyRyuuKeySource(input.value);
      });
    });
    $("#ryuu-key")?.addEventListener("input", (event) => {
      state.lua.ryuuKey = event.currentTarget.value.trim();
      clearTimeout(secretSaveTimers.ryuu); secretSaveTimers.ryuu = setTimeout(() => saveApiSecret("ryuu", event.target).catch(() => {}), 500);
      updateRyuuKeyStatus();
    });
    $("#ryuu-key-visibility")?.addEventListener("click", () => {
      const input = $("#ryuu-key");
      if (!input) return;
      const isPassword = input.type === "password";
      input.type = isPassword ? "text" : "password";
      $(".eye-show", "#ryuu-key-visibility")?.classList.toggle("hidden", isPassword);
      $(".eye-hide", "#ryuu-key-visibility")?.classList.toggle("hidden", !isPassword);
    });
    $("#ryuu-key-paste")?.addEventListener("click", async () => {
      try {
        const text = await navigator.clipboard.readText();
        if (text) {
          const input = $("#ryuu-key");
          input.value = text.trim();
          input.dispatchEvent(new Event("input", { bubbles: true }));
        }
      } catch (_) {}
    });
    $("#check-update-button").addEventListener("click", () => checkForUpdates(true));
    $("#update-install-button")?.addEventListener("click", () => showUpdateDialog());
    $("#app-update-install").addEventListener("click", installAppUpdate);
    $("#app-update-defer").addEventListener("click", deferUpdate);
    $("#app-update-cancel").addEventListener("click", cancelAppUpdate);
    $("#app-update-close").addEventListener("click", closeUpdateDialog);
    $("#download-portable-button").addEventListener("click", () => openUpdateDownload("portable").catch((error) => toast(errorText(error), "error")));
    $("#download-installer-button").addEventListener("click", () => openUpdateDownload("installer").catch((error) => toast(errorText(error), "error")));

    const dropZone = $("#drop-zone");
    ["dragenter", "dragover"].forEach((name) => dropZone.addEventListener(name, (event) => { event.preventDefault(); dropZone.classList.add("dragover"); }));
    ["dragleave", "drop"].forEach((name) => dropZone.addEventListener(name, (event) => { event.preventDefault(); dropZone.classList.remove("dragover"); }));
    dropZone.addEventListener("drop", (event) => {
      const path = event.dataTransfer?.files?.[0]?.path;
      if (path) scanDirectory(path);
    });

    if (tauri?.event?.listen) {
      call("enable_file_drop").catch(() => {});
      const onDropPaths = (paths) => {
        // Перетаскивание файлов не запускает операции во время обновления программы
        if (state.updates.installing) return;
        const path = (paths || [])[0];
        if (!path) return;
        if ($("#view-lua").classList.contains("active")) {
          luaInstall(paths);
        } else if ($("#view-dlc").classList.contains("active")) {
          scanDlcDirectory(path);
        } else if ($("#view-optiscaler")?.classList.contains("active")) {
          window.dispatchEvent(new CustomEvent("cgs:optiscaler-drop", { detail: { paths } }));
        } else {
          switchView("fix");
          scanDirectory(path);
        }
      };
      tauri.event.listen("cgs-file-drop", (event) => onDropPaths(event.payload?.paths)).catch(() => {});
      tauri.event.listen("tauri://drag-drop", (event) => onDropPaths(event.payload?.paths)).catch(() => {});
      tauri.event.listen("tauri://drag-enter", () => {
        if ($("#view-lua")?.classList.contains("active")) luaDrop?.classList.add("dragover");
        else dropZone.classList.add("dragover");
      }).catch(() => {});
      tauri.event.listen("tauri://drag-leave", () => {
        dropZone.classList.remove("dragover");
        luaDrop?.classList.remove("dragover");
      }).catch(() => {});
      // Команды из системного трея: переход в раздел, проверка обновлений, работа со Steam и выход
      tauri.event.listen("cgs-tray-action", async (event) => {
        const action = String(event.payload || "");
        if (action.startsWith("nav:")) {
          const view = action.slice(4);
          if (viewMeta[view]) switchView(view);
        } else if (action === "check-updates") {
          switchView("settings");
          checkForUpdates(true);
        } else if (action === "steam-restarted") {
          toast("Steam перезапущен", "success");
        } else if (action === "steam-closed") {
          toast("Steam закрыт", "success");
        } else if (action === "confirm-quit") {
          const ok = await showModal(
            "Выйти из Eclipse Studio?",
            "Фоновый режим будет остановлен, и программа полностью закроется.",
            { confirm: true, confirmText: "Выйти", cancelText: "Отмена", symbol: "⏻" },
          );
          if (ok) call("exit_app").catch(() => {});
        }
      }).catch(() => {});
    }

    initTraySettings();
  }

  // Настройки фонового режима, поведения кликов и конструктора меню системного трея
  function initTraySettings() {
    const enabledEl = $("#tray-enabled");
    const customMenuEl = $("#tray-custom-menu");
    const hideIconEl = $("#tray-hide-icon");
    const closeEl = $("#tray-close-to-tray");
    const minimizeEl = $("#tray-minimize-to-tray");
    const startEl = $("#tray-start-minimized");
    const confirmQuitEl = $("#tray-confirm-quit");
    const leftClickEl = $("#tray-left-click");
    const tooltipModeEl = $("#tray-tooltip-mode");
    const tooltipTextEl = $("#tray-tooltip-text");
    const tooltipCustomRow = $("#tray-tooltip-custom-row");
    const separatorsEl = $("#tray-separators");
    const menuBuilder = $("#tray-menu-builder");
    const chipsWrap = $("#tray-menu-chips");
    const resetBtn = $("#tray-reset-menu");
    const exitBtn = $("#tray-exit-app");
    if (!enabledEl || !hideIconEl || !closeEl || !startEl) return;

    const DEFAULT_ORDER = [
      "show", "home", "fix", "saves", "dlc", "lua", "hypervisor", "files",
      "utilities", "optiscaler", "settings", "restartSteam", "closeSteam",
      "checkUpdates", "openDataDir", "quit",
    ];
    const DEFAULT_ENABLED = new Set([
      "show", "lua", "optiscaler", "saves", "hypervisor",
      "restartSteam", "checkUpdates", "quit",
    ]);
    const dependentRows = [
      "#tray-custom-menu-row", "#tray-hide-icon-row", "#tray-close-row", "#tray-minimize-row",
      "#tray-start-row", "#tray-confirm-quit-row", "#tray-click-row",
      "#tray-tooltip-row", "#tray-tooltip-custom-row", "#tray-separators-row",
    ].map((sel) => $(sel)).filter(Boolean);

    const applyOrder = (order) => {
      if (!chipsWrap || !Array.isArray(order)) return;
      const chipMap = new Map(
        [...chipsWrap.querySelectorAll(".ctx-chip")].map((el) => [el.dataset.trayChip, el]),
      );
      const seen = new Set();
      order.forEach((key) => {
        const el = chipMap.get(key);
        if (el && !seen.has(key)) { seen.add(key); chipsWrap.appendChild(el); }
      });
      DEFAULT_ORDER.forEach((key) => {
        const el = chipMap.get(key);
        if (el && !seen.has(key)) chipsWrap.appendChild(el);
      });
    };

    const syncDisabled = () => {
      const on = enabledEl.checked;
      const iconVisible = on && !hideIconEl.checked;
      [hideIconEl, closeEl, startEl].forEach((el) => { el.disabled = !on; });
      if (minimizeEl) minimizeEl.disabled = !on;
      if (customMenuEl) customMenuEl.disabled = !iconVisible;
      if (confirmQuitEl) confirmQuitEl.disabled = !iconVisible;
      if (leftClickEl) { leftClickEl.disabled = !iconVisible; window.cgsCustomSelect?.sync(leftClickEl); }
      if (tooltipModeEl) { tooltipModeEl.disabled = !iconVisible; window.cgsCustomSelect?.sync(tooltipModeEl); }
      if (tooltipTextEl) tooltipTextEl.disabled = !iconVisible;
      if (separatorsEl) separatorsEl.disabled = !iconVisible;
      if (tooltipCustomRow) {
        tooltipCustomRow.classList.toggle("hidden", tooltipModeEl?.value !== "custom");
      }
      dependentRows.forEach((row) => {
        const isIconOnly = [
          "tray-custom-menu-row", "tray-confirm-quit-row", "tray-click-row", "tray-tooltip-row",
          "tray-tooltip-custom-row", "tray-separators-row",
        ].includes(row.id);
        row.style.opacity = (isIconOnly ? iconVisible : on) ? "" : "0.48";
      });
      if (menuBuilder) {
        menuBuilder.style.opacity = iconVisible ? "" : "0.48";
        menuBuilder.style.pointerEvents = iconVisible ? "" : "none";
      }
    };

    const readSettings = () => {
      const menuItems = {};
      if (chipsWrap) {
        chipsWrap.querySelectorAll("input[data-tray-item]").forEach((cb) => {
          menuItems[cb.dataset.trayItem] = cb.checked;
        });
      }
      const menuOrder = chipsWrap
        ? [...chipsWrap.querySelectorAll(".ctx-chip")].map((el) => el.dataset.trayChip).filter(Boolean)
        : DEFAULT_ORDER;
      return {
        enabled: enabledEl.checked,
        hideTrayIcon: hideIconEl.checked,
        closeToTray: closeEl.checked,
        minimizeToTray: Boolean(minimizeEl?.checked),
        startMinimized: startEl.checked,
        leftClickAction: leftClickEl?.value || "show",
        tooltipMode: tooltipModeEl?.value || "default",
        tooltipText: (tooltipTextEl?.value || "").trim().slice(0, 120),
        confirmQuit: Boolean(confirmQuitEl?.checked),
        separators: separatorsEl ? separatorsEl.checked : true,
        customMenu: customMenuEl ? customMenuEl.checked : true,
        menuItems,
        menuOrder,
      };
    };

    const applyFromBackend = async () => {
      if (!invoke) { syncDisabled(); return; }
      try {
        const cfg = await call("tray_get_settings");
        if (cfg && typeof cfg === "object") {
          enabledEl.checked = !!cfg.enabled;
          hideIconEl.checked = !!cfg.hideTrayIcon;
          closeEl.checked = !!cfg.closeToTray;
          if (minimizeEl) minimizeEl.checked = !!cfg.minimizeToTray;
          startEl.checked = !!cfg.startMinimized;
          if (confirmQuitEl) confirmQuitEl.checked = !!cfg.confirmQuit;
          if (leftClickEl) leftClickEl.value = cfg.leftClickAction || "show";
          if (tooltipModeEl) tooltipModeEl.value = cfg.tooltipMode || "default";
          if (tooltipTextEl) tooltipTextEl.value = cfg.tooltipText || "";
          if (separatorsEl) separatorsEl.checked = cfg.separators !== false;
          if (customMenuEl) customMenuEl.checked = cfg.customMenu !== false;
          if (Array.isArray(cfg.menuOrder)) applyOrder(cfg.menuOrder);
          if (cfg.menuItems && chipsWrap) {
            chipsWrap.querySelectorAll("input[data-tray-item]").forEach((cb) => {
              const key = cb.dataset.trayItem;
              cb.checked = Object.prototype.hasOwnProperty.call(cfg.menuItems, key)
                ? !!cfg.menuItems[key]
                : DEFAULT_ENABLED.has(key);
            });
          }
        }
      } catch (_) {}
      syncDisabled();
    };

    let tooltipTimer = null;
    const save = async (changed) => {
      syncDisabled();
      if (!invoke) return;
      const next = readSettings();
      try {
        await call("tray_set_settings", { settings: next });
        if (changed === "enabled") {
          toast(next.enabled ? "Фоновый режим включён" : "Фоновый режим отключён", "success");
        } else if (changed === "hideIcon") {
          toast(next.hideTrayIcon ? "Значок в трее скрыт — открывайте студию мгновенно через ярлык" : "Значок в системном трее показан", "success");
        } else if (changed === "close") {
          toast(next.closeToTray ? "Кнопка × теперь сворачивает студию в фон" : "Кнопка × теперь полностью закрывает студию", "success");
        } else if (changed === "minimize") {
          toast(next.minimizeToTray ? "Кнопка − теперь сворачивает студию в трей" : "Кнопка − теперь сворачивает в панель задач", "success");
        } else if (changed === "start") {
          toast(next.startMinimized ? "Студия будет запускаться свёрнутой в фон" : "Запуск в обычном окне", "success");
        } else if (changed === "menu") {
          toast("Меню трея обновлено", "success");
        } else if (changed === "customMenu") {
          toast(next.customMenu ? "Включено современное меню трея" : "Включено стандартное меню Windows", "success");
        }
      } catch (error) {
        toast(errorText(error), "error");
        applyFromBackend();
      }
    };

    enabledEl.addEventListener("change", () => save("enabled"));
    customMenuEl?.addEventListener("change", () => save("customMenu"));
    hideIconEl.addEventListener("change", () => save("hideIcon"));
    closeEl.addEventListener("change", () => save("close"));
    minimizeEl?.addEventListener("change", () => save("minimize"));
    startEl.addEventListener("change", () => save("start"));
    confirmQuitEl?.addEventListener("change", () => save("confirmQuit"));
    leftClickEl?.addEventListener("change", () => save("leftClick"));
    tooltipModeEl?.addEventListener("change", () => save("tooltipMode"));
    separatorsEl?.addEventListener("change", () => save("menu"));
    tooltipTextEl?.addEventListener("input", () => {
      clearTimeout(tooltipTimer);
      tooltipTimer = setTimeout(() => save("tooltipText"), 450);
    });

    if (chipsWrap) {
      chipsWrap.addEventListener("change", (e) => {
        if (e.target.matches("input[data-tray-item]")) save("menu");
      });
      let draggedChip = null;
      chipsWrap.addEventListener("dragstart", (e) => {
        const chip = e.target.closest(".ctx-chip");
        if (!chip) return;
        draggedChip = chip;
        chip.classList.add("dragging");
        e.dataTransfer?.setData("text/plain", chip.dataset.trayChip || "");
      });
      chipsWrap.addEventListener("dragend", () => {
        draggedChip?.classList.remove("dragging");
        draggedChip = null;
        chipsWrap.querySelectorAll(".drag-over").forEach((el) => el.classList.remove("drag-over"));
      });
      chipsWrap.addEventListener("dragover", (e) => {
        if (!draggedChip) return;
        const target = e.target.closest(".ctx-chip");
        if (!target || target === draggedChip) return;
        e.preventDefault();
        chipsWrap.querySelectorAll(".drag-over").forEach((el) => el.classList.remove("drag-over"));
        target.classList.add("drag-over");
      });
      chipsWrap.addEventListener("drop", (e) => {
        if (!draggedChip) return;
        const target = e.target.closest(".ctx-chip");
        if (!target || target === draggedChip) return;
        e.preventDefault();
        target.classList.remove("drag-over");
        const rect = target.getBoundingClientRect();
        const after = e.clientY > rect.top + rect.height / 2 || e.clientX > rect.left + rect.width / 2;
        if (after) target.after(draggedChip);
        else target.before(draggedChip);
        save("menu");
      });
    }

    resetBtn?.addEventListener("click", () => {
      applyOrder(DEFAULT_ORDER);
      chipsWrap?.querySelectorAll("input[data-tray-item]").forEach((cb) => {
        cb.checked = DEFAULT_ENABLED.has(cb.dataset.trayItem);
      });
      save("menu");
    });

    window.addEventListener("cgs:language-changed", () => {
      if (invoke) call("tray_refresh").catch(() => {});
    });

    if (exitBtn) exitBtn.addEventListener("click", () => call("exit_app").catch(() => {}));
    applyFromBackend();
  }

  async function boot() {
    bindEvents();
    try {
      if (await call("perf_mode_enabled")) window.cgsPerf?.setEnabled(true);
    } catch (_) {
    }
    // Сигнал здоровья после обновления и счётчик откладываний — до фоновой проверки версий
    // Проверка обновлений не мешает первому кадру: запускаем в простое
    const startUpdateCheck = () => {
      state.updates.ready = initUpdates().catch(() => {});
    };
    if ("requestIdleCallback" in window) requestIdleCallback(startUpdateCheck, { timeout: 1500 });
    else setTimeout(startUpdateCheck, 400);
    applyAccent(window.cgsStorage.getItem("accent") || "white");
    // Состояние Manifest восстанавливаем до switchView: первый запрос статуса уже знает путь Steam
    const lastPath = window.cgsStorage.getItem("lastGamePath");
    if (lastPath) $("#game-path").value = lastPath;
    state.lua.steamPath = window.cgsStorage.getItem("luaSteamPath") || "";
    state.lua.service = window.cgsStorage.getItem("manifestService") === "hubcap" ? "hubcap" : "ryuu";
    state.lua.hubcapKey = window.cgsStorage.isSecretConfigured("hubcap") ? "stored" : "";
    state.lua.ryuuKey = window.cgsStorage.isSecretConfigured("ryuu") ? "stored" : "";
    const savedRyuuKeySource = window.cgsStorage.getItem("ryuuKeySource");
    applyRyuuKeySource(["crocodile", "custom"].includes(savedRyuuKeySource)
      ? savedRyuuKeySource
      : state.lua.ryuuKey ? "custom" : "crocodile");
    applyManifestService(state.lua.service);
    $("#hubcap-key").value = ""; $("#hubcap-key").placeholder = state.lua.hubcapKey ? "Ключ сохранён в Windows. Введите новый для замены" : "API-ключ HubCap";
    if ($("#ryuu-key")) { $("#ryuu-key").value = ""; $("#ryuu-key").placeholder = state.lua.ryuuKey ? "Ключ сохранён в Windows. Введите новый для замены" : "API-ключ Ryuu"; }
    updateHubcapKeyStatus();
    updateRyuuKeyStatus();
    renderLoaderInfo();
    // Раздел при запуске: ?view= в адресе важнее настройки «Открывать при запуске»
    const requestedView = new URLSearchParams(window.location.search).get("view");
    const start = requestedView && viewMeta[requestedView] ? { view: requestedView, tab: "" }
      : window.cgsHome?.startTarget?.(Object.keys(viewMeta)) || { view: "home", tab: "" };
    switchView(viewMeta[start.view] ? start.view : "home");
    if (start.tab) $(`[data-hv-tab="${start.tab}"]`)?.click();
    updateAboutInfo();
    log(`Eclipse Studio ${state.version} инициализирован`, "system");
    log(invoke ? "Все компоненты готовы к работе" : "Запустите установленное приложение", invoke ? "success" : "error");

    call("show_window").catch(() => {});

    if (window.cgsStorage.getItem("cgs-splash") === "0") {
      try {
        window.cgsAudio?.playStartup();
      } catch (_) {}
    }

    // Фоновые задачи — после заставки, чтобы не тормозить интерфейс
    let idleTasksStarted = false;
    function scheduleIdleTasks() {
      if (idleTasksStarted) return;
      idleTasksStarted = true;
      const hubcapActive = () => state.lua.service === "hubcap" && Boolean(state.lua.hubcapKey.trim());
      if (hubcapActive()) refreshHubcapUsage();
      if (invoke) checkForUpdates(false);
      clearInterval(hubcapUsageTimer);
      hubcapUsageTimer = setInterval(() => {
        if (hubcapActive() && !document.hidden) refreshHubcapUsage();
      }, 30_000);
      const stopHubcapTimer = () => {
        clearInterval(hubcapUsageTimer);
        hubcapUsageTimer = null;
      };
      window.addEventListener("pagehide", stopHubcapTimer, { once: true });
      window.addEventListener("beforeunload", stopHubcapTimer, { once: true });
      // Вместо постоянного 4-секундного опроса обновляем статус плагина при возврате фокуса окна
      let lastFocusRefresh = 0;
      document.addEventListener("visibilitychange", () => {
        if (document.hidden || !$("#view-lua")?.classList.contains("active")) return;
        const now = Date.now();
        if (now - lastFocusRefresh < 15_000) return;
        lastFocusRefresh = now;
        refreshMillenniumStatus();
      });
    }

    const splashEl = document.getElementById("app-splash");
    if (!splashEl || splashEl.classList.contains("hidden") || window.cgsStorage.getItem("cgs-splash") === "0") {
      setTimeout(scheduleIdleTasks, 600);
    } else {
      window.addEventListener("splash-finished", () => {
        setTimeout(scheduleIdleTasks, 800);
      }, { once: true });
      setTimeout(scheduleIdleTasks, 5500);
    }
  }

  window.cgsOpenGame = path => { switchView("fix"); $("#game-path").value = path; scanDirectory(path); };
  // Тихая загрузка библиотек Manifest и Steam для быстрого поиска
  window.cgsLibrary = {
    manifest: () => state.lua.loaded ? state.lua.games.map((game) => ({ appid: String(game.appid), name: state.lua.names[game.appid] || "" })) : null,
    steam: () => state.dlc.libraryScanned ? state.dlc.games.map((game) => ({ ...game })) : null,
    async loadManifest(known = {}) {
      const status = await call("luatools_status", { steamPath: state.lua.steamPath || null, includeExternal: state.lua.showExternal });
      const ids = (status?.games || []).map((game) => String(game.appid));
      const missing = ids.filter((appid) => !state.lua.names[appid] && !known[appid]);
      if (missing.length) {
        const names = await call("luatools_names", { appids: missing.map(Number) }).catch(() => null);
        if (names) Object.assign(state.lua.names, names);
      }
      return ids.map((appid) => ({ appid, name: state.lua.names[appid] || known[appid] || "" }));
    },
    async loadSteam() {
      const result = await call("scan_installed_steam_games", { steamPath: state.lua.steamPath || null, libraryPath: state.dlc.extraLibrary || null });
      return (result?.games || []).map((game) => ({ ...game }));
    },
    openManifest(appid) {
      switchView("lua");
      luaOpenDetail(String(appid));
    },
    openSteam(game) {
      if (!game?.gameDir || state.dlc.scanning || state.dlc.libraryScanning || state.dlc.operating) return false;
      switchView("dlc");
      scanDlcDirectory(game.gameDir, game);
      return true;
    },
  };
  if (window.cgsModulesLoading) window.addEventListener("cgs:modules-loaded", boot, {once:true});
  else if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", boot, { once: true }); else boot();
})();
