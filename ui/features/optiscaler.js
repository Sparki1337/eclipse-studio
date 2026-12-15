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
      // Помечаем кэш релизов сброшенным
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

  function clearCovers() {
    state.coverUrls.forEach((url) => URL.revokeObjectURL(url));
    state.coverUrls = [];
  }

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

  function getBadgeUpdates(badge) {
    if (!badge?.installed) return [];
    const updates = [];
    if (badge.version) {
      const ch = badge.channel === "stable" ? "stable" : "nightly";
      const latest = state.releases[ch]?.[0]?.tag;
      if (latest && badge.version.trim().toLowerCase() !== latest.toLowerCase()) {
        updates.push({ label: "OptiScaler", channel: ch, from: badge.version, to: latest });
      }
    }
    if (badge.mfgVersion) {
      const latestMfg = state.mfgReleases?.[0]?.tag;
      if (latestMfg && badge.mfgVersion.trim().toLowerCase() !== latestMfg.toLowerCase()) {
        updates.push({ label: "MFG", from: badge.mfgVersion, to: latestMfg });
      }
    }
    if (badge.xefgVersion) {
      const latestXefg = state.xefgReleases?.[0]?.tag;
      if (latestXefg && badge.xefgVersion.trim().toLowerCase() !== latestXefg.toLowerCase()) {
        updates.push({ label: "dlssg-to-xefg", from: badge.xefgVersion, to: latestXefg });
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

  function setBatchProgress(visible, text = "", meta = "", percent = null) {
    const wrap = $("opti-batch-progress");
    const textEl = $("opti-batch-text");
    const metaEl = $("opti-batch-meta");
    const bar = $("opti-batch-bar");
    if (!wrap) return;
    wrap.classList.toggle("hidden", !visible);
    if (!visible) return;
    if (textEl) textEl.textContent = text;
    if (metaEl) metaEl.textContent = meta;
    if (bar) {
      if (percent === null || percent === undefined) bar.removeAttribute("value");
      else bar.value = Math.max(0, Math.min(100, percent));
    }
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

          const currentChannel = inspected.installedChannel === "stable" ? "stable" : "nightly";
          const current = getBadgeUpdates({
            installed: inspected.installed,
            version: inspected.installedVersion,
            channel: currentChannel,
            mfgVersion: inspected.mfgUnlockerVersion,
            xefgVersion: inspected.xefgVersion,
          });
          const pending = updates.filter((u) => current.some((c) => c.label === u.label && c.from === u.from));
          if (!pending.length) continue;
          const needOpti = pending.some((u) => u.label === "OptiScaler");
          const needMfg = pending.some((u) => u.label === "MFG");
          const needXefg = pending.some((u) => u.label === "dlssg-to-xefg");
          const latestOpti = state.releases[currentChannel]?.[0] || null;

          if (needOpti && latestOpti) {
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
              },
            });
            latestOpti.cached = true;
          }
          if (state.batchCancelled) break;

          if (needMfg && latestMfg) {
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
            });
            latestMfg.cached = true;
          }
          if (state.batchCancelled) break;

          if (needXefg && latestXefg) {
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
            });
            latestXefg.cached = true;
          }

          if (needMfg || needXefg) {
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

  function renderLibrary() {
    const list = $("opti-game-list");
    const empty = $("opti-library-empty");
    const count = $("opti-library-count");
    const status = $("opti-library-status");
    if (!list || !empty) return;

    const query = ($("opti-library-search")?.value || "").trim().toLowerCase();
    const compatible = state.games.filter((g) => {
      const badge = state.badges.get(g.gameDir);
      return Boolean(badge?.installed || (badge?.upscalers && badge.upscalers.length > 0));
    });
    const filtered = compatible.filter((g) =>
      `${g.name} ${g.appid || ""} ${g.launcherName || ""} ${g.gameDir} ${(state.badges.get(g.gameDir)?.upscalers || []).join(" ")}`.toLowerCase().includes(query)
    );
    if (count) count.textContent = String(filtered.length);

    clearCovers();
    list.replaceChildren();
    renderUpdateAllButton();

    if (!state.libraryScanned) {
      list.classList.add("hidden");
      empty.classList.remove("hidden");
      return;
    }

    if (!filtered.length) {
      list.classList.add("hidden");
      empty.classList.remove("hidden");
      if (status) {
        status.textContent = compatible.length
          ? t("По запросу игры не найдены.", "No matching games found.")
          : t("Игры с поддержкой DLSS / FSR / XeSS не найдены. Выберите папку вручную ниже.", "No games with DLSS / FSR / XeSS detected. Choose a folder manually below.");
      }
      return;
    }

    empty.classList.add("hidden");
    list.classList.remove("hidden");

    const grouped = new Map();
    for (const game of filtered) {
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
        if (game.headerImage) {
          const img = document.createElement("img");
          img.alt = "";
          img.loading = "lazy";
          img.decoding = "async";
          img.src = game.headerImage;
          img.onerror = async () => {
            img.onerror = null;
            if (!invoke || !game.appid) return img.remove();
            try {
              const res = await invoke("steam_library_cover", {
                appid: Number(game.appid),
                steamPath: readStorage("luaSteamPath", "") || null,
              });
              if (!res?.bytes?.length || !img.isConnected) return img.remove();
              const blob = new Blob([new Uint8Array(res.bytes)], { type: res.mime || "image/jpeg" });
              const url = URL.createObjectURL(blob);
              state.coverUrls.push(url);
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

        const badge = state.badges.get(game.gameDir);
        const badgeRow = document.createElement("div");
        badgeRow.className = "opti-card-badges";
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
        invoke("scan_installed_steam_games", { steamPath, libraryPath: null }).catch(() => ({ games: [] })),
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
      state.libraryScanned = true;
      const compatibleCount = state.games.filter((g) => {
        const b = state.badges.get(g.gameDir);
        return Boolean(b?.installed || (b?.upscalers && b.upscalers.length > 0));
      }).length;
      if (status) {
        status.textContent = t(
          `Найдено игр с апскейлерами: ${compatibleCount}. Игры сгруппированы по лаунчерам.`,
          `Games with upscalers found: ${compatibleCount}. Grouped by launcher.`
        );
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
      const verNote = mfgInstalledVer ? ` (${mfgInstalledVer})` : "";
      const asiFlag = state.config?.loadAsiPlugins === false ? "LoadAsiPlugins=false" : "LoadAsiPlugins=true";
      mfgStatus.innerHTML = mfgInstalled
        ? t(`Установлен <code>MFGUnlocker.asi</code>${verNote} · <code>${asiFlag}</code>.`, `Installed <code>MFGUnlocker.asi</code>${verNote} · <code>${asiFlag}</code>.`)
        : t("Ставит <code>MFGUnlocker.asi</code> в <code>optiscaler\\plugins</code> и включает <code>LoadAsiPlugins=true</code>.", "Installs <code>MFGUnlocker.asi</code> into <code>optiscaler\\plugins</code> and enables <code>LoadAsiPlugins=true</code>.");
    }

    const xefgBtn = $("opti-xefg-btn");
    const xefgStatus = $("opti-xefg-status");
    const xefgInstalled = Boolean(state.game?.xefgInstalled);
    const xefgInstalledVer = state.game?.xefgVersion || "";
    const xefgSelectedTag = state.selectedXefgTag || state.xefgReleases[0]?.tag || "";
    const xefgUpdate = hasXefgUpdate();
    const xefgDiff = Boolean(
      xefgInstalled
      && normModuleTag(xefgInstalledVer)
      && normModuleTag(xefgSelectedTag)
      && normModuleTag(xefgSelectedTag) !== normModuleTag(xefgInstalledVer)
    );

    if (xefgBtn) {
      xefgBtn.disabled = state.operating || !state.selectedExe;
      const showAction = !xefgInstalled || xefgUpdate || xefgDiff;
      xefgBtn.classList.toggle("hidden", !showAction);
      xefgBtn.classList.toggle("opti-btn-update", xefgInstalled && (xefgUpdate || xefgDiff));
      if (!xefgInstalled) xefgBtn.textContent = t("Установить DLL", "Install DLL");
      else if (xefgUpdate && normModuleTag(xefgSelectedTag) === normModuleTag(state.xefgReleases[0]?.tag)) xefgBtn.textContent = t(`Обновить до ${xefgSelectedTag}`, `Update to ${xefgSelectedTag}`);
      else if (xefgDiff) xefgBtn.textContent = t(`Установить ${xefgSelectedTag}`, `Install ${xefgSelectedTag}`);
    }
    if (xefgStatus) {
      const verNote = xefgInstalledVer ? ` (${xefgInstalledVer})` : "";
      xefgStatus.innerHTML = xefgInstalled
        ? t(`Установлен <code>dlssg_to_xefg_intel_is_better.dll</code>${verNote} и <code>optiscaler\\custom\\FakeMichau\\dlssg</code>.`, `Installed <code>dlssg_to_xefg_intel_is_better.dll</code>${verNote} and <code>optiscaler\\custom\\FakeMichau\\dlssg</code>.`)
        : t("Ставит <code>dlssg_to_xefg_intel_is_better.dll</code> и <code>optiscaler\\custom\\FakeMichau\\dlssg</code>.", "Installs <code>dlssg_to_xefg_intel_is_better.dll</code> and <code>optiscaler\\custom\\FakeMichau\\dlssg</code>.");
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

  async function loadXefgReleases(refresh = false) {
    if (!invoke || state.xefgReleasesLoading) return;
    state.xefgReleasesLoading = true;
    state.xefgReleasesError = "";
    renderXefgReleases();
    try {
      const res = await invoke("optiscaler_xefg_releases", { refresh });
      state.xefgReleases = Array.isArray(res?.releases) ? res.releases : [];
      state.xefgReleasesLoaded = true;
      state.xefgReleasesError = res?.stale && res?.error ? res.error : "";
    } catch (err) {
      state.xefgReleasesError = errorText(err);
    } finally {
      state.xefgReleasesLoading = false;
      renderXefgReleases();
      if (state.libraryScanned) renderLibrary();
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

  function renderConfigControls() {
    syncSelectValue($("opti-upscaler"), "auto", "auto");
    syncSelectValue($("opti-spoofing"), state.config.spoofing, "auto");
    syncSelectValue($("opti-fg-enabled"), state.config.fgEnabled, "auto");
    syncSelectValue($("opti-fg-input"), state.config.fgInput, "auto");
    syncSelectValue($("opti-fg-output"), state.config.fgOutput, "auto");

    const fgNvgx = $("opti-fg-nvgx");
    const fgHint = $("opti-fg-nvgx-hint");
    const pluginsReady = Boolean(state.game?.fgPluginsInstalled);
    if (fgNvgx) {
      fgNvgx.disabled = !pluginsReady;
      syncSelectValue(fgNvgx, state.config.fgNvgx, "auto");
    }
    if (fgHint) {
      fgHint.textContent = pluginsReady
        ? t("FG-плагины обнаружены — доступно для выбора.", "FG plugins detected — available.")
        : t("Доступно после установки FG-плагинов.", "Available after installing FG plugins.");
    }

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

  function renderDetail() {
    const game = state.game;
    if (!game) return;

    $("opti-game-title").textContent = game.gameName;
    $("opti-engine-value").textContent = game.engine || "—";
    $("opti-exe-count").textContent = String(game.exes?.length || 0);

    const stateChip = $("opti-state-chip");
    if (stateChip) {
      if (game.installed) {
        const ver = game.installedVersion ? ` ${game.installedVersion}` : "";
        const prx = game.installedProxy ? ` · ${game.installedProxy}` : "";
        stateChip.textContent = t(`УСТАНОВЛЕН${ver}${prx}`, `INSTALLED${ver}${prx}`);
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
        span.textContent = game.installed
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

  async function inspectGame(path, displayName = "", selectedExe = null) {
    if (!invoke || !path || state.inspecting) return;
    state.inspecting = true;
    renderUpdateAllButton();
    reportBusy("opti-inspect", true);
    try {
      const result = await invoke("optiscaler_inspect", { path, selectedExe });
      if (displayName) result.gameName = displayName;
      state.game = result;
      state.selectedExe = result.selectedExe || result.exes?.[0]?.path || "";
      const detectedProxy = (result.installedProxy || "").toLowerCase();
      state.proxy = PROXIES.includes(detectedProxy)
        ? detectedProxy
        : result.isVulkan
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
      setLogs([]);
      setDetailMode(true);
      renderDetail();
      if (!state.releasesLoaded[state.channel]) loadReleases(state.channel, false);
      if (!state.mfgReleasesLoaded) loadMfgReleases(false);
      if (!state.xefgReleasesLoaded) loadXefgReleases(false);
    } catch (err) {
      toast(errorText(err), "error");
    } finally {
      state.inspecting = false;
      renderUpdateAllButton();
      reportBusy("opti-inspect", false);
    }
  }

  function setProgress(visible, text = "", meta = "", percent = null) {
    const wrap = $("opti-progress-wrap");
    const textEl = $("opti-progress-text");
    const metaEl = $("opti-progress-meta");
    const bar = $("opti-progress-bar");
    if (!wrap) return;
    wrap.classList.toggle("hidden", !visible);
    $("opti-action-dock")?.classList.toggle("opti-busy", visible);
    if (!visible) return;
    if (textEl) textEl.textContent = text;
    if (metaEl) metaEl.textContent = meta;
    if (bar) {
      if (percent === null || percent === undefined) bar.removeAttribute("value");
      else bar.value = Math.max(0, Math.min(100, percent));
    }
  }

  function setOperatingUi(operating) {
    state.operating = operating;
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
      });
      setProgress(false);
      setLogs(result?.logs || []);
      if (selectedRel) selectedRel.cached = true;
      toast(result?.message || t("DLL установлена", "DLL installed"), "success");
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
    if (!invoke || state.operating || !state.selectedExe) return;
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
      // 1. Проверяем наличие Nightly OptiScaler (или устанавливаем последний Nightly)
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
          },
        });
        if (!state.localArchivePath && latestNightly) latestNightly.cached = true;
        if (optiRes?.logs?.length) logs.push(...optiRes.logs);
      }

      // 2. Устанавливаем MFG Unlocker, если ещё не установлен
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
        });
        if (mfgRel) mfgRel.cached = true;
        if (mfgInstall?.logs?.length) logs.push(...mfgInstall.logs);
      }

      // 3. Устанавливаем dlssg-to-xefg, если ещё не установлен
      if (!state.game?.xefgInstalled) {
        if (!state.xefgReleasesLoaded) {
          const xefgRes = await invoke("optiscaler_xefg_releases", { refresh: false }).catch(() => null);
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
        });
        if (xefgRel) xefgRel.cached = true;
        if (xefgInstall?.logs?.length) logs.push(...xefgInstall.logs);
      }

      // 4. Записываем итоговый профиль в OptiScaler.ini
      const saveRes = await invoke("optiscaler_save_config", {
        request: { exePath: state.selectedExe, config: state.config },
      });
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
      try {
        await invoke("optiscaler_save_config", {
          request: { exePath: state.selectedExe, config: state.config },
        });
        flashAutosaveBadge(t("Сохранено", "Saved"));
        // Синхронизируем текстовый редактор .ini без сброса фокуса и прокрутки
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

  function bindEvents() {
    $("opti-library-scan")?.addEventListener("click", scanSteamLibrary);
    $("opti-cache-clear")?.addEventListener("click", clearCache);
    $("opti-library-search")?.addEventListener("input", renderLibrary);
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

    $("opti-back")?.addEventListener("click", () => setDetailMode(false));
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

    $("opti-spoofing")?.addEventListener("change", (e) => {
      state.config.spoofing = e.target.value;
      scheduleAutosaveConfig();
    });
    $("opti-fg-enabled")?.addEventListener("change", (e) => {
      state.config.fgEnabled = e.target.value;
      scheduleAutosaveConfig();
    });
    $("opti-fg-input")?.addEventListener("change", (e) => {
      state.config.fgInput = e.target.value;
      scheduleAutosaveConfig();
    });
    $("opti-fg-output")?.addEventListener("change", (e) => {
      state.config.fgOutput = e.target.value;
      scheduleAutosaveConfig();
    });
    $("opti-fg-nvgx")?.addEventListener("change", (e) => {
      state.config.fgNvgx = e.target.value;
      scheduleAutosaveConfig();
    });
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
        if (state.batchUpdating) {
          const prefix = state.batchPrefix ? `${state.batchPrefix}: ` : "";
          if (phase === "download" && total > 0) {
            const speedMb = speedBps > 0 ? ` · ${(speedBps / (1024 * 1024)).toFixed(1)} MB/s` : "";
            setBatchProgress(true, `${prefix}${message || t("Загрузка…", "Downloading…")}`, `${Math.round(percent)}%${speedMb}`, percent);
          } else if (message) {
            setBatchProgress(true, `${prefix}${message}`, "", null);
          }
          return;
        }
        if (phase === "download" && total > 0) {
          const speedMb = speedBps > 0 ? ` · ${(speedBps / (1024 * 1024)).toFixed(1)} MB/s` : "";
          const meta = `${formatSize(downloaded)} / ${formatSize(total)} (${Math.round(percent)}%)${speedMb}`;
          setProgress(true, message || t("Загрузка OptiScaler…", "Downloading OptiScaler…"), meta, percent);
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
      if (state.detail) renderDetail();
      else renderReleases();
    });
  }

  bindEvents();
})();
