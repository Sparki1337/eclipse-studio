(() => {
  "use strict";

  // optiscaler — управление OptiScaler: сканирование библиотек, выбор релизов,
  // настройка OptiScaler.ini, кэш, быстрые профили FG в 1 клик, MFG Unlocker и dlssg-to-xefg
  const $ = (id) => document.getElementById(id);
  const invoke = window.cgsApi?.invoke;
  const listen = window.__TAURI__?.event?.listen;
  const storage = window.cgsStorage;
  const en = () => window.cgsI18n?.language === "en";
  const t = (ru, english) => (en() ? english : ru);

  const PROXIES = ["dxgi.dll", "winmm.dll"];
  const SHORTCUT_NAMES = {
    insert: "0x2D", ins: "0x2D", home: "0x24", end: "0x23",
    delete: "0x2E", del: "0x2E", pageup: "0x21", pgup: "0x21",
    pagedown: "0x22", pgdn: "0x22", tilde: "0xC0", grave: "0xC0",
    rctrl: "0xA3", rightctrl: "0xA3",
    f1: "0x70", f2: "0x71", f3: "0x72", f4: "0x73", f5: "0x74", f6: "0x75",
    f7: "0x76", f8: "0x77", f9: "0x78", f10: "0x79", f11: "0x7A", f12: "0x7B",
  };

  function normalizeShortcutKey(raw) {
    const trimmed = String(raw || "").trim();
    if (!trimmed) return "0x2D";
    const lower = trimmed.toLowerCase();
    if (SHORTCUT_NAMES[lower]) return SHORTCUT_NAMES[lower];
    if (/^0x[0-9a-f]+$/i.test(lower)) {
      const code = parseInt(lower.slice(2), 16);
      if (code > 0 && code <= 0xff) return `0x${code.toString(16).toUpperCase().padStart(2, "0")}`;
    }
    if (/^\d+$/.test(lower)) {
      const code = parseInt(lower, 10);
      if (code > 0 && code <= 0xff) return `0x${code.toString(16).toUpperCase().padStart(2, "0")}`;
    }
    return trimmed;
  }

  const readStorage = (key, fallback = "") => {
    try { return storage?.getItem(key) ?? fallback; } catch (_) { return fallback; }
  };
  const writeStorage = (key, value) => {
    try { storage?.setItem(key, value); } catch (_) {}
  };

  const state = {
    games: [],
    badges: new Map(),
    libraryScanned: false,
    libraryScanning: false,
    extraLibrary: readStorage("optiExtraLibrary", ""),
    coverUrls: [],
    coverCache: new Map(),
    coverLibraryKey: "",
    detail: false,
    inspecting: false,
    operating: false,
    channel: readStorage("optiChannel", "nightly") === "stable" ? "stable" : "nightly",
    releases: { stable: [], nightly: [] },
    releasesLoaded: { stable: false, nightly: false },
    releasesLoading: { stable: false, nightly: false },
    releasesError: "",
    selectedReleaseTag: "",
    mfgReleases: [],
    mfgReleasesLoaded: false,
    mfgReleasesLoading: false,
    mfgReleasesError: "",
    selectedMfgTag: "",
    xefgReleases: [],
    xefgReleasesLoaded: false,
    xefgReleasesLoading: false,
    xefgReleasesError: "",
    selectedXefgTag: "",
    xefgSource: readStorage("optiXefgSource", "fakemichau") === "valarck" ? "valarck" : "fakemichau",
    unityBridgeReleases: [],
    unityBridgeReleasesLoaded: false,
    unityBridgeReleasesLoading: false,
    unityBridgeReleasesError: "",
    selectedUnityBridgeTag: readStorage("optiUnityBridgeTag", ""),
    unityMfgReleases: [],
    unityMfgReleasesLoaded: false,
    unityMfgReleasesLoading: false,
    unityMfgReleasesError: "",
    selectedUnityMfgTag: readStorage("optiUnityMfgTag", ""),
    unityXefgReleases: [],
    unityXefgReleasesLoaded: false,
    unityXefgReleasesLoading: false,
    unityXefgReleasesError: "",
    selectedUnityXefgTag: readStorage("optiUnityXefgTag", ""),
    cache: { sizeBytes: 0, fileCount: 0, loaded: false },
    batchUpdating: false,
    batchCancelled: false,
    batchPrefix: "",
    localArchivePath: "",
    game: null,
    selectedExe: "",
    proxy: "dxgi.dll",
    config: {
      gpuPreset: "auto",
      upscaler: "auto",
      spoofing: "auto",
      shortcutKey: "0x2D",
      overlayMenu: true,
      showFps: false,
      fgEnabled: "auto",
      fgInput: "auto",
      fgOutput: "auto",
      fgNvgx: "auto",
      loadAsiPlugins: false,
      logToFile: false,
    },
    logs: [],
  };

  function errorText(err) {
    if (typeof err === "string") return err;
    return err?.message || t("Неизвестная ошибка", "Unknown error");
  }

  function escapeHtml(value) {
    return String(value ?? "")
      .replaceAll("&", "&amp;")
      .replaceAll("<", "&lt;")
      .replaceAll(">", "&gt;")
      .replaceAll('"', "&quot;")
      .replaceAll("'", "&#039;");
  }

  function toast(message, type = "success") {
    if (typeof window.cgsToast === "function") {
      window.cgsToast(message, type);
      return;
    }
    const stack = $("toast-stack");
    if (!stack) return;
    const item = document.createElement("div");
    item.className = `toast ${type}`;
    item.textContent = message;
    stack.appendChild(item);
    window.dispatchEvent(new CustomEvent("cgs:activity", { detail: { type } }));
    setTimeout(() => {
      item.style.opacity = "0";
      item.style.transform = "translateX(15px)";
      setTimeout(() => item.remove(), 250);
    }, 3600);
  }

  function reportBusy(id, busy) {
    window.cgsReportBusy?.(id, busy);
    window.dispatchEvent(new CustomEvent("cgs:busy-changed", { detail: { id, busy } }));
  }

  function formatSize(bytes) {
    if (!Number.isFinite(bytes) || bytes <= 0) return "";
    const mb = bytes / (1024 * 1024);
    return mb >= 1 ? `${mb.toFixed(1)} MB` : `${Math.max(1, Math.round(bytes / 1024))} KB`;
  }

  function formatDate(iso) {
    if (!iso) return "";
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return "";
    return d.toLocaleDateString(en() ? "en-US" : "ru-RU", { day: "2-digit", month: "short", year: "numeric" });
  }

  function pluralFiles(count) {
    if (en()) return count === 1 ? "1 file" : `${count} files`;
    const mod100 = count % 100;
    const mod10 = count % 10;
    if (mod100 >= 11 && mod100 <= 19) return `${count} файлов`;
    if (mod10 === 1) return `${count} файл`;
    if (mod10 >= 2 && mod10 <= 4) return `${count} файла`;
    return `${count} файлов`;
  }

  function renderCacheInfo() {
    const meta = $("opti-cache-meta");
    const btn = $("opti-cache-clear");
    if (!meta) return;
    if (!state.cache.loaded) {
      meta.textContent = t("Проверка кэша…", "Checking cache…");
      if (btn) btn.disabled = true;
      return;
    }
    if (!state.cache.fileCount) {
      meta.textContent = t("Кэш пуст · 0 файлов", "Cache is empty · 0 files");
      if (btn) btn.disabled = true;
      return;
    }
    if (btn) btn.title = t("Удаляет архивы и результаты анализа. Резервные копии сохранятся.", "Removes archives and scan results. Backups are preserved.");
    meta.textContent = `${formatSize(state.cache.sizeBytes) || "0 KB"} · ${pluralFiles(state.cache.fileCount)}`;
    if (btn) btn.disabled = state.operating;
  }

  async function refreshCacheInfo() {
    if (!invoke) return;
    try {
      const info = await invoke("optiscaler_cache_info");
      state.cache = {
        sizeBytes: Number(info?.sizeBytes) || 0,
        fileCount: Number(info?.fileCount) || 0,
        loaded: true,
      };
    } catch (_) {
      state.cache = { sizeBytes: 0, fileCount: 0, loaded: true };
    }
    renderCacheInfo();
  }

  async function clearCache() {
    if (!invoke || state.operating) return;
    const btn = $("opti-cache-clear");
    if (btn) btn.disabled = true;
    try {
      const info = await invoke("optiscaler_clear_cache");
      state.cache = {
        sizeBytes: Number(info?.sizeBytes) || 0,
        fileCount: Number(info?.fileCount) || 0,
        loaded: true,
      };
      Object.values(state.releases).flat().forEach((r) => { r.cached = false; });
      state.mfgReleases.forEach((r) => { r.cached = false; });
      state.xefgReleases.forEach((r) => { r.cached = false; });
      renderCacheInfo();
      renderReleases();
      renderMfgReleases();
      renderXefgReleases();
      toast(t("Кэш OptiScaler очищен", "OptiScaler cache cleared"), "success");
    } catch (err) {
      toast(errorText(err), "error");
      renderCacheInfo();
    }
  }

  let coverGeneration = 0;
  function clearCovers() {
    coverGeneration += 1;
    for (const url of state.coverCache.values()) URL.revokeObjectURL(url);
    state.coverCache.clear();
    state.coverUrls = [];
  }
  window.addEventListener("pagehide", clearCovers);

  function setLogs(lines) {
    state.logs = Array.isArray(lines) ? lines : [];
    const box = $("opti-log-box");
    if (!box) return;
    box.textContent = state.logs.join("\n");
    box.scrollTop = box.scrollHeight;
  }

  function currentExeObj() {
    if (!state.game?.exes?.length) return null;
    return state.game.exes.find((e) => e.path === state.selectedExe) || state.game.exes[0];
  }

  function setDetailMode(open) {
    state.detail = open;
    if (!open) {
      showTools(false);
      $("opti-workspace")?.classList.remove("opti-loading");
    }
    $("view-optiscaler")?.classList.toggle("opti-detail", open);
    $("opti-library-panel")?.classList.toggle("hidden", open);
    $("opti-manual-panel")?.classList.toggle("hidden", open);
    $("opti-workspace")?.classList.toggle("hidden", !open);
  }

  const LAUNCHER_ORDER = ["steam", "epic", "gog", "xbox", "ea", "ubisoft", "rockstar", "custom"];
  const LAUNCHER_BADGE = {
    steam: "STEAM",
    epic: "EPIC",
    gog: "GOG",
    xbox: "XBOX",
    ea: "EA",
    ubisoft: "UBI",
    rockstar: "R*",
    custom: "DIR",
  };

  let bridgeLatest = null;
  let sceneLatest = null;
  let sceneCheck = null;
  function checkSceneVersion() {
    if (!sceneCheck) {
      sceneCheck = invoke("optiscaler_scene_latest")
        .then((tag) => { sceneLatest = tag; })
        .catch(() => { sceneLatest = null; })
        .finally(() => { sceneCheck = null; });
    }
    return sceneCheck;
  }

  const XEFG_SOURCES = {
    fakemichau: {
      label: "FakeMichau (оригинал)",
      labelEn: "FakeMichau (original)",
      path: "optiscaler\\custom\\FakeMichau\\dlssg",
    },
    valarck: {
      label: "Valarck (tuned)",
      labelEn: "Valarck (tuned)",
      path: "optiscaler\\custom\\dlssg-to-xefg-vlck\\dlssg",
    },
  };

  function xefgSourceKey(source = state.xefgSource) {
    return source === "valarck" ? "valarck" : "fakemichau";
  }

  function xefgSourceLabel(source = state.xefgSource) {
    const info = XEFG_SOURCES[xefgSourceKey(source)];
    return en() ? info.labelEn : info.label;
  }

  function xefgInstallPath(source = state.xefgSource) {
    return XEFG_SOURCES[xefgSourceKey(source)].path;
  }

  function xefgVariantPath(variant) {
    if (variant === "valarck") return XEFG_SOURCES.valarck.path;
    return XEFG_SOURCES.fakemichau.path;
  }

  function getBadgeUpdates(badge) {
    if (!badge?.installed) return [];
    if (badge.channel === "scene-feed") {
      return !badge.sceneFeedDisabled && window.cgsSceneUpdate(badge.version, sceneLatest)
        ? [{ label: "Scene Feed", from: badge.version, to: sceneLatest }]
        : [];
    }
    const updates = [];
    if (badge.version) {
      const ch = badge.channel === "stable" ? "stable" : "nightly";
      const latest = state.releases[ch]?.[0]?.tag;
      if (latest && badge.version.trim().toLowerCase() !== latest.toLowerCase()) {
        updates.push({ label: "OptiScaler", channel: ch, from: badge.version, to: latest });
      }
    }
    if (badge.bridgeVersion && bridgeLatest && badge.bridgeVersion !== bridgeLatest) {
      updates.push({ label: "UnityUpscalerBridge", from: badge.bridgeVersion, to: bridgeLatest });
    }
    if (badge.mfgVersion) {
      const latestMfg = state.mfgReleases?.[0]?.tag;
      if (latestMfg && badge.mfgVersion.trim().toLowerCase() !== latestMfg.toLowerCase()) {
        updates.push({ label: "MFG", from: badge.mfgVersion, to: latestMfg });
      }
    }
    if (badge.xefgVersion || badge.xefgVariant) {
      const latestXefg = state.xefgReleases?.[0];
      // Массовое обновление не меняет источник (FakeMichau ↔ Valarck) молча — только версию внутри того же источника
      const sameSource = !badge.xefgVariant || badge.xefgVariant === "legacy" || badge.xefgVariant === state.xefgSource;
      if (latestXefg && sameSource && badge.xefgVersion && badge.xefgVersion.trim().toLowerCase() !== latestXefg.tag.toLowerCase()) {
        updates.push({ label: "dlssg-to-xefg", from: badge.xefgVersion, to: latestXefg.tag });
      }
    }
    return updates;
  }

  function getOutdatedGames() {
    return state.games.filter((g) => getBadgeUpdates(state.badges.get(g.gameDir)).length > 0);
  }

  function batchBlocked() {
    return state.operating || state.libraryScanning || state.inspecting || state.batchUpdating ||
      state.releasesLoading.nightly || state.releasesLoading.stable || state.mfgReleasesLoading || state.xefgReleasesLoading;
  }

  function renderUpdateAllButton() {
    const btn = $("opti-update-all-btn");
    const label = $("opti-update-all-label");
    if (!btn) return;
    const count = getOutdatedGames().length;
    btn.classList.toggle("hidden", count === 0);
    btn.disabled = !count || batchBlocked();
    for (const id of ["opti-library-scan", "opti-library-folder"]) {
      const control = $(id);
      if (control) control.disabled = state.libraryScanning || state.batchUpdating;
    }
    if (label) {
      label.textContent = state.batchUpdating
        ? t("Обновление…", "Updating…")
        : t(`Обновить все (${count})`, `Update all (${count})`);
    }
  }

  // Полоса прогресса: число 0–100 — точный процент, null — бегущая indeterminate-полоса
  function setBarPercent(track, fill, percent) {
    if (!track) return;
    const numeric = percent === null || percent === undefined ? NaN : Number(percent);
    if (!Number.isFinite(numeric)) {
      track.classList.add("is-indeterminate");
      track.removeAttribute("aria-valuenow");
      track.setAttribute("aria-valuetext", t("Выполняется…", "In progress…"));
      if (fill) fill.style.width = "";
      return;
    }
    const value = Math.max(0, Math.min(100, numeric));
    track.classList.remove("is-indeterminate");
    track.setAttribute("aria-valuenow", String(Math.round(value)));
    track.removeAttribute("aria-valuetext");
    if (fill) fill.style.width = `${value}%`;
  }

  function progressPercent(phase, downloaded, total, percent) {
    if (phase !== "download" && phase !== "extract") return null;
    const totalNum = Number(total) || 0;
    if (totalNum <= 0) return null;
    const pct = Number(percent);
    if (Number.isFinite(pct)) return Math.max(0, Math.min(100, pct));
    return Math.max(0, Math.min(100, ((Number(downloaded) || 0) / totalNum) * 100));
  }

  function setBatchProgress(visible, text = "", meta = "", percent = null) {
    const wrap = $("opti-batch-progress");
    const textEl = $("opti-batch-text");
    const metaEl = $("opti-batch-meta");
    const track = $("opti-batch-bar");
    const fill = $("opti-batch-fill");
    if (!wrap) return;
    wrap.classList.toggle("hidden", !visible);
    if (!visible) return;
    if (textEl) textEl.textContent = text;
    if (metaEl) metaEl.textContent = meta;
    setBarPercent(track, fill, percent);
  }

  async function updateAllOutdatedGames() {
    if (!invoke || batchBlocked()) return;
    const targets = getOutdatedGames();
    if (!targets.length) return;

    state.batchUpdating = true;
    state.batchCancelled = false;
    state.operating = true;
    reportBusy("opti-batch-update", true);
    renderLibrary();
    renderCacheInfo();

    const cancelBtn = $("opti-batch-cancel");
    if (cancelBtn) {
      cancelBtn.disabled = false;
      cancelBtn.textContent = t("Отменить", "Cancel");
    }

    const latestMfg = state.mfgReleases?.[0] || null;
    const latestXefg = state.xefgReleases?.[0] || null;

    let updatedCount = 0;
    const failedNames = [];

    try {
      for (let i = 0; i < targets.length; i++) {
        if (state.batchCancelled) break;
        const game = targets[i];
        const badge = state.badges.get(game.gameDir);
        const updates = getBadgeUpdates(badge);
        if (!updates.length) continue;

        const prefix = `[${i + 1}/${targets.length}] ${game.name}`;
        state.batchPrefix = prefix;
        const basePct = Math.round((i / targets.length) * 100);
        setBatchProgress(
          true,
          t(`${prefix}: чтение настроек…`, `${prefix}: reading config…`),
          `${i + 1}/${targets.length}`,
          basePct
        );

        try {
          const inspected = await invoke("optiscaler_inspect", { path: game.gameDir });
          if (state.batchCancelled) break;
          const exePath = inspected?.selectedExe || inspected?.exes?.[0]?.path;
          if (!exePath || !inspected.installed) {
            failedNames.push(game.name);
            continue;
          }

          const preservedConfig = {
            gpuPreset: "auto",
            upscaler: "auto",
            spoofing: inspected.config?.spoofing || "auto",
            shortcutKey: normalizeShortcutKey(inspected.config?.shortcutKey || "0x2D"),
            overlayMenu: inspected.config?.overlayMenu !== false,
            showFps: Boolean(inspected.config?.showFps),
            fgEnabled: inspected.config?.fgEnabled || "auto",
            fgInput: inspected.config?.fgInput || "auto",
            fgOutput: inspected.config?.fgOutput || "auto",
            fgNvgx: inspected.config?.fgNvgx || "auto",
            loadAsiPlugins: true,
            logToFile: Boolean(inspected.config?.logToFile),
          };
          const proxyDll = PROXIES.includes((inspected.installedProxy || "").toLowerCase())
            ? inspected.installedProxy.toLowerCase()
            : inspected.isVulkan
              ? "winmm.dll"
              : "dxgi.dll";

          if (badge.channel === "scene-feed" || inspected.installedChannel === "scene-feed") {
            if (badge.channel !== "scene-feed" || inspected.installedChannel !== "scene-feed" ||
                badge.version !== inspected.installedVersion || !window.cgsSceneUpdate(inspected.installedVersion, sceneLatest)) {
              continue;
            }
            setBatchProgress(true, `${prefix} · Scene Feed ${sceneLatest}`, `${i + 1}/${targets.length}`, null);
            const result = await invoke("optiscaler_scene_update", { exe: exePath });
            if (result?.rows?.some((row) => row.updated)) updatedCount += 1;
            continue;
          }
          const currentChannel = inspected.installedChannel === "stable" ? "stable" : "nightly";
          const current = getBadgeUpdates({
            installed: inspected.installed,
            version: inspected.installedVersion,
            channel: currentChannel,
            bridgeVersion: inspected.bridgeVersion,
            mfgVersion: inspected.mfgUnlockerVersion,
            xefgVersion: inspected.xefgVersion,
            xefgVariant: inspected.xefgVariant,
          });
          const pending = updates.filter((u) => current.some((c) => c.label === u.label && c.from === u.from));
          if (!pending.length) continue;
          const needOpti = pending.some((u) => u.label === "OptiScaler");
          const needMfg = pending.some((u) => u.label === "MFG");
          const needXefg = pending.some((u) => u.label === "dlssg-to-xefg");
          const latestOpti = state.releases[currentChannel]?.[0] || null;

          const bundle = inspected.profile ? inspected.profile === "unity" : inspected.engine === "Unity";
          if (bundle && !latestOpti) throw new Error(t("Нет доступной сборки OptiScaler", "No OptiScaler build available"));
          if ((needOpti || bundle) && latestOpti) {
            setBatchProgress(
              true,
              `${prefix}: OptiScaler ${latestOpti.tag}…`,
              `${i + 1}/${targets.length}`,
              null
            );
            await invoke("optiscaler_install", {
              request: {
                exePath,
                channel: currentChannel,
                version: latestOpti.tag,
                assetName: latestOpti.assetName,
                downloadUrl: latestOpti.downloadUrl,
                localArchivePath: null,
                proxyDll,
                config: preservedConfig,
                digest: latestOpti.digest || null,
                ...(bundle ? {
                  unityBridgeVersion: state.selectedUnityBridgeTag || null,
                  unityMfgVersion: state.selectedUnityMfgTag || null,
                  unityXefgVersion: state.selectedUnityXefgTag || null,
                } : {}),
              },
            });
            latestOpti.cached = true;
          }
          if (state.batchCancelled) break;

          if (!bundle && needMfg && latestMfg) {
            setBatchProgress(
              true,
              `${prefix}: MFG Unlocker ${latestMfg.tag}…`,
              `${i + 1}/${targets.length}`,
              null
            );
            await invoke("optiscaler_install_mfg_unlocker", {
              exePath,
              version: latestMfg.tag,
              assetName: latestMfg.assetName,
              downloadUrl: latestMfg.downloadUrl,
              digest: latestMfg.digest || null,
            });
            latestMfg.cached = true;
          }
          if (state.batchCancelled) break;

          if (!bundle && needXefg && latestXefg) {
            setBatchProgress(
              true,
              `${prefix}: dlssg-to-xefg ${latestXefg.tag}…`,
              `${i + 1}/${targets.length}`,
              null
            );
            await invoke("optiscaler_install_xefg", {
              exePath,
              version: latestXefg.tag,
              assetName: latestXefg.assetName,
              downloadUrl: latestXefg.downloadUrl,
              source: state.xefgSource,
              digest: latestXefg.digest || null,
            });
            latestXefg.cached = true;
          }

          if (!inspected.managed && !bundle && (needMfg || needXefg)) {
            await invoke("optiscaler_save_config", {
              request: { exePath, config: preservedConfig },
            });
          }

          updatedCount += 1;
        } catch (err) {
          const msg = errorText(err);
          if (msg.includes("отменена") || state.batchCancelled) {
            state.batchCancelled = true;
            break;
          }
          failedNames.push(game.name);
        }
      }

      if (state.batchCancelled) {
        toast(
          updatedCount > 0
            ? t(`Массовое обновление отменено (успело обновиться: ${updatedCount})`, `Batch update cancelled (updated: ${updatedCount})`)
            : t("Массовое обновление отменено", "Batch update cancelled"),
          "warning"
        );
      } else if (failedNames.length) {
        toast(
          t(
            `Обновлено игр: ${updatedCount}. Ошибки: ${failedNames.join(", ")}`,
            `Updated games: ${updatedCount}. Errors: ${failedNames.join(", ")}`
          ),
          "warning"
        );
      } else if (updatedCount > 0) {
        toast(
          t(`Обновлено игр: ${updatedCount} (настройки FG и Proxy сохранены)`, `Updated games: ${updatedCount} (FG settings & Proxy preserved)`),
          "success"
        );
      }
    } finally {
      // Держим блокировку массового обновления до перечитывания бейджей, включая отмену
      try {
        const badges = await invoke("optiscaler_scan_badges", { gameDirs: state.games.map((g) => g.gameDir) });
        state.badges.clear();
        (badges || []).forEach((b) => state.badges.set(b.gameDir, b));
      } catch (_) {}
      state.batchUpdating = false;
      state.batchCancelled = false;
      state.batchPrefix = "";
      state.operating = false;
      setBatchProgress(false);
      reportBusy("opti-batch-update", false);
      refreshCacheInfo();
      renderLibrary();
      renderCacheInfo();
    }
  }

  function launcherLabel(launcher, fallback) {
    if (launcher === "custom") return t("Папка пользователя", "Custom Folder");
    return fallback || launcher;
  }

  function applyLibraryFilter() {
    const list = $("opti-game-list");
    const empty = $("opti-library-empty");
    const count = $("opti-library-count");
    const status = $("opti-library-status");
    if (!list || !empty) return;
    const query = ($("opti-library-search")?.value || "").trim().toLowerCase();
    const compatibleCount = Number(list.dataset.compatibleCount || 0);
    let visibleTotal = 0;
    for (const group of list.querySelectorAll(".opti-launcher-group")) {
      let visibleInGroup = 0;
      for (const card of group.querySelectorAll(".dlc-library-game")) {
        const match = !query || (card.dataset.search || "").includes(query);
        card.classList.toggle("hidden", !match);
        if (match) visibleInGroup += 1;
      }
      const num = group.querySelector(".opti-launcher-group-count");
      if (num) num.textContent = String(visibleInGroup);
      group.classList.toggle("hidden", visibleInGroup === 0);
      visibleTotal += visibleInGroup;
    }
    if (count) count.textContent = String(visibleTotal);
    if (!state.libraryScanned) {
      list.classList.add("hidden");
      empty.classList.remove("hidden");
      return;
    }
    if (!visibleTotal) {
      list.classList.add("hidden");
      empty.classList.remove("hidden");
      if (status) {
        status.textContent = compatibleCount
          ? t("По запросу игры не найдены.", "No matching games found.")
          : t("Игры с поддержкой DLSS / FSR / XeSS не найдены. Выберите папку вручную ниже.", "No games with DLSS / FSR / XeSS detected. Choose a folder manually below.");
      }
      return;
    }
    empty.classList.add("hidden");
    list.classList.remove("hidden");
  }

  function renderLibrary() {
    const list = $("opti-game-list");
    const empty = $("opti-library-empty");
    const count = $("opti-library-count");
    if (!list || !empty) return;

    const compatible = state.games.filter((g) => {
      const badge = state.badges.get(g.gameDir);
      return Boolean(badge?.installed || badge?.sceneFeedAvailable || (badge?.upscalers && badge.upscalers.length > 0));
    });
    if (count) count.textContent = String(compatible.length);

    // Обложки сбрасываем только при смене состава библиотеки, а не при фильтрации
    const libraryKey = state.games.map((g) => `${g.gameDir}|${g.appid || ""}`).join("\n");
    if (libraryKey !== state.coverLibraryKey) {
      clearCovers();
      state.coverLibraryKey = libraryKey;
    }
    list.replaceChildren();
    list.dataset.compatibleCount = String(compatible.length);
    renderUpdateAllButton();

    if (!state.libraryScanned) {
      list.classList.add("hidden");
      empty.classList.remove("hidden");
      return;
    }

    if (!compatible.length) {
      applyLibraryFilter();
      return;
    }

    empty.classList.add("hidden");
    list.classList.remove("hidden");

    const grouped = new Map();
    for (const game of compatible) {
      const key = game.launcher || "steam";
      if (!grouped.has(key)) grouped.set(key, []);
      grouped.get(key).push(game);
    }

    const keys = [...grouped.keys()].sort((a, b) => {
      const ia = LAUNCHER_ORDER.indexOf(a);
      const ib = LAUNCHER_ORDER.indexOf(b);
      return (ia === -1 ? 99 : ia) - (ib === -1 ? 99 : ib);
    });

    for (const key of keys) {
      const items = grouped.get(key) || [];
      if (!items.length) continue;

      const details = document.createElement("details");
      details.className = "opti-launcher-group";
      details.open = true;

      const summary = document.createElement("summary");
      summary.className = "opti-launcher-group-head";

      const titleWrap = document.createElement("div");
      titleWrap.className = "opti-launcher-group-title";
      const pill = document.createElement("span");
      pill.className = `opti-launcher-pill ${key}`;
      pill.textContent = LAUNCHER_BADGE[key] || key.toUpperCase();
      const heading = document.createElement("strong");
      heading.textContent = launcherLabel(key, items[0].launcherName);
      titleWrap.append(pill, heading);

      const metaWrap = document.createElement("div");
      metaWrap.className = "opti-launcher-group-meta";
      const num = document.createElement("span");
      num.className = "opti-launcher-group-count";
      num.textContent = String(items.length);
      metaWrap.appendChild(num);
      metaWrap.insertAdjacentHTML("beforeend", '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4 6l4 4 4-4"/></svg>');

      summary.append(titleWrap, metaWrap);
      details.appendChild(summary);

      const grid = document.createElement("div");
      grid.className = "opti-launcher-grid";

      for (const game of items) {
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = "dlc-library-game";
        btn.disabled = state.inspecting || state.batchUpdating;
        const badge = state.badges.get(game.gameDir);
        btn.dataset.search = `${game.name} ${game.appid || ""} ${game.launcherName || ""} ${game.gameDir} ${(badge?.upscalers || []).join(" ")}`.toLowerCase();

        const cover = document.createElement("div");
        cover.className = "dlc-library-cover";
        const fallback = document.createElement("span");
        if (key === "steam") {
          fallback.innerHTML = '<svg viewBox="0 0 24 24" style="width:26px;height:26px;stroke:currentColor;fill:none;stroke-width:1.6"><line x1="6" x2="10" y1="12" y2="12"/><line x1="8" x2="8" y1="10" y2="14"/><line x1="15" x2="15.01" y1="13" y2="13"/><line x1="18" x2="18.01" y1="11" y2="11"/><rect width="20" height="12" x="2" y="6" rx="6"/></svg>';
        } else {
          fallback.className = "opti-cover-tag";
          fallback.textContent = LAUNCHER_BADGE[key] || "GAME";
        }
        cover.appendChild(fallback);
        const coverKey = String(game.appid || game.gameDir || game.name);
        const cachedCover = state.coverCache.get(coverKey);
        if (cachedCover) {
          const img = document.createElement("img");
          img.alt = "";
          img.loading = "lazy";
          img.decoding = "async";
          img.src = cachedCover;
          cover.appendChild(img);
        } else if (game.headerImage) {
          const img = document.createElement("img");
          img.alt = "";
          img.loading = "lazy";
          img.decoding = "async";
          img.src = game.headerImage;
          img.onerror = async () => {
            img.onerror = null;
            if (!invoke || !game.appid) return img.remove();
            const generation = coverGeneration;
            try {
              const res = await invoke("steam_library_cover", {
                appid: Number(game.appid),
                steamPath: readStorage("luaSteamPath", "") || null,
              });
              if (!res?.bytes?.length) return img.remove();
              const blob = new Blob([new Uint8Array(res.bytes)], { type: res.mime || "image/jpeg" });
              const url = URL.createObjectURL(blob);
              if (generation !== coverGeneration) {
                URL.revokeObjectURL(url);
                return img.remove();
              }
              state.coverCache.set(coverKey, url);
              state.coverUrls.push(url);
              if (!img.isConnected) return;
              img.src = url;
            } catch (_) {
              img.remove();
            }
          };
          cover.appendChild(img);
        }

        const copy = document.createElement("div");
        copy.className = "dlc-library-copy";
        const title = document.createElement("strong");
        title.textContent = game.name;
        title.title = game.name;
        const meta = document.createElement("small");
        meta.textContent = key === "steam" && game.appid
          ? `Steam · AppID ${game.appid}`
          : launcherLabel(key, game.launcherName);
        const pathEl = document.createElement("code");
        pathEl.textContent = game.gameDir;
        pathEl.title = game.gameDir;
        copy.append(title, meta, pathEl);

        const badgeRow = document.createElement("div");
        badgeRow.className = "opti-card-badges";
        if (badge?.sceneFeedAvailable) {
          const pill = document.createElement("span");
          pill.className = "opti-tech-badge";
          pill.textContent = "Scene Feed · BETA";
          badgeRow.appendChild(pill);
        }
        for (const tech of badge?.upscalers || []) {
          const techPill = document.createElement("span");
          techPill.className = `opti-tech-badge ${tech.toLowerCase()}`;
          techPill.textContent = tech;
          badgeRow.appendChild(techPill);
        }
        if (badge?.isVulkan) {
          const vkPill = document.createElement("span");
          vkPill.className = "opti-tech-badge vulkan";
          vkPill.textContent = "Vulkan";
          badgeRow.appendChild(vkPill);
        }
        if (badge?.installed) {
          const chip = document.createElement("span");
          chip.className = "opti-library-badge";
          chip.textContent = badge.version
            ? `OptiScaler ${badge.version}${badge.proxyDll ? ` · ${badge.proxyDll}` : ""}`
            : t("OptiScaler установлен", "OptiScaler installed");
          badgeRow.appendChild(chip);

          const updates = getBadgeUpdates(badge);
          if (updates.length) {
            const updChip = document.createElement("span");
            updChip.className = "opti-update-badge";
            const names = updates.map((u) => u.label).join(", ");
            updChip.textContent = t(`↑ Обновление: ${names}`, `↑ Update: ${names}`);
            updChip.title = updates.map((u) => `${u.label}: ${u.from} → ${u.to}`).join("\n");
            badgeRow.appendChild(updChip);
          }
        }
        if (badgeRow.children.length) copy.appendChild(badgeRow);

        const arrow = document.createElement("span");
        arrow.className = "dlc-library-arrow";
        arrow.innerHTML = '<svg viewBox="0 0 16 16" style="width:16px;height:16px;stroke-width:2"><path d="M3 8h10m-4-4 4 4-4 4"/></svg>';

        btn.append(cover, copy, arrow);
        btn.addEventListener("click", () => inspectGame(game.gameDir, game.name));
        grid.appendChild(btn);
      }

      details.appendChild(grid);
      list.appendChild(details);
    }
    applyLibraryFilter();
  }

  async function scanSteamLibrary() {
    if (!invoke || state.libraryScanning || state.batchUpdating) return;
    state.libraryScanning = true;
    reportBusy("opti-library-scan", true);
    renderUpdateAllButton();
    const status = $("opti-library-status");
    if (status) {
      status.textContent = t(
        "Сканируем Steam, Epic Games, GOG, Xbox, EA и Ubisoft и проверяем апскейлеры…",
        "Scanning Steam, Epic Games, GOG, Xbox, EA & Ubisoft and checking upscalers…"
      );
    }
    try {
      const steamPath = readStorage("luaSteamPath", "") || null;
      const [steamRes, otherRes] = await Promise.all([
        invoke("scan_installed_steam_games", { steamPath, libraryPath: state.extraLibrary || null })
          .catch(() => (state.extraLibrary ? invoke("scan_installed_steam_games", { steamPath, libraryPath: null }) : { games: [] }))
          .catch(() => ({ games: [] })),
        invoke("optiscaler_scan_launchers", { extraLibrary: state.extraLibrary || null }).catch(() => []),
      ]);

      const merged = [];
      const seenDirs = new Set();

      for (const g of Array.isArray(steamRes?.games) ? steamRes.games : []) {
        const key = (g.gameDir || "").trim().toLowerCase();
        if (!key || seenDirs.has(key)) continue;
        seenDirs.add(key);
        merged.push({ ...g, launcher: "steam", launcherName: "Steam" });
      }
      for (const g of Array.isArray(otherRes) ? otherRes : []) {
        const key = (g.gameDir || "").trim().toLowerCase();
        if (!key || seenDirs.has(key)) continue;
        seenDirs.add(key);
        merged.push({
          name: g.name,
          gameDir: g.gameDir,
          appid: g.appId || "",
          headerImage: "",
          launcher: g.launcher || "custom",
          launcherName: g.launcherName || "Other",
        });
      }

      state.games = merged;
      state.badges.clear();
      if (state.games.length) {
        const badges = await invoke("optiscaler_scan_badges", {
          gameDirs: state.games.map((g) => g.gameDir),
        });
        (badges || []).forEach((b) => state.badges.set(b.gameDir, b));
      }
      const hasScene = [...state.badges.values()].some((b) => b.channel === "scene-feed" && !b.sceneFeedDisabled);
      const hasBridge = [...state.badges.values()].some((b) => b.bridgeVersion);
      await Promise.all([
        hasScene && checkSceneVersion(),
        hasBridge && invoke("optiscaler_bridge_latest").then((tag) => { bridgeLatest = tag; }).catch(() => { bridgeLatest = null; }),
      ]);
      state.libraryScanned = true;
      const compatibleCount = state.games.filter((g) => {
        const b = state.badges.get(g.gameDir);
        return Boolean(b?.installed || b?.sceneFeedAvailable || (b?.upscalers && b.upscalers.length > 0));
      }).length;
      if (status) {
        status.textContent = t(
          `Найдено игр для OptiScaler: ${compatibleCount}. Игры сгруппированы по лаунчерам.`,
          `Games found for OptiScaler: ${compatibleCount}. Grouped by launcher.`
        );
        if (hasScene && !sceneLatest) {
          status.textContent += t(" Не удалось проверить совместимую пару Scene Feed.", " Could not verify a matching Scene Feed release.");
        }
      }
      renderLibrary();
    } catch (err) {
      if (status) status.textContent = errorText(err);
      toast(errorText(err), "error");
    } finally {
      state.libraryScanning = false;
      reportBusy("opti-library-scan", false);
      renderUpdateAllButton();
    }
  }

  function formatReleaseLabel(rel) {
    const parts = [rel.tag];
    const date = formatDate(rel.publishedAt);
    if (date) parts.push(date);
    const size = formatSize(rel.size);
    if (size) parts.push(size);
    if (rel.cached) parts.push(t("в кэше", "cached"));
    return parts.join(" · ");
  }

  function closeReleaseMenu() {
    $("opti-release-dropdown")?.classList.remove("open");
    $("opti-release-trigger")?.setAttribute("aria-expanded", "false");
    $("opti-release-menu")?.classList.add("hidden");
  }

  function renderReleases() {
    const trigger = $("opti-release-trigger");
    const labelEl = $("opti-release-label");
    const menu = $("opti-release-menu");
    const status = $("opti-release-status");
    document.querySelectorAll("[data-opti-channel]").forEach((b) => {
      const active = b.dataset.optiChannel === state.channel;
      b.classList.toggle("active", active);
      b.setAttribute("aria-pressed", String(active));
    });

    if (!trigger || !labelEl || !menu) return;
    const list = state.releases[state.channel] || [];
    menu.replaceChildren();
    closeReleaseMenu();

    const isChannelLoading = Boolean(state.releasesLoading[state.channel]);
    if (isChannelLoading && !list.length) {
      labelEl.textContent = t("Загрузка релизов с GitHub…", "Loading GitHub releases…");
      trigger.disabled = true;
    } else if (!list.length) {
      labelEl.textContent = t("Релизы недоступны — используйте локальный архив", "Releases unavailable — use a local archive");
      trigger.disabled = true;
    } else {
      trigger.disabled = Boolean(state.localArchivePath);
      if (!list.some((r) => r.tag === state.selectedReleaseTag)) {
        state.selectedReleaseTag = list[0].tag;
      }
      const current = list.find((r) => r.tag === state.selectedReleaseTag) || list[0];
      labelEl.textContent = formatReleaseLabel(current);
      for (const rel of list) {
        const opt = document.createElement("button");
        opt.type = "button";
        opt.role = "option";
        opt.className = "opti-dropdown-option";
        const isActive = rel.tag === state.selectedReleaseTag;
        opt.classList.toggle("active", isActive);
        opt.setAttribute("aria-selected", String(isActive));
        opt.textContent = formatReleaseLabel(rel);
        opt.addEventListener("click", () => {
          state.selectedReleaseTag = rel.tag;
          labelEl.textContent = formatReleaseLabel(rel);
          menu.querySelectorAll(".opti-dropdown-option").forEach((el) => {
            const selected = el === opt;
            el.classList.toggle("active", selected);
            el.setAttribute("aria-selected", String(selected));
          });
          closeReleaseMenu();
        });
        menu.appendChild(opt);
      }
    }

    if (status) {
      if (isChannelLoading) {
        status.textContent = t("Проверяем релизы на GitHub…", "Checking GitHub releases…");
        status.className = "opti-note";
      } else if (state.releasesError && !list.length) {
        status.textContent = state.releasesError;
        status.className = "opti-note error";
      } else if (state.releasesError) {
        status.textContent = t("Показан локальный кэш релизов (GitHub временно недоступен).", "Showing cached releases (GitHub temporarily unavailable).");
        status.className = "opti-note warning";
      } else {
        const repoLabel = state.channel === "nightly" ? "optiscaler/OptiScaler-nightly" : "optiscaler/OptiScaler";
        const installedPrefix = state.game?.installedVersion
          ? t(`Установлена: ${state.game.installedVersion} · `, `Installed: ${state.game.installedVersion} · `)
          : "";
        status.textContent = `${installedPrefix}${t(`Источник: ${repoLabel}`, `Source: ${repoLabel}`)}`;
        status.className = "opti-note";
      }
    }

    const chip = $("opti-local-chip");
    if (chip) {
      chip.classList.toggle("hidden", !state.localArchivePath);
      const span = chip.querySelector("span");
      if (span) span.textContent = state.localArchivePath.split(/[\\/]/).pop() || state.localArchivePath;
    }
  }

  function closeMfgMenu() {
    $("opti-mfg-dropdown")?.classList.remove("open");
    $("opti-mfg-trigger")?.setAttribute("aria-expanded", "false");
    $("opti-mfg-menu")?.classList.add("hidden");
  }

  function closeXefgMenu() {
    $("opti-xefg-dropdown")?.classList.remove("open");
    $("opti-xefg-trigger")?.setAttribute("aria-expanded", "false");
    $("opti-xefg-menu")?.classList.add("hidden");
  }

  // Нормализация тега версии модуля (убираем префикс v и пометку кэша)
  function normModuleTag(tag) {
    const clean = String(tag || "").trim().toLowerCase();
    if (!clean || clean === "(кэш)" || clean === "(cache)") return "";
    return clean.replace(/^v/, "");
  }

  function hasMfgUpdate() {
    const latest = normModuleTag(state.mfgReleases[0]?.tag);
    if (!latest || !state.game?.mfgUnlockerInstalled) return false;
    const installedVer = normModuleTag(state.game?.mfgUnlockerVersion);
    if (!installedVer) return false;
    return installedVer !== latest;
  }

  function hasXefgUpdate() {
    const latest = normModuleTag(state.xefgReleases[0]?.tag);
    if (!latest || !state.game?.xefgInstalled) return false;
    const variant = state.game?.xefgVariant;
    if (variant && variant !== "legacy" && variant !== state.xefgSource) return true;
    const installedVer = normModuleTag(state.game?.xefgVersion);
    if (!installedVer) return false;
    return installedVer !== latest;
  }

  function renderReleaseDropdownList({ trigger, labelEl, menu, list, selectedTag, installed, installedVer, updateAvailable, loading, loadingText, fallbackText, onSelect }) {
    menu.replaceChildren();
    if (loading && !list.length) {
      labelEl.textContent = loadingText;
      trigger.disabled = true;
      return;
    }
    if (!list.length) {
      labelEl.textContent = fallbackText;
      trigger.disabled = true;
      return;
    }
    trigger.disabled = false;
    const resolvedTag = list.some((r) => r.tag === selectedTag) ? selectedTag : list[0].tag;
    const current = list.find((r) => r.tag === resolvedTag) || list[0];
    labelEl.textContent = formatReleaseLabel(current);

    list.forEach((rel, index) => {
      const opt = document.createElement("button");
      opt.type = "button";
      opt.role = "option";
      opt.className = "opti-dropdown-option";
      const isActive = rel.tag === resolvedTag;
      const isNewest = index === 0 && (updateAvailable || !installed);
      const isCurrentInstalled = Boolean(
        installed && normModuleTag(installedVer) && normModuleTag(rel.tag) === normModuleTag(installedVer)
      );
      opt.classList.toggle("active", isActive);
      opt.classList.toggle("is-new", isNewest && updateAvailable);
      opt.setAttribute("aria-selected", String(isActive));

      const textSpan = document.createElement("span");
      textSpan.className = "opti-dropdown-option-text";
      textSpan.textContent = formatReleaseLabel(rel);
      opt.appendChild(textSpan);

      if (index === 0 && updateAvailable) {
        const badge = document.createElement("span");
        badge.className = "opti-option-badge";
        badge.textContent = "NEW";
        opt.appendChild(badge);
      } else if (isCurrentInstalled) {
        const badge = document.createElement("span");
        badge.className = "opti-option-badge";
        badge.textContent = t("УСТАНОВЛЕН", "INSTALLED");
        opt.appendChild(badge);
      } else if (index === 0) {
        const badge = document.createElement("span");
        badge.className = "opti-option-badge";
        badge.textContent = "LATEST";
        opt.appendChild(badge);
      }

      opt.addEventListener("click", () => onSelect(rel, opt));
      menu.appendChild(opt);
    });
    return resolvedTag;
  }

  function renderMfgReleases() {
    const trigger = $("opti-mfg-trigger");
    const labelEl = $("opti-mfg-label");
    const menu = $("opti-mfg-menu");
    const pill = $("opti-mfg-update-pill");
    if (!trigger || !labelEl || !menu) return;

    const list = state.mfgReleases || [];
    const installed = Boolean(state.game?.mfgUnlockerInstalled);
    const installedVer = state.game?.mfgUnlockerVersion || "";
    const updateAvailable = hasMfgUpdate();
    closeMfgMenu();

    const resolved = renderReleaseDropdownList({
      trigger,
      labelEl,
      menu,
      list,
      selectedTag: state.selectedMfgTag,
      installed,
      installedVer,
      updateAvailable,
      loading: state.mfgReleasesLoading,
      loadingText: t("Загрузка версий MFG Unlocker…", "Loading MFG Unlocker versions…"),
      fallbackText: t("Список версий недоступен (скачается последняя)", "Version list unavailable (will fetch latest)"),
      onSelect: (rel, opt) => {
        state.selectedMfgTag = rel.tag;
        labelEl.textContent = formatReleaseLabel(rel);
        menu.querySelectorAll(".opti-dropdown-option").forEach((el) => {
          const selected = el === opt;
          el.classList.toggle("active", selected);
          el.setAttribute("aria-selected", String(selected));
        });
        closeMfgMenu();
        renderFgModulesControls();
      },
    });
    if (resolved) state.selectedMfgTag = resolved;

    if (pill) {
      if (updateAvailable) {
        pill.textContent = t(`НОВАЯ ВЕРСИЯ · ${list[0].tag}`, `NEW VERSION · ${list[0].tag}`);
        pill.classList.remove("hidden");
      } else {
        pill.classList.add("hidden");
      }
    }

    renderFgModulesControls();
  }

  function renderXefgReleases() {
    const trigger = $("opti-xefg-trigger");
    const labelEl = $("opti-xefg-label");
    const menu = $("opti-xefg-menu");
    const pill = $("opti-xefg-update-pill");
    if (!trigger || !labelEl || !menu) return;

    document.querySelectorAll("[data-opti-xefg-source]").forEach((button) => {
      const active = button.dataset.optiXefgSource === state.xefgSource;
      button.classList.toggle("active", active);
      button.setAttribute("aria-pressed", String(active));
    });

    const list = state.xefgReleases || [];
    const installed = Boolean(state.game?.xefgInstalled);
    const installedVer = state.game?.xefgVersion || "";
    const updateAvailable = hasXefgUpdate();
    closeXefgMenu();

    const resolved = renderReleaseDropdownList({
      trigger,
      labelEl,
      menu,
      list,
      selectedTag: state.selectedXefgTag,
      installed,
      installedVer,
      updateAvailable,
      loading: state.xefgReleasesLoading,
      loadingText: t("Загрузка версий dlssg-to-xefg…", "Loading dlssg-to-xefg versions…"),
      fallbackText: t("Список версий недоступен (скачается последняя)", "Version list unavailable (will fetch latest)"),
      onSelect: (rel, opt) => {
        state.selectedXefgTag = rel.tag;
        labelEl.textContent = formatReleaseLabel(rel);
        menu.querySelectorAll(".opti-dropdown-option").forEach((el) => {
          const selected = el === opt;
          el.classList.toggle("active", selected);
          el.setAttribute("aria-selected", String(selected));
        });
        closeXefgMenu();
        renderFgModulesControls();
      },
    });
    if (resolved) state.selectedXefgTag = resolved;

    if (pill) {
      if (updateAvailable) {
        pill.textContent = t(`НОВАЯ ВЕРСИЯ · ${list[0].tag}`, `NEW VERSION · ${list[0].tag}`);
        pill.classList.remove("hidden");
      } else {
        pill.classList.add("hidden");
      }
    }

    renderFgModulesControls();
  }

  function renderFgModulesControls() {
    const mfgBtn = $("opti-mfg-btn");
    const mfgStatus = $("opti-mfg-status");
    const mfgInstalled = Boolean(state.game?.mfgUnlockerInstalled);
    const mfgInstalledVer = state.game?.mfgUnlockerVersion || "";
    const mfgSelectedTag = state.selectedMfgTag || state.mfgReleases[0]?.tag || "";
    const mfgUpdate = hasMfgUpdate();
    const mfgDiff = Boolean(
      mfgInstalled
      && normModuleTag(mfgInstalledVer)
      && normModuleTag(mfgSelectedTag)
      && normModuleTag(mfgSelectedTag) !== normModuleTag(mfgInstalledVer)
    );

    if (mfgBtn) {
      mfgBtn.disabled = state.operating || !state.selectedExe;
      const showAction = !mfgInstalled || mfgUpdate || mfgDiff;
      mfgBtn.classList.toggle("hidden", !showAction);
      mfgBtn.classList.toggle("opti-btn-update", mfgInstalled && (mfgUpdate || mfgDiff));
      if (!mfgInstalled) mfgBtn.textContent = t("Установить плагин", "Install plugin");
      else if (mfgUpdate && normModuleTag(mfgSelectedTag) === normModuleTag(state.mfgReleases[0]?.tag)) mfgBtn.textContent = t(`Обновить до ${mfgSelectedTag}`, `Update to ${mfgSelectedTag}`);
      else if (mfgDiff) mfgBtn.textContent = t(`Установить ${mfgSelectedTag}`, `Install ${mfgSelectedTag}`);
    }
    if (mfgStatus) {
      const verNote = mfgInstalledVer ? ` (${escapeHtml(mfgInstalledVer)})` : "";
      const asiFlag = state.config?.loadAsiPlugins === false ? "LoadAsiPlugins=false" : "LoadAsiPlugins=true";
      mfgStatus.innerHTML = mfgInstalled
        ? t(`Установлен <code>MFGUnlocker.asi</code>${verNote} · <code>${asiFlag}</code>.`, `Installed <code>MFGUnlocker.asi</code>${verNote} · <code>${asiFlag}</code>.`)
        : t("Ставит <code>MFGUnlocker.asi</code> в <code>optiscaler\\plugins</code> и включает <code>LoadAsiPlugins=true</code>.", "Installs <code>MFGUnlocker.asi</code> into <code>optiscaler\\plugins</code> and enables <code>LoadAsiPlugins=true</code>.");
    }

    const xefgBtn = $("opti-xefg-btn");
    const xefgStatus = $("opti-xefg-status");
    const xefgInstalled = Boolean(state.game?.xefgInstalled);
    const xefgInstalledVer = state.game?.xefgVersion || "";
    const xefgVariant = state.game?.xefgVariant || null;
    const xefgSelectedTag = state.selectedXefgTag || state.xefgReleases[0]?.tag || "";
    const xefgUpdate = hasXefgUpdate();
    const xefgVariantMismatch = Boolean(
      xefgInstalled
      && xefgVariant
      && xefgVariant !== "legacy"
      && xefgVariant !== state.xefgSource
    );
    const xefgDiff = Boolean(
      xefgInstalled
      && normModuleTag(xefgInstalledVer)
      && normModuleTag(xefgSelectedTag)
      && normModuleTag(xefgSelectedTag) !== normModuleTag(xefgInstalledVer)
    ) || xefgVariantMismatch;

    if (xefgBtn) {
      xefgBtn.disabled = state.operating || !state.selectedExe;
      const showAction = !xefgInstalled || xefgUpdate || xefgDiff;
      xefgBtn.classList.toggle("hidden", !showAction);
      xefgBtn.classList.toggle("opti-btn-update", xefgInstalled && (xefgUpdate || xefgDiff));
      if (!xefgInstalled) xefgBtn.textContent = t("Установить DLL", "Install DLL");
      else if (xefgVariantMismatch) xefgBtn.textContent = t(`Установить ${xefgSelectedTag}`, `Install ${xefgSelectedTag}`);
      else if (xefgUpdate && normModuleTag(xefgSelectedTag) === normModuleTag(state.xefgReleases[0]?.tag)) xefgBtn.textContent = t(`Обновить до ${xefgSelectedTag}`, `Update to ${xefgSelectedTag}`);
      else if (xefgDiff) xefgBtn.textContent = t(`Установить ${xefgSelectedTag}`, `Install ${xefgSelectedTag}`);
    }
    if (xefgStatus) {
      const verNote = xefgInstalledVer ? ` (${escapeHtml(xefgInstalledVer)})` : "";
      const selectedPath = escapeHtml(xefgInstallPath());
      const selectedLabel = escapeHtml(xefgSourceLabel());
      if (xefgInstalled) {
        const installedPath = escapeHtml(xefgVariantPath(xefgVariant));
        const installedLabel = xefgVariant === "valarck"
          ? escapeHtml(xefgSourceLabel("valarck"))
          : xefgVariant === "fakemichau"
            ? escapeHtml(xefgSourceLabel("fakemichau"))
            : t("прежняя версия", "legacy");
        const switchNote = xefgVariantMismatch
          ? t(` Выбран источник ${selectedLabel}: установка заменит файлы на <code>${selectedPath}</code>.`, ` Selected source ${selectedLabel}: installing will replace files with <code>${selectedPath}</code>.`)
          : "";
        xefgStatus.innerHTML = t(
          `Установлен <code>dlssg_to_xefg_intel_is_better.dll</code>${verNote} · ${installedLabel} · <code>${installedPath}</code>.${switchNote}`,
          `Installed <code>dlssg_to_xefg_intel_is_better.dll</code>${verNote} · ${installedLabel} · <code>${installedPath}</code>.${switchNote}`
        );
      } else {
        xefgStatus.innerHTML = t(
          `Ставит <code>dlssg_to_xefg_intel_is_better.dll</code> и <code>${selectedPath}</code> (${selectedLabel}).`,
          `Installs <code>dlssg_to_xefg_intel_is_better.dll</code> and <code>${selectedPath}</code> (${selectedLabel}).`
        );
      }
    }

    const removeBtn = $("opti-fg-remove-btn");
    if (removeBtn) {
      removeBtn.classList.toggle("hidden", !(mfgInstalled || xefgInstalled));
      removeBtn.disabled = state.operating || !state.selectedExe;
    }
  }

  async function loadMfgReleases(refresh = false) {
    if (!invoke || state.mfgReleasesLoading) return;
    state.mfgReleasesLoading = true;
    state.mfgReleasesError = "";
    renderMfgReleases();
    try {
      const res = await invoke("optiscaler_mfg_releases", { refresh });
      state.mfgReleases = Array.isArray(res?.releases) ? res.releases : [];
      state.mfgReleasesLoaded = true;
      state.mfgReleasesError = res?.stale && res?.error ? res.error : "";
    } catch (err) {
      state.mfgReleasesError = errorText(err);
    } finally {
      state.mfgReleasesLoading = false;
      renderMfgReleases();
      if (state.libraryScanned) renderLibrary();
    }
  }

  let xefgLoadSeq = 0;

  function setXefgSource(source) {
    const next = xefgSourceKey(source);
    if (next === state.xefgSource) return;
    state.xefgSource = next;
    writeStorage("optiXefgSource", next);
    state.xefgReleases = [];
    state.xefgReleasesLoaded = false;
    state.xefgReleasesError = "";
    state.selectedXefgTag = "";
    renderXefgReleases();
    loadXefgReleases(false);
  }

  async function loadXefgReleases(refresh = false) {
    if (!invoke) return;
    const seq = ++xefgLoadSeq;
    const source = state.xefgSource;
    state.xefgReleasesLoading = true;
    state.xefgReleasesError = "";
    renderXefgReleases();
    try {
      const res = await invoke("optiscaler_xefg_releases", { refresh, source });
      if (seq !== xefgLoadSeq) return;
      state.xefgReleases = Array.isArray(res?.releases) ? res.releases : [];
      state.xefgReleasesLoaded = true;
      state.xefgReleasesError = res?.stale && res?.error ? res.error : "";
    } catch (err) {
      if (seq !== xefgLoadSeq) return;
      state.xefgReleasesError = errorText(err);
    } finally {
      if (seq === xefgLoadSeq) {
        state.xefgReleasesLoading = false;
        renderXefgReleases();
        if (state.libraryScanned) renderLibrary();
      }
    }
  }

  let unityReleasesSeq = 0;

  async function loadUnityReleases(refresh = false) {
    if (!invoke) return;
    const allLoaded = state.unityBridgeReleasesLoaded && state.unityMfgReleasesLoaded && state.unityXefgReleasesLoaded;
    if (!refresh && allLoaded) {
      renderUnityPack();
      return;
    }
    if (state.unityBridgeReleasesLoading || state.unityMfgReleasesLoading || state.unityXefgReleasesLoading) return;
    const seq = ++unityReleasesSeq;
    state.unityBridgeReleasesLoading = true;
    state.unityMfgReleasesLoading = true;
    state.unityXefgReleasesLoading = true;
    state.unityBridgeReleasesError = "";
    state.unityMfgReleasesError = "";
    state.unityXefgReleasesError = "";
    renderUnityPack();
    const [bridgeRes, mfgRes, xefgRes] = await Promise.allSettled([
      invoke("optiscaler_bridge_releases", { refresh }),
      invoke("optiscaler_mfg_releases", { refresh }),
      invoke("optiscaler_xefg_releases", { refresh, source: "fakemichau" }),
    ]);
    if (seq !== unityReleasesSeq) return;
    const apply = (res, listKey, loadedKey, errorKey) => {
      if (res.status === "fulfilled") {
        const data = res.value;
        state[listKey] = Array.isArray(data?.releases) ? data.releases : [];
        state[loadedKey] = true;
        state[errorKey] = data?.stale && data?.error ? data.error : "";
      } else {
        state[errorKey] = errorText(res.reason);
      }
    };
    apply(bridgeRes, "unityBridgeReleases", "unityBridgeReleasesLoaded", "unityBridgeReleasesError");
    apply(mfgRes, "unityMfgReleases", "unityMfgReleasesLoaded", "unityMfgReleasesError");
    apply(xefgRes, "unityXefgReleases", "unityXefgReleasesLoaded", "unityXefgReleasesError");
    state.unityBridgeReleasesLoading = false;
    state.unityMfgReleasesLoading = false;
    state.unityXefgReleasesLoading = false;
    const resolveTag = (list, selected) => (list.some((rel) => rel.tag === selected) ? selected : (list[0]?.tag || ""));
    state.selectedUnityBridgeTag = resolveTag(state.unityBridgeReleases, state.selectedUnityBridgeTag);
    state.selectedUnityMfgTag = resolveTag(state.unityMfgReleases, state.selectedUnityMfgTag);
    state.selectedUnityXefgTag = resolveTag(state.unityXefgReleases, state.selectedUnityXefgTag);
    writeStorage("optiUnityBridgeTag", state.selectedUnityBridgeTag);
    writeStorage("optiUnityMfgTag", state.selectedUnityMfgTag);
    writeStorage("optiUnityXefgTag", state.selectedUnityXefgTag);
    renderUnityPack();
  }

  function renderUnityPack() {
    const note = $("unity-pack-note");
    const syncSelect = (id, list, selectedKey, loading, error) => {
      const select = $(id);
      if (!select) return;
      select.replaceChildren();
      if (!list.length) {
        const opt = document.createElement("option");
        opt.value = "";
        opt.textContent = loading
          ? t("Загрузка…", "Loading…")
          : error
            ? t("Ошибка загрузки версий (будет установлена последняя)", "Failed to load versions (latest will be installed)")
            : t("Последняя версия", "Latest release");
        select.appendChild(opt);
        select.value = "";
        select.disabled = true;
        return;
      }
      list.forEach((rel) => {
        const opt = document.createElement("option");
        opt.value = rel.tag;
        opt.textContent = formatReleaseLabel(rel);
        select.appendChild(opt);
      });
      const resolved = list.some((rel) => rel.tag === state[selectedKey]) ? state[selectedKey] : list[0].tag;
      state[selectedKey] = resolved;
      select.value = resolved;
      select.disabled = state.operating || state.inspecting;
    };
    syncSelect("unity-bridge-select", state.unityBridgeReleases, "selectedUnityBridgeTag", state.unityBridgeReleasesLoading, state.unityBridgeReleasesError);
    syncSelect("unity-mfg-select", state.unityMfgReleases, "selectedUnityMfgTag", state.unityMfgReleasesLoading, state.unityMfgReleasesError);
    syncSelect("unity-xefg-select", state.unityXefgReleases, "selectedUnityXefgTag", state.unityXefgReleasesLoading, state.unityXefgReleasesError);
    if (note) {
      const loading = state.unityBridgeReleasesLoading || state.unityMfgReleasesLoading || state.unityXefgReleasesLoading;
      const hasError = Boolean(state.unityBridgeReleasesError || state.unityMfgReleasesError || state.unityXefgReleasesError);
      let text = `Upscaler → DLSS-G → MFGUnlocker · ${t("Можно выбрать версии компонентов; по умолчанию используются последние.", "You can choose component versions; latest are used by default.")}`;
      if (loading) text += ` · ${t("Загрузка версий компонентов Unity…", "Loading Unity component versions…")}`;
      else if (hasError) text += ` · ${t("Список версий компонентов недоступен (будет установлена последняя)", "Component version list unavailable (latest will be installed)")}`;
      note.textContent = text;
    }
  }

  async function loadReleases(channel = state.channel, refresh = false) {
    if (!invoke || state.releasesLoading[channel]) return;
    state.releasesLoading[channel] = true;
    state.releasesError = "";
    renderReleases();
    try {
      const res = await invoke("optiscaler_releases", { channel, refresh });
      state.releases[channel] = Array.isArray(res?.releases) ? res.releases : [];
      state.releasesLoaded[channel] = true;
      state.releasesError = res?.stale && res?.error ? res.error : "";
    } catch (err) {
      state.releasesError = errorText(err);
    } finally {
      state.releasesLoading[channel] = false;
      renderReleases();
      if (state.libraryScanned) renderLibrary();
    }
  }

  function renderProxies() {
    const container = $("opti-proxy-grid");
    const note = $("opti-proxy-note");
    const dest = $("opti-proxy-destination");
    if (!container) return;

    const exe = currentExeObj();
    const conflicts = new Set((exe?.existingProxies || []).map((p) => p.toLowerCase()));
    container.replaceChildren();

    for (const proxy of PROXIES) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "opti-proxy-pill";
      btn.textContent = proxy;
      const isActive = state.proxy.toLowerCase() === proxy;
      const isConflict = conflicts.has(proxy);
      btn.classList.toggle("active", isActive);
      btn.classList.toggle("conflict", isConflict);
      btn.setAttribute("aria-pressed", String(isActive));
      btn.addEventListener("click", () => {
        state.proxy = proxy;
        renderProxies();
      });
      container.appendChild(btn);
    }

    if (dest) {
      dest.textContent = exe?.installDir ? `${exe.installDir}\\${state.proxy}` : "—";
    }
    if (note) {
      const isVulkan = Boolean(state.game?.isVulkan);
      if (conflicts.has(state.proxy.toLowerCase())) {
        note.textContent = t(
          `В папке уже есть сторонний ${state.proxy}. Перед заменой будет создана резервная копия в .cgs-optiscaler-backup, либо выберите другой proxy DLL.`,
          `A foreign ${state.proxy} already exists in this folder. A backup will be saved in .cgs-optiscaler-backup before replacing, or choose another proxy DLL.`
        );
        note.className = "opti-note warning";
      } else if (isVulkan && state.proxy.toLowerCase() === "winmm.dll") {
        note.textContent = t(
          "Обнаружена игра на Vulkan — автоматически выбран winmm.dll для корректной работы OptiScaler и всех функций плагинов.",
          "Vulkan game detected — winmm.dll selected automatically so OptiScaler and all plugin features work properly."
        );
        note.className = "opti-note opti-note-info";
      } else if (isVulkan) {
        note.textContent = t(
          "Обнаружена игра на Vulkan — с dxgi.dll OptiScaler и плагины могут не работать. Рекомендуется выбрать winmm.dll.",
          "Vulkan game detected — OptiScaler and plugins may not work with dxgi.dll. Selecting winmm.dll is recommended."
        );
        note.className = "opti-note warning";
      } else {
        note.innerHTML = t(
          "dxgi.dll — для большинства игр.<br/>winmm.dll — для игр на Vulkan, чтобы работал OptiScaler и все функции плагинов, а также если dxgi.dll занят ReShade.",
          "dxgi.dll — for most games.<br/>winmm.dll — for Vulkan games so OptiScaler and plugins work properly, or if ReShade uses dxgi.dll."
        );
        note.className = "opti-note";
      }
    }
  }

  function syncSelectValue(select, value, fallback = "auto") {
    if (!select) return;
    const val = String(value ?? "").trim() || fallback;
    const match = [...select.options].find((o) => o.value.toLowerCase() === val.toLowerCase());
    select.value = match ? match.value : fallback;
    window.cgsCustomSelect?.sync(select);
  }

  function renderPresetButtons() {
    const noFgBtn = $("opti-preset-no-fg");
    const withFgBtn = $("opti-preset-with-fg");
    const fgInput = (state.config.fgInput || "").toLowerCase();
    const fgOutput = (state.config.fgOutput || "").toLowerCase();
    const fgNvgx = (state.config.fgNvgx || "").toLowerCase();
    const isNoFg = fgInput === "upscaler" && fgOutput === "dlssg" && fgNvgx === "mfgunlocker";
    const isWithFg = fgInput === "nvngxfg" && fgNvgx === "mfgunlocker";
    if (noFgBtn) {
      noFgBtn.classList.toggle("active", isNoFg);
      noFgBtn.disabled = state.operating || !state.selectedExe;
    }
    if (withFgBtn) {
      withFgBtn.classList.toggle("active", isWithFg);
      withFgBtn.disabled = state.operating || !state.selectedExe;
    }
  }

  function isUnity() {
    return state.game?.profile ? state.game.profile === "unity" : state.game?.engine === "Unity";
  }

  function renderFgOptions(select, choices, value) {
    if (!select) return;
    select.replaceChildren(...Object.entries(choices).map(([v, label]) => new Option(label, v)));
    // Сохраняем текущее значение из INI видимым, но не предлагаем его для нового выбора
    if (!Object.hasOwn(choices, value)) {
      const current = new Option(value, value);
      current.hidden = current.disabled = true;
      select.add(current);
    }
    select.value = value;
    window.cgsCustomSelect?.sync(select);
  }

  function renderFg() {
    for (const [field, , id, choices] of window.cgsFgFields(isUnity())) {
      const select = $(id);
      const value = state.config[field] || "auto";
      renderFgOptions(select, choices, value);
      if (select) select.disabled = state.operating;
    }
    const hint = $("opti-fg-nvgx-hint");
    if (hint) {
      hint.textContent = t(
        "Изменения FG могут потребовать перезапуска игры.",
        "FG changes may require restarting the game."
      );
    }
  }

  let pendingFg = Promise.resolve();
  function changeFg(field, value) {
    const exe = state.selectedExe;
    const game = state.game;
    const previous = state.config[field];
    state.config[field] = value;
    renderFg();
    renderPresetButtons();
    if (!invoke || !game?.installed || !exe || state.operating) return;
    pendingFg = pendingFg.then(async () => {
      try {
        const raw = await invoke("optiscaler_fg_change", { exe, resolved: null, field, value });
        if (game !== state.game || exe !== state.selectedExe) return;
        game.rawIni = raw;
        const rawEl = $("opti-raw-ini");
        if (rawEl) rawEl.value = raw;
        flashAutosaveBadge(t("Сохранено", "Saved"));
      } catch (err) {
        if (game === state.game && exe === state.selectedExe && state.config[field] === value) {
          state.config[field] = previous;
          renderFg();
        }
        toast(errorText(err), "error");
      }
    });
  }

  function renderConfigControls() {
    syncSelectValue($("opti-upscaler"), "auto", "auto");
    syncSelectValue($("opti-spoofing"), state.config.spoofing, "auto");
    renderFgOptions($("opti-fg-enabled"), { true: t("Включено", "On") }, state.config.fgEnabled || "auto");
    renderFg();

    const shortcut = $("opti-shortcut");
    if (shortcut) {
      const normalized = normalizeShortcutKey(state.config.shortcutKey || "0x2D");
      state.config.shortcutKey = normalized;
      let match = [...shortcut.options].find((o) => o.value.toLowerCase() === normalized.toLowerCase());
      if (!match) {
        match = document.createElement("option");
        match.value = normalized;
        match.textContent = normalized;
        match.dataset.customShortcut = "1";
        shortcut.appendChild(match);
      }
      shortcut.value = match.value;
      window.cgsCustomSelect?.sync(shortcut);
    }

    const overlay = $("opti-overlay-menu");
    if (overlay) overlay.checked = state.config.overlayMenu !== false;
    const fps = $("opti-show-fps");
    if (fps) fps.checked = Boolean(state.config.showFps);
    const logToFile = $("opti-log-to-file");
    if (logToFile) logToFile.checked = Boolean(state.config.logToFile);

    renderPresetButtons();
    renderFgModulesControls();
  }

  function renderSceneButton(game) {
    const btn = $("scene-install");
    if (!btn) return;
    const update = window.cgsSceneUpdate(game.installedVersion, sceneLatest);
    btn.textContent = game.installedChannel === "scene-feed"
      ? (update ? t("Обновить до ", "Update to ") + sceneLatest : t("Проверить и обновить", "Check and update"))
      : t("Установить Scene Feed", "Install Scene Feed");
  }

  async function installScene() {
    const updating = state.game?.installedChannel === "scene-feed";
    if (!invoke || state.operating || state.inspecting || isUnity() || (!updating && !state.game?.sceneFeedAvailable) || !state.selectedExe) return;
    const exe = state.selectedExe;
    const name = state.game.gameName;
    const game = state.game;
    clearTimeout(autosaveTimer);
    setOperatingUi(true);
    reportBusy("opti-preset", true);
    setProgress(true, "Scene Feed · MFGUnlocker", "", null);
    try {
      const result = updating
        ? await invoke("optiscaler_scene_update", { exe })
        : await invoke("optiscaler_scene_feed", { exe, proxy: state.proxy });
      toast(result.title);
      await inspectGame(exe, name, exe);
      const badges = await invoke("optiscaler_scan_badges", { gameDirs: [game.gameDir] });
      for (const badge of badges || []) state.badges.set(badge.gameDir, badge);
      renderLibrary();
    } catch (error) {
      toast(errorText(error), "error");
    } finally {
      setProgress(false);
      reportBusy("opti-preset", false);
      setOperatingUi(false);
      renderDetail();
    }
  }

  function renderDetail() {
    const game = state.game;
    if (!game) return;
    $("opti-workspace")?.classList.remove("opti-loading");

    const sceneInstalled = game.installedChannel === "scene-feed";
    const scene = game.profile ? game.profile === "scene-feed" : !isUnity() && (sceneInstalled || (!game.installed && game.sceneFeedAvailable));
    $("opti-workspace")?.classList.toggle("scene-game", Boolean(scene));
    $("scene-pack")?.classList.toggle("hidden", !scene);
    renderSceneButton(game);
    const sceneDesc = $("scene-description");
    if (sceneDesc) {
      sceneDesc.textContent = sceneInstalled
        ? `${game.installedVersion} · ${t("Proxy DLL и MFGUnlocker обновляются вместе. Настройки сохраняются.", "Proxy DLL and MFGUnlocker update together. Settings are preserved.")}`
        : t("Для игр без встроенного апскейлера. Плагин ищет данные для масштабирования и генерации кадров. Совместимость зависит от игры. Перед установкой закройте игру.", "For games without native upscaling. The plugin looks for data for upscaling and frame generation. Compatibility varies. Close the game first.");
    }
    const sceneComp = $("scene-components");
    if (sceneComp) {
      sceneComp.textContent = t("Nightly с полным набором Streamline, специальной Proxy DLL и одним плагином MFGUnlocker.asi.", "Nightly with full Streamline, a matched proxy DLL and MFGUnlocker.asi as the only plugin.");
    }
    $("opti-workspace")?.classList.toggle("unity-game", isUnity());
    $("unity-pack")?.classList.toggle("hidden", !isUnity());
    if (isUnity()) {
      if (rr.open) showTools(false);
      const unityStatus = $("unity-pack-status");
      if (unityStatus) {
        unityStatus.textContent = game.unityBridgeInstalled && game.mfgUnlockerInstalled && game.xefgInstalled
          ? [t("Комплект установлен", "Bundle installed"), game.bridgeVersion && `Bridge ${game.bridgeVersion}`, game.mfgUnlockerVersion && `MFGUnlocker ${game.mfgUnlockerVersion}`, game.xefgVersion && `dlssg-to-xefg ${game.xefgVersion}`].filter(Boolean).join(" · ")
          : t("Все три компонента установятся вместе с OptiScaler.", "All three components will install with OptiScaler.");
      }
      renderUnityPack();
      if (!state.unityBridgeReleasesLoaded || !state.unityMfgReleasesLoaded || !state.unityXefgReleasesLoaded) {
        loadUnityReleases(false);
      }
    }

    $("opti-game-title").textContent = game.gameName;
    $("opti-engine-value").textContent = game.engine || "—";
    $("opti-exe-count").textContent = String(game.exes?.length || 0);

    const stateChip = $("opti-state-chip");
    if (stateChip) {
      if (game.installed) {
        const ver = game.installedVersion ? ` ${game.installedVersion}` : "";
        const prx = game.installedProxy ? ` · ${game.installedProxy}` : "";
        stateChip.textContent = `${t("УСТАНОВЛЕН", "INSTALLED")}${ver}${prx}`;
        stateChip.classList.add("installed");
      } else {
        stateChip.textContent = t("НЕ УСТАНОВЛЕН", "NOT INSTALLED");
        stateChip.classList.remove("installed");
      }
    }

    const tags = $("opti-upscaler-tags");
    if (tags) {
      tags.replaceChildren();
      const list = game.detectedUpscalers || [];
      if (!list.length && !game.isVulkan) {
        const span = document.createElement("span");
        span.className = "opti-upscaler-tag";
        span.textContent = t("Встроенные апскейлеры не обнаружены", "No built-in upscalers detected");
        tags.appendChild(span);
      } else {
        list.forEach((label) => {
          const span = document.createElement("span");
          span.className = `opti-tech-badge ${label.toLowerCase()}`;
          span.textContent = label;
          tags.appendChild(span);
        });
        if (game.isVulkan) {
          const vk = document.createElement("span");
          vk.className = "opti-tech-badge vulkan";
          vk.textContent = "Vulkan";
          tags.appendChild(vk);
        }
      }
    }

    const exeSelect = $("opti-exe-select");
    if (exeSelect) {
      exeSelect.replaceChildren();
      if (!game.exes?.length) {
        const opt = document.createElement("option");
        opt.value = "";
        opt.textContent = t("EXE-файлы не найдены", "No EXE files found");
        exeSelect.appendChild(opt);
        exeSelect.disabled = true;
      } else {
        exeSelect.disabled = false;
        game.exes.forEach((exe) => {
          const opt = document.createElement("option");
          opt.value = exe.path;
          const tag = exe.hasOptiscaler ? ` [${exe.installedVersion || "OptiScaler"}]` : "";
          opt.textContent = `${exe.relativePath}${tag}`;
          exeSelect.appendChild(opt);
        });
        exeSelect.value = state.selectedExe || game.exes[0].path;
      }
      window.cgsCustomSelect?.sync(exeSelect);
    }

    const rawIni = $("opti-raw-ini");
    if (rawIni) rawIni.value = game.rawIni || "";

    $("opti-uninstall-btn")?.classList.toggle("hidden", !game.installed);

    const installBtn = $("opti-install-btn");
    if (installBtn) {
      installBtn.disabled = state.operating || !game.exes?.length;
      const span = installBtn.querySelector("span");
      if (span) {
        span.textContent = isUnity()
          ? (game.installed ? t("Обновить комплект Unity", "Update Unity bundle") : t("Установить комплект Unity", "Install Unity bundle"))
          : game.installed
            ? t("Обновить / переустановить OptiScaler", "Update / Reinstall OptiScaler")
            : t("Установить OptiScaler", "Install OptiScaler");
      }
    }

    renderProxies();
    renderConfigControls();
    renderReleases();
    renderMfgReleases();
    renderXefgReleases();
  }

  let inspectToken = 0;

  function pathBasename(path) {
    return String(path || "").split(/[\\/]/).filter(Boolean).pop() || "";
  }

  // Панель настроек открывается сразу, не дожидаясь ответа optiscaler_inspect
  function renderInspectLoading(path, displayName = "") {
    const title = displayName || pathBasename(path) || String(path || "");
    const titleEl = $("opti-game-title");
    if (titleEl) titleEl.textContent = title;
    const chip = $("opti-state-chip");
    if (chip) {
      chip.textContent = t("Проверяем…", "Checking…");
      chip.classList.remove("installed");
    }
    const engine = $("opti-engine-value");
    if (engine) engine.textContent = "…";
    const exeCount = $("opti-exe-count");
    if (exeCount) exeCount.textContent = "…";
    $("opti-upscaler-tags")?.replaceChildren();
    $("opti-uninstall-btn")?.classList.add("hidden");
    const installBtn = $("opti-install-btn");
    if (installBtn) installBtn.disabled = true;
    const workspace = $("opti-workspace");
    workspace?.classList.remove("scene-game", "unity-game");
    workspace?.classList.add("opti-loading");
    renderUnityPack();
  }

  async function inspectGame(path, displayName = "", selectedExe = null) {
    if (!invoke || !path || state.inspecting || rr.busy) return;
    const token = ++inspectToken;
    const previousGame = state.game;
    const previousExe = state.selectedExe;
    const previousProxy = state.proxy;
    const previousConfig = state.config;
    const previousDetail = state.detail;
    state.inspecting = true;
    renderUpdateAllButton();
    reportBusy("opti-inspect", true);
    setDetailMode(true);
    renderInspectLoading(path, displayName);
    try {
      const result = await invoke("optiscaler_inspect", { path, selectedExe });
      if (token !== inspectToken) return;
      if (displayName) result.gameName = displayName;
      state.game = result;
      if (result.installedChannel === "scene-feed") {
        checkSceneVersion().then(() => {
          if (state.game === result) renderSceneButton(result);
          if (state.libraryScanned && !state.batchUpdating) renderLibrary();
        });
      }
      state.selectedExe = result.selectedExe || result.exes?.[0]?.path || "";
      const detectedProxy = (result.installedProxy || "").toLowerCase();
      state.proxy = PROXIES.includes(detectedProxy)
        ? detectedProxy
        : result.isVulkan || (result.sceneFeedAvailable && result.exes?.find((x) => x.path === state.selectedExe)?.existingProxies?.includes("dxgi.dll"))
          ? "winmm.dll"
          : "dxgi.dll";
      if (result.config) {
        state.config = {
          gpuPreset: "auto",
          upscaler: "auto",
          spoofing: result.config.spoofing || "auto",
          shortcutKey: normalizeShortcutKey(result.config.shortcutKey || "0x2D"),
          overlayMenu: result.config.overlayMenu !== false,
          showFps: Boolean(result.config.showFps),
          fgEnabled: result.config.fgEnabled || "auto",
          fgInput: result.config.fgInput || "auto",
          fgOutput: result.config.fgOutput || "auto",
          fgNvgx: result.config.fgNvgx || "auto",
          loadAsiPlugins: Boolean(result.config.loadAsiPlugins),
          logToFile: Boolean(result.config.logToFile),
        };
      }
      if (isUnity() && !result.installed) {
        Object.assign(state.config, { fgInput: "upscaler", fgOutput: "dlssg", fgNvgx: "MFGUnlocker" });
      }
      lastSavedConfigKey = configKey();
      setLogs([]);
      setDetailMode(true);
      renderDetail();
      if (rr.open) loadTools();
      if (!state.releasesLoaded[state.channel]) loadReleases(state.channel, false);
      if (!state.mfgReleasesLoaded) loadMfgReleases(false);
      if (!state.xefgReleasesLoaded) loadXefgReleases(false);
    } catch (err) {
      if (token !== inspectToken) return;
      if (previousGame) {
        state.game = previousGame;
        state.selectedExe = previousExe;
        state.proxy = previousProxy;
        state.config = previousConfig;
        if (previousDetail) {
          setDetailMode(true);
          renderDetail();
        } else {
          setDetailMode(false);
        }
      } else {
        state.game = null;
        setDetailMode(false);
      }
      toast(errorText(err), "error");
    } finally {
      state.inspecting = false;
      renderUpdateAllButton();
      renderUnityPack();
      reportBusy("opti-inspect", false);
    }
  }

  function setProgress(visible, text = "", meta = "", percent = null) {
    const wrap = $("opti-progress-wrap");
    const textEl = $("opti-progress-text");
    const metaEl = $("opti-progress-meta");
    const track = $("opti-progress-bar");
    const fill = $("opti-progress-fill");
    if (!wrap) return;
    wrap.classList.toggle("hidden", !visible);
    $("opti-action-dock")?.classList.toggle("opti-busy", visible);
    if (!visible) return;
    if (textEl) textEl.textContent = text;
    if (metaEl) metaEl.textContent = meta;
    setBarPercent(track, fill, percent);
  }

  function setOperatingUi(operating) {
    state.operating = operating;
    const sceneBtn = $("scene-install");
    if (sceneBtn) sceneBtn.disabled = operating;
    for (const [, , id] of window.cgsFgFields()) {
      const el = $(id);
      if (el) el.disabled = operating;
    }
    $("rr-main").disabled = $("rr-tools").disabled = $("opti-back").disabled = operating;
    const cancelBtn = $("opti-cancel-btn");
    const installBtn = $("opti-install-btn");
    const uninstallBtn = $("opti-uninstall-btn");
    const saveBtn = $("opti-save-raw-btn");
    if (cancelBtn) {
      cancelBtn.classList.toggle("hidden", !operating);
      cancelBtn.disabled = false;
      cancelBtn.textContent = t("Отменить", "Cancel");
    }
    if (installBtn) installBtn.disabled = operating || !state.game?.exes?.length;
    if (uninstallBtn) uninstallBtn.disabled = operating;
    if (saveBtn) saveBtn.disabled = operating;
    renderPresetButtons();
    renderFgModulesControls();
    renderUnityPack();
    renderCacheInfo();
    renderUpdateAllButton();
  }

  function refreshBadgesAsync() {
    if (!state.games.length || !invoke) return;
    invoke("optiscaler_scan_badges", { gameDirs: state.games.map((g) => g.gameDir) })
      .then((badges) => {
        state.badges.clear();
        (badges || []).forEach((b) => state.badges.set(b.gameDir, b));
        renderLibrary();
      })
      .catch(() => {});
  }

  async function installOptiscaler() {
    if (!invoke || state.operating || !state.selectedExe) return;
    const list = state.releases[state.channel] || [];
    const selectedRel = list.find((r) => r.tag === state.selectedReleaseTag);

    if (!state.localArchivePath && !selectedRel) {
      toast(t("Выберите версию OptiScaler или локальный архив (.7z / .zip).", "Select an OptiScaler version or a local archive (.7z / .zip)."), "error");
      return;
    }

    setOperatingUi(true);
    reportBusy("opti-install-btn", true);
    setProgress(true, t("Подготовка установки OptiScaler…", "Preparing OptiScaler installation…"), "", null);
    setLogs([]);

    try {
      const versionLabel = state.localArchivePath
        ? (state.localArchivePath.split(/[\\/]/).pop() || "local").replace(/\.(7z|zip)$/i, "")
        : selectedRel.tag;
      const result = await invoke("optiscaler_install", {
        request: {
          exePath: state.selectedExe,
          channel: state.localArchivePath ? "local" : state.channel,
          version: versionLabel,
          assetName: state.localArchivePath ? null : selectedRel.assetName,
          downloadUrl: state.localArchivePath ? null : selectedRel.downloadUrl,
          localArchivePath: state.localArchivePath || null,
          proxyDll: state.proxy,
          config: state.config,
          digest: selectedRel?.digest || null,
          ...(isUnity() ? {
            unityBridgeVersion: state.selectedUnityBridgeTag || null,
            unityMfgVersion: state.selectedUnityMfgTag || null,
            unityXefgVersion: state.selectedUnityXefgTag || null,
          } : {}),
        },
      });
      setProgress(false);
      setLogs(result?.logs || []);
      toast(result?.message || t("OptiScaler установлен", "OptiScaler installed"), "success");
      if (!state.localArchivePath && selectedRel) selectedRel.cached = true;
      const prevName = state.game?.gameName || "";
      await inspectGame(state.game?.gameDir || state.selectedExe, prevName, state.selectedExe || null);
      refreshBadgesAsync();
      refreshCacheInfo();
    } catch (err) {
      setProgress(false);
      const msg = errorText(err);
      setLogs([msg]);
      toast(msg, msg.includes("отменена") ? "warning" : "error");
    } finally {
      setOperatingUi(false);
      reportBusy("opti-install-btn", false);
      renderDetail();
    }
  }

  async function cancelInstall() {
    if (!invoke || !state.operating) return;
    const cancelBtn = $("opti-cancel-btn");
    if (cancelBtn) {
      cancelBtn.disabled = true;
      cancelBtn.textContent = t("Отменяем…", "Cancelling…");
    }
    try {
      await invoke("optiscaler_cancel_install");
    } catch (_) {}
  }

  async function installMfgUnlocker() {
    if (!invoke || state.operating || !state.selectedExe) return;
    const selectedRel = state.mfgReleases.find((r) => r.tag === state.selectedMfgTag) || state.mfgReleases[0] || null;
    setOperatingUi(true);
    reportBusy("opti-mfg-btn", true);
    setProgress(
      true,
      t(
        `Загрузка и установка MFG Unlocker${selectedRel ? ` ${selectedRel.tag}` : ""}…`,
        `Downloading and installing MFG Unlocker${selectedRel ? ` ${selectedRel.tag}` : ""}…`
      ),
      "",
      null
    );
    try {
      const result = await invoke("optiscaler_install_mfg_unlocker", {
        exePath: state.selectedExe,
        version: selectedRel ? selectedRel.tag : null,
        assetName: selectedRel ? selectedRel.assetName : null,
        downloadUrl: selectedRel ? selectedRel.downloadUrl : null,
        digest: selectedRel?.digest || null,
      });
      setProgress(false);
      setLogs(result?.logs || []);
      if (selectedRel) selectedRel.cached = true;
      toast(result?.message || t("Плагин установлен", "Plugin installed"), "success");
      const prevName = state.game?.gameName || "";
      await inspectGame(state.game?.gameDir || state.selectedExe, prevName, state.selectedExe || null);
      refreshCacheInfo();
    } catch (err) {
      setProgress(false);
      const msg = errorText(err);
      setLogs([msg]);
      toast(msg, msg.includes("отменена") ? "warning" : "error");
    } finally {
      setOperatingUi(false);
      reportBusy("opti-mfg-btn", false);
      renderDetail();
    }
  }

  async function installXefg() {
    if (!invoke || state.operating || !state.selectedExe) return;
    const selectedRel = state.xefgReleases.find((r) => r.tag === state.selectedXefgTag) || state.xefgReleases[0] || null;
    setOperatingUi(true);
    reportBusy("opti-xefg-btn", true);
    setProgress(
      true,
      t(
        `Загрузка и установка dlssg-to-xefg${selectedRel ? ` ${selectedRel.tag}` : ""}…`,
        `Downloading and installing dlssg-to-xefg${selectedRel ? ` ${selectedRel.tag}` : ""}…`
      ),
      "",
      null
    );
    try {
      const result = await invoke("optiscaler_install_xefg", {
        exePath: state.selectedExe,
        version: selectedRel ? selectedRel.tag : null,
        assetName: selectedRel ? selectedRel.assetName : null,
        downloadUrl: selectedRel ? selectedRel.downloadUrl : null,
        source: state.xefgSource,
        digest: selectedRel?.digest || null,
      });
      setProgress(false);
      setLogs(result?.logs || []);
      if (selectedRel) selectedRel.cached = true;
      toast(result?.message || t("DLL установлена", "DLL installed"), "success");
      const prevName = state.game?.gameName || "";
      await inspectGame(state.game?.gameDir || state.selectedExe, prevName, state.selectedExe || null);
      refreshBadgesAsync();
      refreshCacheInfo();
    } catch (err) {
      setProgress(false);
      const msg = errorText(err);
      setLogs([msg]);
      toast(msg, msg.includes("отменена") ? "warning" : "error");
    } finally {
      setOperatingUi(false);
      reportBusy("opti-xefg-btn", false);
      renderDetail();
    }
  }

  async function uninstallFgModules() {
    if (!invoke || state.operating || !state.selectedExe) return;
    setOperatingUi(true);
    reportBusy("opti-fg-remove-btn", true);
    try {
      const result = await invoke("optiscaler_uninstall_fg_modules", { exePath: state.selectedExe });
      setLogs(result?.logs || []);
      toast(result?.message || t("Модули FG удалены", "FG modules removed"), "success");
      const prevName = state.game?.gameName || "";
      await inspectGame(state.game?.gameDir || state.selectedExe, prevName, state.selectedExe || null);
    } catch (err) {
      const msg = errorText(err);
      setLogs([msg]);
      toast(msg, "error");
    } finally {
      setOperatingUi(false);
      reportBusy("opti-fg-remove-btn", false);
      renderDetail();
    }
  }

  async function applyQuickProfile(preset) {
    if (!invoke || state.operating || !state.selectedExe || isUnity()) return;
    const nextPatch = preset === "with-fg"
      ? { fgEnabled: "true", fgInput: "nvngxfg", fgOutput: "auto", fgNvgx: "MFGUnlocker", loadAsiPlugins: true }
      : { fgEnabled: "true", fgInput: "upscaler", fgOutput: "dlssg", fgNvgx: "MFGUnlocker", loadAsiPlugins: true };

    state.config = { ...state.config, ...nextPatch };
    renderConfigControls();

    setOperatingUi(true);
    reportBusy("opti-preset", true);
    const logs = [];
    setLogs([]);
    setProgress(true, t("Применение быстрого профиля FG…", "Applying quick FG profile…"), "", null);

    try {
      if (!state.game?.installed || state.game?.installedChannel !== "nightly") {
        if (!state.releasesLoaded.nightly) {
          const relRes = await invoke("optiscaler_releases", { channel: "nightly", refresh: false });
          state.releases.nightly = Array.isArray(relRes?.releases) ? relRes.releases : [];
          state.releasesLoaded.nightly = true;
        }
        const latestNightly = state.releases.nightly[0];
        if (!latestNightly && !state.localArchivePath) {
          throw new Error(t("Не удалось получить список Nightly-релизов OptiScaler", "Failed to load OptiScaler Nightly releases"));
        }
        state.channel = "nightly";
        writeStorage("optiChannel", "nightly");
        if (latestNightly) state.selectedReleaseTag = latestNightly.tag;
        const optiRes = await invoke("optiscaler_install", {
          request: {
            exePath: state.selectedExe,
            channel: state.localArchivePath ? "local" : "nightly",
            version: state.localArchivePath
              ? (state.localArchivePath.split(/[\\/]/).pop() || "local").replace(/\.(7z|zip)$/i, "")
              : latestNightly.tag,
            assetName: state.localArchivePath ? null : latestNightly.assetName,
            downloadUrl: state.localArchivePath ? null : latestNightly.downloadUrl,
            localArchivePath: state.localArchivePath || null,
            proxyDll: state.proxy,
            config: state.config,
            digest: latestNightly?.digest || null,
          },
        });
        if (!state.localArchivePath && latestNightly) latestNightly.cached = true;
        if (optiRes?.logs?.length) logs.push(...optiRes.logs);
      }

      if (!state.game?.mfgUnlockerInstalled) {
        if (!state.mfgReleasesLoaded) {
          const mfgRes = await invoke("optiscaler_mfg_releases", { refresh: false }).catch(() => null);
          if (mfgRes?.releases) {
            state.mfgReleases = mfgRes.releases;
            state.mfgReleasesLoaded = true;
          }
        }
        const mfgRel = state.mfgReleases[0] || null;
        const mfgInstall = await invoke("optiscaler_install_mfg_unlocker", {
          exePath: state.selectedExe,
          version: mfgRel ? mfgRel.tag : null,
          assetName: mfgRel ? mfgRel.assetName : null,
          downloadUrl: mfgRel ? mfgRel.downloadUrl : null,
          digest: mfgRel?.digest || null,
        });
        if (mfgRel) mfgRel.cached = true;
        if (mfgInstall?.logs?.length) logs.push(...mfgInstall.logs);
      }

      const xefgNeedsInstall = !state.game?.xefgInstalled
        || Boolean(state.game?.xefgVariant && state.game.xefgVariant !== "legacy" && state.game.xefgVariant !== state.xefgSource);
      if (xefgNeedsInstall) {
        if (!state.xefgReleasesLoaded) {
          const xefgRes = await invoke("optiscaler_xefg_releases", { refresh: false, source: state.xefgSource }).catch(() => null);
          if (xefgRes?.releases) {
            state.xefgReleases = xefgRes.releases;
            state.xefgReleasesLoaded = true;
          }
        }
        const xefgRel = state.xefgReleases[0] || null;
        const xefgInstall = await invoke("optiscaler_install_xefg", {
          exePath: state.selectedExe,
          version: xefgRel ? xefgRel.tag : null,
          assetName: xefgRel ? xefgRel.assetName : null,
          downloadUrl: xefgRel ? xefgRel.downloadUrl : null,
          source: state.xefgSource,
          digest: xefgRel?.digest || null,
        });
        if (xefgRel) xefgRel.cached = true;
        if (xefgInstall?.logs?.length) logs.push(...xefgInstall.logs);
      }

      const saveRes = await invoke("optiscaler_save_config", {
        request: { exePath: state.selectedExe, config: state.config },
      });
      lastSavedConfigKey = configKey();
      if (saveRes?.logs?.length) logs.push(...saveRes.logs);

      setProgress(false);
      setLogs(logs);
      toast(
        preset === "with-fg"
          ? t("Профиль «С FG» применён (NvngxFG → MFGUnlocker)", "Profile “With FG” applied (NvngxFG → MFGUnlocker)")
          : t("Профиль «БЕЗ FG» применён (Upscaler → DLSS-G → MFGUnlocker)", "Profile “No FG” applied (Upscaler → DLSS-G → MFGUnlocker)"),
        "success"
      );
      const prevName = state.game?.gameName || "";
      await inspectGame(state.game?.gameDir || state.selectedExe, prevName, state.selectedExe || null);
      refreshBadgesAsync();
      refreshCacheInfo();
    } catch (err) {
      setProgress(false);
      const msg = errorText(err);
      logs.push(msg);
      setLogs(logs);
      toast(msg, msg.includes("отменена") ? "warning" : "error");
    } finally {
      setOperatingUi(false);
      reportBusy("opti-preset", false);
      renderDetail();
    }
  }

  let autosaveTimer = null;
  let badgeTimer = null;
  let lastSavedConfigKey = "";

  function configKey() {
    return `${state.selectedExe || ""}\n${JSON.stringify(state.config)}`;
  }

  function flashAutosaveBadge(text) {
    const badge = $("opti-autosave-badge");
    if (!badge) return;
    badge.textContent = text;
    badge.classList.add("visible");
    clearTimeout(badgeTimer);
    badgeTimer = setTimeout(() => badge.classList.remove("visible"), 1800);
  }

  function scheduleAutosaveConfig() {
    renderPresetButtons();
    if (!invoke || !state.game?.installed || !state.selectedExe || state.operating) return;
    clearTimeout(autosaveTimer);
    autosaveTimer = setTimeout(async () => {
      if (!invoke || !state.game?.installed || !state.selectedExe || state.operating) return;
      const key = configKey();
      if (key === lastSavedConfigKey) return;
      try {
        await invoke("optiscaler_save_config", {
          request: { exePath: state.selectedExe, config: state.config },
        });
        lastSavedConfigKey = key;
        flashAutosaveBadge(t("Сохранено", "Saved"));
        const refreshed = await invoke("optiscaler_inspect", {
          path: state.game.gameDir || state.selectedExe,
          selectedExe: state.selectedExe || null,
        });
        if (refreshed?.rawIni) {
          state.game.rawIni = refreshed.rawIni;
          const rawEl = $("opti-raw-ini");
          if (rawEl && document.activeElement !== rawEl) rawEl.value = refreshed.rawIni;
        }
      } catch (err) {
        toast(errorText(err), "error");
      }
    }, 180);
  }

  async function saveConfig(useRaw = false) {
    if (!invoke || state.operating || !state.selectedExe) return;
    setOperatingUi(true);
    reportBusy("opti-save-raw-btn", true);
    try {
      const payload = useRaw
        ? { exePath: state.selectedExe, rawIni: $("opti-raw-ini")?.value || "" }
        : { exePath: state.selectedExe, config: state.config };
      const result = await invoke("optiscaler_save_config", { request: payload });
      if (!useRaw) lastSavedConfigKey = configKey();
      setLogs(result?.logs || []);
      toast(result?.message || t("Настройки сохранены", "Settings saved"), "success");
      const prevName = state.game?.gameName || "";
      await inspectGame(state.game?.gameDir || state.selectedExe, prevName, state.selectedExe || null);
    } catch (err) {
      toast(errorText(err), "error");
    } finally {
      setOperatingUi(false);
      reportBusy("opti-save-raw-btn", false);
      renderDetail();
    }
  }

  async function uninstallOptiscaler() {
    if (!invoke || state.operating || !state.selectedExe) return;
    setOperatingUi(true);
    reportBusy("opti-uninstall-btn", true);
    try {
      const result = await invoke("optiscaler_uninstall", { exePath: state.selectedExe });
      setLogs(result?.logs || []);
      toast(result?.message || t("OptiScaler удалён", "OptiScaler removed"), "success");
      const prevName = state.game?.gameName || "";
      await inspectGame(state.game?.gameDir || state.selectedExe, prevName, state.selectedExe || null);
      refreshBadgesAsync();
    } catch (err) {
      toast(errorText(err), "error");
    } finally {
      setOperatingUi(false);
      reportBusy("opti-uninstall-btn", false);
      renderDetail();
    }
  }

  async function chooseGameDirectory() {
    if (!invoke) return;
    try {
      const picked = await invoke("pick_game_directory");
      if (!picked) return;
      const input = $("opti-path");
      if (input) input.value = picked;
      await inspectGame(picked);
    } catch (err) {
      toast(errorText(err), "error");
    }
  }

  const rr = { open: false, busy: false, seq: 0, local: null, releases: {}, error: "" };
  const providers = [
    ["openrr", "OpenRR", "OpenNeuralRendering", "openrr-amd"],
    ["otterrr", "OtterRR", "TheAutomatic", "OtterRR"],
  ];

  function showTools(open) {
    if (open && isUnity()) return;
    rr.open = open;
    for (const [id, selected] of [["rr-main", !open], ["rr-tools", open]]) {
      $(id)?.classList.toggle("active", selected);
      $(id)?.setAttribute("aria-pressed", String(selected));
      $(id)?.setAttribute("aria-selected", String(selected));
    }
    $("rr-panel")?.classList.toggle("hidden", !open);
    $("rr-main-panel")?.classList.toggle("hidden", open);
    $("opti-action-dock")?.classList.toggle("hidden", open);
    if (open) loadTools();
    else rr.seq++;
  }

  async function loadTools() {
    const seq = ++rr.seq;
    const exe = state.selectedExe;
    rr.local = null;
    rr.error = exe ? "" : t("Выберите EXE игры", "Select the game EXE");
    rr.releases = {};
    renderTools();
    if (!exe || !invoke) return;
    const valid = () => seq === rr.seq && exe === state.selectedExe && rr.open;
    const local = invoke("rr_status", { exe }).then((data) => {
      if (valid()) rr.local = data;
    }).catch((e) => { if (valid()) rr.error = errorText(e); });
    const versions = providers.map(async ([tool]) => {
      let release;
      try { release = { tag: await invoke("rr_latest", { tool }) }; }
      catch (e) { release = { error: errorText(e) }; }
      if (valid()) { rr.releases[tool] = release; renderTools(); }
    });
    await local;
    if (valid()) renderTools();
    await Promise.all(versions);
  }

  function renderTools() {
    const toolsLabel = $("rr-tools-label");
    if (toolsLabel) toolsLabel.textContent = t("Инструменты", "Tools");
    if (!rr.open) return;
    const refresh = $("rr-refresh");
    if (refresh) {
      refresh.textContent = t("Проверить обновления", "Check for updates");
      refresh.disabled = rr.busy || (!rr.error && (!rr.local || providers.some(([id]) => !rr.releases[id])));
    }
    if ($("rr-game")) $("rr-game").textContent = state.game?.gameName || "OPTISCALER";
    if ($("rr-exe")) $("rr-exe").textContent = state.selectedExe;
    if ($("rr-cancel")) $("rr-cancel").textContent = t("Отменить", "Cancel");
    const local = rr.local;
    const device = $("rr-device");
    if (device) {
      device.classList.toggle("rr-warning", !!(rr.error || (local && (!local.rdna || !local.ready))));
      device.textContent = rr.error || (!local ? t("Проверяем видеокарту…", "Checking graphics adapters…") :
        [local.gpu.join(" · ") || t("Видеокарта не определена", "GPU not detected"),
         local.rdna ? "RDNA " + local.rdna : t("Требуется AMD RDNA 3 или 4", "AMD RDNA 3 or 4 required"),
         local.ready ? "" : t("Сначала установите OptiScaler", "Install OptiScaler first")].filter(Boolean).join("  ·  "));
    }
    const cards = $("rr-cards");
    if (!cards) return;
    cards.replaceChildren();
    for (const [id, name, author, stem] of providers) {
      const row = local?.tools.find((r) => r.id === id);
      const conflict = local?.tools.find((r) => r.id !== id && r.active);
      const release = rr.releases[id];
      const card = document.createElement("section");
      card.className = "premium-panel opti-card rr-card";
      card.dataset.rrTool = id;
      const add = (parent, tag, cls, label) => {
        const el = document.createElement(tag);
        el.className = cls;
        el.textContent = label;
        parent.append(el);
        return el;
      };
      const head = add(card, "div", "opti-card-head", "");
      const title = add(head, "div", "", "");
      add(title, "span", "coming-label", author);
      add(title, "h3", "", name);
      const versions = add(card, "div", "rr-versions", "");
      for (const [label, value] of [
        [t("Установлено", "Installed"), row?.active ? row.version || t("Вручную", "Manual") : "—"],
        [t("Последняя версия", "Latest release"), release?.tag || (release?.error ? "—" : "…")],
      ]) {
        const cell = add(versions, "div", "", "");
        add(cell, "span", "", label);
        add(cell, "strong", "", value);
      }
      add(card, "code", "rr-path", t("Папка игрового EXE", "Game EXE folder") + "\n├─ OptiScaler\\plugins\\" + stem + ".asi\n├─ " + stem + "\\\n└─ " + stem + ".ini");
      const updated = row?.active && release?.tag && row.version === release.tag;
      const note = row?.foreign ? t("Обнаружена ручная установка. Файлы защищены от замены.", "Manual installation detected. Files are protected.") :
        conflict ? t("Сначала удалите ", "Remove first: ") + providers.find(([key]) => key === conflict.id)[1] :
        release?.error || (id === "openrr" && local?.rdna === 3 ? t("RDNA 3 · экспериментальные шейдеры GFX11 загрузятся автоматически.", "RDNA 3 · experimental GFX11 shaders download automatically.") :
          t("Загрузка ASI-плагинов включится автоматически.", "ASI plugin loading will be enabled automatically."));
      add(card, "p", "rr-note", note);
      const controls = add(card, "div", "rr-actions", "");
      const install = add(controls, "button", "opti-action-btn", updated ? t("Установлена последняя версия", "Up to date") :
        row?.active ? t("Обновить", "Update") : t("Установить", "Install"));
      install.dataset.rrAction = "install";
      install.disabled = !!(rr.busy || !row || !local?.rdna || !local.ready || conflict || row.foreign || !release?.tag || updated);
      install.onclick = () => applyTool(id, false);
      if (row?.version) {
        const remove = add(controls, "button", "uninstall-button", t("Удалить", "Remove"));
        remove.dataset.rrAction = "remove";
        remove.disabled = rr.busy;
        remove.onclick = () => applyTool(id, true);
      }
      cards.append(card);
    }
  }

  async function applyTool(tool, remove) {
    if (state.operating || rr.busy || !state.selectedExe) return;
    const exe = state.selectedExe;
    rr.busy = true;
    setOperatingUi(true);
    reportBusy("rr-tool", true);
    $("rr-message").textContent = remove ? t("Удаление…", "Removing…") : t("Проверяем последний релиз…", "Checking latest release…");
    setBarPercent($("rr-bar"), $("rr-progress-fill"), null);
    $("rr-progress").classList.remove("hidden");
    $("rr-cancel").disabled = remove;
    renderTools();
    try {
      await invoke("rr_apply", { tool, remove, exe });
      toast(remove ? t("RR-плагин удалён", "RR plugin removed") : t("RR-плагин установлен", "RR plugin installed"), "success");
      if (!remove) state.config.loadAsiPlugins = true;
      const game = await invoke("optiscaler_inspect", { path: exe }).catch(() => null);
      if (game?.rawIni && state.selectedExe === exe) {
        state.game.rawIni = game.rawIni;
        $("opti-raw-ini").value = game.rawIni;
      }
    } catch (e) {
      toast(errorText(e), "error");
    } finally {
      $("rr-progress").classList.add("hidden");
      rr.busy = false;
      setOperatingUi(false);
      reportBusy("rr-tool", false);
      if (rr.open) loadTools();
    }
  }

  function bindEvents() {
    $("rr-main")?.addEventListener("click", () => showTools(false));
    $("rr-tools")?.addEventListener("click", () => showTools(true));
    $("rr-refresh")?.addEventListener("click", () => loadTools());
    $("rr-cancel")?.addEventListener("click", () => cancelInstall());
    renderTools();
    $("scene-install")?.addEventListener("click", installScene);
    $("opti-library-scan")?.addEventListener("click", scanSteamLibrary);
    $("opti-cache-clear")?.addEventListener("click", clearCache);
    let librarySearchTimer = null;
    $("opti-library-search")?.addEventListener("input", () => {
      clearTimeout(librarySearchTimer);
      librarySearchTimer = setTimeout(applyLibraryFilter, 160);
    });
    const steamPlugin = $("opti-steam-plugin");
    if (steamPlugin) {
      let pluginState = { installed: false, legacyFound: false, legacyName: "" };
      let legacyPromptShown = false;
      const translatePlugin = () => {
        const label = steamPlugin.querySelector("span");
        steamPlugin.classList.toggle("is-danger", pluginState.installed && !pluginState.legacyFound);
        steamPlugin.classList.toggle("is-migrate", pluginState.legacyFound);
        if (pluginState.legacyFound && !pluginState.installed) {
          steamPlugin.title = t(
            `Обнаружен ${pluginState.legacyName || "Crocodile OptiScaler"} — нажмите, чтобы перейти на Eclipse OptiScaler`,
            `Detected ${pluginState.legacyName || "Crocodile OptiScaler"} — click to switch to Eclipse OptiScaler`,
          );
          if (label) label.textContent = t("Перейти на Eclipse", "Switch to Eclipse");
        } else if (pluginState.installed) {
          steamPlugin.title = t("Удалить Eclipse OptiScaler из Millennium", "Remove Eclipse OptiScaler from Millennium");
          if (label) label.textContent = t("Удалить плагин", "Remove plugin");
        } else {
          steamPlugin.title = t("Установить Eclipse OptiScaler в Millennium", "Install Eclipse OptiScaler in Millennium");
          if (label) label.textContent = t("Плагин Steam", "Steam plugin");
        }
      };
      const migrateLegacyPlugin = async () => {
        const name = pluginState.legacyName || "Crocodile OptiScaler";
        const accepted = typeof window.cgsShowModal === "function"
          ? await window.cgsShowModal(
              t("Перейти на Eclipse OptiScaler?", "Switch to Eclipse OptiScaler?"),
              t(
                `В Millennium обнаружен старый плагин «${name}». Удалить его и установить Eclipse OptiScaler?`,
                `Legacy plugin “${name}” was found in Millennium. Remove it and install Eclipse OptiScaler?`,
              ),
              { confirm: true, confirmText: t("Перейти на Eclipse", "Switch to Eclipse"), cancelText: t("Позже", "Later"), symbol: "!" },
            )
          : window.confirm(t(`Удалить «${name}» и установить Eclipse OptiScaler?`, `Remove “${name}” and install Eclipse OptiScaler?`));
        if (!accepted) return;
        steamPlugin.disabled = true;
        try {
          await invoke("millennium_migrate_opti_from_croc");
          pluginState = { installed: true, legacyFound: false, legacyName: "" };
          translatePlugin();
          toast(t("Переход выполнен! Перезапустите Steam и включите Eclipse OptiScaler в плагинах Millennium.", "Migration complete! Restart Steam and enable Eclipse OptiScaler in Millennium plugins."));
        } catch (error) {
          toast(errorText(error), "error");
        } finally {
          steamPlugin.disabled = false;
        }
      };
      const refreshPluginState = async (offerMigration = false) => {
        if (!invoke) return;
        try {
          const st = await invoke("millennium_opti_status");
          pluginState = {
            installed: Boolean(st?.installed),
            legacyFound: Boolean(st?.legacyFound),
            legacyName: String(st?.legacyName || ""),
          };
        } catch (_) {
          pluginState = { installed: false, legacyFound: false, legacyName: "" };
        }
        translatePlugin();
        if (offerMigration && pluginState.legacyFound && !legacyPromptShown) {
          legacyPromptShown = true;
          await migrateLegacyPlugin();
        }
      };
      translatePlugin();
      refreshPluginState(false);
      window.addEventListener("cgs:language-changed", translatePlugin);
      window.addEventListener("cgs:view-changed", (event) => {
        if (event.detail === "optiscaler") refreshPluginState(true);
      });
      steamPlugin.addEventListener("click", async () => {
        if (!invoke || steamPlugin.disabled) return;
        if (pluginState.legacyFound && !pluginState.installed) {
          await migrateLegacyPlugin();
          return;
        }
        if (pluginState.installed) {
          const accepted = typeof window.cgsShowModal === "function"
            ? await window.cgsShowModal(
                t("Удалить плагин Steam?", "Remove Steam plugin?"),
                t("Плагин Eclipse OptiScaler будет удалён из Millennium. После этого перезапустите Steam.", "Eclipse OptiScaler plugin will be removed from Millennium. Restart Steam afterwards."),
                { confirm: true, confirmText: t("Удалить", "Remove"), cancelText: t("Отмена", "Cancel"), symbol: "!" },
              )
            : window.confirm(t("Удалить Eclipse OptiScaler из Millennium?", "Remove Eclipse OptiScaler from Millennium?"));
          if (!accepted) return;
          steamPlugin.disabled = true;
          try {
            await invoke("millennium_remove_opti");
            pluginState = { installed: false, legacyFound: false, legacyName: "" };
            translatePlugin();
            toast(t("Плагин Eclipse OptiScaler удалён. Перезапустите Steam.", "Eclipse OptiScaler plugin removed. Restart Steam."));
          } catch (error) {
            toast(errorText(error), "error");
          } finally {
            steamPlugin.disabled = false;
          }
          return;
        }
        steamPlugin.disabled = true;
        try {
          await invoke("millennium_install_opti");
          pluginState = { installed: true, legacyFound: false, legacyName: "" };
          translatePlugin();
          toast(t("Перезапустите Steam и включите Eclipse OptiScaler в плагинах Millennium.", "Restart Steam and enable Eclipse OptiScaler in Millennium plugins."));
        } catch (error) {
          toast(errorText(error), "error");
        } finally {
          steamPlugin.disabled = false;
        }
      });
    }
    $("opti-update-all-btn")?.addEventListener("click", updateAllOutdatedGames);
    $("opti-batch-cancel")?.addEventListener("click", async () => {
      if (!state.batchUpdating) return;
      state.batchCancelled = true;
      const btn = $("opti-batch-cancel");
      if (btn) {
        btn.disabled = true;
        btn.textContent = t("Отменяем…", "Cancelling…");
      }
      try {
        await invoke?.("optiscaler_cancel_install");
      } catch (_) {}
    });
    $("opti-library-folder")?.addEventListener("click", async () => {
      if (!invoke) return;
      try {
        const picked = await invoke("pick_game_directory");
        if (!picked) return;
        state.extraLibrary = picked;
        writeStorage("optiExtraLibrary", picked);
        await scanSteamLibrary();
      } catch (err) {
        toast(errorText(err), "error");
      }
    });

    $("opti-browse-button")?.addEventListener("click", chooseGameDirectory);
    const dropZone = $("opti-drop-zone");
    if (dropZone) {
      dropZone.addEventListener("dblclick", chooseGameDirectory);
      ["dragenter", "dragover"].forEach((name) => dropZone.addEventListener(name, (e) => { e.preventDefault(); dropZone.classList.add("dragover"); }));
      ["dragleave", "drop"].forEach((name) => dropZone.addEventListener(name, (e) => { e.preventDefault(); dropZone.classList.remove("dragover"); }));
      dropZone.addEventListener("drop", (e) => {
        const first = e.dataTransfer?.files?.[0]?.path;
        if (!first) return;
        window.dispatchEvent(new CustomEvent("cgs:optiscaler-drop", { detail: { paths: [first] } }));
      });
    }

    $("opti-scan-button")?.addEventListener("click", () => {
      const value = ($("opti-path")?.value || "").trim();
      if (value) inspectGame(value);
    });
    $("opti-path")?.addEventListener("keydown", (e) => {
      if (e.key === "Enter") {
        const value = e.target.value.trim();
        if (value) inspectGame(value);
      }
    });

    $("opti-back")?.addEventListener("click", () => {
      inspectToken += 1;
      setDetailMode(false);
    });
    $("opti-rescan-button")?.addEventListener("click", () => {
      if (state.game?.gameDir) inspectGame(state.game.gameDir, state.game.gameName);
    });

    document.querySelectorAll("[data-opti-channel]").forEach((btn) => {
      btn.addEventListener("click", () => {
        const next = btn.dataset.optiChannel;
        if (next !== "stable" && next !== "nightly") return;
        state.channel = next;
        writeStorage("optiChannel", next);
        renderReleases();
        if (!state.releasesLoaded[next]) loadReleases(next, false);
      });
    });

    $("opti-release-refresh")?.addEventListener("click", () => loadReleases(state.channel, true));
    $("opti-release-trigger")?.addEventListener("click", (e) => {
      e.stopPropagation();
      const wrap = $("opti-release-dropdown");
      const menu = $("opti-release-menu");
      const trigger = $("opti-release-trigger");
      if (!wrap || !menu || !trigger || trigger.disabled) return;
      const opening = menu.classList.contains("hidden");
      closeMfgMenu();
      closeXefgMenu();
      menu.classList.toggle("hidden", !opening);
      wrap.classList.toggle("open", opening);
      trigger.setAttribute("aria-expanded", String(opening));
      if (opening) {
        const active = menu.querySelector(".opti-dropdown-option.active");
        if (active) active.scrollIntoView({ block: "nearest" });
      }
    });
    document.addEventListener("click", (e) => {
      const wrap = $("opti-release-dropdown");
      if (wrap && !wrap.contains(e.target)) closeReleaseMenu();
      const mfgWrap = $("opti-mfg-dropdown");
      if (mfgWrap && !mfgWrap.contains(e.target)) closeMfgMenu();
      const xefgWrap = $("opti-xefg-dropdown");
      if (xefgWrap && !xefgWrap.contains(e.target)) closeXefgMenu();
    });
    document.addEventListener("keydown", (e) => {
      if (e.key === "Escape") {
        closeReleaseMenu();
        closeMfgMenu();
        closeXefgMenu();
      }
    });

    $("opti-mfg-refresh")?.addEventListener("click", () => loadMfgReleases(true));
    $("opti-mfg-trigger")?.addEventListener("click", (e) => {
      e.stopPropagation();
      const wrap = $("opti-mfg-dropdown");
      const menu = $("opti-mfg-menu");
      const trigger = $("opti-mfg-trigger");
      if (!wrap || !menu || !trigger || trigger.disabled) return;
      const opening = menu.classList.contains("hidden");
      closeReleaseMenu();
      closeXefgMenu();
      menu.classList.toggle("hidden", !opening);
      wrap.classList.toggle("open", opening);
      trigger.setAttribute("aria-expanded", String(opening));
      if (opening) {
        const active = menu.querySelector(".opti-dropdown-option.active");
        if (active) active.scrollIntoView({ block: "nearest" });
      }
    });

    $("opti-xefg-refresh")?.addEventListener("click", () => loadXefgReleases(true));
    document.querySelectorAll("[data-opti-xefg-source]").forEach((button) => {
      button.addEventListener("click", () => setXefgSource(button.dataset.optiXefgSource));
    });
    $("opti-xefg-trigger")?.addEventListener("click", (e) => {
      e.stopPropagation();
      const wrap = $("opti-xefg-dropdown");
      const menu = $("opti-xefg-menu");
      const trigger = $("opti-xefg-trigger");
      if (!wrap || !menu || !trigger || trigger.disabled) return;
      const opening = menu.classList.contains("hidden");
      closeReleaseMenu();
      closeMfgMenu();
      menu.classList.toggle("hidden", !opening);
      wrap.classList.toggle("open", opening);
      trigger.setAttribute("aria-expanded", String(opening));
      if (opening) {
        const active = menu.querySelector(".opti-dropdown-option.active");
        if (active) active.scrollIntoView({ block: "nearest" });
      }
    });

    $("opti-pick-local")?.addEventListener("click", async () => {
      if (!invoke) return;
      try {
        const picked = await invoke("optiscaler_pick_archive");
        if (!picked) return;
        state.localArchivePath = picked;
        renderReleases();
      } catch (err) {
        toast(errorText(err), "error");
      }
    });

    $("opti-clear-local")?.addEventListener("click", () => {
      state.localArchivePath = "";
      renderReleases();
    });

    $("opti-exe-select")?.addEventListener("change", (e) => {
      state.selectedExe = e.target.value;
      if (state.game?.gameDir && state.selectedExe) {
        inspectGame(state.game.gameDir, state.game.gameName, state.selectedExe);
        return;
      }
      const exe = currentExeObj();
      if (exe?.installedProxy) state.proxy = exe.installedProxy;
      renderProxies();
    });

    const bindUnitySelect = (id, key, storageKey) => {
      $(id)?.addEventListener("change", (e) => {
        state[key] = e.target.value || "";
        writeStorage(storageKey, state[key]);
        renderUnityPack();
      });
    };
    bindUnitySelect("unity-bridge-select", "selectedUnityBridgeTag", "optiUnityBridgeTag");
    bindUnitySelect("unity-mfg-select", "selectedUnityMfgTag", "optiUnityMfgTag");
    bindUnitySelect("unity-xefg-select", "selectedUnityXefgTag", "optiUnityXefgTag");

    $("opti-spoofing")?.addEventListener("change", (e) => {
      state.config.spoofing = e.target.value;
      scheduleAutosaveConfig();
    });
    $("opti-fg-enabled")?.addEventListener("change", (e) => {
      state.config.fgEnabled = e.target.value;
      scheduleAutosaveConfig();
    });
    for (const [field, , id] of window.cgsFgFields()) {
      $(id)?.addEventListener("change", (e) => changeFg(field, e.target.value));
    }
    $("opti-shortcut")?.addEventListener("change", (e) => {
      state.config.shortcutKey = normalizeShortcutKey(e.target.value);
      scheduleAutosaveConfig();
    });
    $("opti-overlay-menu")?.addEventListener("change", (e) => {
      state.config.overlayMenu = e.target.checked;
      scheduleAutosaveConfig();
    });
    $("opti-show-fps")?.addEventListener("change", (e) => {
      state.config.showFps = e.target.checked;
      scheduleAutosaveConfig();
    });
    $("opti-log-to-file")?.addEventListener("change", (e) => {
      state.config.logToFile = e.target.checked;
      scheduleAutosaveConfig();
    });

    document.querySelectorAll("[data-opti-preset]").forEach((btn) => {
      btn.addEventListener("click", () => applyQuickProfile(btn.dataset.optiPreset));
    });

    $("opti-install-btn")?.addEventListener("click", installOptiscaler);
    $("opti-cancel-btn")?.addEventListener("click", cancelInstall);
    $("opti-mfg-btn")?.addEventListener("click", installMfgUnlocker);
    $("opti-xefg-btn")?.addEventListener("click", installXefg);
    $("opti-fg-remove-btn")?.addEventListener("click", uninstallFgModules);
    $("opti-save-raw-btn")?.addEventListener("click", () => saveConfig(true));
    $("opti-uninstall-btn")?.addEventListener("click", uninstallOptiscaler);

    if (listen) {
      listen("optiscaler:progress", ({ payload }) => {
        if (!state.operating || !payload) return;
        const { phase, message, downloaded, total, percent, speedBps } = payload;
        const pct = progressPercent(phase, downloaded, total, percent);
        if (rr.busy) {
          $("rr-message").textContent = message || t("Загрузка…", "Downloading…");
          setBarPercent($("rr-bar"), $("rr-progress-fill"), pct);
          if (pct !== null) $("rr-message").textContent += " · " + Math.round(pct) + "%";
          $("rr-cancel").disabled = phase === "install";
          return;
        }
        if (state.batchUpdating) {
          const prefix = state.batchPrefix ? `${state.batchPrefix}: ` : "";
          if (pct !== null) {
            const speedMb = speedBps > 0 ? ` · ${(speedBps / (1024 * 1024)).toFixed(1)} MB/s` : "";
            setBatchProgress(true, `${prefix}${message || t("Загрузка…", "Downloading…")}`, `${Math.round(pct)}%${speedMb}`, pct);
          } else if (message) {
            setBatchProgress(true, `${prefix}${message}`, "", null);
          }
          return;
        }
        if (pct !== null) {
          const speedMb = speedBps > 0 ? ` · ${(speedBps / (1024 * 1024)).toFixed(1)} MB/s` : "";
          const meta = `${formatSize(downloaded)} / ${formatSize(total)} (${Math.round(pct)}%)${speedMb}`;
          setProgress(true, message || t("Загрузка OptiScaler…", "Downloading OptiScaler…"), meta, pct);
        } else if (phase === "download" && downloaded > 0) {
          const speedMb = speedBps > 0 ? ` · ${(speedBps / (1024 * 1024)).toFixed(1)} MB/s` : "";
          setProgress(true, message || t("Загрузка OptiScaler…", "Downloading OptiScaler…"), `${formatSize(downloaded)}${speedMb}`, null);
        } else {
          setProgress(true, message || t("Установка OptiScaler…", "Installing OptiScaler…"), "", null);
        }
      }).catch(() => {});
    }

    window.addEventListener("cgs:view-changed", ({ detail }) => {
      if (detail === "optiscaler") {
        refreshCacheInfo();
        if (!state.releasesLoaded[state.channel]) loadReleases(state.channel, false);
        if (!state.releasesLoaded.nightly) loadReleases("nightly", false);
        if (!state.mfgReleasesLoaded) loadMfgReleases(false);
        if (!state.xefgReleasesLoaded) loadXefgReleases(false);
        if (!state.libraryScanned) scanSteamLibrary();
      }
    });

    window.addEventListener("cgs:optiscaler-drop", ({ detail }) => {
      const first = detail?.paths?.[0];
      if (!first) return;
      if (/\.(7z|zip)$/i.test(first)) {
        state.localArchivePath = first;
        renderReleases();
        toast(t("Выбран локальный архив OptiScaler", "Local OptiScaler archive selected"), "success");
      } else {
        const input = $("opti-path");
        if (input) input.value = first;
        inspectGame(first);
      }
    });

    window.addEventListener("cgs:language-changed", () => {
      renderCacheInfo();
      renderLibrary();
      renderTools();
      if (state.detail) renderDetail();
      else renderReleases();
    });
  }

  bindEvents();
})();
