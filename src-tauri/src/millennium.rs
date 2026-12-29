//! Менеджер плагина Millennium «Eclipse Manifest»: установка, обновление, миграция с CrocLua.

use crate::{luatools::resolve_steam_path, models::OperationResult};
use serde::Serialize;
use std::{
    fs,
    path::{Path, PathBuf},
};

const OPTI_FILES: &[(&str, &[u8])] = &[
    (
        "backend/main.lua",
        include_bytes!("../../eclipse-optiscaler/backend/main.lua"),
    ),
    (
        ".millennium/Dist/index.js",
        include_bytes!("../../eclipse-optiscaler/.millennium/Dist/index.js"),
    ),
    (
        "plugin.json",
        include_bytes!("../../eclipse-optiscaler/plugin.json"),
    ),
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OptiPluginStatus {
    pub installed: bool,
    pub legacy_found: bool,
    pub legacy_name: Option<String>,
}

// Поиск устаревших папок плагина Crocodile OptiScaler
fn find_legacy_croc_opti_plugins(steam: &Path) -> Vec<PathBuf> {
    let plugins_dir = millennium_dir(steam).join("plugins");
    if !plugins_dir.is_dir() {
        return Vec::new();
    }
    let Ok(entries) = fs::read_dir(&plugins_dir) else {
        return Vec::new();
    };
    let mut matches = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let folder_name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if folder_name == "eclipse-optiscaler" {
            continue;
        }
        if folder_name == "crocodile-optiscaler"
            || folder_name == "croc-optiscaler"
            || folder_name == "croc-opti"
            || folder_name == "cgs-optiscaler"
            || (folder_name.contains("croc") && folder_name.contains("opti"))
        {
            matches.push(path);
            continue;
        }
        let plugin_json = path.join("plugin.json");
        if plugin_json.is_file() {
            if let Ok(data) = fs::read(&plugin_json) {
                if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&data) {
                    let name = val
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    let common_name = val
                        .get("common_name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    let is_croc_opti = name == "crocodile-optiscaler"
                        || name == "croc-optiscaler"
                        || name == "cgs-optiscaler"
                        || (name.contains("croc") && name.contains("opti"))
                        || (common_name.contains("croc") && common_name.contains("opti"))
                        || (common_name.contains("crocodile")
                            && common_name.contains("optiscaler"));
                    if is_croc_opti {
                        matches.push(path);
                    }
                }
            }
        }
    }
    matches
}

/// Проверяет статус плагина Steam «Eclipse OptiScaler» и наличие старого Crocodile OptiScaler.
fn opti_status_impl() -> OptiPluginStatus {
    let Some(steam) = resolve_steam_path(None) else {
        return OptiPluginStatus {
            installed: false,
            legacy_found: false,
            legacy_name: None,
        };
    };
    let dir = millennium_dir(&steam).join("plugins/eclipse-optiscaler");
    let installed = dir.join("plugin.json").is_file()
        && installed_plugin_name(&dir).as_deref() == Some("eclipse-optiscaler");
    let legacy = find_legacy_croc_opti_plugins(&steam);
    let legacy_name = legacy.first().and_then(|p| {
        installed_plugin_name(p).or_else(|| p.file_name().map(|f| f.to_string_lossy().to_string()))
    });
    OptiPluginStatus {
        installed,
        legacy_found: !legacy.is_empty(),
        legacy_name,
    }
}

#[tauri::command]
pub async fn millennium_opti_status() -> OptiPluginStatus {
    tauri::async_runtime::spawn_blocking(opti_status_impl)
        .await
        .unwrap_or(OptiPluginStatus {
            installed: false,
            legacy_found: false,
            legacy_name: None,
        })
}

fn copy_dir_recursive(source: &Path, target: &Path) -> Result<(), String> {
    fs::create_dir_all(target)
        .map_err(|e| format!("Не удалось создать {}: {e}", target.display()))?;
    let entries = fs::read_dir(source)
        .map_err(|e| format!("Не удалось прочитать {}: {e}", source.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let src = entry.path();
        let dst = target.join(entry.file_name());
        let file_type = entry.file_type().map_err(|e| e.to_string())?;
        if file_type.is_dir() {
            copy_dir_recursive(&src, &dst)?;
        } else if file_type.is_file() {
            fs::copy(&src, &dst)
                .map_err(|e| format!("Не удалось скопировать {}: {e}", src.display()))?;
        } else {
            return Err(format!(
                "Неподдерживаемый тип файла в резервной копии: {}",
                src.display()
            ));
        }
    }
    Ok(())
}

// Резервная копия удаляемого плагина в millennium/backups с меткой времени
fn backup_legacy_plugin(steam: &Path, path: &Path) -> Result<PathBuf, String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_secs())
        .unwrap_or_default();
    let name = path
        .file_name()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| "legacy".into());
    let backup = millennium_dir(steam)
        .join("backups")
        .join(format!("{name}-{stamp}"));
    copy_dir_recursive(path, &backup)?;
    Ok(backup)
}

