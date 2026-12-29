//! Умное меню Проводника: единое мини-окно у курсора для EXE, ярлыков и папок.
//! Каждое умное меню работает в отдельном процессе и держит окно, пока идут операции.

use super::*;
use serde_json::{json, Value};

static RUNNING: AtomicBool = AtomicBool::new(false);

struct OperationGuard;
impl Drop for OperationGuard {
    fn drop(&mut self) {
        RUNNING.store(false, Ordering::Release);
    }
}

/// Целевой путь, переданный приложению аргументом `--smart-menu`.
pub(crate) struct SmartState(pub Mutex<Option<String>>);

/// Разбирает аргумент запуска умного меню `--smart-menu <путь>`.
pub(crate) fn parse_cli_smart_menu() -> Option<String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|s| s == "--smart-menu") {
        return args.get(1).cloned();
    }
    None
}

fn target(state: &SmartState) -> Result<String, String> {
    state
        .0
        .lock()
        .ok()
        .and_then(|v| v.clone())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Не выбран EXE, ярлык или папка".into())
}

/// Разрешает цель меню (steam-app, ярлык, EXE или папку) в путь для инспекции игры.
fn resolve_smart_target(raw: &str) -> Result<String, String> {
    if let Some(id) = raw.strip_prefix("steam-app:") {
        return steam_opti_dir(id, true);
    }
    let trimmed = raw.trim().trim_matches('"');
    let path = Path::new(trimmed);
    if path.is_dir() {
        return Ok(trimmed.to_string());
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if ext == "url" {
        let bytes = fs::read(path).map_err(|e| format!("Не удалось прочитать ярлык .url: {e}"))?;
        let text = crate::context_menu::decode_url_file_bytes(&bytes);
        let (url_opt, _) = crate::context_menu::parse_url_shortcut_fields(&text);
        let url = url_opt.ok_or("В ярлыке .url отсутствует поле URL=")?;
        let appid = crate::context_menu::parse_steam_url_appid(&url).ok_or(
            "Этот .url ярлык не связан с игрой Steam (не найдена ссылка steam://rungameid/...).",
        )?;
        let steam = crate::luatools::resolve_steam_path(None);
        let game = crate::steam_library::find_installed_game_by_appid(steam.as_deref(), appid)
            .ok_or_else(|| {
                format!("Установленная игра Steam (AppID {appid}) не найдена в библиотеках.")
            })?;
        return Ok(game.game_dir);
    }
    if ext == "lnk" {
        let (target, args, working_dir) = crate::context_menu::read_lnk_target(path)?;
        if let Some(t) = target {
            let is_hv = t.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                n.eq_ignore_ascii_case("Eclipse-HV.exe")
                    || n.eq_ignore_ascii_case("Crocodile-HV.exe")
            });
            if is_hv {
                if let Some(arg_exe) = crate::context_menu::extract_exe_from_args(&args) {
                    if arg_exe.exists() {
                        return Ok(display_path(&arg_exe));
                    }
                }
            }
            if t.exists() {
                return Ok(display_path(&t));
            }
            return Err(format!("Цель ярлыка не найдена: {}", display_path(&t)));
        }
        if let Some(dir) = working_dir.filter(|d| d.is_dir()) {
            return Ok(display_path(&dir));
        }
        return Err("Не удалось прочитать путь цели из ярлыка .lnk".into());
    }
    if path.exists() {
        return Ok(display_path(path));
    }
    Err("Указанный путь не существует".into())
}

