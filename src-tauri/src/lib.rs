//! Ядро библиотеки: модули, регистрация Tauri-команд, встроенные ресурсы и управление окном.

mod anticheat;
mod archive_policy;
mod audio_cache;
mod backup;
mod bcd_policy;
mod context_menu;
mod dlc;
mod dlc_catalog;
mod download;
mod durable;
mod elevation;
mod engine;
mod external_vbs_plan;
mod files;
mod game_artwork;
mod http_pool;
mod hubcap;
mod hypervisor;
mod jobs;
mod key_menu;
mod loader_updates;
mod local_cloud;
mod local_cloud_core;
mod lua_loader;
mod luatools;
mod millennium;
mod models;
mod native_dialog;
mod native_drop;
mod operation_outcome;
mod optiscaler;
mod process_util;
mod resource_lock;
mod ryuu;
mod ryuu_auth;
mod safe_path;
mod saves;
mod secure_state;
mod smaki;
mod startup_policy;
mod steam;
mod steam_hv;
mod steam_library;
mod steam_patch;
#[cfg(windows)]
mod system_lock;
mod tray;
#[cfg(windows)]
mod uefi_bcd;
mod uefi_files;
mod uefi_transaction;
mod update_core;
mod updates;
mod vbs;
#[cfg(windows)]
mod windows_probe;
mod windows_probe_core;
#[cfg(windows)]
mod windows_token;
#[cfg(windows)]
mod windows_wmi;

use std::process::Command;
use tauri::{AppHandle, Manager, WebviewWindow};

const EMBEDDED_CORE_COMPONENTS: &[(&str, &[u8])] = &[
    (
        "SteamFix64.dll",
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/resources/core_engine/SteamFix64.dll"
        )),
    ),
    (
        "winmm_unity.dll",
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/resources/core_engine/winmm_unity.dll"
        )),
    ),
    (
        "EpicFix64.dll",
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/resources/core_engine/EpicFix64.dll"
        )),
    ),
    (
        "EpicFix.ini",
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/resources/core_engine/EpicFix.ini"
        )),
    ),
    (
        "EOSSDK-Win64-Shipping.dll",
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/resources/core_engine/EOSSDK-Win64-Shipping.dll"
        )),
    ),
];

const EMBEDDED_DLC_COMPONENTS: &[(&str, &[u8])] = &[
    (
        "steam_api.dll",
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/resources/creamapi/steam_api.dll"
        )),
    ),
    (
        "steam_api64.dll",
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/resources/creamapi/steam_api64.dll"
        )),
    ),
];

#[tauri::command]
async fn pick_game_directory(window: WebviewWindow) -> Result<Option<String>, String> {
    #[cfg(windows)]
    let owner = window.hwnd().map_err(|error| error.to_string())?.0 as isize;
    #[cfg(not(windows))]
    let owner = {
        let _ = window;
        0
    };
    tauri::async_runtime::spawn_blocking(move || {
        native_dialog::pick_folder("Выберите папку с игрой", owner)
    })
    .await
    .map_err(|error| format!("Диалог выбора прерван: {error}"))?
}

fn open_path_sync(path: &str) -> Result<(), String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("Укажите путь для открытия".into());
    }
    if trimmed.chars().any(char::is_control) {
        return Err("Путь содержит недопустимые символы".into());
    }
    let target = std::path::PathBuf::from(trimmed);
    #[cfg(target_os = "windows")]
    {
        if target.is_file() {
            Command::new("explorer.exe")
                .arg(format!("/select,{}", target.to_string_lossy()))
                .spawn()
                .map(|_| ())
                .map_err(|error| format!("Не удалось открыть в проводнике: {error}"))
        } else if target.is_dir() {
            Command::new("explorer.exe")
                .arg(&target)
                .spawn()
                .map(|_| ())
                .map_err(|error| format!("Не удалось открыть в проводнике: {error}"))
        } else {
            if let Some(parent) = target.parent().filter(|p| p.is_dir()) {
                return Command::new("explorer.exe")
                    .arg(parent)
                    .spawn()
                    .map(|_| ())
                    .map_err(|error| format!("Не удалось открыть в проводнике: {error}"));
            }
            Err("Указанный путь не найден".into())
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = target;
        Err("Поддерживается только в Windows".into())
    }
}

#[tauri::command]
async fn open_path(path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || open_path_sync(&path))
        .await
        .map_err(|error| format!("Открытие пути прервано: {error}"))?
}