/// Удаляет устаревший Crocodile OptiScaler и устанавливает Eclipse OptiScaler.
fn migrate_opti_from_croc_impl() -> Result<(), String> {
    let steam = resolve_steam_path(None).ok_or("Не найдена папка Steam.")?;
    for path in find_legacy_croc_opti_plugins(&steam) {
        backup_legacy_plugin(&steam, &path)?;
        fs::remove_dir_all(&path)
            .map_err(|e| format!("Не удалось удалить старый плагин {}: {e}", path.display()))?;
    }
    install_opti_impl()
}

#[tauri::command]
pub async fn millennium_migrate_opti_from_croc() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(migrate_opti_from_croc_impl)
        .await
        .map_err(|error| format!("Миграция плагина прервана: {error}"))?
}

/// Удаляет плагин Steam «Eclipse OptiScaler» из Millennium.
fn remove_opti_impl() -> Result<(), String> {
    let steam = resolve_steam_path(None).ok_or("Не найдена папка Steam.")?;
    let dir = millennium_dir(&steam).join("plugins/eclipse-optiscaler");
    if !dir.exists() {
        return Ok(());
    }
    if installed_plugin_name(&dir).as_deref() != Some("eclipse-optiscaler") {
        return Err("В папке находится другой плагин — удаление отменено.".into());
    }
    fs::remove_dir_all(&dir).map_err(|e| format!("Не удалось удалить плагин: {e}"))
}

#[tauri::command]
pub async fn millennium_remove_opti() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(remove_opti_impl)
        .await
        .map_err(|error| format!("Удаление плагина прервано: {error}"))?
}