/// Определяет название игры, AppID и папку для резервных копий по ярлыку, EXE или папке.
fn shortcut_save_target(
    shortcut_path: &str,
) -> Result<(String, Option<u64>, Option<PathBuf>), String> {
    let trimmed = shortcut_path.trim().trim_matches('"');
    let path = Path::new(trimmed);
    if path.is_dir() {
        // Корень игры в Steam common/<game> может быть на несколько уровней выше Binaries/Win64.
        let steam_root = path.ancestors().find(|dir| {
            dir.parent().is_some_and(|p| {
                p.file_name()
                    .is_some_and(|n| n.eq_ignore_ascii_case("common"))
                    && p.parent().is_some_and(|apps| {
                        apps.file_name()
                            .is_some_and(|n| n.eq_ignore_ascii_case("steamapps"))
                    })
            })
        });
        if let Some(root) = steam_root {
            if let Some(game) = crate::steam_library::installed_game_for_path(root) {
                return Ok((game.name, Some(game.appid), Some(root.to_path_buf())));
            }
        }
        let root = steam_root
            .map(Path::to_path_buf)
            .unwrap_or_else(|| game_root_from_directory(path.to_path_buf()));
        let name = root
            .file_name()
            .ok_or("Выберите папку игры")?
            .to_string_lossy()
            .into_owned();
        return Ok((name, None, Some(root)));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let fallback_name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Game")
        .trim()
        .to_string();

    let (game_name, appid, game_dir): (String, Option<u64>, Option<PathBuf>) = if ext == "url" {
        let bytes = fs::read(path).map_err(|e| format!("Не удалось прочитать ярлык .url: {e}"))?;
        let text = crate::context_menu::decode_url_file_bytes(&bytes);
        let (url_opt, _) = crate::context_menu::parse_url_shortcut_fields(&text);
        let appid = url_opt
            .as_deref()
            .and_then(crate::context_menu::parse_steam_url_appid);
        let mut resolved_name = fallback_name;
        let mut resolved_dir = None;
        if let Some(id) = appid {
            let steam = crate::luatools::resolve_steam_path(None);
            if let Some(game) =
                crate::steam_library::find_installed_game_by_appid(steam.as_deref(), id)
            {
                if !game.name.trim().is_empty() {
                    resolved_name = game.name;
                }
                resolved_dir = Some(PathBuf::from(game.game_dir));
            }
        }
        (resolved_name, appid, resolved_dir)
    } else if ext == "lnk" {
        let target_dir = resolve_smart_target(shortcut_path).ok().map(|p| {
            let pb = PathBuf::from(p);
            if pb.is_file() {
                pb.parent().map(Path::to_path_buf).unwrap_or(pb)
            } else {
                pb
            }
        });
        (fallback_name, None, target_dir)
    } else {
        (fallback_name, None, path.parent().map(Path::to_path_buf))
    };

    Ok((game_name, appid, game_dir))
}

fn restore_game(raw: &str) -> Result<crate::saves::quick_restore::Game, String> {
    // Сначала пробуем полный разбор цели: так имя игры совпадает с папкой бэкапа
    if let Ok(target) = crate::context_menu::resolve_context_target(raw) {
        let steam = crate::steam_library::installed_game_for_path(&target.game_dir);
        return Ok(crate::saves::quick_restore::Game {
            name: target.game_name,
            id: target.steam_appid.or_else(|| steam.map(|s| s.appid)),
            dir: Some(target.game_dir),
        });
    }
    let (name, id, dir) = shortcut_save_target(raw)?;
    let steam = dir
        .as_deref()
        .and_then(crate::steam_library::installed_game_for_path);
    Ok(crate::saves::quick_restore::Game {
        name,
        id: id.or_else(|| steam.map(|s| s.appid)),
        dir,
    })
}

/// Инспектирует цель меню и отсекает общие папки и неоднозначные наборы EXE.
pub(super) fn inspect_menu_target(resolved: &str) -> Result<OptiInspectResult, String> {
    let root = Path::new(resolved);
    if root.is_dir()
        && (root.parent().is_none()
            || root.join("steamapps").is_dir()
            || root.join("libraryfolders.vdf").is_file()
            || (root.ends_with("common")
                && root.parent().is_some_and(|p| p.ends_with("steamapps"))))
    {
        return Err("Выберите папку конкретной игры.".into());
    }
    let game = inspect_game_impl(resolved)?;
    // Один подходящий EXE в корне игры важнее неизвестных помощников в подпапках.
    // Проверку неоднозначности оставляем для независимых установок игр.
    let named_root = game.exes.first().is_some_and(|exe| {
        let rel = Path::new(&exe.relative_path);
        rel.components().count() == 1 && matches_game_title(root, rel)
    });
    if root.is_dir() {
        let mut branches = game.exes.iter().filter_map(|exe| {
            let path = Path::new(&exe.relative_path);
            let name = path.file_name()?.to_str()?.to_ascii_lowercase();
            if name.contains("launcher") || name.contains("setup") || name.contains("config") {
                return None;
            }
            if named_root
                && !exe.has_optiscaler
                && !path
                    .parent()
                    .is_some_and(|dir| matches_game_title(dir, path))
                && !matches_game_title(root, path)
                && !name.ends_with("-shipping.exe")
            {
                return None;
            }
            let mut parts = path.components();
            let branch = parts.next()?;
            if parts.next().is_some() {
                Some(branch)
            } else {
                named_root.then_some(std::path::Component::CurDir)
            }
        });
        if let Some(first) = branches.next() {
            if branches.any(|branch| branch != first) {
                return Err("Найдено несколько папок с EXE. Выберите папку нужной игры.".into());
            }
        }
    }
    Ok(game)
}

/// Проверяет, что выбранный EXE игры не изменился с момента открытия меню.
pub(super) fn checked_quick_game(
    dir: &str,
    expected: Option<&str>,
) -> Result<OptiInspectResult, String> {
    let game = if expected.is_some() {
        inspect_menu_target(dir)?
    } else {
        inspect_game_impl(dir)?
    };
    if expected.is_some() && game.selected_exe.as_deref() != expected {
        return Err("Игровой EXE изменился. Откройте меню заново.".into());
    }
    Ok(game)
}

/// Открывает папку игры в Проводнике Windows.
fn open_game_folder(folder: &Path) -> Result<(), String> {
    if !folder.is_dir() || !folder.is_absolute() {
        return Err("Папка игры не найдена".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("explorer.exe")
            .arg(folder)
            .creation_flags(0x08000000)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Не удалось открыть папку игры: {e}"))
    }
    #[cfg(not(windows))]
    {
        Err("Проводник доступен только в Windows".into())
    }
}

/// Список доступных действий для конкретной цели с учётом настроек ПКМ.
fn actions(
    cfg: &crate::context_menu::ContextMenuConfig,
    folder: bool,
    installed: bool,
    supported: bool,
    exe: bool,
) -> Vec<String> {
    if folder && !exe {
        return Vec::new();
    }
    crate::context_menu::normalize_ctx_order(&cfg.order)
        .into_iter()
        .filter(|id| match id.as_str() {
            "noFg" => !installed && supported && cfg.no_fg,
            "withFg" => !installed && supported && cfg.with_fg,
            "update" => installed && cfg.update,
            "uninstall" => installed && cfg.uninstall,
            "hvAdd" => exe && cfg.hv_add,
            "backupSaves" => cfg.backup_saves,
            "openGameDir" => cfg.open_game_dir,
            _ => false,
        })
        .collect()
}

/// Пути активного и отключённого proxy DLL OptiScaler по манифесту.
fn managed_paths(dir: &Path, m: &OptiManifest) -> Option<(PathBuf, PathBuf)> {
    let name = validate_proxy_name(&m.proxy_dll).ok()?;
    if !m
        .installed_files
        .iter()
        .any(|f| f.eq_ignore_ascii_case(name))
    {
        return None;
    }
    Some((dir.join(name), dir.join(format!("{name}.cgs-disabled"))))
}

/// Не позволяет удалять или обновлять OptiScaler, пока он временно отключён в меню.
pub(super) fn ensure_active(dir: &Path, m: &OptiManifest) -> Result<(), String> {
    if managed_paths(dir, m).is_some_and(|(_, off)| off.exists()) {
        return Err("Сначала включите OptiScaler в умном ПКМ. Отключённый файл сохранён.".into());
    }
    Ok(())
}

/// Определяет активный или отключённый proxy DLL, если манифест ему соответствует.
fn proxy_state(exe: &str) -> Option<(PathBuf, PathBuf, bool)> {
    let dir = Path::new(exe).parent()?;
    let (active, off) = managed_paths(dir, &read_manifest(dir)?)?;
    let disabled = off.exists();
    if disabled == active.exists() {
        return None;
    }
    let source = if disabled { &off } else { &active };
    let meta = fs::symlink_metadata(source).ok()?;
    if !meta.is_file() || meta.len() > 128 * 1024 * 1024 {
        return None;
    }
    // Не трогаем чужую DLL, даже если рядом остался старый манифест.
    let bytes = fs::read(source).ok()?;
    if !bytes.starts_with(b"MZ")
        || !bytes
            .windows(10)
            .any(|s| s.eq_ignore_ascii_case(b"OptiScaler"))
    {
        return None;
    }
    Some((active, off, disabled))
}

/// Временное переключение proxy DLL OptiScaler переименованием файла.
#[cfg(windows)]
fn toggle_proxy(exe: &str, enable: bool) -> Result<(), String> {
    use windows::{core::HSTRING, Win32::Storage::FileSystem::MoveFileW};
    let (active, off, disabled) =
        proxy_state(exe).ok_or("Не удалось подтвердить файл OptiScaler. Проверьте папку игры.")?;
    if enable != disabled {
        return Err("Состояние уже изменилось".into());
    }
    let (from, to) = if enable { (off, active) } else { (active, off) };
    // MoveFileW завершается ошибкой, если файл назначения уже существует.
    unsafe {
        MoveFileW(
            &HSTRING::from(from.as_os_str()),
            &HSTRING::from(to.as_os_str()),
        )
    }
    .map_err(|e| format!("Закройте игру и проверьте доступ к файлу: {e}"))
}

/// Возвращает краткий статус OptiScaler для кнопки плагина в библиотеке Steam.
pub(crate) fn steam_status(id: &str) -> Option<&'static str> {
    let dir = steam_opti_dir(id, false).ok()?;
    let game = inspect_menu_target(&dir).ok()?;
    if !game.installed {
        return Some("absent");
    }
    if game.managed && proxy_state(game.selected_exe.as_deref()?)?.2 {
        return Some("disabled");
    }
    if let Some(base) = std::env::var_os("LOCALAPPDATA") {
        let base = PathBuf::from(base).join("studio.sparki.desktop");
        if let Some((versions, _)) = load_cached_releases(&base, "nightly") {
            if let (Some(latest), Some(installed)) = (versions.first(), game.installed_version) {
                if installed.starts_with("nightly-") && latest.tag > installed {
                    return Some("update");
                }
            }
        }
    }
    Some("active")
}

/// Точечно обновляет один параметр секции `[FrameGen]` в `OptiScaler.ini` с атомарной записью.
#[tauri::command]
pub(crate) async fn optiscaler_fg_change(
    state: tauri::State<'_, SmartState>,
    exe: String,
    resolved: Option<String>,
    field: String,
    value: String,
) -> Result<String, String> {
    let target_path = if resolved.is_some() {
        Some(target(&state)?)
    } else {
        None
    };
    RUNNING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .map_err(|_| "Операция уже выполняется")?;
    let _guard = OperationGuard;
    tauri::async_runtime::spawn_blocking(move || {
        if let (Some(raw), Some(path)) = (target_path, resolved) {
            if resolve_smart_target(&raw)? != path
                || inspect_menu_target(&path)?.selected_exe.as_ref() != Some(&exe)
            {
                return Err("Путь к игре изменился. Откройте меню заново.".into());
            }
        }
        let exe = Path::new(&exe);
        if !exe.is_file()
            || !exe
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("exe"))
        {
            return Err("EXE не найден".into());
        }
        let file = exe.parent().ok_or("Папка игры не найдена")?.join(INI_FILE);
        let source = fs::read_to_string(&file).map_err(|e| e.to_string())?;
        let dir = file.parent().ok_or("Папка игры не найдена")?;
        if unity::directory(dir) && !unity::PROFILE.contains(&(field.as_str(), value.as_str())) {
            return Err("Unity: Upscaler → DLSS-G → MFGUnlocker".into());
        }
        scene::protect(dir)?;
        let _process_lock = crate::resource_lock::FileLock::acquire(dir)?;
        let next = fg_change(&source, &field, &value)?;
        crate::jobs::run(
            &[dir.to_path_buf()],
            "Изменение настроек FrameGen",
            || -> Result<String, String> {
                crate::durable::write(&file, next.as_bytes())?;
                Ok(next.clone())
            },
        )?
    })
    .await
    .map_err(|e| e.to_string())?
}

