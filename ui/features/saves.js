(() => {
  "use strict";

  // saves — раздел «Менеджер сохранений»: сканирование, архивация, восстановление
  window.cgsSaves = { create({ state, $, $$, call, setBusy, log, toast, errorText, consumeResult, showModal, formatBytes }) {
  function updateSaveSelection() {
    const checkboxes = $$("#save-list input[type='checkbox']");
    const selected = checkboxes.filter((item) => item.checked);
    const button = $("#create-save-archive");
    button.disabled = selected.length === 0;
    const label = button.querySelector("span");
    if (label) label.textContent = selected.length ? `Создать архив · ${selected.length}` : "Создать архив";
    const toggle = $("#save-toggle-selection");
    toggle.disabled = checkboxes.length === 0;
    toggle.textContent = checkboxes.length > 0 && selected.length === checkboxes.length
      ? "Снять выделение"
      : "Выделить все";
  }

  function getSaveSortMode() {
    const select = $("#save-sort");
    return select?.value || window.cgsStorage?.getItem("cgs-save-sort") || "size-desc";
  }

  // Сортирует найденные папки сохранений по размеру или названию
  function sortSaveLocationsList(locations) {
    const mode = getSaveSortMode();
    const copy = [...locations];
    const cmpName = (a, b) => String(a.label || "").localeCompare(String(b.label || ""), undefined, { sensitivity: "base" });
    if (mode === "size-asc") {
      copy.sort((a, b) => (Number(a.totalBytes) || 0) - (Number(b.totalBytes) || 0) || cmpName(a, b));
    } else if (mode === "name-asc") {
      copy.sort((a, b) => cmpName(a, b) || (Number(b.totalBytes) || 0) - (Number(a.totalBytes) || 0));
    } else {
      copy.sort((a, b) => (Number(b.totalBytes) || 0) - (Number(a.totalBytes) || 0) || cmpName(a, b));
    }
    return copy;
  }

  function renderSaveLocations(preserveSelection = false) {
    const rawLocations = state.saveLocations || [];
    const checkedPaths = preserveSelection
      ? new Set($$("#save-list input[type='checkbox']:checked").map((item) => item.dataset.path))
      : null;
    const locations = sortSaveLocationsList(rawLocations);
    const fileCount = locations.reduce((sum, item) => sum + (Number(item.fileCount) || 0), 0);
    const totalBytes = locations.reduce((sum, item) => sum + (Number(item.totalBytes) || 0), 0);
    $("#save-location-count").textContent = locations.length.toLocaleString(window.cgsI18n?.locale?.() || "ru-RU");
    $("#save-file-count").textContent = fileCount.toLocaleString(window.cgsI18n?.locale?.() || "ru-RU");
    $("#save-total-size").textContent = formatBytes(totalBytes);

    const list = $("#save-list");
    const empty = $("#save-empty");
    list.replaceChildren();
    list.classList.toggle("hidden", locations.length === 0);
    empty.classList.toggle("hidden", locations.length > 0);
    if (!locations.length) {
      $("#save-empty h3").textContent = state.savesScanned ? "Сохранения не найдены" : "Сканирование ещё не запускалось";
      $("#save-empty p").textContent = state.savesScanned
        ? "Популярные расположения проверены. Возможно, игра хранит прогресс в собственной папке."
        : "Нажмите «Найти сохранения», чтобы проверить популярные расположения.";
      updateSaveSelection();
      return;
    }

    locations.forEach((location) => {
      const row = document.createElement("label");
      row.className = "save-location";
      const checkbox = document.createElement("input");
      checkbox.type = "checkbox";
      checkbox.checked = checkedPaths ? checkedPaths.has(location.path) : true;
      checkbox.dataset.path = location.path;
      checkbox.addEventListener("change", updateSaveSelection);

      const icon = document.createElement("span");
      icon.className = "save-location-icon";
      const cat = String(location.category || "").toLowerCase();
      if (cat.includes("steam") || cat.includes("cloud")) {
        icon.innerHTML = `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M7.5 18h9.25a4.25 4.25 0 0 0 .88-8.41A5.75 5.75 0 0 0 6.38 8.3 4.5 4.5 0 0 0 7.5 18z"/></svg>`;
      } else if (cat.includes("эмулятор") || cat.includes("репак") || cat.includes("emulator")) {
        icon.innerHTML = `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 3.5 4.5 7.5v9L12 20.5l7.5-4v-9L12 3.5z"/><path d="M4.5 7.5 12 11.5l7.5-4M12 11.5v9"/></svg>`;
      } else {
        icon.innerHTML = `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M5 4.5h11.2L19.5 7.8V19a1.5 1.5 0 0 1-1.5 1.5H6A1.5 1.5 0 0 1 4.5 19V6A1.5 1.5 0 0 1 5 4.5z"/><path d="M8 4.5v4.5h7V4.5M8 20.5v-6h8v6"/></svg>`;
      }

      const copy = document.createElement("span");
      copy.className = "save-location-copy";
      const title = document.createElement("strong");
      title.textContent = location.label;
      const path = document.createElement("code");
      path.textContent = location.path;
      path.title = location.path;
      copy.append(title, path);

      const meta = document.createElement("span");
      meta.className = "save-location-meta";
      const numbers = document.createElement("b");
      numbers.textContent = `${Number(location.fileCount).toLocaleString(window.cgsI18n?.locale?.() || "ru-RU")} файлов · ${formatBytes(location.totalBytes)}`;
      const category = document.createElement("span");
      category.textContent = location.category;
      category.title = location.category;
      meta.append(numbers, category);
      const openBtn = document.createElement("button");
      openBtn.type = "button";
      openBtn.className = "save-open-folder";
      openBtn.title = "Открыть папку в Проводнике";
      openBtn.setAttribute("aria-label", "Открыть папку в Проводнике");
      openBtn.innerHTML = `<svg viewBox="0 0 20 20" aria-hidden="true"><path d="M2.5 5.5a1 1 0 0 1 1-1h4.1l1.8 2h7.1a1 1 0 0 1 1 1v7a1 1 0 0 1-1 1h-13a1 1 0 0 1-1-1z"/></svg>`;
      openBtn.addEventListener("click", async (event) => {
        event.preventDefault();
        event.stopPropagation();
        try {
          await call("open_save_directory", { path: location.path });
        } catch (error) {
          toast(errorText(error), "error");
        }
      });

      const exclude = document.createElement("button"); exclude.type = "button"; exclude.className = "ghost-button save-exclude";
      exclude.textContent = "Исключить"; exclude.setAttribute("aria-label", `Исключить ${location.label}`);
      exclude.addEventListener("click", async event => { event.preventDefault(); await call("save_exclude_location", { path: location.path, reset: false }); await scanSaveLocations(); });
      row.append(checkbox, icon, copy, meta, openBtn, exclude);
      list.appendChild(row);
    });
    updateSaveSelection();
  }

  async function scanSaveLocations() {
    const button = $("#scan-saves-button");
    setBusy(button, true, "Сканируем…");
    log("Запущен поиск папок с игровыми сохранениями", "system");
    try {
      const result = await call("scan_save_locations");
      state.saveLocations = Array.isArray(result) ? result : [];
      state.savesScanned = true;
      renderSaveLocations();
      const files = state.saveLocations.reduce((sum, item) => sum + (Number(item.fileCount) || 0), 0);
      log(`Найдено папок сохранений: ${state.saveLocations.length}; файлов: ${files}`, "success");
      toast(state.saveLocations.length ? `Найдено папок: ${state.saveLocations.length}` : "Сохранения не найдены", state.saveLocations.length ? "success" : "error");
    } catch (error) {
      log(`Ошибка поиска сохранений: ${errorText(error)}`, "error");
      toast(errorText(error), "error");
    } finally {
      setBusy(button, false);
    }
  }

  async function createSaveArchive() {
    const paths = $$("#save-list input[type='checkbox']:checked").map((item) => item.dataset.path).filter(Boolean);
    if (!paths.length) return toast("Выберите хотя бы одну папку", "error");
    const format = $("#save-format").value === "rar" ? "rar" : "zip";
    let destination;
    try {
      destination = await call("pick_save_archive", { format });
    } catch (error) {
      return toast(errorText(error), "error");
    }
    if (!destination) return;
    let preview;
    try { preview = await call("preview_save_backup", { paths }); }
    catch (error) { return toast(errorText(error), "error"); }
    if (preview.skipped?.length) return showModal("Есть недоступные файлы", preview.skipped.join("\n"), { symbol: "!" });
    const accepted = await showModal(
      "Создать архив сохранений?",
      `Папок: ${paths.length}; файлов: ${preview.fileCount}; размер: ${formatBytes(preview.totalBytes)}.\n${preview.files.slice(0, 30).join("\n")}${preview.truncated || preview.files.length > 30 ? "\n…Полный состав проверяется при создании" : ""}\nОригинальные файлы не изменятся. Формат: ${format.toUpperCase()}.`,
      { confirm: true, confirmText: "Создать архив", cancelText: "Отмена", symbol: "↓" },
    );
    if (!accepted) return;

    const button = $("#create-save-archive");
    setBusy(button, true, "Архивация…");
    log(`Создание ${format.toUpperCase()}-архива сохранений`, "system");
    try {
      const result = await call("create_save_archive", { paths, destination, format });
      if (consumeResult(result)) {
        await showModal("Архив готов", `Резервная копия успешно создана:\n${result.archivePath || destination}`, { symbol: "✓" });
      }
    } catch (error) {
      log(`Ошибка архивации: ${errorText(error)}`, "error");
      toast(errorText(error), "error");
    } finally {
      setBusy(button, false);
      updateSaveSelection();
    }
  }

  async function restoreSaveArchive() {
    let archive;
    try {
      archive = await call("pick_save_restore_archive");
    } catch (error) {
      return toast(errorText(error), "error");
    }
    if (!archive) return;
    let preview;
    try { preview = await call("inspect_save_archive", { archive }); }
    catch (error) { return toast(errorText(error), "error"); }
    const accepted = await showModal(
      "Восстановить сохранения?",
      `Архив проверен. Файлов: ${preview.fileCount}; размер: ${formatBytes(preview.totalBytes)}.\n${preview.files.join("\n")}\nПеред изменениями будет создан снимок для кнопки «Вернуть как было». Закройте игры.`,
      { confirm: true, confirmText: "Восстановить", cancelText: "Отмена", symbol: "↺" },
    );
    if (!accepted) return;

    const button = $("#restore-save-archive");
    setBusy(button, true, "Восстановление…");
    log(`Восстановление сохранений из архива: ${archive}`, "system");
    try {
      const result = await call("restore_save_archive", { archive });
      if (consumeResult(result)) {
        await showModal(
          "Сохранения восстановлены",
          "Файлы автоматически разложены по исходным папкам. Можно запускать игры и проверять прогресс.",
          { symbol: "✓" },
        );
        await scanSaveLocations();
      }
    } catch (error) {
      log(`Ошибка восстановления сохранений: ${errorText(error)}`, "error");
      toast(errorText(error), "error");
    } finally {
      setBusy(button, false);
    }
  }

  const saveSortEl = document.querySelector("#save-sort");
  if (saveSortEl) {
    const savedSort = window.cgsStorage?.getItem("cgs-save-sort");
    if (savedSort && [...saveSortEl.options].some((option) => option.value === savedSort)) {
      saveSortEl.value = savedSort;
    }
    saveSortEl.addEventListener("change", () => {
      try { window.cgsStorage?.setItem("cgs-save-sort", saveSortEl.value); } catch (_) {}
      if (state.saveLocations?.length) renderSaveLocations(true);
    });
  }
  document.querySelector("#save-add-location")?.addEventListener("click", async () => { try { const path = await call("save_add_location"); if (path) await scanSaveLocations(); } catch (error) { toast(errorText(error), "error"); } });
  document.querySelector("#save-reset-exclusions")?.addEventListener("click", async () => { try { await call("save_exclude_location", { path: "", reset: true }); await scanSaveLocations(); } catch (error) { toast(errorText(error), "error"); } });
  document.querySelector("#save-undo-restore")?.addEventListener("click", async () => { if (!await showModal("Вернуть как было?", "Будут возвращены файлы до последнего восстановления. Новые изменения существующих файлов будут защищены отдельной копией. Созданные восстановлением файлы удаляются только при совпадении хеша.", { confirm: true, confirmText: "Вернуть как было" })) return;
    try { consumeResult(await call("save_undo_restore")); } catch (error) { toast(errorText(error), "error"); } });
  document.querySelector("#save-discard-rollback")?.addEventListener("click", async () => { if (!await showModal("Удалить резервную копию отката?", "Отменить прошлое восстановление после этого будет нельзя. Архивы сохранений не удаляются.", { confirm: true, confirmText: "Удалить копию отката" })) return;
    try { await call("save_discard_restore_backup", { confirmed: true }); toast("Копия отката удалена"); } catch (error) { toast(errorText(error), "error"); } });
  return { updateSaveSelection, renderSaveLocations, scanSaveLocations, createSaveArchive, restoreSaveArchive };
  } };
})();