// Замеры производительности включаются только флагом --perf.
#[tauri::command]
fn perf_mode_enabled() -> bool {
    let args = std::env::args().collect::<Vec<_>>();
    args.iter().any(|argument| argument == "--perf")
        && !args.iter().any(|argument| argument == "--no-perf")
}

// Запись строк замеров выполняется в фоне, чтобы не блокировать главный поток.
#[tauri::command]
async fn perf_log(app: AppHandle, line: String) {
    if !perf_mode_enabled() {
        return;
    }
    let _ = tauri::async_runtime::spawn_blocking(move || {
        let Ok(directory) = app.path().app_local_data_dir() else {
            return;
        };
        let _ = std::fs::create_dir_all(&directory);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_secs())
            .unwrap_or_default();
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(directory.join("perf.log"))
        {
            use std::io::Write;
            let _ = writeln!(file, "{stamp} {line}");
        }
    })
    .await;
}

fn open_external_sync(url: &str) -> Result<(), String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("Укажите ссылку для открытия".into());
    }
    if trimmed.chars().any(char::is_control) {
        return Err("Ссылка содержит недопустимые символы".into());
    }
    if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        #[cfg(target_os = "windows")]
        {
            Command::new("explorer.exe")
                .arg(trimmed)
                .spawn()
                .map(|_| ())
                .map_err(|error| format!("Не удалось открыть ссылку: {error}"))
        }
        #[cfg(not(target_os = "windows"))]
        {
            Err("Открытие ссылок поддерживается только в Windows".into())
        }
    } else {
        open_path_sync(trimmed)
    }
}

#[tauri::command]
async fn open_external(url: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || open_external_sync(&url))
        .await
        .map_err(|error| format!("Открытие ссылки прервано: {error}"))?
}

#[tauri::command]
fn minimize_window(window: WebviewWindow, app: AppHandle) -> Result<(), String> {
    let context_mode = app
        .try_state::<context_menu::ContextLaunchState>()
        .is_some_and(|state| state.payload.is_some());
    if window.label() == "main" && !context_mode && tray::should_hide_on_minimize(&app) {
        return window.hide().map_err(|error| error.to_string());
    }
    window.minimize().map_err(|error| error.to_string())
}

#[tauri::command]
fn toggle_maximize_window(window: WebviewWindow) -> Result<(), String> {
    if window.is_maximized().map_err(|error| error.to_string())? {
        window.unmaximize().map_err(|error| error.to_string())
    } else {
        window.maximize().map_err(|error| error.to_string())
    }
}

#[tauri::command]
fn close_window(window: WebviewWindow, app: AppHandle) -> Result<(), String> {
    // Быстрый запуск из контекстного меню использует главное окно, его закрываем как обычно
    let context_mode = app
        .try_state::<context_menu::ContextLaunchState>()
        .is_some_and(|state| state.payload.is_some());
    if window.label() == "main" && !context_mode && tray::should_hide_on_close(&app) {
        return window.hide().map_err(|error| error.to_string());
    }
    window.close().map_err(|error| error.to_string())
}

#[tauri::command]
fn start_dragging_window(window: WebviewWindow) -> Result<(), String> {
    window.start_dragging().map_err(|error| error.to_string())
}

#[tauri::command]
fn show_window(window: WebviewWindow) -> Result<(), String> {
    window.show().map_err(|error| error.to_string())?;
    window.set_focus().map_err(|error| error.to_string())?;
    Ok(())
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PlatformInfo {
    os: &'static str,
    windows: bool,
    windows_only_modules: Vec<&'static str>,
    session_id: &'static str,
}

fn session_id() -> &'static str {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| uuid::Uuid::new_v4().to_string())
}

#[tauri::command]
fn platform_info() -> PlatformInfo {
    PlatformInfo {
        os: std::env::consts::OS,
        windows: cfg!(target_os = "windows"),
        windows_only_modules: if cfg!(target_os = "windows") {
            Vec::new()
        } else {
            vec!["hypervisor"]
        },
        session_id: session_id(),
    }
}

// Блокирующая системная проверка выполняется вне главного потока
#[tauri::command(async)]
fn process_is_elevated() -> bool {
    elevation::is_elevated().unwrap_or(false)
}