fn fg_change(source: &str, field: &str, value: &str) -> Result<String, String> {
    let (key, choices): (&str, &[&str]) = match field {
        "fgInput" => ("FGInput", &["upscaler", "dlssg", "nvngxfg"]),
        "fgOutput" => ("FGOutput", &["dlssg", "flipmeter"]),
        "fgNvgx" => ("FGNvngxReplacement", &["MFGUnlocker"]),
        _ => return Err("Неизвестный параметр FG".into()),
    };
    if !choices.contains(&value) {
        return Err("Недопустимое значение FG".into());
    }
    let fields = vec![(key, value.to_owned())];
    Ok(patch_ini_fields(
        source,
        BTreeMap::from([("FrameGen", fields)]),
    ))
}

#[tauri::command]
pub(crate) async fn smart_info(
    app: AppHandle,
    state: tauri::State<'_, SmartState>,
) -> Result<Value, String> {
    let raw = target(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let path = Path::new(&raw);
        let resolved = resolve_smart_target(&raw)?;
        let game = inspect_menu_target(&resolved)?;
        let scene_installed = game.installed && Profile::game(&game) == Profile::SceneFeed;
        let (tags, fg) = match game.selected_exe.as_deref() {
            Some(exe) if !game.installed => {
                scan_game_graphics(Path::new(&game.game_dir), Path::new(exe), true)
            }
            _ => (game.detected_upscalers.clone(), FgEvidence::default()),
        };
        let latest = app
            .path()
            .app_local_data_dir()
            .ok()
            .and_then(|d| load_cached_releases(&d, "nightly"))
            .filter(|(_, fresh)| *fresh)
            .and_then(|(v, _)| v.into_iter().next())
            .map(|r| r.tag);
        let exe = game.selected_exe.clone();
        let disabled = exe
            .as_deref()
            .filter(|_| game.managed)
            .and_then(proxy_state)
            .map(|(_, _, off)| off);
        let steam_source = raw.starts_with("steam-app:");
        let cfg = crate::context_menu::saved_config();
        let mut ids = actions(
            &cfg,
            path.is_dir(),
            game.installed,
            (game.engine == "Unity" || !tags.is_empty()) && exe.is_some(),
            exe.is_some(),
        );
        if steam_source {
            ids = if game.installed {
                vec!["update".into(), "uninstall".into()]
            } else if exe.is_some() && (game.engine == "Unity" || !tags.is_empty()) {
                vec!["withFg".into(), "noFg".into()]
            } else {
                vec![]
            };
        }
        let scene_available = scene::eligible(&game, &tags, &fg);
        if scene_available {
            ids.insert(0, "sceneFeed".into());
        }
        let profile = Profile::select(game.engine == "Unity", scene_installed || scene_available);
        let backups = if exe.is_some() && ids.iter().any(|id| id == "backupSaves") {
            restore_game(&raw).map(|g| g.list()).unwrap_or_default()
        } else {
            vec![]
        };
        let installed = game.installed && exe.is_some();
        let name = if steam_source || path.is_dir() {
            game.game_name
        } else {
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        };
        Ok(json!({
            "profile": profile,
            "backups": backups,
            "fg": fg.assessment(),
            "spatialFsr": fg.spatial_fsr,
            "disabled": disabled,
            "name": name,
            "fgConfig": {
                "fgInput": game.config.fg_input,
                "fgOutput": game.config.fg_output,
                "fgNvgx": game.config.fg_nvgx
            },
            "xefg": game.xefg_installed,
            "unityBridge": game.unity_bridge_installed,
            "mfg": game.mfg_unlocker_installed,
            "engine": game.engine,
            "managed": game.managed,
            "proxy": game.installed_proxy,
            "exe": exe,
            "installed": installed,
            "version": game.installed_version,
            "latest": latest.filter(|_| !scene_installed),
            "sceneInstalled": scene_installed,
            "tags": tags,
            "vulkan": game.is_vulkan,
            "actions": ids,
            "resolved": resolved
        }))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn smart_operation(
    app: AppHandle,
    state: tauri::State<'_, SmartState>,
    id: String,
    resolved: String,
    exe: Option<String>,
) -> Result<Value, String> {
    let raw = target(&state)?;
    let action = match id.as_str() {
        "sceneFeed" => "opti-scene-feed",
        "noFg" => "opti-no-fg",
        "withFg" => "opti-with-fg",
        "update" => "opti-update",
        "uninstall" => "opti-remove",
        "backupSaves" => "backup-saves",
        "hvAdd" => "hv-add",
        _ => return Err("Неизвестная команда".into()),
    };
    RUNNING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .map_err(|_| "Операция уже выполняется")?;
    let _guard = OperationGuard;
    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if resolve_smart_target(&raw)? != resolved {
            return Err("Ярлык изменился. Откройте меню заново.".into());
        }
        let target = crate::context_menu::resolve_context_target(&resolved)?;
        let _process_lock = crate::resource_lock::FileLock::acquire(&target.game_dir)?;
        let base_dir = app_handle
            .path()
            .app_local_data_dir()
            .unwrap_or_else(|_| std::env::temp_dir());
        let summary = crate::jobs::run(
            &[target.game_dir, base_dir],
            "Действие умного меню",
            || {
                crate::context_menu::run_smart_operation(
                    &app_handle,
                    action,
                    &resolved,
                    exe.as_deref(),
                )
            },
        )??;
        Ok(json!({
            "success": true,
            "title": summary.title,
            "subtitle": summary.subtitle,
            "rows": summary.items.into_iter().map(|item| json!({
                "label": item.label,
                "value": item.value,
                "updated": false
            })).collect::<Vec<_>>(),
            "installDir": summary.game_dir,
            "revealPath": summary.reveal_path
        }))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn smart_action(
    state: tauri::State<'_, SmartState>,
    id: String,
    resolved: String,
    exe: Option<String>,
) -> Result<(), String> {
    let raw = target(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        if id != "studio" {
            if resolve_smart_target(&raw)? != resolved {
                return Err("Ярлык изменился. Откройте меню заново.".into());
            }
            match id.as_str() {
                "openGameDir" => {
                    let target_path = Path::new(&resolved);
                    let folder = if target_path.is_dir() {
                        target_path.to_path_buf()
                    } else {
                        game_root_from_directory(
                            target_path
                                .parent()
                                .ok_or("Папка игры не найдена")?
                                .to_path_buf(),
                        )
                    };
                    return open_game_folder(&folder);
                }
                #[cfg(windows)]
                "enable" | "disable" => {
                    let game = checked_quick_game(
                        &resolved,
                        Some(exe.as_deref().ok_or("EXE не найден")?),
                    )?;
                    let exe_path = game.selected_exe.as_deref().ok_or("EXE не найден")?;
                    let dir = Path::new(exe_path)
                        .parent()
                        .ok_or("Папка игры не найдена")?
                        .to_path_buf();
                    let _process_lock = crate::resource_lock::FileLock::acquire(&dir)?;
                    crate::jobs::run(&[dir], "Переключение OptiScaler", || {
                        toggle_proxy(exe_path, id == "enable")
                    })??;
                    return Ok(());
                }
                _ => return Err("Неизвестная команда".into()),
            }
        }
        std::process::Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn smart_restore(
    app: AppHandle,
    state: tauri::State<'_, SmartState>,
    resolved: String,
    exe: String,
    action: String,
    value: String,
) -> Result<Value, String> {
    let raw = target(&state)?;
    RUNNING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .map_err(|_| "Операция уже выполняется")?;
    let _guard = OperationGuard;
    tauri::async_runtime::spawn_blocking(move || {
        if resolve_smart_target(&raw)? != resolved {
            return Err("Путь к игре изменился. Откройте меню заново.".into());
        }
        checked_quick_game(&resolved, Some(exe.as_str()))?;
        let game = restore_game(&raw)?;
        let resource = game.dir.clone().unwrap_or_else(|| PathBuf::from(&resolved));
        let _process_lock = crate::resource_lock::FileLock::acquire(&resource)?;
        let last = std::cell::Cell::new(0);
        crate::jobs::run(
            &[resource],
            "Восстановление сохранений",
            || {
                crate::saves::quick_restore::run(game, &exe, &action, &value, |n, total| {
                    let percent = n * 100 / total.max(1);
                    if percent != last.replace(percent) {
                        let msg = if n <= total / 2 {
                            "Страховочная копия…"
                        } else {
                            "Восстановление файлов…"
                        };
                        emit_progress(Some(&app), "restore", msg, n as u64, total as u64, 0.0);
                    }
                })
            },
        )?
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn smart_rr_apply(
    app: AppHandle,
    state: tauri::State<'_, SmartState>,
    resolved: String,
    exe: String,
    tool: ray_reconstruction::Tool,
    remove: bool,
) -> Result<(), String> {
    let raw = target(&state)?;
    RUNNING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .map_err(|_| "Операция уже выполняется")?;
    let _guard = OperationGuard;
    let checked = tauri::async_runtime::spawn_blocking(move || {
        if resolve_smart_target(&raw)? != resolved {
            return Err(String::from("Путь к игре изменился. Откройте меню заново."));
        }
        if checked_quick_game(&resolved, Some(exe.as_str()))?
            .selected_exe
            .as_deref()
            != Some(exe.as_str())
        {
            return Err(String::from("Путь к игре изменился. Откройте меню заново."));
        }
        Ok(exe)
    })
    .await
    .map_err(|e| e.to_string())??;
    let app_clone = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = Path::new(&checked)
            .parent()
            .ok_or("Папка игры не найдена")?
            .to_path_buf();
        let _process_lock = crate::resource_lock::FileLock::acquire(&dir)?;
        ray_reconstruction::rr_apply_blocking(&app_clone, checked, tool, remove)
    })
    .await
    .map_err(|e| e.to_string())?
}

struct AnchorBottom(bool);

/// Начальная физическая позиция окна при перетаскивании заголовка умного меню.
static DRAG_ORIGIN: Mutex<Option<(i32, i32, f64)>> = Mutex::new(None);

#[tauri::command]
pub(crate) fn smart_drag_start(window: WebviewWindow) -> Result<(), String> {
    if window.label() != "smart-menu" {
        return Err("Invalid window".into());
    }
    let pos = window.outer_position().map_err(|e| e.to_string())?;
    let scale = window.scale_factor().unwrap_or(1.0);
    if let Ok(mut guard) = DRAG_ORIGIN.lock() {
        *guard = Some((pos.x, pos.y, scale));
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn smart_drag_move(window: WebviewWindow, dx: f64, dy: f64) -> Result<(), String> {
    if window.label() != "smart-menu" {
        return Err("Invalid window".into());
    }
    let origin = DRAG_ORIGIN.lock().ok().and_then(|guard| *guard);
    let Some((ox, oy, scale)) = origin else {
        return Ok(());
    };
    let nx = ox + (dx * scale).round() as i32;
    let ny = oy + (dy * scale).round() as i32;
    window
        .set_position(tauri::PhysicalPosition::new(nx, ny))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) fn smart_drag_end() {
    if let Ok(mut guard) = DRAG_ORIGIN.lock() {
        *guard = None;
    }
}

#[tauri::command]
pub(crate) async fn smart_height(window: WebviewWindow, height: u32) -> Result<(), String> {
    if window.label() != "smart-menu" {
        return Err("Invalid window".into());
    }
    let resize = || -> tauri::Result<()> {
        let Some(m) = window.current_monitor()? else {
            return Ok(());
        };
        let area = m.work_area();
        let size = window.inner_size()?;
        let h = ((height.clamp(250, 620) as f64 * m.scale_factor()).round() as u32)
            .min(area.size.height);
        if h == size.height {
            return Ok(());
        }
        let mut pos = window.outer_position()?;
        let offset = if window.try_state::<AnchorBottom>().is_some_and(|a| a.0) {
            size.height as i32 - h as i32
        } else {
            0
        };
        let y = (pos.y + offset).clamp(
            area.position.y,
            area.position.y + (area.size.height - h) as i32,
        );
        if y != pos.y {
            pos.y = y;
            window.set_position(pos)?;
        }
        window.set_size(tauri::PhysicalSize::new(size.width, h))
    };
    resize().map_err(|e| e.to_string())
}

/// Создаёт окно умного меню рядом с курсором с учётом границ монитора.
pub(crate) fn show(app: &AppHandle) -> tauri::Result<()> {
    let cursor = app.cursor_position().ok();
    let origin = cursor
        .and_then(|pt| {
            let monitor = app.monitor_from_point(pt.x, pt.y).ok()??;
            let area = monitor.work_area();
            let x = if pt.x + 6. + 354. * monitor.scale_factor()
                > f64::from(area.position.x) + f64::from(area.size.width)
            {
                "right"
            } else {
                "left"
            };
            let y = if pt.y + 6. + 518. * monitor.scale_factor()
                > f64::from(area.position.y) + f64::from(area.size.height)
            {
                "bottom"
            } else {
                "top"
            };
            Some(format!("{x} {y}"))
        })
        .unwrap_or_default();
    let (theme, accent, language, motion) = crate::tray::read_appearance(app);
    let url = format!(
        "smart-menu.html?theme={}&accent={}&lang={}&motion={}",
        theme,
        accent,
        language,
        if motion { "1" } else { "0" }
    );
    let w = tauri::WebviewWindowBuilder::new(app, "smart-menu", tauri::WebviewUrl::App(url.into()))
        .title("Eclipse Studio")
        .background_color(crate::tray::theme_bg_color(&theme))
        .initialization_script(format!("window.menuOrigin='{origin}'"))
        .inner_size(354., 518.)
        .visible(false)
        .decorations(false)
        .shadow(false)
        .resizable(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .build()?;
    if let Some((p, m)) = cursor.and_then(|p| {
        w.monitor_from_point(p.x, p.y)
            .ok()
            .flatten()
            .map(|m| (p, m))
    }) {
        let area = m.work_area();
        let scale = m.scale_factor();
        let width = (354. * scale).round().min(area.size.width as f64) as i32;
        let height = (518. * scale).round().min(area.size.height as f64) as i32;
        let fit = |x: i32, start: i32, span: u32, len: i32| {
            let end = start + span as i32 - len;
            (if x + 6 > end { x - len - 6 } else { x + 6 }).clamp(start, end)
        };
        w.set_position(tauri::PhysicalPosition::new(
            fit(p.x as i32, area.position.x, area.size.width, width),
            fit(p.y as i32, area.position.y, area.size.height, height),
        ))?;
        w.set_size(tauri::PhysicalSize::new(width as u32, height as u32))?;
    } else {
        w.center()?;
    }
    let above = cursor.is_some_and(|p| w.outer_position().is_ok_and(|pos| pos.y < p.y as i32));
    app.manage(AnchorBottom(above));
    w.on_window_event(|event| {
        if let tauri::WindowEvent::CloseRequested { api, .. } = event {
            if RUNNING.load(Ordering::Acquire) {
                api.prevent_close();
            } else {
                crate::saves::quick_restore::clear_preview();
            }
        }
    });
    w.show()?;
    w.set_focus()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fg_edit_only_patches_selected_key() {
        let raw = "[Upscalers]\r\nDx12Upscaler=fsr31\r\n[FrameGen]\r\nFGInput=auto\r\nFGOutput=dlssg\r\nFGNvngxReplacement=None\r\n";
        assert!(fg_change(raw, "fgInput", "plugin").is_err());
        let result = fg_change(raw, "fgInput", "upscaler").unwrap();
        assert_eq!(result, raw.replace("FGInput=auto", "FGInput=upscaler"));
        assert!(fg_change(raw, "fgOutput", "plugin").is_err());
        assert!(fg_change(raw, "fgNvgx", "MFGUnlocker\n[X]").is_err());
        assert!(fg_change(raw, "fgNvgx", "MFGUnlocker")
            .unwrap()
            .contains("FGNvngxReplacement=MFGUnlocker"));
    }
    #[test]
    fn manual_proxy_rename_tracks_active_and_disabled_files() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let exe = dir.join("Game.exe");
        fs::write(&exe, b"MZ").unwrap();
        let exe = exe.to_str().unwrap();
        let bytes: Vec<u8> = b"MZOptiScaler"
            .iter()
            .copied()
            .chain("OptiScaler.dll".encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        for (old, new) in [("dxgi.dll", "winmm.dll"), ("winmm.dll", "dxgi.dll")] {
            let m = OptiManifest {
                version: "test".into(),
                channel: "nightly".into(),
                proxy_dll: old.into(),
                installed_files: vec![old.into()],
                backed_up_files: vec![old.into()],
                bridge_version: None,
                installed_at: 0,
            };
            write_manifest(dir, &m).unwrap();
            fs::write(dir.join(new), b"MZsomething else").unwrap();
            assert!(proxy_state(exe).is_none());
            fs::write(dir.join(new), &bytes).unwrap();
            let actual = read_manifest(dir).unwrap();
            assert_eq!(actual.proxy_dll, new);
            assert_eq!(actual.installed_files, [new]);
            assert_eq!(actual.backed_up_files, [old]);
            assert_eq!(
                inspect_menu_target(exe).unwrap().installed_proxy.as_deref(),
                Some(new)
            );
            assert!(!proxy_state(exe).unwrap().2);
            let off = dir.join(format!("{new}.cgs-disabled"));
            fs::rename(dir.join(new), &off).unwrap();
            assert!(proxy_state(exe).unwrap().2);
            assert!(ensure_active(dir, &read_manifest(dir).unwrap()).is_err());
            fs::remove_file(off).unwrap();
        }
    }

    #[test]
    #[ignore]
    fn inspect_local_proxy() {
        let path = std::env::var("CGS_TEST_FOLDER").unwrap();
        let game = inspect_menu_target(&path).unwrap();
        let exe = game.selected_exe.unwrap();
        let (active, _, disabled) = proxy_state(&exe).unwrap();
        assert_eq!(
            active.file_name().unwrap(),
            game.installed_proxy.unwrap().as_str()
        );
        println!("Proxy={} disabled={disabled}", active.display());
    }

    #[test]
    fn silver_palace_targets_shipping_from_launcher_and_bootstrap() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("SilverPalaceLauncherGlobal");
        let game = root.join("Silver Palace");
        let shipping =
            game.join("SilverPalace/Binaries/Win64/SilverPalaceClient-Win64-Shipping.exe");
        let launcher = root.join("Launcher.exe");
        let versioned = root.join("1.2.8.2345/SilverPalaceLauncherGlobal.exe");
        let stub = game.join("SilverPalaceClient.exe");
        let other = game.join("Other.exe");
        for file in [
            &shipping,
            &launcher,
            &versioned,
            &stub,
            &other,
            &game.join("Installer/VC_redist.x64.exe"),
            &root.join("1.2.8.2345/Update.exe"),
        ] {
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, b"MZ").unwrap();
        }
        for input in [
            &root, &game, &launcher, &versioned, &stub, &shipping, &other,
        ] {
            let result = inspect_menu_target(&display_path(input)).unwrap();
            let expected = if input == &other { &other } else { &shipping };
            assert_eq!(
                result.selected_exe.as_deref().map(Path::new),
                Some(expected.as_path())
            );
        }
        assert!(silver_palace_client(tmp.path()).is_none());
    }

    #[test]
    fn standalone_folder_backup_keeps_the_title() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Games").join("Titanfall 2");
        fs::create_dir_all(&root).unwrap();
        let (name, id, dir) = shortcut_save_target(&display_path(&root)).unwrap();
        assert_eq!(name, "Titanfall 2");
        assert_eq!(id, None);
        assert_eq!(dir.as_ref(), Some(&root));
    }

    #[test]
    fn folder_save_target_uses_game_root() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp
            .path()
            .join("steamapps")
            .join("common")
            .join("Example.Game");
        let bin = root.join("Binaries").join("Win64");
        fs::create_dir_all(&bin).unwrap();
        fs::write(
            temp.path().join("steamapps/appmanifest_123.acf"),
            r#""AppState" { "appid" "123" "name" "Example Game" "StateFlags" "4" "installdir" "Example.Game" }"#,
        )
        .unwrap();
        for path in [&root, &bin] {
            let (name, id, dir) = shortcut_save_target(&display_path(path)).unwrap();
            assert_eq!(name, "Example Game");
            assert_eq!(id, Some(123));
            assert_eq!(dir.as_ref(), Some(&root));
        }
    }

    #[test]
    fn game_exe_beats_auxiliary_programs() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Titanfall 2");
        fs::create_dir(&root).unwrap();
        let inspect = || inspect_menu_target(&display_path(&root)).unwrap();
        for file in [
            "Crocodile-HV.exe",
            "Language Selector.exe",
            "unins000.exe",
            "Core/ActivationUI.exe",
            "_Redist/dxwebsetup.exe",
            "_Redist/QuickSFV.EXE",
            "__overlay/overlayinjector.exe",
        ] {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"helper").unwrap();
        }
        assert!(inspect().selected_exe.is_none());
        let exe = root.join("Titanfall2.exe");
        fs::write(&exe, b"game").unwrap();
        assert_eq!(inspect().exes.len(), 1);
        for dir in ["Vendor", "Services"] {
            fs::create_dir(root.join(dir)).unwrap();
            fs::File::create(root.join(dir).join("Extra.exe"))
                .unwrap()
                .set_len(64 << 20)
                .unwrap();
        }
        assert_eq!(inspect().selected_exe, Some(display_path(&exe)));
        let expected = display_path(&exe);
        assert_eq!(
            checked_quick_game(&display_path(&root), Some(expected.as_str()))
                .unwrap()
                .selected_exe,
            Some(expected.clone())
        );
        fs::write(root.join("Vendor/Vendor.exe"), b"another title").unwrap();
        assert!(inspect_menu_target(&display_path(&root)).is_err());
        assert!(checked_quick_game(&display_path(&root), Some(expected.as_str())).is_err());
    }

    #[test]
    fn folder_targets_and_recheck() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Test Game");
        let bin = root.join("Game/Binaries/Win64");
        let engine = root.join("Engine/Plugins/DLSS");
        fs::create_dir_all(&bin).unwrap();
        fs::create_dir_all(&engine).unwrap();
        fs::write(root.join("Launcher.exe"), b"stub").unwrap();
        fs::write(engine.join("nvngx_dlss.dll"), b"test").unwrap();
        let exe = bin.join("Game-Win64-Shipping.exe");
        fs::write(&exe, b"test").unwrap();
        for folder in [&root, &bin] {
            let path = display_path(folder);
            let game = inspect_menu_target(&path).unwrap();
            assert_eq!(Path::new(game.selected_exe.as_ref().unwrap()), exe);
            assert!(scan_game_graphics(folder, &exe, true)
                .0
                .contains(&"DLSS".to_string()));
            assert!(checked_quick_game(&path, Some("wrong.exe")).is_err());
        }
        fs::create_dir(root.join("Another")).unwrap();
        fs::write(root.join("Another/Other.exe"), b"other").unwrap();
        assert!(inspect_menu_target(&display_path(&root)).is_err());
    }

    #[test]
    #[ignore]
    fn inspect_local_folder() {
        let path = std::env::var("CGS_TEST_FOLDER").unwrap();
        let (name, id, dir) = shortcut_save_target(&path).unwrap();
        let saves = crate::saves::find_game_save_dirs(&name, id, dir.as_deref());
        println!("Game={name} Save folders={} AppID={id:?}", saves.len());
        for path in &saves {
            println!("Found {}", path.display());
        }
        let game = inspect_menu_target(&path).unwrap();
        let Some(exe) = game.selected_exe else {
            assert!(actions(
                &crate::context_menu::ContextMenuConfig::default(),
                true,
                game.installed,
                false,
                false
            )
            .is_empty());
            println!("EXE=none");
            return;
        };
        let (tags, fg) = scan_game_graphics(Path::new(&game.game_dir), Path::new(&exe), true);
        println!(
            "EXE={exe} tags={tags:?} FG={} spatial_fsr={}",
            fg.assessment(),
            fg.spatial_fsr
        );
    }
    #[cfg(windows)]
    #[test]
    fn proxy_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let exe = dir.join("Test.exe");
        let exe = exe.to_str().unwrap();
        let m = OptiManifest {
            version: "test".into(),
            channel: "nightly".into(),
            proxy_dll: "dxgi.dll".into(),
            installed_files: vec!["dxgi.dll".into()],
            backed_up_files: vec![],
            bridge_version: None,
            installed_at: 0,
        };
        write_manifest(dir, &m).unwrap();
        let dll = dir.join("dxgi.dll");
        fs::write(&dll, b"MZother").unwrap();
        assert!(toggle_proxy(exe, false).is_err());
        fs::write(&dll, b"MZOptiScaler").unwrap();
        toggle_proxy(exe, false).unwrap();
        assert!(ensure_active(dir, &m).is_err());
        fs::write(&dll, b"other").unwrap();
        assert!(toggle_proxy(exe, true).is_err());
        assert_eq!(fs::read(&dll).unwrap(), b"other");
        fs::remove_file(&dll).unwrap();
        toggle_proxy(exe, true).unwrap();
        assert_eq!(fs::read(&dll).unwrap(), b"MZOptiScaler");
    }

    #[test]
    fn ignores_mod_copies_and_checks_streamline_components() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        for path in [
            "OptiScaler/streamline",
            "Mods/Streamline",
            ".cgs-optiscaler-backup",
            "backup",
        ] {
            let dir = root.join(path);
            fs::create_dir_all(&dir).unwrap();
            for name in ["sl.interposer.dll", "sl.dlss_g.dll", "nvngx_dlssg.dll"] {
                fs::write(dir.join(name), b"test").unwrap();
            }
        }
        let dir = root.join("Engine/Plugins/Runtime/Nvidia/Streamline/Binaries/ThirdParty/Win64");
        fs::create_dir_all(&dir).unwrap();
        for name in [
            "nvngx_dlss.dll",
            "libxess_fg.dll",
            "ffx_fsr3.dll",
            "sl.interposer.dll",
            "nvngx_dlssg.dll",
        ] {
            fs::write(dir.join(name), b"test").unwrap();
        }
        assert!(!scan_upscaler_dlls(root, true).1.has_dlss_fg());
        fs::write(dir.join("sl.dlss_g.dll"), b"test").unwrap();
        assert!(scan_upscaler_dlls(root, true).1.has_dlss_fg());
    }

    #[test]
    fn menu_filters() {
        let mut cfg = crate::context_menu::ContextMenuConfig::default();
        assert!(actions(&cfg, true, true, false, false).is_empty());
        assert_eq!(
            actions(&cfg, true, false, true, true),
            ["noFg", "withFg", "hvAdd", "backupSaves", "openGameDir"]
        );
        assert_eq!(
            actions(&cfg, true, true, false, true),
            ["update", "uninstall", "hvAdd", "backupSaves", "openGameDir"]
        );
        assert_eq!(
            actions(&cfg, true, false, false, true),
            ["hvAdd", "backupSaves", "openGameDir"]
        );
        cfg.hv_add = false;
        assert_eq!(
            actions(&cfg, true, false, false, true),
            ["backupSaves", "openGameDir"]
        );
        cfg.order = vec!["openGameDir".into(), "backupSaves".into()];
        assert_eq!(
            actions(&cfg, false, false, false, true),
            ["openGameDir", "backupSaves"]
        );
        cfg.open_game_dir = false;
        assert_eq!(actions(&cfg, false, false, false, true), ["backupSaves"]);
        assert_eq!(
            actions(&cfg, false, true, true, true),
            ["backupSaves", "update", "uninstall"]
        );
    }
}
