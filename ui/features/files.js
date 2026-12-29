(() => {
  "use strict";

  // files — Crack Vault: каталог, поиск, загрузка и установка в 1 клик
  const invoke = window.cgsApi?.invoke;
  const listen = window.__TAURI__?.event?.listen;
  const $ = (selector, root = document) => root.querySelector(selector);
  const PAGE_SIZE = 12;

  const DOWNLOAD_DIR_KEY = "filesDownloadDir";
  const AUTO_INSTALL_KEY = "filesAutoInstall";
  const VIEW_MODE_KEY = "filesViewMode";
  const PAUSED_KEY = "filesPausedDownloads";
  const SORT_MODE_KEY = "filesSortMode";
  const CRACKER_GROUP_KEY = "filesCrackerGroup";
  const state = {
    files: [],
    page: 1,
    query: "",
    loaded: false,
    loading: false,
    refreshing: false,
    cached: false,
    error: "",
    progress: new Map(readPaused().map(entry => [entry.url, { ...entry, paused: true, resumable: true, status: "Приостановлено" }])),
    downloads: new Map(),
    // Подтверждение только для текущего посещения, а не проверка файлов на диске
    installed: new Map(),
    autoInstall: readAutoInstall(),
    pinnedCollapsed: readPinnedCollapsed(),
    viewMode: readViewMode(),
    sort: readSortMode(),
    group: readCrackerGroup(),
  };

  let defaultDownloadDir = "";
  let catalogActive = false;

  function readPaused() { try { const value = JSON.parse(window.cgsStorage.getItem(PAUSED_KEY) || "[]"); return Array.isArray(value) ? value : []; } catch (_) { return []; } }
  function rememberDownload(item, targetDir) {
    const list = readPaused().filter(entry => entry.url !== item.url);
    list.push({ url: item.url, suggestedName: fileNameFromUrl(item.url), targetDir: targetDir || null, percent: state.progress.get(item.url)?.percent || 0 });
    window.cgsStorage.setItem(PAUSED_KEY, JSON.stringify(list));
  }
  function forgetDownload(url) { window.cgsStorage.setItem(PAUSED_KEY, JSON.stringify(readPaused().filter(entry => entry.url !== url))); }
  function downloadFailed(item, error) {
    const message = String(error); const previous = state.progress.get(item.url) || {};
    if (message.includes("приостановлена") || (previous.resumable && !message.includes("отменена"))) {
      state.progress.set(item.url, { ...previous, paused: true, cancelling: false, status: "Можно продолжить" });
      rememberDownload(item, previous.targetDir);
    } else { state.progress.delete(item.url); forgetDownload(item.url); }
    render();
    $("#files-status").textContent = message.includes("приостановлена") ? "Пауза: сегменты сохранены. Продолжить можно и после перезапуска." : message.includes("отменена") ? "Загрузка отменена, временные сегменты удалены" : "Загрузка не завершена: " + message;
  }
  async function pauseDownload(item) {
    try { await invoke("files_pause_download", { url: item.url }); }
    catch (error) { $("#files-status").textContent = String(error); }
  }
  function installationComplete(item, gameDir, result) {
    state.progress.delete(item.url);
    if (result?.success !== true || result?.status === "partial" || result?.skipped?.length) {
      state.installed.delete(item.url); render();
      const message = ["Выполнено частично или с ошибкой. Архив и оригиналы сохранены.", result?.message, ...(result?.skipped || [])].filter(Boolean).join("\n");
      $("#files-status").textContent = message; notify(message, true); return false;
    }
    state.downloads.delete(item.url); state.installed.set(item.url, { gameDir, result });
    render(); showSuccessState(item.url); return true;
  }

  function readViewMode() {
    try {
      const mode = window.cgsStorage.getItem(VIEW_MODE_KEY);
      // Без сохранённого выбора каталог открывается списком-таблицей, как в дизайне; выбор пользователя не меняется
      return mode === "grid" ? "grid" : "list";
    } catch (_) {
      return "list";
    }
  }

  function setViewMode(mode) {
    const valid = mode === "list" ? "list" : "grid";
    state.viewMode = valid;
    try { window.cgsStorage.setItem(VIEW_MODE_KEY, valid); } catch (_) {}
    applyViewMode();
  }

  function applyViewMode() {
    const catalog = $(".files-catalog");
    if (!catalog) return;
    const isList = state.viewMode === "list";
    catalog.classList.toggle("view-list", isList);

    document.querySelectorAll("#view-files .files-view-btn").forEach((btn) => {
      const active = btn.dataset.mode === state.viewMode;
      btn.classList.toggle("active", active);
      btn.setAttribute("aria-pressed", String(active));
    });
  }

  function clearInstallationFeedback() {
    if (!state.installed.size) return;
    state.installed.clear();
    render();
  }

  function readAutoInstall() {
    try {
      const val = window.cgsStorage.getItem(AUTO_INSTALL_KEY);
      return val === null ? true : val !== "false";
    } catch (_) {
      return true;
    }
  }

  function readDownloadDir() {
    try { return (window.cgsStorage.getItem(DOWNLOAD_DIR_KEY) || "").trim(); } catch (_) { return ""; }
  }

  function folderName(path) {
    const parts = String(path).split(/[\\/]+/).filter(Boolean);
    return parts[parts.length - 1] || path;
  }

  function notify(message, error = false) {
    const stack = document.getElementById("toast-stack");
    if (!stack) return;
    const toast = document.createElement("div");
    toast.className = `toast ${error ? "error" : "success"}`;
    toast.textContent = message;
    stack.append(toast);
    setTimeout(() => {
      toast.classList.add("closing");
      setTimeout(() => toast.remove(), 290);
    }, 3200);
  }

  function notifyCrackSuccess(message = "Кряк установлен успешно!") {
    const stack = document.getElementById("toast-stack");
    if (!stack) return;
    const toast = document.createElement("div");
    toast.className = "toast toast-crack-success";
    toast.innerHTML = `
      <div class="toast-success-icon-wrap">
        <svg viewBox="0 0 28 28" class="toast-checkmark-svg">
          <circle class="toast-checkmark-circle" cx="14" cy="14" r="12" fill="none" />
          <path class="toast-checkmark-check" d="M8.5 14.5 L12.2 18.2 L19.8 10.2" fill="none" stroke-linecap="round" stroke-linejoin="round" />
        </svg>
      </div>
      <div class="toast-success-content">
        <strong class="toast-success-title">${escapeHtml(message)}</strong>
      </div>
      <div class="toast-progress-bar"></div>
    `;
    stack.append(toast);

    let closed = false;
    const dismiss = () => {
      if (closed) return;
      closed = true;
      toast.classList.add("closing");
      setTimeout(() => toast.remove(), 360);
    };

    toast.addEventListener("click", dismiss);
    setTimeout(dismiss, 3200);
  }

  const isMissingCommand = (error) => /command\s+\S+\s+not\s+found/i.test(String(error));
  let backendWarningShown = false;

  function warnOutdatedBackend() {
    if (backendWarningShown) return;
    backendWarningShown = true;
    notify("Бэкенд программы устарел: пересоберите её вместе с папкой src-tauri из архива", true);
  }

  function sameFolder(filePath, folder) {
    const normalize = (value) => String(value || "").replace(/[\\/]+/g, "\\").replace(/\\$/, "").toLowerCase();
    const file = normalize(filePath);
    const dir = normalize(folder);
    return Boolean(dir) && file.startsWith(`${dir}\\`);
  }

  function parentFolder(path) {
    const value = String(path || "");
    const index = Math.max(value.lastIndexOf("\\"), value.lastIndexOf("/"));
    return index > 0 ? value.slice(0, index) : "";
  }

  function renderDownloadDir() {
    const custom = readDownloadDir();
    const path = custom || defaultDownloadDir;
    const pathNode = $("#download-dir-path");
    if (!pathNode) return;
    $("#download-dir-kind").textContent = custom ? "Своя папка" : "По умолчанию";
    pathNode.textContent = path || "Папка «Загрузки»";
    pathNode.title = path;
    $("#download-dir-reset").classList.toggle("hidden", !custom);
  }

  async function pickDownloadDir() {
    if (!invoke) return;
    const button = $("#download-dir-pick");
    button.disabled = true;
    try {
      let path;
      try {
        path = await invoke("files_pick_download_dir");
      } catch (error) {
        if (!isMissingCommand(error)) throw error;
        path = await invoke("pick_game_directory");
      }
      if (path) {
        try { window.cgsStorage.setItem(DOWNLOAD_DIR_KEY, path); } catch (_) {}
        renderDownloadDir();
        notify("Папка загрузки сохранена");
      }
    } catch (error) {
      notify(String(error), true);
    } finally {
      button.disabled = false;
    }
  }

  function resetDownloadDir() {
    try { window.cgsStorage.removeItem(DOWNLOAD_DIR_KEY); } catch (_) {}
    renderDownloadDir();
    notify("Папка загрузки сброшена");
  }

  async function openDownloadDir() {
    if (!invoke) return;
    try {
      await invoke("files_open_download_dir", { path: readDownloadDir() || null });
    } catch (error) {
      if (!isMissingCommand(error)) { notify(String(error), true); return; }
      const last = [...state.downloads.values()].pop();
      if (last?.path) {
        try { await invoke("files_reveal", { path: last.path }); return; } catch (_) {}
      }
      warnOutdatedBackend();
    }
  }

  async function initDownloadDir() {
    $("#download-dir-pick")?.addEventListener("click", pickDownloadDir);
    $("#download-dir-reset")?.addEventListener("click", resetDownloadDir);
    $("#download-dir-open")?.addEventListener("click", openDownloadDir);
    const autoInstallBox = $("#files-auto-install");
    if (autoInstallBox) {
      autoInstallBox.checked = state.autoInstall;
      autoInstallBox.addEventListener("change", () => {
        state.autoInstall = autoInstallBox.checked;
        try { window.cgsStorage.setItem(AUTO_INSTALL_KEY, state.autoInstall ? "true" : "false"); } catch (_) {}
        render();
      });
    }
    renderDownloadDir();
    if (invoke) {
      try { defaultDownloadDir = await invoke("files_default_download_dir"); }
      catch (error) { if (isMissingCommand(error)) defaultDownloadDir = ""; }
      renderDownloadDir();
    }
  }

  function readPinnedCollapsed() {
    try { return window.cgsStorage.getItem("filesPinnedCollapsed") === "1"; } catch (_) { return false; }
  }

  function applyPinnedCollapsed() {
    const isEn = window.cgsI18n?.language === "en";
    const collapsed = state.pinnedCollapsed;
    $("#files-featured")?.classList.toggle("collapsed", collapsed);
    $("#files-featured-toggle")?.setAttribute("aria-expanded", String(!collapsed));
    const label = $("#files-featured-label");
    if (label) label.textContent = collapsed ? (isEn ? "Show" : "Показать") : (isEn ? "Hide" : "Скрыть");
  }

  function togglePinned() {
    state.pinnedCollapsed = !state.pinnedCollapsed;
    try { window.cgsStorage.setItem("filesPinnedCollapsed", state.pinnedCollapsed ? "1" : "0"); } catch (_) {}
    applyPinnedCollapsed();
  }

  function escapeHtml(value) {
    return String(value ?? "")
      .replaceAll("&", "&amp;")
      .replaceAll("<", "&lt;")
      .replaceAll(">", "&gt;")
      .replaceAll('"', "&quot;")
      .replaceAll("'", "&#039;");
  }


  function readSortMode() {
    try {
      const mode = window.cgsStorage?.getItem(SORT_MODE_KEY);
      return ["default", "new", "old", "name", "cracker"].includes(mode) ? mode : "default";
    } catch (_) {
      return "default";
    }
  }

  function readCrackerGroup() {
    try {
      return (window.cgsStorage?.getItem(CRACKER_GROUP_KEY) || "").trim();
    } catch (_) {
      return "";
    }
  }

  function setSortMode(mode) {
    state.sort = ["default", "new", "old", "name", "cracker"].includes(mode) ? mode : "default";
    try { window.cgsStorage?.setItem(SORT_MODE_KEY, state.sort); } catch (_) {}
    state.page = 1;
    syncSortUi();
    render();
  }

  function setCrackerGroup(group) {
    state.group = String(group || "").trim();
    try { window.cgsStorage?.setItem(CRACKER_GROUP_KEY, state.group); } catch (_) {}
    state.page = 1;
    syncSortUi();
    render();
  }

  function parseCrackerGroup(file) {
    const base = String(file || "").replace(/(\.(rar|zip|7z|exe|dll|tar|gz))+$/i, "");
    const parts = base.split("-");
    const service = /^(crack\.?fix|fix|hotfix|v?\d+(\.\d+)*)$/i;
    while (parts.length > 2 && service.test(parts[parts.length - 1])) parts.pop();
    let group = parts.length > 1 ? parts[parts.length - 1] : "";
    if (!group) group = (base.match(/_([A-Z][A-Z0-9]{2,})$/) || [])[1] || "";
    group = group.replace(/\.\d+$/, "").trim();
    if (service.test(group)) return "";
    return /^\p{L}[\p{L}\p{N}._]{1,23}$/u.test(group) ? group : "";
  }

  function parseBuildNumber(build) {
    const match = String(build || "").match(/\d{6,}/);
    return match ? Number(match[0]) : 0;
  }

  function normalizeCrackerGroups(files) {
    const counts = new Map();
    files.forEach((f) => {
      if (f.group) counts.set(f.group, (counts.get(f.group) || 0) + 1);
    });
    const names = [...counts.keys()].sort((a, b) => counts.get(b) - counts.get(a));
    const canon = new Map();
    names.forEach((n, i) => {
      const low = n.toLowerCase();
      const main = names.slice(0, i).find((m) => m.toLowerCase() === low);
      canon.set(n, main ? canon.get(main) : n);
    });
    files.forEach((f) => {
      if (f.group) f.group = canon.get(f.group) || f.group;
    });
  }

  function enrichFiles(list) {
    list.forEach((f, idx) => {
      f.idx = idx;
      f.file = fileNameFromUrl(f.url);
      f.group = parseCrackerGroup(f.file);
      f.bnum = parseBuildNumber(f.build);
    });
    normalizeCrackerGroups(list);
  }

  const collator = new Intl.Collator("ru-RU", { numeric: true, sensitivity: "base", ignorePunctuation: true });

  const SORT_COMPARATORS = {
    default: (a, b) => a.idx - b.idx,
    new: (a, b) => {
      if (a.bnum && b.bnum) return (b.bnum - a.bnum) || (b.idx - a.idx);
      if (a.bnum || b.bnum) return a.bnum ? -1 : 1;
      return b.idx - a.idx;
    },
    old: (a, b) => {
      if (a.bnum && b.bnum) return (a.bnum - b.bnum) || (a.idx - b.idx);
      if (a.bnum || b.bnum) return a.bnum ? -1 : 1;
      return a.idx - b.idx;
    },
    name: (a, b) => collator.compare(a.name, b.name) || (a.idx - b.idx),
    cracker: (a, b) => (!a.group - !b.group) || collator.compare(a.group, b.group) || collator.compare(a.name, b.name) || (a.idx - b.idx),
  };

  const SORT_LABELS = {
    default: "По умолчанию",
    new: "Сначала новые",
    old: "Сначала старые",
    name: "По названию",
    cracker: "По взломщику",
  };

  const SORT_LABELS_EN = {
    default: "Default",
    new: "Newest first",
    old: "Oldest first",
    name: "By name",
    cracker: "By cracker",
  };

  function syncSortUi() {
    const isEn = window.cgsI18n?.language === "en";
    const label = $("#files-sort-label");
    if (label) {
      const labels = isEn ? SORT_LABELS_EN : SORT_LABELS;
      label.textContent = labels[state.sort] || (isEn ? "Default" : "По умолчанию");
    }

    const groupChip = $("#files-sort-group");
    if (groupChip) {
      if (state.group) {
        groupChip.textContent = state.group;
        groupChip.hidden = false;
      } else {
        groupChip.hidden = true;
      }
    }

    document.querySelectorAll(".files-sort-item[data-sort]").forEach((btn) => {
      const active = btn.dataset.sort === state.sort;
      btn.classList.toggle("active", active);
      btn.setAttribute("aria-checked", String(active));
    });

    const crackerSec = $("#files-cracker-sec");
    const crackerList = $("#files-cracker-list");
    if (crackerSec && crackerList) {
      const counts = new Map();
      state.files.forEach((f) => {
        if (!isFeatured(f) && f.group) {
          counts.set(f.group, (counts.get(f.group) || 0) + 1);
        }
      });

      if (counts.size > 0) {
        crackerSec.hidden = false;
        const sortedGroups = [...counts.entries()].sort((a, b) => b[1] - a[1]);
        const allText = isEn ? "All crackers" : "Все взломщики";
        const allItem = `<button type="button" class="files-sort-item ${!state.group ? "active" : ""}" role="menuitemradio" aria-checked="${String(!state.group)}" data-group=""><span>${allText}</span></button>`;
        const groupItems = sortedGroups.map(([grp, count]) => {
          const active = state.group === grp;
          return `<button type="button" class="files-sort-item ${active ? "active" : ""}" role="menuitemradio" aria-checked="${String(active)}" data-group="${escapeHtml(grp)}"><span>${escapeHtml(grp)}</span><b>${count}</b></button>`;
        }).join("");
        crackerList.innerHTML = allItem + groupItems;
      } else {
        crackerSec.hidden = true;
      }
    }
  }

  function initSortMenu() {
    const sortWrap = $("#files-sort");
    const sortBtn = $("#files-sort-btn");
    const sortMenu = $("#files-sort-menu");
    if (!sortWrap || !sortBtn || !sortMenu) return;

    let menuOpen = false;
    const openMenu = () => {
      if (menuOpen) return;
      menuOpen = true;
      syncSortUi();
      sortMenu.hidden = false;
      sortWrap.classList.add("open");
      sortBtn.setAttribute("aria-expanded", "true");
    };

    const closeMenu = (restoreFocus) => {
      if (!menuOpen) return;
      menuOpen = false;
      sortWrap.classList.remove("open");
      sortBtn.setAttribute("aria-expanded", "false");
      sortMenu.hidden = true;
      if (restoreFocus) sortBtn.focus();
    };

    sortBtn.addEventListener("click", () => (menuOpen ? closeMenu(false) : openMenu()));
    sortBtn.addEventListener("keydown", (e) => {
      if (e.key === "ArrowDown" || e.key === "ArrowUp") { e.preventDefault(); openMenu(); }
      else if (e.key === "Escape") closeMenu(false);
    });

    document.addEventListener("pointerdown", (e) => {
      if (sortWrap && !sortWrap.contains(e.target)) closeMenu(false);
    });

    sortMenu.addEventListener("click", (e) => {
      const item = e.target.closest(".files-sort-item");
      if (!item) return;
      if ("sort" in item.dataset) {
        setSortMode(item.dataset.sort);
      } else if ("group" in item.dataset) {
        setCrackerGroup(item.dataset.group);
      }
      closeMenu(true);
    });
  }
  function filteredFiles() {
    const query = state.query.trim().toLocaleLowerCase("ru-RU");
    let result = state.files.filter((item) => {
      if (isFeatured(item)) return false;
      if (state.group && item.group !== state.group) return false;
      return !query || `${item.name} ${item.build}`.toLocaleLowerCase("ru-RU").includes(query);
    });
    const cmp = SORT_COMPARATORS[state.sort] || SORT_COMPARATORS.default;
    return result.slice().sort(cmp);
  }

  function isFeatured(item) {
    return item?.pinned === true;
  }

  function isStudio(item) {
    const name = String(item?.name || "").toLowerCase().trim();
    const url = String(item?.url || "").toLowerCase();
    return name.includes("studio") || name.includes("студи") || url.includes("studio");
  }

  function formatBuild(build) {
    const raw = String(build || "").trim();
    const isEn = window.cgsI18n?.language === "en";
    if (!raw) return isEn ? "Not specified" : "Не указан";

    if (/^place in the game'?s root directory$/i.test(raw)) {
      return isEn ? "Place in the game's root directory" : "Поместить в корневую папку игры";
    }

    if (!isEn) {
      let localized = raw;
      localized = localized.replace(/,?\s*CRACK\s*FIX\b/gi, ", фикс кряка");
      localized = localized.replace(/,?\s*EA\s*BUILD\s*ONLY\b/gi, ", только для EA");
      localized = localized.replace(/,?\s*(?:ONLY\s*UBISOFT|UBISOFT\s*ONLY)\b/gi, ", только для Ubisoft");
      return localized;
    } else {
      let localized = raw;
      if (/СКАЧАЙТЕ ЧЕРЕЗ СТИМ МАНИФЕСТ ИГРУ/i.test(localized)) {
        localized = localized.replace(/СКАЧАЙТЕ ЧЕРЕЗ СТИМ МАНИФЕСТ ИГРУ И УДАЛИТЕ steam_api64\.dll и ЗАКИНЬТЕ КРЯК/gi, "Download via Steam manifest, remove steam_api64.dll and apply crack");
      }
      if (/^Build ХЗ$/i.test(localized)) {
        localized = "Build Unknown";
      }
      return localized;
    }
  }

  function featuredFiles() {
    return state.files.filter(isFeatured);
  }

  function fileNameFromUrl(url) {
    try {
      return decodeURIComponent(new URL(url).pathname.split("/").filter(Boolean).pop() || "Архив");
    } catch (_) {
      return "Архив";
    }
  }

  function pageNumbers(current, total) {
    if (total <= 5) return Array.from({ length: total }, (_, index) => index + 1);
    let start = Math.max(1, current - 2);
    let end = Math.min(total, start + 4);
    start = Math.max(1, end - 4);
    return Array.from({ length: end - start + 1 }, (_, index) => start + index);
  }

  function showSuccessState(url) {
    const isEn = window.cgsI18n?.language === "en";
    const successMsg = isEn ? "Crack installed successfully!" : "Кряк установлен успешно!";
    notifyCrackSuccess(successMsg);
    const status = $("#files-status");
    if (status) {
      status.innerHTML = `<span class="files-status-dot"></span> ${escapeHtml(successMsg)}`;
    }
    const card = document.querySelector(`[data-card-url="${CSS.escape(url)}"]`);
    if (card) {
      card.classList.remove("crack-install-success");
      void card.offsetWidth;
      card.classList.add("crack-install-success");

      const reinstallBtn = card.querySelector('[data-files-action="reinstall"]');
      if (reinstallBtn) {
        reinstallBtn.classList.add("file-success-burst");
        reinstallBtn.innerHTML = `<svg viewBox="0 0 16 16" style="width:13px;height:13px;stroke-width:2.2;fill:none;stroke:#2ed573;vertical-align:-1px"><polyline points="13 4 6 11 3 8"/></svg> <span>${escapeHtml(successMsg)}</span>`;
        setTimeout(() => {
          if (!reinstallBtn.isConnected) return;
          reinstallBtn.classList.add("btn-text-fading");
          setTimeout(() => {
            if (!reinstallBtn.isConnected) return;
            reinstallBtn.classList.remove("file-success-burst", "btn-text-fading");
            reinstallBtn.innerHTML = `<svg viewBox="0 0 24 24" style="width:13px;height:13px;stroke-width:2;fill:none;stroke:currentColor;vertical-align:-1px"><path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/></svg> <span>${isEn ? "Reinstall" : "Переустановить"}</span>`;
          }, 180);
        }, 2200);
      }

      setTimeout(() => {
        if (card.isConnected) card.classList.remove("crack-install-success");
      }, 1100);
    }
  }

  function renderCard(item, position, featured = false) {
    const isEn = window.cgsI18n?.language === "en";
    const password = item.password || (isEn ? "Not required" : "Не требуется");
    const progress = state.progress.get(item.url);
    const downloaded = state.downloads.get(item.url);
    const installed = state.installed.get(item.url);
    const url = escapeHtml(item.url);
    const newest = !featured && !state.query && position < 3;
    const marker = featured ? (isEn ? "PINNED" : "ЗАКРЕПЛЕНО") : `${isEn ? "FILE" : "ФАЙЛ"} ${String(position + 1).padStart(3, "0")}`;
    const studio = isStudio(item);
    const autoInstall = state.autoInstall && !studio;
    const buildDisplay = formatBuild(item.build);
    return `
      <article class="file-card ${featured ? "featured" : ""} ${installed && !studio ? "is-installed" : ""}" data-card-url="${url}">
        <div class="file-card-top">
          <span class="file-icon"><svg viewBox="0 0 24 24" style="width:18px;height:18px"><path d="m7.5 4.27 9 5.15"/><path d="M21 8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16Z"/><path d="m3.3 7 8.7 5 8.7-5"/><path d="M12 22V12"/></svg></span>
          <div class="file-title">
            <div>
              <span>${marker}</span>
              ${installed && !studio ? `<b class="file-badge-installed"><svg viewBox="0 0 16 16"><polyline points="13 4 6 11 3 8"/></svg> ${isEn ? "INSTALLED" : "УСТАНОВЛЕНО"}</b>` : (newest ? `<b>${isEn ? "NEW" : "НОВОЕ"}</b>` : "")}
            </div>
            <h3 title="${escapeHtml(item.name)}">${escapeHtml(item.name)}</h3>
          </div>
        </div>
        <div class="file-details">
          <div><small>${isEn ? "BUILD" : "БИЛД"}</small><strong title="${escapeHtml(buildDisplay)}">${escapeHtml(buildDisplay)}</strong></div>
          <div><small>${isEn ? "PASSWORD" : "ПАРОЛЬ"}</small><strong class="file-password ${item.password ? "" : "empty"}" title="${escapeHtml(password)}">${escapeHtml(password)}</strong></div>
        </div>
        <div class="file-actions">
          ${item.password ? `<button class="file-copy" data-files-action="copy" data-files-url="${url}"><svg viewBox="0 0 16 16" style="width:13px;height:13px;stroke-width:1.8;vertical-align:-1px"><rect width="9" height="9" x="5.5" y="5.5" rx="1.5"/><path d="M10.5 5.5V3a1.5 1.5 0 0 0-1.5-1.5H3A1.5 1.5 0 0 0 1.5 3v6A1.5 1.5 0 0 0 3 10.5h2.5"/></svg> <span>${isEn ? "Copy password" : "Копировать пароль"}</span></button>` : `<span class="file-no-password">${isEn ? "No password" : "Без пароля"}</span>`}
          ${installed && !studio
            ? `<button class="file-download downloaded file-reinstall-btn" data-files-action="reinstall" data-files-url="${url}" title="${isEn ? "Reinstall crack" : "Переустановить кряк"}"><svg viewBox="0 0 24 24" style="width:13px;height:13px;stroke-width:2;fill:none;stroke:currentColor;vertical-align:-1px"><path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/></svg> <span>${isEn ? "Reinstall" : "Переустановить"}</span></button>`
            : downloaded
              ? studio
                ? `<button class="file-download downloaded" data-files-action="reveal" data-files-url="${url}" title="${isEn ? "Open folder with file" : "Открыть папку с файлом"}"><svg viewBox="0 0 16 16" style="width:13px;height:13px;stroke-width:1.8;vertical-align:-1px"><path d="M2.5 5.5A1.5 1.5 0 0 1 4 4h3.5l1.8 2H16A1.5 1.5 0 0 1 17.5 7.5v8a1.5 1.5 0 0 1-1.5 1.5H4a1.5 1.5 0 0 1-1.5-1.5z"/></svg> <span>${isEn ? "Folder" : "Папка"}</span></button>`
                : `<button class="file-download downloaded" data-files-action="install-existing" data-files-url="${url}" title="${isEn ? "Install downloaded crack into game" : "Установить скачанный кряк в игру"}"><svg viewBox="0 0 16 16" style="width:13px;height:13px;stroke-width:1.8;vertical-align:-1px"><path d="M8 2.5v8m-3.5-3.5 3.5 3.5 3.5-3.5M2.5 13.5h11"/></svg> <span>${isEn ? "Install to game" : "Установить в игру"}</span></button>`
              : progress
                ? progress.paused
                  ? `<button class="file-download" data-files-action="resume" data-files-url="${url}">${isEn ? "Resume" : "Продолжить"} ${progress.percent || 0}%</button><button class="file-cancel" data-files-action="cancel" data-files-url="${url}">${isEn ? "Delete download" : "Удалить загрузку"}</button>`
                  : `<button class="file-cancel" data-files-action="cancel" data-files-url="${url}" ${progress.cancelling || progress.installing ? "disabled" : ""}>${progress.installing ? (isEn ? "Installing…" : "Установка…") : progress.cancelling ? (isEn ? "Cancelling…" : "Отменяем…") : `${isEn ? "Cancel" : "Отменить"} ${progress.percent ?? ""}%`}</button>${progress.resumable && !progress.installing ? `<button class="file-download" data-files-action="pause" data-files-url="${url}">${isEn ? "Pause" : "Пауза"}</button>` : ""}`
                : autoInstall
                  ? `<button class="file-download" data-files-action="install-flow" data-files-url="${url}"><svg viewBox="0 0 16 16" style="width:13px;height:13px;stroke-width:1.8;vertical-align:-1px"><path d="M8 2.5v8m-3.5-3.5 3.5 3.5 3.5-3.5M2.5 13.5h11"/></svg> <span>${isEn ? "Install to game" : "Установить в игру"}</span></button>`
                  : `<button class="file-download" data-files-action="download" data-files-url="${url}"><svg viewBox="0 0 16 16" style="width:13px;height:13px;stroke-width:1.8;vertical-align:-1px"><path d="M8 2.5v8m-3.5-3.5 3.5 3.5 3.5-3.5M2.5 13.5h11"/></svg> <span>${isEn ? "Download" : "Скачать"}</span></button>`}
        </div>
      </article>`;
  }

    function render() {
    const pinned = featuredFiles();
    const all = filteredFiles();
    const totalPages = Math.max(1, Math.ceil(all.length / PAGE_SIZE));
    state.page = Math.min(Math.max(1, state.page), totalPages);
    const start = (state.page - 1) * PAGE_SIZE;
    const pageItems = all.slice(start, start + PAGE_SIZE);

    $("#files-total").textContent = String(state.files.length || 0);
    $("#files-loading").classList.toggle("hidden", !state.loading);
    $("#files-featured").classList.toggle("hidden", state.loading || pinned.length === 0);
    $("#files-regular-divider").classList.toggle("hidden", state.loading || pinned.length === 0);
    $("#files-empty").classList.toggle("hidden", state.loading || pageItems.length > 0);
    $("#files-grid").classList.toggle("hidden", state.loading || pageItems.length === 0);
    $("#files-pagination").classList.toggle("hidden", state.loading || all.length <= PAGE_SIZE);

    $("#files-featured-count").textContent = String(pinned.length);
    applyPinnedCollapsed();
    $("#files-featured-grid").innerHTML = pinned
      .map((item, index) => renderCard(item, index, true))
      .join("");
    $("#files-grid").innerHTML = pageItems
      .map((item, pageIndex) => renderCard(item, start + pageIndex))
      .join("");

    const isEn = window.cgsI18n?.language === "en";
    $("#files-pages").innerHTML = pageNumbers(state.page, totalPages)
      .map((page) => `<button class="${page === state.page ? "active" : ""}" data-files-page="${page}">${page}</button>`)
      .join("");
    $("#files-prev").disabled = state.page <= 1;
    $("#files-next").disabled = state.page >= totalPages;
    $("#files-page-state").textContent = isEn ? `Page ${state.page} of ${totalPages}` : `Страница ${state.page} из ${totalPages}`;

    if (!state.loading && state.error) {
      $("#files-status").textContent = state.error;
    } else if (!state.loading) {
      const range = all.length ? (isEn ? `${start + 1}–${start + pageItems.length} of ${all.length}` : `${start + 1}–${start + pageItems.length} из ${all.length}`) : (isEn ? "0 files" : "0 файлов");
      const source = state.cached ? (isEn ? " · local copy" : " · локальная копия") : "";
      $("#files-status").textContent = `${range}${source}`;
    }
  }

  async function checkEclipseStudioRelease() {
    if (!invoke) return null;
    try {
      const update = await invoke("check_for_update");
      if (!update || !update.latestVersion) return null;
      const tag = update.latestVersion;
      const url = update.portableUrl || update.installerUrl || update.releaseUrl;
      if (!url || !url.startsWith("https://")) return null;
      return {
        name: "Eclipse Studio",
        build: `Build ${tag}`,
        url: url,
        password: "",
        pinned: true,
      };
    } catch (_) {
      return null;
    }
  }

  async function loadCatalog(force = false, silent = false) {
    if (state.refreshing || (state.loaded && !force)) return;
    state.refreshing = true;
    state.loading = !silent;
    state.error = "";
    if (!silent) $("#files-status").textContent = "Загрузка списка из Gist…";
    $("#files-refresh").disabled = true;
    if (!silent) render();

    try {
      if (!invoke) throw new Error("Системный модуль недоступен");
      const catalog = await invoke("files_catalog");
      state.files = Array.isArray(catalog?.files) ? catalog.files : [];
    enrichFiles(state.files);
    syncSortUi();
      state.cached = Boolean(catalog?.cached);
      state.error = "";
      state.loaded = true;
      if (!silent) state.page = 1;

      if (!state.files.some((f) => f.name.toLowerCase() === "eclipse studio")) {
        try {
          const eclipseItem = await checkEclipseStudioRelease();
          if (eclipseItem && !state.files.some((f) => f.name.toLowerCase() === "eclipse studio")) {
            const crocIndex = state.files.findIndex((f) => f.name.toLowerCase().includes("crocodile gena studio"));
            if (crocIndex !== -1) {
              state.files.splice(crocIndex + 1, 0, eclipseItem);
            } else {
              state.files.unshift(eclipseItem);
            }
          }
        } catch (_) {}
      }
    } catch (error) {
      if (!silent) {
        state.files = [];
        state.loaded = false;
        state.error = `Не удалось получить каталог: ${String(error)}`;
      }
    } finally {
      state.loading = false;
      state.refreshing = false;
      $("#files-refresh").disabled = false;
      render();
    }
  }

  const copyFeedback = new WeakMap();

  function createCheckIcon() {
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    svg.setAttribute("viewBox", "0 0 16 16");
    svg.style.cssText = "width:13px;height:13px;stroke-width:2;vertical-align:-1px";
    const polyline = document.createElementNS("http://www.w3.org/2000/svg", "polyline");
    polyline.setAttribute("points", "13 4 6 11 3 8");
    svg.appendChild(polyline);
    return svg;
  }

  async function copyPassword(item, button) {
    if (!item?.password) return;
    try {
      await navigator.clipboard.writeText(item.password);
      if (!button.isConnected) return;
      const label = button.querySelector("span");
      if (!label) return;
      const copiedText = window.cgsI18n?.language === "en" ? "Copied" : "Скопировано";
      let saved = copyFeedback.get(button);
      if (!saved) {
        saved = { label, labelText: label.textContent, icon: button.querySelector("svg"), check: null, timer: 0 };
        copyFeedback.set(button, saved);
      }
      clearTimeout(saved.timer);
      label.textContent = copiedText;
      if (saved.icon?.isConnected) {
        if (!saved.check) saved.check = createCheckIcon();
        saved.icon.replaceWith(saved.check);
      }
      saved.timer = window.setTimeout(() => {
        saved.timer = 0;
        // Не затираем кнопку, если за это время карточка перерисовалась или текст изменился
        if (!button.isConnected || copyFeedback.get(button) !== saved) return;
        if (label.isConnected && label.textContent === copiedText) label.textContent = saved.labelText;
        if (saved.check?.isConnected && saved.icon) saved.check.replaceWith(saved.icon);
        copyFeedback.delete(button);
      }, 1400);
    } catch (error) {
      $("#files-status").textContent = `Не удалось скопировать пароль: ${String(error)}`;
    }
  }

  async function download(item) {
    if (!item?.url || !invoke) return;
    const saved = state.progress.get(item.url);
    const targetDir = saved?.targetDir || readDownloadDir();
    state.progress.set(item.url, { percent: saved?.percent || 0, targetDir });
    render();
    try {
      const result = await invoke("files_download", {
        url: item.url,
        suggestedName: fileNameFromUrl(item.url),
        targetDir: targetDir || null,
        expectedSha256: item.sha256 || null,
      });
      state.downloads.set(item.url, result);
      forgetDownload(item.url);
      state.progress.delete(item.url);
      render();
      const savedTo = parentFolder(result.path);
      if (targetDir && !sameFolder(result.path, targetDir)) warnOutdatedBackend();
      $("#files-status").textContent = savedTo
        ? `Файл «${result.fileName}» сохранён в папку «${folderName(savedTo)}»`
        : `Файл «${result.fileName}» сохранён в папку «Загрузки»`;
    } catch (error) { downloadFailed(item, error); }
  }

  async function cancelDownload(item) {
    const progress = state.progress.get(item?.url);
    if (!progress || !invoke) return;
    if (progress.paused) {
      try { await invoke("files_discard_download", { url: item.url, suggestedName: fileNameFromUrl(item.url), targetDir: progress.targetDir || null }); forgetDownload(item.url); state.progress.delete(item.url); render(); }
      catch (error) { $("#files-status").textContent = String(error); }
      return;
    }
    state.progress.set(item.url, { ...progress, cancelling: true });
    render();
    try {
      await invoke("files_cancel_download", { url: item.url });
    } catch (error) {
      state.progress.set(item.url, { ...progress, cancelling: false });
      render();
      $("#files-status").textContent = `Не удалось отменить скачивание: ${String(error)}`;
    }
  }

  async function installFlow(item) {
    if (!item?.url || !invoke) return;
    if (isStudio(item)) {
      download(item);
      return;
    }
    let gameDir;
    try {
      gameDir = await invoke("pick_game_directory");
    } catch (err) {
      notify("Не удалось открыть выбор папки: " + err, true);
      return;
    }
    if (!gameDir) return;

    state.progress.set(item.url, { percent: 0, targetDir: readDownloadDir(), status: "Скачивание…" });
    render();

    try {
      const targetDir = readDownloadDir();
      const downloadResult = await invoke("files_download", {
        url: item.url,
        suggestedName: fileNameFromUrl(item.url),
        targetDir: targetDir || null,
        expectedSha256: item.sha256 || null,
      });

      forgetDownload(item.url);
      state.downloads.set(item.url, downloadResult);
      state.progress.set(item.url, { percent: 100, installing: true, status: "Установка в игру…" });
      render();

      const installResult = await invoke("files_install_crack", {
        archivePath: downloadResult.path,
        gameDir: gameDir,
        password: item.password || null,
        deleteArchive: true,
      });

      installationComplete(item, gameDir, installResult);
    } catch (error) {
      if (!state.progress.get(item.url)?.installing) downloadFailed(item, error);
      else { state.progress.delete(item.url); render(); $("#files-status").textContent = "Ошибка установки: " + String(error); }
    }
  }

  async function installExisting(item) {
    const downloaded = state.downloads.get(item?.url);
    if (!downloaded?.path || !invoke) return;
    let gameDir;
    try {
      gameDir = await invoke("pick_game_directory");
    } catch (err) {
      notify("Не удалось открыть выбор папки: " + err, true);
      return;
    }
    if (!gameDir) return;

    state.progress.set(item.url, { percent: 100, installing: true, status: "Установка в игру…" });
    render();

    try {
      const installResult = await invoke("files_install_crack", {
        archivePath: downloaded.path,
        gameDir: gameDir,
        password: item.password || null,
        deleteArchive: true,
      });

      installationComplete(item, gameDir, installResult);
    } catch (error) {
      state.progress.delete(item.url);
      render();
      notify(`Ошибка установки: ${error}`, true);
      $("#files-status").textContent = `Ошибка установки: ${String(error)}`;
    }
  }

  async function reveal(item) {
    const downloaded = state.downloads.get(item?.url);
    if (!downloaded?.path || !invoke) return;
    try {
      await invoke("files_reveal", { path: downloaded.path });
    } catch (error) {
      $("#files-status").textContent = `Не удалось открыть папку: ${String(error)}`;
    }
  }

  function updateProgress(payload) {
    if (!payload?.url || !state.progress.has(payload.url)) return;
    const prev = state.progress.get(payload.url) || {};
    const resumable = payload.resumable === true;
    state.progress.set(payload.url, { ...prev, resumable, percent: Number.isFinite(payload.percent) ? payload.percent : null });
    if (resumable) {
      const item = state.files.find(entry => entry.url === payload.url);
      if (item && (!prev.resumable || Math.floor((prev.percent || 0) / 10) !== Math.floor((payload.percent || 0) / 10))) rememberDownload(item, prev.targetDir);
    }
    if (prev.resumable !== resumable) render();
    else {
      const card = document.querySelector(`[data-card-url="${CSS.escape(payload.url)}"]`);
      const button = card?.querySelector('[data-files-action="cancel"]');
      if (button && button.dataset.filesUrl === payload.url && !prev.cancelling && !prev.installing) {
        button.textContent = `Отменить ${payload.percent ?? ""}%`;
      }
    }
  }

  let searchTimer = null;

  function bindEvents() {
    $("#files-featured-toggle")?.addEventListener("click", togglePinned);
    $("#files-refresh")?.addEventListener("click", () => loadCatalog(true, state.loaded));
    $("#files-search")?.addEventListener("input", (event) => {
      state.query = event.currentTarget.value;
      state.page = 1;
      clearTimeout(searchTimer);
      searchTimer = setTimeout(render, 160);
    });
    $("#files-prev")?.addEventListener("click", () => { state.page -= 1; render(); });
    $("#files-next")?.addEventListener("click", () => { state.page += 1; render(); });
    $("#files-pages")?.addEventListener("click", (event) => {
      const button = event.target.closest("[data-files-page]");
      if (!button) return;
      state.page = Number(button.dataset.filesPage) || 1;
      render();
      document.querySelector("#view-files")?.scrollIntoView({ block: "start", behavior: "smooth" });
    });
    $("#view-files")?.addEventListener("click", (event) => {
      const button = event.target.closest("[data-files-action]");
      if (!button) return;
      const item = state.files.find((entry) => entry.url === button.dataset.filesUrl);
      if (button.dataset.filesAction === "copy") copyPassword(item, button);
      if (button.dataset.filesAction === "download") download(item);
      if (button.dataset.filesAction === "install-flow") installFlow(item);
      if (button.dataset.filesAction === "install-existing") installExisting(item);
      if (button.dataset.filesAction === "reinstall") installFlow(item);
      if (button.dataset.filesAction === "installed-info") {
        notifyCrackSuccess("Кряк установлен успешно!");
      }
      if (button.dataset.filesAction === "pause") pauseDownload(item);
      if (button.dataset.filesAction === "resume") download(item);
      if (button.dataset.filesAction === "cancel") cancelDownload(item);
      if (button.dataset.filesAction === "reveal") reveal(item);
    });
    window.addEventListener("cgs:language-changed", () => {
      syncSortUi();
      render();
    });
    window.addEventListener("cgs:view-changed", (event) => {
      const active = event.detail === "files";
      // Сбрасываем отметки при выходе и входе: установка могла завершиться в фоне
      if (!active || !catalogActive) clearInstallationFeedback();
      catalogActive = active;
      // Повторный вход обновляет каталог тихо, без спиннера и сброса страницы
      if (active) loadCatalog(true, state.loaded);
    });
    document.querySelectorAll("#view-files .files-view-btn").forEach((btn) => {
      btn.addEventListener("click", () => setViewMode(btn.dataset.mode));
    });
    if (listen) {
      listen("files-download-progress", (event) => updateProgress(event.payload ?? event)).catch(() => {});
    }
  }

  window.cgsFiles = {
    list: () => state.files.map(({ name, build, group, url, pinned }) => ({ name, build, group, url, pinned })),
    isLoaded: () => state.loaded,
    load: () => loadCatalog(false, true),
  };

  // Удаляем старые сохранённые отметки; новый статус существует только в памяти
  try { window.cgsStorage.removeItem("filesInstalledMap"); } catch (_) {}

  bindEvents();
  initDownloadDir();
    initSortMenu();
    syncSortUi();
  applyViewMode();
})();