#[cfg(target_os = "windows")]
#[tauri::command(async)]
fn relaunch_as_admin(app: AppHandle) -> Result<(), String> {
    let handoff = crate::resource_lock::begin_handoff()?;
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        core::PCWSTR,
        Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    };
    let executable = std::env::current_exe()
        .map_err(|error| format!("Не удалось определить путь программы: {error}"))?;
    let executable: Vec<u16> = executable
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let verb: Vec<u16> = "runas".encode_utf16().chain(std::iter::once(0)).collect();
    let arguments: Vec<u16> = "--elevated-handoff --relaunch"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let result = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(executable.as_ptr()),
            PCWSTR(arguments.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize <= 32 {
        return Err(if result.0 as isize == 5 {
            "Запрос прав администратора отменён".into()
        } else {
            format!(
                "Не удалось запустить программу с правами администратора (код {})",
                result.0 as isize
            )
        });
    }
    // Блокировка передаётся новому процессу; отмена UAC сохраняет текущий экземпляр
    std::mem::forget(handoff);
    app.exit(0);
    Ok(())
}

#[cfg(not(target_os = "windows"))]
#[tauri::command(async)]
fn relaunch_as_admin() -> Result<(), String> {
    Err("Повышение прав через UAC доступно только в Windows".into())
}

/// Выполняется до модулей UI и фоновых заданий; при отказе процесс остаётся открытым.
#[tauri::command(async)]
fn startup_admin(app: AppHandle) -> Result<bool, String> {
    static CHECKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !startup_policy::first_check(&CHECKED) {
        return Ok(false);
    }
    // Dev-сервер и тестовый стенд нельзя передавать неуправляемому дочернему процессу.
    if cfg!(debug_assertions) {
        return Ok(false);
    }
    #[cfg(windows)]
    {
        let enabled = secure_state::run_as_admin_enabled(&app)?;
        let handoff = std::env::args_os().any(|arg| arg == "--elevated-handoff");
        if !startup_policy::needs_elevation(enabled, false, handoff, updates::has_launch_context())
        {
            return Ok(false);
        }
        if elevation::is_elevated()? {
            return Ok(false);
        }
        relaunch_as_admin(app)?;
        Ok(true)
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        Ok(false)
    }
}

/// Запуск в роли помощника обновления: замена EXE без окна и WebView
pub fn run_update_helper() -> Option<i32> {
    updates::helper_main()
}

/// Мгновенное открытие папки игры из контекстного меню без инициализации WebView2
pub fn handle_instant_cli_action() -> bool {
    context_menu::try_handle_instant_cli_action()
}

