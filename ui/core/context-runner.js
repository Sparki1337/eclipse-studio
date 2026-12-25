// Управление контекстным меню Windows в Настройках и компактным окном --context-action
(() => {
  "use strict";

  const invoke = window.__TAURI__?.core?.invoke;
  const listen = window.__TAURI__?.event?.listen;
  const t = (ru, en) => (window.cgsI18n?.language === "en" && en ? en : ru);

  function closeRunnerWindow() {
    if (invoke) {
      invoke("close_window").catch(() => window.close());
    } else {
      window.close();
    }
  }

  // Монтирует компактное окно выполнения быстрого действия из контекстного меню
  async function runContextMode(launch) {
    document.documentElement.classList.add("context-runner-mode", "no-splash");
    document.querySelector("#app-splash")?.remove();

    const korona = document.querySelector("#korona") || document.body;
    const root = document.createElement("div");
    root.id = "context-runner-root";

    const titlebar = document.createElement("div");
    titlebar.className = "ctx-titlebar";
    titlebar.setAttribute("data-tauri-drag-region", "");

    const brand = document.createElement("div");
    brand.className = "ctx-brand";
    brand.setAttribute("data-tauri-drag-region", "");
    brand.innerHTML = `<span class="ctx-brand-dot"></span><span>Eclipse Studio</span><span class="ctx-brand-sep">|</span><span class="ctx-brand-section"></span>`;
    brand.querySelector(".ctx-brand-section").textContent = launch.sectionBadge || "OptiScaler";

    const closeBtn = document.createElement("button");
    closeBtn.type = "button";
    closeBtn.className = "ctx-close-btn";
    closeBtn.setAttribute("aria-label", t("Закрыть", "Close"));
    closeBtn.innerHTML = `<svg viewBox="0 0 16 16"><path d="M4 4l8 8M12 4l-8 8"/></svg>`;
    closeBtn.addEventListener("click", closeRunnerWindow);

    titlebar.append(brand, closeBtn);

    const body = document.createElement("div");
    body.className = "ctx-body";

    const head = document.createElement("div");
    head.className = "ctx-head";
    const iconBox = document.createElement("div");
    iconBox.className = "ctx-icon-box";
    iconBox.innerHTML = `<span class="ctx-spinner" aria-hidden="true"></span>`;

    const titles = document.createElement("div");
    titles.className = "ctx-titles";
    const h2 = document.createElement("h2");
    h2.textContent = launch.title || t("Выполнение…", "Working…");
    const targetSub = document.createElement("p");
    targetSub.textContent = launch.target || "";
    targetSub.title = launch.target || "";
    titles.append(h2, targetSub);
    head.append(iconBox, titles);

    const box = document.createElement("div");
    box.className = "ctx-box";
    const statusRow = document.createElement("div");
    statusRow.className = "ctx-status-row";
    const msgEl = document.createElement("span");
    msgEl.className = "ctx-status-msg";
    msgEl.textContent = t("Инициализация…", "Initializing…");
    const pctEl = document.createElement("span");
    pctEl.className = "ctx-status-pct";
    pctEl.textContent = "";
    statusRow.append(msgEl, pctEl);

    const track = document.createElement("div");
    track.className = "ctx-progress-track";
    const fill = document.createElement("div");
    fill.className = "ctx-progress-fill";
    track.append(fill);

    const footer = document.createElement("div");
    footer.className = "ctx-footer hidden";
    const openFolderBtn = document.createElement("button");
    openFolderBtn.type = "button";
    openFolderBtn.className = "ctx-secondary-btn hidden";
    openFolderBtn.textContent = t("Открыть папку", "Open Folder");

    const cancelBtn = document.createElement("button");
    cancelBtn.type = "button";
    cancelBtn.className = "ctx-secondary-btn hidden";
    cancelBtn.textContent = t("Отмена", "Cancel");
    cancelBtn.addEventListener("click", closeRunnerWindow);

    const confirmBtn = document.createElement("button");
    confirmBtn.type = "button";
    confirmBtn.className = "ctx-done-btn hidden";
    confirmBtn.textContent = t("Установить", "Install");

    const doneBtn = document.createElement("button");
    doneBtn.type = "button";
    doneBtn.className = "ctx-done-btn";
    doneBtn.textContent = t("Готово", "Done");
    doneBtn.addEventListener("click", closeRunnerWindow);
    footer.append(cancelBtn, confirmBtn, openFolderBtn, doneBtn);

    body.append(head, box, footer);
    root.append(titlebar, body);
    korona.append(root);

    // Сразу показываем окно без ожидания таймера основного сплеша
    if (invoke) {
      invoke("show_window").catch(() => {});
    }

    if (listen) {
      await listen("context:progress", (ev) => {
        const p = ev?.payload;
        if (!p) return;
        if (p.message) {
          msgEl.textContent = p.message;
          msgEl.title = p.message;
        }
        if (typeof p.percent === "number") {
          const pct = Math.max(4, Math.min(100, Math.round(p.percent)));
          fill.style.width = `${pct}%`;
          pctEl.textContent = `${pct}%`;
        }
      });
      await listen("optiscaler:progress", (ev) => {
        const p = ev?.payload;
        if (!p) return;
        if (p.message) {
          msgEl.textContent = p.message;
          msgEl.title = p.message;
        }
      });
    }

    // Запуск бэкенд-операции после (опционального) подтверждения
    async function executeAction() {
      iconBox.classList.remove("is-done", "is-error");
      iconBox.innerHTML = `<span class="ctx-spinner" aria-hidden="true"></span>`;
      h2.textContent = launch.title || t("Выполнение…", "Working…");
      targetSub.textContent = launch.target || "";
      cancelBtn.classList.add("hidden");
      confirmBtn.classList.add("hidden");
      openFolderBtn.classList.add("hidden");
      doneBtn.classList.add("hidden");
      footer.classList.add("hidden");
      box.replaceChildren(statusRow, track);

      try {
        const summary = await invoke("context_launch_run");
        iconBox.classList.add("is-done");
        iconBox.innerHTML = `<svg viewBox="0 0 24 24"><path d="M5 12.5 10 17.5 19 6.5"/></svg>`;
        h2.textContent = summary.title || t("Готово", "Done");
        targetSub.textContent = summary.subtitle || "";

        box.replaceChildren();
        if (Array.isArray(summary.items) && summary.items.length) {
          const itemsWrap = document.createElement("div");
          itemsWrap.className = "ctx-items";
          for (const item of summary.items) {
            const row = document.createElement("div");
            row.className = "ctx-item-row";
            const lbl = document.createElement("span");
            lbl.className = "ctx-item-label";
            lbl.textContent = item.label || "";
            const val = document.createElement("span");
            val.className = "ctx-item-val";
            val.textContent = item.value || "";
            val.title = item.value || "";
            row.append(lbl, val);
            itemsWrap.append(row);
          }
          box.append(itemsWrap);
        }
        if (summary.gameDir) {
          const pathLine = document.createElement("div");
          pathLine.className = "ctx-path-line";
          pathLine.textContent = summary.gameDir;
          pathLine.title = summary.gameDir;
          box.append(pathLine);
          openFolderBtn.classList.remove("hidden");
          openFolderBtn.onclick = () => {
            invoke("open_path", { path: summary.gameDir }).catch(() => {});
          };
        }
        doneBtn.classList.remove("hidden");
        footer.classList.remove("hidden");
      } catch (err) {
        iconBox.classList.add("is-error");
        iconBox.innerHTML = `<svg viewBox="0 0 24 24"><path d="M12 8v5m0 3.5h.01M10.3 3.9 2.6 17.2a2 2 0 0 0 1.7 3h15.4a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0Z"/></svg>`;
        h2.textContent = t("Не удалось выполнить операцию", "Operation failed");
        targetSub.textContent = launch.target || "";
        box.replaceChildren();
        const errP = document.createElement("p");
        errP.className = "ctx-error-text";
        errP.textContent = String(err?.message || err || t("Неизвестная ошибка", "Unknown error"));
        box.append(errP);
        doneBtn.textContent = t("Закрыть", "Close");
        doneBtn.classList.remove("hidden");
        footer.classList.remove("hidden");
      }
    }

    const onKey = (ev) => {
      if (ev.key === "Escape" && !footer.classList.contains("hidden")) {
        closeRunnerWindow();
      } else if (ev.key === "Enter") {
        if (!confirmBtn.classList.contains("hidden")) {
          confirmBtn.click();
        } else if (!doneBtn.classList.contains("hidden") && !footer.classList.contains("hidden")) {
          closeRunnerWindow();
        }
      }
    };
    document.addEventListener("keydown", onKey);

    const action = String(launch.action || "");
    const needsConfirm = action.startsWith("opti-no-fg") || action.startsWith("opti-with-fg");
    if (needsConfirm) {
      const withFg = action.startsWith("opti-with-fg");
      iconBox.innerHTML = `<svg viewBox="0 0 24 24"><path d="M12 3v12m-4-4 4 4 4-4M5 17v2a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2v-2"/></svg>`;
      h2.textContent = withFg
        ? t("Установить OptiScaler (С FG)?", "Install OptiScaler (With FG)?")
        : t("Установить OptiScaler (БЕЗ FG)?", "Install OptiScaler (No FG)?");
      const confirmBox = document.createElement("div");
      confirmBox.className = "ctx-confirm-box";
      confirmBox.innerHTML = withFg
        ? `<p>${t(
            "Будут установлены последний <strong>Nightly-релиз OptiScaler</strong>, плагин <strong>MFG Unlocker</strong> и DLL <code>dlssg-to-xefg</code> (профиль «С FG», автовыбор <code>dxgi.dll</code> / <code>winmm.dll</code>).",
            "The latest <strong>Nightly OptiScaler release</strong>, <strong>MFG Unlocker</strong>, and <code>dlssg-to-xefg</code> («With FG» preset, auto <code>dxgi.dll</code> / <code>winmm.dll</code>) will be installed."
          )}</p><p class="muted">${t(
            "Перед установкой движок проверит наличие DLSS / FSR / XeSS в игре. Заменяемые файлы сохраняются в <code>.cgs-optiscaler-backup</code>.",
            "Before installing, the engine will check for built-in DLSS / FSR / XeSS. Replaced files are backed up to <code>.cgs-optiscaler-backup</code>."
          )}</p>`
        : `<p>${t(
            "Будут установлены последний <strong>Nightly-релиз OptiScaler</strong>, плагин <strong>MFG Unlocker</strong> и DLL <code>dlssg-to-xefg</code> (профиль «БЕЗ FG», автовыбор <code>dxgi.dll</code> / <code>winmm.dll</code>).",
            "The latest <strong>Nightly OptiScaler release</strong>, <strong>MFG Unlocker</strong>, and <code>dlssg-to-xefg</code> («No FG» preset, auto <code>dxgi.dll</code> / <code>winmm.dll</code>) will be installed."
          )}</p><p class="muted">${t(
            "Перед установкой движок проверит наличие DLSS / FSR / XeSS в игре. Заменяемые файлы сохраняются в <code>.cgs-optiscaler-backup</code>.",
            "Before installing, the engine will check for built-in DLSS / FSR / XeSS. Replaced files are backed up to <code>.cgs-optiscaler-backup</code>."
          )}</p>`;
      box.replaceChildren(confirmBox);
      doneBtn.classList.add("hidden");
      cancelBtn.classList.remove("hidden");
      confirmBtn.classList.remove("hidden");
      footer.classList.remove("hidden");
      confirmBtn.onclick = () => executeAction();
    } else {
      await executeAction();
    }
  }

  // Настройка контекстного меню Windows в Настройках: мастер-тумблер, пункты и порядок
  function initSettingsToggle() {
    const toggle = document.querySelector("#settings-context-menu-toggle");
    const smartToggle = document.querySelector("#settings-context-menu-smart");
    const note = document.querySelector("#settings-context-menu-note");
    const groupsWrap = document.querySelector("#settings-ctx-groups");
    const chipsWrap = document.querySelector("#settings-ctx-chips");
    const resetOrderBtn = document.querySelector("#settings-ctx-reset-order");
    if (!toggle || !invoke) return;

    const DEFAULT_ORDER = ["noFg", "withFg", "update", "uninstall", "hvAdd", "backupSaves", "openGameDir"];
    let currentCfg = null;
    let saving = false;

    function applyChipsOrder(order) {
      if (!chipsWrap || !Array.isArray(order)) return;
      const chipMap = new Map(
        [...chipsWrap.querySelectorAll(".ctx-chip")].map((el) => [el.dataset.ctxChip, el]),
      );
      const seen = new Set();
      order.forEach((key) => {
        const el = chipMap.get(key);
        if (el && !seen.has(key)) {
          seen.add(key);
          chipsWrap.appendChild(el);
        }
      });
      DEFAULT_ORDER.forEach((key) => {
        const el = chipMap.get(key);
        if (el && !seen.has(key)) chipsWrap.appendChild(el);
      });
    }

    function readFormConfig(overrideEnabled) {
      const checkboxes = chipsWrap ? [...chipsWrap.querySelectorAll("input[data-ctx-action]")] : [];
      const flags = {};
      checkboxes.forEach((cb) => { flags[cb.dataset.ctxAction] = cb.checked; });
      const order = chipsWrap
        ? [...chipsWrap.querySelectorAll(".ctx-chip")].map((el) => el.dataset.ctxChip).filter(Boolean)
        : DEFAULT_ORDER;
      return {
        enabled: typeof overrideEnabled === "boolean" ? overrideEnabled : toggle.checked,
        smart: Boolean(smartToggle?.checked),
        noFg: flags.noFg ?? true,
        withFg: flags.withFg ?? true,
        update: flags.update ?? true,
        uninstall: flags.uninstall ?? true,
        hvAdd: flags.hvAdd ?? true,
        backupSaves: flags.backupSaves ?? true,
        openGameDir: flags.openGameDir ?? true,
        order,
      };
    }

    function renderConfig(cfg) {
      currentCfg = cfg || null;
      const enabled = Boolean(cfg?.enabled);
      const supported = cfg?.supported !== false;
      toggle.checked = enabled;
      toggle.disabled = !supported || saving;
      if (smartToggle) {
        smartToggle.checked = Boolean(cfg?.smart);
        smartToggle.disabled = !supported || saving;
      }
      if (groupsWrap) {
        groupsWrap.classList.toggle("hidden", !supported || !enabled);
      }
      if (chipsWrap && cfg) {
        chipsWrap.querySelectorAll("input[data-ctx-action]").forEach((cb) => {
          const key = cb.dataset.ctxAction;
          if (key in cfg) cb.checked = Boolean(cfg[key]);
          cb.disabled = !supported || saving;
        });
        applyChipsOrder(cfg.order);
      }
      if (!note) return;
      if (!supported) {
        note.textContent = t("Доступно только в Windows.", "Available on Windows only.");
      } else if (enabled) {
        note.innerHTML = t(
          "Включено в <code>HKCU\\Software\\Classes</code> (ярлыки .lnk, Steam .url, .exe и папки). Права администратора не требуются.",
          "Enabled in <code>HKCU\\Software\\Classes</code> (.lnk, Steam .url, .exe & folders). No administrator rights required.",
        );
      } else {
        note.textContent = t(
          "Отключено: контекстное меню Проводника Windows не затрагивается.",
          "Disabled: Windows Explorer context menu stays untouched.",
        );
      }
    }

    async function refreshConfig() {
      try {
        const cfg = await invoke("context_menu_config");
        renderConfig(cfg);
      } catch (_) {}
    }

    async function persistConfig(nextCfg, toastOnSuccess) {
      if (saving) return;
      const prev = currentCfg;
      saving = true;
      toggle.disabled = true;
      try {
        const saved = await invoke("set_context_menu_config", { config: nextCfg });
        saving = false;
        renderConfig(saved);
        if (toastOnSuccess) {
          window.cgsToast?.(toastOnSuccess, "success");
        }
      } catch (err) {
        saving = false;
        if (prev) renderConfig(prev);
        else toggle.disabled = false;
        window.cgsToast?.(String(err?.message || err), "error");
      }
    }

    toggle.addEventListener("change", () => {
      const want = toggle.checked;
      const nextCfg = readFormConfig(want);
      persistConfig(
        nextCfg,
        want
          ? t("Контекстное меню «Eclipse Studio» добавлено в Проводник Windows", "Windows Explorer context menu added")
          : t("Контекстное меню «Eclipse Studio» удалено из Проводника Windows", "Windows Explorer context menu removed"),
      );
    });

    smartToggle?.addEventListener("change", () => {
      persistConfig(readFormConfig());
    });

    if (chipsWrap) {
      chipsWrap.addEventListener("change", (ev) => {
        if (!ev.target.matches("input[data-ctx-action]")) return;
        const nextCfg = readFormConfig();
        const anyChecked = DEFAULT_ORDER.some((k) => Boolean(nextCfg[k]));
        if (!anyChecked) nextCfg.enabled = false;
        persistConfig(nextCfg);
      });

      // Перетаскивание чипов для настройки порядка пунктов меню
      let draggedChip = null;
      chipsWrap.addEventListener("dragstart", (ev) => {
        const chip = ev.target.closest(".ctx-chip");
        if (!chip) return;
        draggedChip = chip;
        chip.classList.add("dragging");
        if (ev.dataTransfer) {
          ev.dataTransfer.effectAllowed = "move";
          ev.dataTransfer.setData("text/plain", chip.dataset.ctxChip || "");
        }
      });
      chipsWrap.addEventListener("dragover", (ev) => {
        const target = ev.target.closest(".ctx-chip");
        if (!draggedChip || !target || target === draggedChip) return;
        ev.preventDefault();
        chipsWrap.querySelectorAll(".ctx-chip.drag-over").forEach((el) => el.classList.remove("drag-over"));
        target.classList.add("drag-over");
      });
      chipsWrap.addEventListener("dragleave", (ev) => {
        ev.target.closest(".ctx-chip")?.classList.remove("drag-over");
      });
      chipsWrap.addEventListener("drop", (ev) => {
        const target = ev.target.closest(".ctx-chip");
        chipsWrap.querySelectorAll(".ctx-chip.drag-over").forEach((el) => el.classList.remove("drag-over"));
        if (!draggedChip || !target || target === draggedChip) return;
        ev.preventDefault();
        const rect = target.getBoundingClientRect();
        const insertAfter = (ev.clientX - rect.left) > rect.width / 2;
        chipsWrap.insertBefore(draggedChip, insertAfter ? target.nextSibling : target);
        persistConfig(readFormConfig());
      });
      chipsWrap.addEventListener("dragend", () => {
        draggedChip?.classList.remove("dragging");
        chipsWrap.querySelectorAll(".ctx-chip.drag-over").forEach((el) => el.classList.remove("drag-over"));
        draggedChip = null;
      });
    }

    resetOrderBtn?.addEventListener("click", () => {
      applyChipsOrder(DEFAULT_ORDER);
      persistConfig(readFormConfig());
    });

    window.addEventListener("cgs:ready", refreshConfig);
    window.addEventListener("cgs:language-changed", refreshConfig);
    refreshConfig();
  }

  if (window.__cgsContextLaunch) {
    runContextMode(window.__cgsContextLaunch);
  } else {
    initSettingsToggle();
  }
})();
