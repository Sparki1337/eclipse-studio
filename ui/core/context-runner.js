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
    box.append(statusRow, track);

    const footer = document.createElement("div");
    footer.className = "ctx-footer hidden";
    const doneBtn = document.createElement("button");
    doneBtn.type = "button";
    doneBtn.className = "ctx-done-btn";
    doneBtn.textContent = t("Готово", "Done");
    doneBtn.addEventListener("click", closeRunnerWindow);
    footer.append(doneBtn);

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
        if (p.message) msgEl.textContent = p.message;
        if (typeof p.percent === "number") {
          const pct = Math.max(4, Math.min(100, Math.round(p.percent)));
          fill.style.width = `${pct}%`;
          pctEl.textContent = `${pct}%`;
        }
      });
      await listen("optiscaler:progress", (ev) => {
        const p = ev?.payload;
        if (!p) return;
        if (p.message) msgEl.textContent = p.message;
      });
    }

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
      }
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
      footer.classList.remove("hidden");
    }
  }

  // Настройка опционального тумблера интеграции в контекстное меню Windows
  function initSettingsToggle() {
    const toggle = document.querySelector("#settings-context-menu-toggle");
    const note = document.querySelector("#settings-context-menu-note");
    if (!toggle || !invoke) return;

    function renderStatus(status) {
      const enabled = Boolean(status?.enabled);
      toggle.checked = enabled;
      toggle.disabled = status?.supported === false;
      if (!note) return;
      if (status?.supported === false) {
        note.textContent = t("Доступно только в Windows.", "Available on Windows only.");
      } else if (enabled) {
        note.innerHTML = t(
          "Включено в <code>HKCU\\Software\\Classes</code> (ярлыки .lnk, Steam .url, .exe и папки). Права администратора не требуются.",
          "Enabled in <code>HKCU\\Software\\Classes</code> (.lnk, Steam .url, .exe & folders). No administrator rights required."
        );
      } else {
        note.textContent = t(
          "Отключено: контекстное меню Проводника Windows не затрагивается.",
          "Disabled: Windows Explorer context menu stays untouched."
        );
      }
    }

    async function refreshStatus() {
      try {
        const st = await invoke("context_menu_status");
        renderStatus(st);
      } catch (_) {}
    }

    toggle.addEventListener("change", async () => {
      const want = toggle.checked;
      toggle.disabled = true;
      try {
        const st = await invoke("context_menu_set_enabled", { enabled: want });
        renderStatus(st);
        window.cgsToast?.(
          want
            ? t("Контекстное меню «Eclipse Studio» добавлено в Проводник Windows", "Windows Explorer context menu added")
            : t("Контекстное меню «Eclipse Studio» удалено из Проводника Windows", "Windows Explorer context menu removed"),
          "success"
        );
      } catch (err) {
        toggle.checked = !want;
        toggle.disabled = false;
        window.cgsToast?.(String(err?.message || err), "error");
      }
    });

    window.addEventListener("cgs:ready", refreshStatus);
    window.addEventListener("cgs:language-changed", refreshStatus);
    refreshStatus();
  }

  if (window.__cgsContextLaunch) {
    runContextMode(window.__cgsContextLaunch);
  } else {
    initSettingsToggle();
  }
})();