pub fn run() {
    updates::init_launch_context();
    let context_payload = context_menu::parse_context_launch_args();
    let context_badge = context_payload.as_ref().map(|c| c.section_badge.clone());
    let smart_target = optiscaler::smart_menu::parse_cli_smart_menu();
    let is_smart = smart_target.is_some();
    let is_context = context_payload.is_some();
    // Защита от повторного запуска действует только для обычного главного окна:
    // быстрые окна из контекстного меню и умное меню работают отдельными процессами
    let single_instance_guard = if is_smart || is_context {
        None
    } else {
        let wait_for_relaunch = updates::has_launch_context()
            || std::env::args()
                .any(|argument| argument == "--relaunch" || argument == "--elevated-handoff");
        match tray::acquire_single_instance(wait_for_relaunch) {
            Some(guard) => Some(guard),
            None => return,
        }
    };
    let mut single_instance_guard = single_instance_guard;
    let mut tauri_context = tauri::generate_context!();
    if is_smart {
        // Для умного меню главное окно не создаётся — открывается только мини-окно у курсора
        tauri_context.config_mut().app.windows.clear();
    }
    tauri::Builder::default()
        .manage(context_menu::ContextLaunchState {
            payload: context_payload,
            started: std::sync::Mutex::new(false),
        })
        .manage(optiscaler::smart_menu::SmartState(std::sync::Mutex::new(
            smart_target,
        )))
        .manage(tray::TrayState::new(tray::TraySettings::default()))
        .on_window_event(|window, event| {
            if window.label() == "main" {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    let context_mode = window
                        .try_state::<context_menu::ContextLaunchState>()
                        .is_some_and(|state| state.payload.is_some());
                    if !context_mode && tray::should_hide_on_close(window.app_handle()) {
                        api.prevent_close();
                        let _ = window.hide();
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            pick_game_directory,
            native_drop::enable_file_drop,
            open_path,
            open_external,
            perf_mode_enabled,
            perf_log,
            platform_info,
            process_is_elevated,
            relaunch_as_admin,
            startup_admin,
            minimize_window,
            toggle_maximize_window,
            close_window,
            start_dragging_window,
            show_window,
            secure_state::state_bootstrap,
            secure_state::state_apply,
            secure_state::state_set_secret,
            jobs::jobs_list,
            audio_cache::audio_save_custom_sound,
            audio_cache::audio_list_custom_sounds,
            audio_cache::audio_delete_custom_sound,
            audio_cache::audio_read_custom_sound,
            game_artwork::game_artwork,
            game_artwork::game_artwork_store_url,
            saves::scan_save_locations,
            saves::open_save_directory,
            saves::save_add_location,
            saves::save_exclude_location,
            saves::preview_save_backup,
            saves::inspect_save_archive,
            saves::save_undo_restore,
            saves::save_discard_restore_backup,
            saves::pick_save_archive,
            saves::create_save_archive,
            saves::pick_save_restore_archive,
            saves::restore_save_archive,
            engine::scan_game_directory,
            engine::install_fix,
            engine::uninstall_fix,
            engine::install_epicfix_only,
            engine::restore_eos_only,
            dlc::scan_dlc_target,
            dlc::fetch_dlc_catalog,
            steam_library::scan_installed_steam_games,
            steam_library::steam_library_cover,
            smaki::install_smaki,
            smaki::uninstall_smaki,
            dlc_catalog::scan_dlc_catalog,
            dlc::install_dlc_unlocker,
            dlc::uninstall_dlc_unlocker,
            luatools::luatools_status,
            luatools::luatools_restore_manifests,
            luatools::luatools_detect_steam,
            luatools::luatools_pick_files,
            luatools::luatools_install,
            luatools::luatools_toggle,
            luatools::luatools_remove,
            luatools::luatools_restart_steam,
            luatools::luatools_game_detail,
            luatools::luatools_names,
            luatools::luatools_headers,
            luatools::luatools_get_loader_info,
            luatools::luatools_set_loader_source,
            luatools::luatools_apply_loader,
            luatools::luatools_update_loader,
            luatools::luatools_is_steam_running,
            luatools::luatools_close_steam,
            steam_patch::steam_patch_status,
            steam_patch::steam_patch_apply,
            steam_patch::steam_patch_restore,
            loader_updates::luatools_check_loader_updates,
            lua_loader::luatools_loader_info,
            millennium::millennium_install_opti,
            millennium::millennium_opti_status,
            millennium::millennium_migrate_opti_from_croc,
            millennium::millennium_remove_opti,
            millennium::millennium_plugin_status,
            millennium::millennium_install_plugin,
            millennium::millennium_remove_plugin,
            millennium::millennium_migrate_from_croclua,
            millennium::millennium_remove_legacy_croclua,
            millennium::millennium_install_bundled,
            ryuu::ryuu_search,
            ryuu::ryuu_get,
            ryuu::ryuu_usage,
            hubcap::hubcap_search,
            hubcap::hubcap_get,
            hubcap::hubcap_usage,
            hypervisor::get_app_status,
            hypervisor::check_asset_updates,
            hypervisor::list_games,
            hypervisor::select_game_exe,
            hypervisor::add_game,
            hypervisor::set_game_launcher,
            hypervisor::set_selected_game,
            hypervisor::remove_game,
            hypervisor::verify_game,
            hypervisor::launch_selected_game,
            hypervisor::is_selected_game_running,
            hypervisor::eclipse_hv_status,
            hypervisor::eclipse_hv_check_update,
            hypervisor::eclipse_hv_download,
            hypervisor::create_game_shortcut,
            hypervisor::remove_game_shortcut,
            hypervisor::steam_launch_accounts,
            hypervisor::steam_launch_status,
            hypervisor::set_steam_launch,
            anticheat::anticheat_scan,
            anticheat::anticheat_restore,
            anticheat::anticheat_pick_backup_directory,
            anticheat::anticheat_remove,
            anticheat::anticheat_remove_all,
            vbs::vbs_scan,
            vbs::vbs_get_protections,
            vbs::vbs_set_protection,
            vbs::vbs_disable,
            vbs::hv_disable_protections,
            vbs::vbs_restore,
            vbs::vbs_restore_external,
            vbs::vbs_enable_all,
            vbs::vbs_set_test_mode,
            vbs::vbs_restart,
            vbs::vbs_prepare_uefi_optout,
            vbs::vbs_disable_faceit,
            vbs::vbs_troubleshoot,
            vbs::vbs_repair,
            files::files_catalog,
            files::files_download,
            files::files_install_crack,
            files::files_cancel_download,
            files::files_pause_download,
            files::files_discard_download,
            files::files_reveal,
            files::files_default_download_dir,
            files::files_pick_download_dir,
            files::files_open_download_dir,
            steam::search_game,
            steam::get_app_details,
            steam::steam_drm_info,
            updates::check_for_update,
            updates::updates_page_url,
            updates::install_update,
            updates::cancel_update,
            updates::update_launch_ready,
            updates::cleanup_old_app_versions,
            local_cloud::local_cloud_status,
            local_cloud::local_cloud_set,
            local_cloud::local_cloud_update_component,
            local_cloud::local_cloud_pick_folder,
            optiscaler::optiscaler_releases,
            optiscaler::optiscaler_bridge_releases,
            optiscaler::optiscaler_inspect,
            optiscaler::optiscaler_scene_feed,
            optiscaler::optiscaler_scene_latest,
            optiscaler::optiscaler_bridge_latest,
            optiscaler::optiscaler_scene_update,
            optiscaler::optiscaler_scan_launchers,
            optiscaler::optiscaler_scan_badges,
            optiscaler::optiscaler_install,
            optiscaler::optiscaler_cancel_install,
            optiscaler::optiscaler_save_config,
            optiscaler::optiscaler_uninstall,
            optiscaler::optiscaler_mfg_releases,
            optiscaler::optiscaler_install_mfg_unlocker,
            optiscaler::optiscaler_uninstall_mfg_unlocker,
            optiscaler::optiscaler_xefg_releases,
            optiscaler::optiscaler_install_xefg,
            optiscaler::optiscaler_uninstall_fg_modules,
            optiscaler::optiscaler_cache_info,
            optiscaler::optiscaler_clear_cache,
            optiscaler::optiscaler_pick_archive,
            optiscaler::ray_reconstruction::rr_status,
            optiscaler::ray_reconstruction::rr_latest,
            optiscaler::ray_reconstruction::rr_apply,
            optiscaler::smart_menu::optiscaler_fg_change,
            optiscaler::smart_menu::smart_info,
            optiscaler::smart_menu::smart_height,
            optiscaler::smart_menu::smart_drag_start,
            optiscaler::smart_menu::smart_drag_move,
            optiscaler::smart_menu::smart_drag_end,
            optiscaler::smart_menu::smart_action,
            optiscaler::smart_menu::smart_operation,
            optiscaler::smart_menu::smart_restore,
            optiscaler::smart_menu::smart_rr_apply,
            tray::tray_get_settings,
            tray::tray_set_settings,
            tray::tray_refresh,
            tray::tray_popup_info,
            tray::tray_popup_action,
            tray::tray_popup_hide,
            tray::tray_popup_height,
            tray::exit_app,
            context_menu::context_menu_status,
            context_menu::context_menu_set_enabled,
            context_menu::context_menu_config,
            context_menu::set_context_menu_config,
            context_menu::context_launch_info,
            context_menu::context_launch_run,
        ])
        .setup(move |app| {
            if let Ok(base) = app.path().app_local_data_dir() {
                optiscaler::init_cache(base);
            }
            if !is_smart && !is_context {
                jobs::init(app.handle()).map_err(std::io::Error::other)?;
            }
            if is_smart {
                optiscaler::smart_menu::show(app.handle())?;
                return Ok(());
            }
            if let Some(ref badge) = context_badge {
                // Компактный режим быстрого действия из контекстного меню Windows
                if let Some(window) = app.get_webview_window("main") {
                    key_menu::install(&window);
                    let _ = window.set_title(&format!("Eclipse Studio · {badge}"));
                    let _ = window.set_min_size(Some(tauri::LogicalSize::new(460.0, 300.0)));
                    let _ = window.set_size(tauri::LogicalSize::new(520.0, 390.0));
                    let _ = window.set_resizable(false);
                    let _ = window.center();
                    let win = window.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(900));
                        let _ = win.show();
                        let _ = win.set_focus();
                    });
                }
                return Ok(());
            }

            // Слушатель пробуждения: повторный запуск ярлыка показывает уже открытое окно
            if let Some(guard) = single_instance_guard.take() {
                tray::spawn_wakeup_listener(guard, app.handle().clone());
            }
            let tray_cfg = tray::load_settings(app.handle());
            app.state::<tray::TrayState>().set(tray_cfg.clone());
            if let Err(error) = tray::sync_tray_icon(app.handle(), &tray_cfg) {
                eprintln!("System Tray: {error}");
            }

            // Показываем окно после первого кадра заставки; таймер страхует от задержки WebView2
            if let Some(window) = app.get_webview_window("main") {
                // Одиночный Alt не уводит окно в невидимый режим меню (см. key_menu.rs)
                key_menu::install(&window);
                // При запуске свёрнутым в фон окно остаётся скрытым до открытия из трея или ярлыка
                if !(tray_cfg.enabled && tray_cfg.start_minimized) {
                    let win = window.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(2500));
                        let _ = win.show();
                        let _ = win.set_focus();
                    });
                }
            }

            // Фоновая очистка старых версий и обновление пути контекстного меню
            std::thread::spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(800));
                let _ = updates::cleanup_old_versions();
                context_menu::refresh_registered_exe_if_enabled();
            });

            // Фоновая синхронизация установленного плагина Eclipse Manifest с ресурсами загрузчика
            #[cfg(target_os = "windows")]
            tauri::async_runtime::spawn_blocking(|| {
                if let Some(steam) = luatools::resolve_steam_path(None) {
                    if let Err(error) = millennium::update_installed_for_loader(&steam) {
                        eprintln!("Eclipse Manifest: {error}");
                    }
                }
            });

            Ok(())
        })
        .run(tauri_context)
        .unwrap_or_else(|error| {
            eprintln!("Не удалось запустить Eclipse Studio: {error}");
            std::process::exit(1);
        });
}