/// Устанавливает или обновляет плагин Steam «Eclipse OptiScaler» в Millennium.
fn install_opti_impl() -> Result<(), String> {
    let steam = resolve_steam_path(None).ok_or("Не найдена папка Steam.")?;
    let _resource_guard = crate::resource_lock::Guard::scope(std::slice::from_ref(&steam))?;
    let _file_lock = crate::resource_lock::FileLock::acquire(&steam)?;
    if !millennium_is_installed(&steam) {
        return Err(
            "Для плагина требуется Millennium. Установите его в настройках Steam в Eclipse Manifest."
                .into(),
        );
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = millennium_dir(&steam).join("plugins/eclipse-optiscaler");
    if dir.join("plugin.json").exists()
        && installed_plugin_name(&dir).as_deref() != Some("eclipse-optiscaler")
    {
        return Err("Папка занята другим плагином.".into());
    }
    let exe = exe.to_str().ok_or("Недопустимый путь к программе")?;
    if exe.contains(['%', '!']) {
        return Err("Перенесите программу в папку без % и !".into());
    }
    for (name, data) in OPTI_FILES
        .iter()
        .copied()
        .chain([("studio.txt", exe.as_bytes())])
    {
        let path = dir.join(name);
        let parent = path
            .parent()
            .ok_or_else(|| format!("Недопустимый путь плагина: {}", path.display()))?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        crate::durable::write(&path, data).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

#[tauri::command]
pub async fn millennium_install_opti() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(install_opti_impl)
        .await
        .map_err(|error| format!("Установка плагина прервана: {error}"))?
}

const PLUGIN_FOLDER_NAME: &str = "eclipse-manifest";
const BUNDLED_PLUGIN_VERSION: &str = "6.0.0";

const EMBEDDED_MILLENNIUM_FILES: &[(&str, &[u8])] = &[
    ("wsock32.dll", include_bytes!("../../millenium/wsock32.dll")),
    (
        "millennium/bin/millennium.crashhandler64.exe",
        include_bytes!("../../millenium/millennium/bin/millennium.crashhandler64.exe"),
    ),
    (
        "millennium/bin/millennium.luavm64.exe",
        include_bytes!("../../millenium/millennium/bin/millennium.luavm64.exe"),
    ),
    (
        "millennium/lib/millennium.dll",
        include_bytes!("../../millenium/millennium/lib/millennium.dll"),
    ),
    (
        "millennium/lib/millennium.hhx64.dll",
        include_bytes!("../../millenium/millennium/lib/millennium.hhx64.dll"),
    ),
];

const EMBEDDED_PLUGIN_FILES: &[(&str, &[u8])] = &[
    (
        "backend/install-loader.ps1",
        include_bytes!("../../eclipse-manifest/backend/install-loader.ps1"),
    ),
    (
        "backend/loader/OpenSteamTool.dll",
        include_bytes!("../resources/opensteamtool/OpenSteamTool.dll"),
    ),
    (
        "backend/loader/dwmapi.dll",
        include_bytes!("../resources/opensteamtool/dwmapi.dll"),
    ),
    (
        "backend/loader/xinput1_4.dll",
        include_bytes!("../resources/opensteamtool/xinput1_4.dll"),
    ),
    (
        "backend/loader/revision.txt",
        include_bytes!("../resources/opensteamtool/loader-revision.txt"),
    ),
    (
        "backend/loader/opensteamtool.toml",
        include_bytes!("../resources/opensteamtool/opensteamtool.toml"),
    ),
    (
        "plugin.json",
        include_bytes!("../../eclipse-manifest/plugin.json"),
    ),
    (
        "backend/safe-io.ps1",
        include_bytes!("../../eclipse-manifest/backend/safe-io.ps1"),
    ),
    (
        "backend/state-store.ps1",
        include_bytes!("../../eclipse-manifest/backend/state-store.ps1"),
    ),
    (
        "backend/file-transaction.ps1",
        include_bytes!("../../eclipse-manifest/backend/file-transaction.ps1"),
    ),
    (
        "backend/download-package.ps1",
        include_bytes!("../../eclipse-manifest/backend/download-package.ps1"),
    ),
    (
        "backend/main.lua",
        include_bytes!("../../eclipse-manifest/backend/main.lua"),
    ),
    (
        ".millennium/Dist/index.js",
        include_bytes!("../../eclipse-manifest/.millennium/Dist/index.js"),
    ),
    (
        ".millennium/Dist/webkit.js",
        include_bytes!("../../eclipse-manifest/.millennium/Dist/webkit.js"),
    ),
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MillenniumPluginStatus {
    pub steam_path: Option<String>,
    pub millennium_installed: bool,
    pub millennium_path: Option<String>,
    pub plugin_path: Option<String>,
    pub plugin_installed: bool,
    pub plugin_current: bool,
    pub plugin_version: Option<String>,
    pub bundled_version: String,
    pub legacy_croclua_found: bool,
    pub legacy_croclua_path: Option<String>,
    pub legacy_croclua_name: Option<String>,
    pub status: String,
    pub message: String,
}

fn millennium_dir(steam: &Path) -> PathBuf {
    steam.join("millennium")
}

fn plugin_dir(steam: &Path) -> PathBuf {
    millennium_dir(steam)
        .join("plugins")
        .join(PLUGIN_FOLDER_NAME)
}

// Поиск устаревших папок плагина CrocLua (Crocodile Manifest)
fn find_legacy_croclua_plugins(steam: &Path) -> Vec<PathBuf> {
    let plugins_dir = millennium_dir(steam).join("plugins");
    if !plugins_dir.is_dir() {
        return Vec::new();
    }
    let mut matches = Vec::new();
    let entries = match fs::read_dir(&plugins_dir) {
        Ok(e) => e,
        Err(_) => return Vec::new(),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let folder_name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if folder_name == PLUGIN_FOLDER_NAME || folder_name.contains("opti") {
            continue;
        }
        if folder_name == "crocodile-manifest"
            || folder_name == "croclua"
            || folder_name == "croc-manifest"
            || folder_name == "crocodile-lua"
        {
            matches.push(path);
            continue;
        }
        let plugin_json = path.join("plugin.json");
        if plugin_json.is_file() {
            if let Ok(data) = fs::read(&plugin_json) {
                if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&data) {
                    let name = val
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    let common_name = val
                        .get("common_name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    if name.contains("opti") || common_name.contains("opti") {
                        continue;
                    }
                    if name == "crocodile-manifest"
                        || name == "croclua"
                        || name == "croc-manifest"
                        || common_name.contains("crocodile")
                        || common_name.contains("croclua")
                    {
                        matches.push(path);
                    }
                }
            }
        }
    }
    matches
}

fn millennium_is_installed(steam: &Path) -> bool {
    (steam.join("wsock32.dll").is_file()
        && millennium_dir(steam)
            .join("lib")
            .join("millennium.dll")
            .is_file()
        && millennium_dir(steam)
            .join("bin")
            .join("millennium.luavm64.exe")
            .is_file())
        || steam.join("millennium.dll").is_file()
        || steam.join("user32.dll").is_file()
}

fn installed_plugin_version(plugin: &Path) -> Option<String> {
    let data = fs::read(plugin.join("plugin.json")).ok()?;
    let value: serde_json::Value = serde_json::from_slice(&data).ok()?;
    value
        .get("version")
        .and_then(|version| version.as_str())
        .map(str::to_owned)
}

fn installed_plugin_name(plugin: &Path) -> Option<String> {
    let data = fs::read(plugin.join("plugin.json")).ok()?;
    let value: serde_json::Value = serde_json::from_slice(&data).ok()?;
    value
        .get("name")
        .and_then(|name| name.as_str())
        .map(str::to_owned)
}

fn status_for(steam_path: Option<String>) -> MillenniumPluginStatus {
    let Some(steam) = resolve_steam_path(steam_path) else {
        return MillenniumPluginStatus {
            steam_path: None,
            millennium_installed: false,
            millennium_path: None,
            plugin_path: None,
            plugin_installed: false,
            plugin_current: false,
            plugin_version: None,
            bundled_version: BUNDLED_PLUGIN_VERSION.into(),
            legacy_croclua_found: false,
            legacy_croclua_path: None,
            legacy_croclua_name: None,
            status: "steam_missing".into(),
            message: "Сначала укажите папку Steam".into(),
        };
    };

    let millennium = millennium_dir(&steam);
    let plugin = plugin_dir(&steam);
    let millennium_installed = millennium_is_installed(&steam);
    let plugin_version = installed_plugin_version(&plugin);
    let plugin_installed = plugin.join("plugin.json").is_file();
    let plugin_current = plugin_version.as_deref() == Some(BUNDLED_PLUGIN_VERSION);

    let legacy_croclua_paths = find_legacy_croclua_plugins(&steam);
    let legacy_croclua_found = !legacy_croclua_paths.is_empty();
    let legacy_croclua_path = legacy_croclua_paths
        .first()
        .map(|p| p.display().to_string());
    let legacy_croclua_name = legacy_croclua_paths.first().and_then(|p| {
        installed_plugin_name(p).or_else(|| p.file_name().map(|f| f.to_string_lossy().to_string()))
    });

    let (status, message) = if !steam.join("steam.exe").is_file() {
        ("steam_invalid", "В выбранной папке не найден steam.exe")
    } else if !millennium_installed {
        (
            "millennium_missing",
            "Millennium не установлен. Программа может установить встроенные файлы напрямую в Steam",
        )
    } else if legacy_croclua_found && !plugin_installed {
        (
            "croclua_detected",
            "Обнаружен плагин CrocLua (Crocodile Manifest). Рекомендуется удалить его и установить Eclipse Manifest",
        )
    } else if !plugin_installed {
        (
            "plugin_missing",
            "Millennium найден — плагин готов к установке",
        )
    } else if !plugin_current {
        (
            "update_available",
            "Доступна новая встроенная версия плагина",
        )
    } else {
        ("ready", "Eclipse Manifest установлен и готов к работе")
    };

    MillenniumPluginStatus {
        steam_path: Some(steam.display().to_string()),
        millennium_installed,
        millennium_path: Some(millennium.display().to_string()),
        plugin_path: Some(plugin.display().to_string()),
        plugin_installed,
        plugin_current,
        plugin_version,
        bundled_version: BUNDLED_PLUGIN_VERSION.into(),
        legacy_croclua_found,
        legacy_croclua_path,
        legacy_croclua_name,
        status: status.into(),
        message: message.into(),
    }
}

// Блокирующая системная проверка выполняется вне главного потока
fn plugin_status_impl(steam_path: Option<String>) -> MillenniumPluginStatus {
    status_for(steam_path)
}

#[tauri::command]
pub async fn millennium_plugin_status(steam_path: Option<String>) -> MillenniumPluginStatus {
    tauri::async_runtime::spawn_blocking(move || plugin_status_impl(steam_path))
        .await
        .unwrap_or_else(|_| status_for(None))
}

fn install_plugin_impl(steam_path: Option<String>) -> OperationResult {
    let _resource_guard =
        match crate::resource_lock::Guard::scope(&[match resolve_steam_path(steam_path.clone()) {
            Some(p) => p,
            None => return OperationResult::error("Папка Steam не найдена", vec![]),
        }]) {
            Ok(guard) => guard,
            Err(error) => {
                return OperationResult::error(error, vec![]);
            }
        };

    let Some(steam) = resolve_steam_path(steam_path) else {
        return OperationResult::error("Папка Steam не найдена", vec![]);
    };
    if !steam.join("steam.exe").is_file() {
        return OperationResult::error("steam.exe не найден в выбранной папке", vec![]);
    }
    if !millennium_is_installed(&steam) {
        return OperationResult::error(
            "Millennium не установлен. Сначала установите встроенный комплект Millennium",
            vec![],
        );
    }

    if let Err(message) = crate::lua_loader::ensure(&steam) {
        return OperationResult::error(message, vec![]);
    }

    install_plugin_files(&steam)
}

#[tauri::command]
pub async fn millennium_install_plugin(steam_path: Option<String>) -> OperationResult {
    tauri::async_runtime::spawn_blocking(move || install_plugin_impl(steam_path))
        .await
        .unwrap_or_else(|error| {
            OperationResult::error(format!("Установка плагина прервана: {error}"), vec![])
        })
}

fn install_plugin_files(steam: &Path) -> OperationResult {
    let _lock = match crate::lua_loader::acquire_file_lock(steam) {
        Ok(lock) => lock,
        Err(error) => return OperationResult::error(error, vec![]),
    };
    let target_root = plugin_dir(steam);
    let legacy_compat = target_root
        .join("backend")
        .join("loader")
        .join("compatibility");
    if legacy_compat.is_dir() {
        let _ = fs::remove_dir_all(&legacy_compat);
    }
    let previous_version = installed_plugin_version(&target_root);
    let mut logs = Vec::new();
    let mut changed = 0_u32;

    // Старый плагин не удаляется автоматически: удаление требует отдельного подтверждения и бэкапа
    for (relative, contents) in EMBEDDED_PLUGIN_FILES {
        let target = relative
            .split('/')
            .fold(target_root.clone(), |path, part| path.join(part));
        if let Err(e) = crate::safe_path::child(steam, &target) {
            return OperationResult::error(e, logs);
        }
        if let Some(parent) = target.parent() {
            if let Err(error) = fs::create_dir_all(parent) {
                return OperationResult::error(
                    format!("Не удалось создать папку плагина: {error}"),
                    logs,
                );
            }
        }

        let relative = match target.strip_prefix(steam) {
            Ok(path) => path.to_string_lossy().into_owned(),
            Err(error) => return OperationResult::error(error.to_string(), logs),
        };
        // Прошлые версии не фиксировали хеш установленных файлов плагина
        let _ = crate::backup::record_installed(steam, &relative);
        if fs::read(&target).ok().as_deref() == Some(*contents) {
            logs.push(format!("Без изменений: {relative}"));
            continue;
        }
        if let Err(error) = crate::backup::protect(steam, &relative, "millennium-install")
            .and_then(|_| crate::durable::write(&target, contents))
            .and_then(|_| crate::backup::record_installed(steam, &relative))
        {
            return OperationResult::error(
                format!("Не удалось записать {}: {error}", target.display()),
                logs,
            );
        }
        changed += 1;
        logs.push(format!("Установлен: {relative}"));
    }

    let action = match previous_version.as_deref() {
        None => "Плагин Eclipse Manifest установлен",
        Some(BUNDLED_PLUGIN_VERSION) if changed == 0 => "Плагин Eclipse Manifest уже установлен",
        Some(_) => "Плагин Eclipse Manifest обновлён",
    };
    logs.push(format!("Папка: {}", target_root.display()));
    OperationResult::ok(
        format!("{action}. Перезапустите Steam, чтобы применить изменения"),
        logs,
    )
}

// Обновление установленного плагина Millennium для синхронизации с закреплённым загрузчиком
pub(crate) fn update_installed_for_loader(steam: &Path) -> Result<(), String> {
    let plugin = plugin_dir(steam);
    if !plugin.join("plugin.json").is_file() {
        return Ok(());
    }
    if installed_plugin_name(&plugin).as_deref() != Some(PLUGIN_FOLDER_NAME) {
        return Err("В папке плагина найден другой манифест-плагин. Проверьте поддержку закрепления DLL вручную.".into());
    }
    let installed_version = installed_plugin_version(&plugin);
    if let Some(version) = &installed_version {
        let parts: Vec<u32> = version
            .split('.')
            .map(str::parse)
            .collect::<Result<_, _>>()
            .map_err(|_| "Неизвестная версия установленного плагина. Проверьте поддержку закрепления DLL вручную.".to_string())?;
        if parts.len() != 3 {
            return Err("Неизвестная версия установленного плагина. Проверьте его вручную.".into());
        }
        if parts.as_slice() > [5, 5, 0].as_slice() {
            return Ok(());
        }
    }
    if installed_version.as_deref() == Some(BUNDLED_PLUGIN_VERSION)
        && EMBEDDED_PLUGIN_FILES
            .iter()
            .all(|(name, bytes)| fs::read(plugin.join(name)).ok().as_deref() == Some(*bytes))
    {
        return Ok(());
    }
    let result = install_plugin_files(steam);
    if result.success {
        Ok(())
    } else {
        Err(result.message)
    }
}

fn remove_plugin_impl(steam_path: Option<String>) -> OperationResult {
    let _resource_guard =
        match crate::resource_lock::Guard::scope(&[match resolve_steam_path(steam_path.clone()) {
            Some(p) => p,
            None => return OperationResult::error("Папка Steam не найдена", vec![]),
        }]) {
            Ok(guard) => guard,
            Err(error) => {
                return OperationResult::error(error, vec![]);
            }
        };

    let Some(steam) = resolve_steam_path(steam_path) else {
        return OperationResult::error("Папка Steam не найдена", vec![]);
    };
    let target = plugin_dir(&steam);
    let legacy_target = millennium_dir(&steam)
        .join("plugins")
        .join("crocodile-manifest");
    if !target.is_dir() && !legacy_target.is_dir() {
        return OperationResult::error("Плагин Eclipse Manifest не установлен", vec![]);
    }
    if target.is_dir() && installed_plugin_name(&target).as_deref() != Some(PLUGIN_FOLDER_NAME) {
        return OperationResult::error(
            "Удаление отменено: папка не принадлежит Eclipse Manifest",
            vec![],
        );
    }

    let mut logs = Vec::new();
    if legacy_target.is_dir() {
        let _ = fs::remove_dir_all(&legacy_target);
        logs.push(format!(
            "Удалена устаревшая папка: {}",
            legacy_target.display()
        ));
    }
    if target.is_dir() {
        match fs::remove_dir_all(&target) {
            Ok(_) => {
                logs.push(format!("Удалена папка: {}", target.display()));
            }
            Err(error) => {
                return OperationResult::error(format!("Не удалось удалить плагин: {error}"), logs);
            }
        }
    }

    OperationResult::ok(
        "Плагин Eclipse Manifest удалён. Перезапустите Steam, чтобы применить изменения",
        logs,
    )
}

#[tauri::command]
pub async fn millennium_remove_plugin(steam_path: Option<String>) -> OperationResult {
    tauri::async_runtime::spawn_blocking(move || remove_plugin_impl(steam_path))
        .await
        .unwrap_or_else(|error| {
            OperationResult::error(format!("Удаление плагина прервано: {error}"), vec![])
        })
}

// Замена устаревшего плагина CrocLua на Eclipse Manifest
fn migrate_from_croclua_impl(steam_path: Option<String>) -> OperationResult {
    let _resource_guard =
        match crate::resource_lock::Guard::scope(&[match resolve_steam_path(steam_path.clone()) {
            Some(p) => p,
            None => return OperationResult::error("Папка Steam не найдена", vec![]),
        }]) {
            Ok(guard) => guard,
            Err(error) => {
                return OperationResult::error(error, vec![]);
            }
        };

    let Some(steam) = resolve_steam_path(steam_path.clone()) else {
        return OperationResult::error("Папка Steam не найдена", vec![]);
    };
    let mut logs = Vec::new();
    let legacy_paths = find_legacy_croclua_plugins(&steam);
    for path in legacy_paths {
        if let Err(err) = backup_legacy_plugin(&steam, &path) {
            logs.push(format!(
                "Не удалось создать резервную копию {}: {err}",
                path.display()
            ));
            continue;
        }
        if let Err(err) = fs::remove_dir_all(&path) {
            logs.push(format!("Не удалось удалить {}: {err}", path.display()));
        } else {
            logs.push(format!(
                "Удалена папка устаревшего плагина CrocLua: {}",
                path.display()
            ));
        }
    }
    let install_res = install_plugin_impl(steam_path);
    logs.extend(install_res.logs);
    if install_res.success {
        OperationResult::ok(
            "CrocLua успешно заменён на Eclipse Manifest. Перезапустите Steam, чтобы применить изменения",
            logs,
        )
    } else {
        OperationResult::error(
            format!(
                "Плагин удалён, но при установке Eclipse Manifest произошла ошибка: {}",
                install_res.message
            ),
            logs,
        )
    }
}

#[tauri::command]
pub async fn millennium_migrate_from_croclua(steam_path: Option<String>) -> OperationResult {
    tauri::async_runtime::spawn_blocking(move || migrate_from_croclua_impl(steam_path))
        .await
        .unwrap_or_else(|error| {
            OperationResult::error(format!("Миграция плагина прервана: {error}"), vec![])
        })
}

// Удаление устаревшего плагина CrocLua без немедленной установки
fn remove_legacy_croclua_impl(steam_path: Option<String>) -> OperationResult {
    let _resource_guard =
        match crate::resource_lock::Guard::scope(&[match resolve_steam_path(steam_path.clone()) {
            Some(p) => p,
            None => return OperationResult::error("Папка Steam не найдена", vec![]),
        }]) {
            Ok(guard) => guard,
            Err(error) => {
                return OperationResult::error(error, vec![]);
            }
        };

    let Some(steam) = resolve_steam_path(steam_path) else {
        return OperationResult::error("Папка Steam не найдена", vec![]);
    };
    let mut logs = Vec::new();
    let legacy_paths = find_legacy_croclua_plugins(&steam);
    if legacy_paths.is_empty() {
        return OperationResult::ok("Устаревший плагин CrocLua не найден", logs);
    }
    for path in legacy_paths {
        if let Err(err) = backup_legacy_plugin(&steam, &path) {
            logs.push(format!(
                "Не удалось создать резервную копию {}: {err}",
                path.display()
            ));
            continue;
        }
        if let Err(err) = fs::remove_dir_all(&path) {
            logs.push(format!("Не удалось удалить {}: {err}", path.display()));
        } else {
            logs.push(format!("Удалена папка CrocLua: {}", path.display()));
        }
    }
    OperationResult::ok(
        "Плагин CrocLua удалён. Перезапустите Steam, чтобы применить изменения",
        logs,
    )
}

#[tauri::command]
pub async fn millennium_remove_legacy_croclua(steam_path: Option<String>) -> OperationResult {
    tauri::async_runtime::spawn_blocking(move || remove_legacy_croclua_impl(steam_path))
        .await
        .unwrap_or_else(|error| {
            OperationResult::error(format!("Удаление плагина прервано: {error}"), vec![])
        })
}

fn install_bundled_runtime(steam: &Path) -> OperationResult {
    let _resource_guard = match crate::resource_lock::Guard::scope(&[steam.to_path_buf()]) {
        Ok(guard) => guard,
        Err(error) => {
            return OperationResult::error(error, vec![]);
        }
    };

    let mut logs = Vec::new();
    let mut changed = 0_u32;
    for (relative, contents) in EMBEDDED_MILLENNIUM_FILES {
        if contents.len() < 1024 || !contents.starts_with(b"MZ") {
            return OperationResult::error(
                format!("Встроенный файл Millennium повреждён: {relative}"),
                logs,
            );
        }
        let target = relative
            .split('/')
            .fold(steam.to_path_buf(), |path, part| path.join(part));
        if let Err(e) = crate::safe_path::child(steam, &target) {
            return OperationResult::error(e, logs);
        }
        if let Some(parent) = target.parent() {
            if let Err(error) = fs::create_dir_all(parent) {
                return OperationResult::error(
                    format!("Не удалось создать {}: {error}", parent.display()),
                    logs,
                );
            }
        }
        let relative = match target.strip_prefix(steam) {
            Ok(path) => path.to_string_lossy().into_owned(),
            Err(error) => return OperationResult::error(error.to_string(), logs),
        };
        // Комплект Millennium наш: подтверждаем файлы прошлых версий без хеша
        let _ = crate::backup::record_installed(steam, &relative);
        if fs::read(&target).ok().as_deref() == Some(*contents) {
            logs.push(format!("Без изменений: {relative}"));
            continue;
        }
        if let Err(error) = crate::backup::protect(steam, &relative, "millennium-install")
            .and_then(|_| crate::durable::write(&target, contents))
            .and_then(|_| crate::backup::record_installed(steam, &relative))
        {
            return OperationResult::error(
                format!("Не удалось записать {}: {error}", target.display()),
                logs,
            );
        }
        changed += 1;
        logs.push(format!("Установлен: {relative}"));
    }
    logs.push(format!("Папка Steam: {}", steam.display()));
    OperationResult::ok(
        if changed == 0 {
            "Millennium уже установлен. Перезапустите Steam, если плагин ещё не появился"
        } else {
            "Millennium установлен напрямую в папку Steam. Полностью перезапустите Steam"
        },
        logs,
    )
}

fn install_bundled_impl(steam_path: Option<String>) -> OperationResult {
    let _resource_guard =
        match crate::resource_lock::Guard::scope(&[match resolve_steam_path(steam_path.clone()) {
            Some(p) => p,
            None => return OperationResult::error("Папка Steam не найдена", vec![]),
        }]) {
            Ok(guard) => guard,
            Err(error) => {
                return OperationResult::error(error, vec![]);
            }
        };

    let Some(steam) = resolve_steam_path(steam_path) else {
        return OperationResult::error("Папка Steam не найдена", vec![]);
    };
    if !steam.join("steam.exe").is_file() {
        return OperationResult::error("steam.exe не найден в выбранной папке", vec![]);
    }
    install_bundled_runtime(&steam)
}

#[tauri::command]
pub async fn millennium_install_bundled(steam_path: Option<String>) -> OperationResult {
    tauri::async_runtime::spawn_blocking(move || install_bundled_impl(steam_path))
        .await
        .unwrap_or_else(|error| {
            OperationResult::error(format!("Установка Millennium прервана: {error}"), vec![])
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn test_steam_dir() -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "cgs-millennium-test-{}-{unique}",
            std::process::id()
        ))
    }

    #[test]
    fn installs_plugin_into_millennium_plugins_folder() {
        let steam = test_steam_dir();
        fs::create_dir_all(&steam).expect("create fake Steam");
        fs::write(steam.join("steam.exe"), []).expect("create fake steam.exe");
        let runtime = install_bundled_runtime(&steam);
        assert!(runtime.success, "{}", runtime.message);

        let before = status_for(Some(steam.display().to_string()));
        assert_eq!(before.status, "plugin_missing");

        let result = install_plugin_impl(Some(steam.display().to_string()));
        assert!(result.success, "{}", result.message);

        let expected = steam
            .join("millennium")
            .join("plugins")
            .join(PLUGIN_FOLDER_NAME);
        assert!(expected.join("plugin.json").is_file());
        assert!(expected.join("backend").join("main.lua").is_file());
        assert!(expected
            .join(".millennium")
            .join("Dist")
            .join("index.js")
            .is_file());

        let after = status_for(Some(steam.display().to_string()));
        assert_eq!(after.status, "ready");
        assert!(after.plugin_current);
        assert_eq!(
            after.plugin_version.as_deref(),
            Some(BUNDLED_PLUGIN_VERSION)
        );

        let removed = remove_plugin_impl(Some(steam.display().to_string()));
        assert!(removed.success, "{}", removed.message);
        assert!(!expected.exists());
        assert_eq!(
            status_for(Some(steam.display().to_string())).status,
            "plugin_missing"
        );

        fs::remove_dir_all(steam).expect("clean test directory");
    }

    #[test]
    fn updates_plugin_left_without_installed_hash() {
        let steam = test_steam_dir();
        fs::create_dir_all(&steam).expect("create fake Steam");
        fs::write(steam.join("steam.exe"), []).expect("create fake steam.exe");
        let runtime = install_bundled_runtime(&steam);
        assert!(runtime.success, "{}", runtime.message);

        // Повторяем состояние после сбоя прошлых версий: оригинал защищён,
        // поверх записана новая версия, а установленный хеш не зафиксирован.
        let plugin = plugin_dir(&steam);
        fs::create_dir_all(&plugin).expect("create plugin folder");
        let plugin_json = plugin.join("plugin.json");
        fs::write(
            &plugin_json,
            br#"{"name":"eclipse-manifest","common_name":"Eclipse Manifest","version":"0.5.2"}"#,
        )
        .expect("write original plugin.json");
        let relative = plugin_json
            .strip_prefix(&steam)
            .expect("relative plugin path")
            .to_string_lossy()
            .into_owned();
        crate::backup::protect(&steam, &relative, "millennium-install").expect("protect original");
        fs::write(
            &plugin_json,
            br#"{"name":"eclipse-manifest","common_name":"Eclipse Manifest","version":"0.5.3"}"#,
        )
        .expect("write unconfirmed plugin.json");

        let result = install_plugin_impl(Some(steam.display().to_string()));
        assert!(result.success, "{}", result.message);
        let installed = fs::read_to_string(&plugin_json).expect("read plugin.json");
        assert!(installed.contains(BUNDLED_PLUGIN_VERSION), "{installed}");

        fs::remove_dir_all(steam).expect("clean test directory");
    }

    #[test]
    fn installs_bundled_millennium_directly_into_steam() {
        let steam = test_steam_dir();
        fs::create_dir_all(&steam).expect("create fake Steam");
        fs::write(steam.join("steam.exe"), []).expect("create fake steam.exe");

        let result = install_bundled_impl(Some(steam.display().to_string()));
        assert!(result.success, "{}", result.message);
        assert!(steam.join("wsock32.dll").is_file());
        assert!(steam.join("millennium/lib/millennium.dll").is_file());
        assert!(steam
            .join("millennium/bin/millennium.luavm64.exe")
            .is_file());
        assert!(millennium_is_installed(&steam));

        fs::remove_dir_all(steam).expect("clean test directory");
    }

    #[test]
    fn reports_missing_after_millennium_directory_is_removed() {
        let steam = test_steam_dir();
        fs::create_dir_all(steam.join("ext")).expect("create leftover ext directory");
        fs::write(steam.join("steam.exe"), []).expect("create fake steam.exe");

        let status = status_for(Some(steam.display().to_string()));
        assert_eq!(status.status, "millennium_missing");
        assert!(!status.millennium_installed);
        assert!(!status.plugin_installed);

        fs::remove_dir_all(steam).expect("clean test directory");
    }

    #[test]
    fn detects_and_migrates_croclua_plugin() {
        let steam = test_steam_dir();
        fs::create_dir_all(&steam).expect("create fake Steam");
        fs::write(steam.join("steam.exe"), []).expect("create fake steam.exe");
        let runtime = install_bundled_runtime(&steam);
        assert!(runtime.success, "{}", runtime.message);

        // Имитируем наличие старого плагина crocodile-manifest
        let legacy = steam
            .join("millennium")
            .join("plugins")
            .join("crocodile-manifest");
        fs::create_dir_all(&legacy).expect("create legacy folder");
        fs::write(
            legacy.join("plugin.json"),
            br#"{"name":"crocodile-manifest","common_name":"Crocodile Manifest","version":"0.4.9"}"#,
        )
        .expect("write legacy plugin.json");

        let status = status_for(Some(steam.display().to_string()));
        assert_eq!(status.status, "croclua_detected");
        assert!(status.legacy_croclua_found);

        let migration = migrate_from_croclua_impl(Some(steam.display().to_string()));
        assert!(migration.success, "{}", migration.message);
        assert!(!legacy.exists(), "legacy plugin must be removed");

        let after = status_for(Some(steam.display().to_string()));
        assert_eq!(after.status, "ready");
        assert!(!after.legacy_croclua_found);
        assert!(after.plugin_installed);

        fs::remove_dir_all(steam).expect("clean test directory");
    }
}