fn extract_embedded(
    app: &AppHandle,
    folder: &str,
    components: &[(&str, &[u8])],
) -> Option<std::path::PathBuf> {
    let directory = app.path().app_local_data_dir().ok()?.join(folder);
    std::fs::create_dir_all(&directory).ok()?;

    for (name, contents) in components {
        let target = directory.join(name);
        let is_current = std::fs::metadata(&target)
            .map(|metadata| {
                metadata.is_file()
                    && crate::durable::hash_file(&target).ok().as_deref()
                        == Some(&format!(
                            "{:x}",
                            <sha2::Sha256 as sha2::Digest>::digest(contents)
                        ))
            })
            .unwrap_or(false);
        if !is_current {
            crate::durable::write(&target, contents).ok()?;
        }
    }

    Some(directory)
}

fn extract_embedded_core(app: &AppHandle) -> Option<std::path::PathBuf> {
    extract_embedded(app, "core_engine", EMBEDDED_CORE_COMPONENTS)
}

pub(crate) fn core_engine_path(app: &AppHandle) -> std::path::PathBuf {
    let mut candidates = Vec::new();
    if let Ok(resource_dir) = app.path().resource_dir() {
        candidates.extend([
            resource_dir.join("backend").join("core_engine"),
            resource_dir
                .join("_up_")
                .join("backend")
                .join("core_engine"),
        ]);
    }
    if let Ok(executable) = std::env::current_exe() {
        if let Some(directory) = executable.parent() {
            candidates.push(directory.join("backend").join("core_engine"));
        }
    }
    for candidate in candidates {
        if candidate.join("SteamFix64.dll").is_file() {
            return candidate;
        }
    }

    if let Some(directory) = extract_embedded_core(app) {
        return directory;
    }

    #[cfg(debug_assertions)]
    {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("resources")
            .join("core_engine")
    }

    #[cfg(not(debug_assertions))]
    app.path()
        .app_local_data_dir()
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("core_engine")
}

pub(crate) fn dlc_unlocker_path(app: &AppHandle) -> std::path::PathBuf {
    let mut candidates = Vec::new();
    if let Ok(resource_dir) = app.path().resource_dir() {
        candidates.extend([
            resource_dir.join("CreamAPI"),
            resource_dir.join("DLCUnlocker"),
            resource_dir.join("_up_").join("CreamAPI"),
            resource_dir.join("_up_").join("DLCUnlocker"),
        ]);
    }
    if let Ok(executable) = std::env::current_exe() {
        if let Some(directory) = executable.parent() {
            candidates.push(directory.join("CreamAPI"));
            candidates.push(directory.join("DLCUnlocker"));
        }
    }
    for candidate in candidates {
        if candidate.join("steam_api64.dll").is_file() {
            return candidate;
        }
    }

    if let Some(directory) = extract_embedded(app, "CreamAPI", EMBEDDED_DLC_COMPONENTS) {
        return directory;
    }

    #[cfg(debug_assertions)]
    {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("resources")
            .join("creamapi")
    }

    #[cfg(not(debug_assertions))]
    app.path()
        .app_local_data_dir()
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("CreamAPI")
}
