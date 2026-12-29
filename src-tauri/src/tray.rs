//! Системный трей, фоновый режим, гибкий конструктор меню и защита от повторного запуска приложения.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tauri::menu::{Menu, MenuBuilder, MenuItemBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Wry};

pub const TRAY_ID: &str = "main-tray";
pub const POPUP_LABEL: &str = "tray-menu";
const POPUP_WIDTH: f64 = 248.0;

/// Порядок пунктов меню трея по умолчанию (открытие, разделы, действия, выход).
pub const DEFAULT_MENU_ORDER: &[&str] = &[
    "show",
    "home",
    "fix",
    "saves",
    "dlc",
    "lua",
    "hypervisor",
    "files",
    "utilities",
    "optiscaler",
    "settings",
    "restartSteam",
    "closeSteam",
    "checkUpdates",
    "openDataDir",
    "quit",
];

fn item_group(id: &str) -> u8 {
    match id {
        "show" => 0,
        "home" | "fix" | "saves" | "dlc" | "lua" | "hypervisor" | "files" | "utilities"
        | "optiscaler" | "settings" => 1,
        "restartSteam" | "closeSteam" | "checkUpdates" | "openDataDir" => 2,
        "quit" => 3,
        _ => 2,
    }
}

fn default_item_enabled(id: &str) -> bool {
    matches!(
        id,
        "show"
            | "lua"
            | "optiscaler"
            | "saves"
            | "hypervisor"
            | "restartSteam"
            | "checkUpdates"
            | "quit"
    )
}

fn default_menu_items() -> BTreeMap<String, bool> {
    DEFAULT_MENU_ORDER
        .iter()
        .map(|&id| (id.to_string(), default_item_enabled(id)))
        .collect()
}

fn default_menu_order() -> Vec<String> {
    DEFAULT_MENU_ORDER
        .iter()
        .map(|&id| id.to_string())
        .collect()
}

fn default_left_click_action() -> String {
    "show".to_string()
}

fn default_tooltip_mode() -> String {
    "default".to_string()
}

fn default_true() -> bool {
    true
}

/// Настройки фонового режима, поведения кликов и состава меню в системном трее.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraySettings {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub hide_tray_icon: bool,
    #[serde(default = "default_true")]
    pub close_to_tray: bool,
    #[serde(default)]
    pub minimize_to_tray: bool,
    #[serde(default)]
    pub start_minimized: bool,
    #[serde(default = "default_left_click_action")]
    pub left_click_action: String,
    #[serde(default = "default_tooltip_mode")]
    pub tooltip_mode: String,
    #[serde(default)]
    pub tooltip_text: String,
    #[serde(default)]
    pub confirm_quit: bool,
    #[serde(default = "default_true")]
    pub separators: bool,
    #[serde(default = "default_true")]
    pub custom_menu: bool,
    #[serde(default = "default_menu_items")]
    pub menu_items: BTreeMap<String, bool>,
    #[serde(default = "default_menu_order")]
    pub menu_order: Vec<String>,
}

impl Default for TraySettings {
    fn default() -> Self {
        Self {
            enabled: true,
            hide_tray_icon: false,
            close_to_tray: true,
            minimize_to_tray: false,
            start_minimized: false,
            left_click_action: default_left_click_action(),
            tooltip_mode: default_tooltip_mode(),
            tooltip_text: String::new(),
            confirm_quit: false,
            separators: true,
            custom_menu: true,
            menu_items: default_menu_items(),
            menu_order: default_menu_order(),
        }
    }
}

/// Приводит настройки трея к безопасному нормализованному виду (совместимость со старым JSON).
pub fn normalize_settings(mut cfg: TraySettings) -> TraySettings {
    cfg.left_click_action = match cfg.left_click_action.as_str() {
        "show" | "toggle" | "menu" | "double" => cfg.left_click_action,
        _ => default_left_click_action(),
    };
    cfg.tooltip_mode = match cfg.tooltip_mode.as_str() {
        "default" | "version" | "custom" => cfg.tooltip_mode,
        _ => default_tooltip_mode(),
    };
    cfg.tooltip_text = cfg.tooltip_text.trim().chars().take(120).collect();

    let mut normalized_order = Vec::with_capacity(DEFAULT_MENU_ORDER.len());
    let mut seen = HashSet::new();
    for id in &cfg.menu_order {
        if DEFAULT_MENU_ORDER.contains(&id.as_str()) && seen.insert(id.clone()) {
            normalized_order.push(id.clone());
        }
    }
    for &id in DEFAULT_MENU_ORDER {
        if seen.insert(id.to_string()) {
            normalized_order.push(id.to_string());
        }
    }
    cfg.menu_order = normalized_order;

    let mut normalized_items = BTreeMap::new();
    for &id in DEFAULT_MENU_ORDER {
        let enabled = cfg
            .menu_items
            .get(id)
            .copied()
            .unwrap_or_else(|| default_item_enabled(id));
        normalized_items.insert(id.to_string(), enabled);
    }
    cfg.menu_items = normalized_items;
    cfg
}

/// Общее состояние трея: текущие настройки и признак полного выхода.
pub struct TrayState {
    settings: Mutex<TraySettings>,
    quitting: AtomicBool,
    pending_cursor: Mutex<Option<(f64, f64)>>,
}

impl TrayState {
    pub fn new(settings: TraySettings) -> Self {
        Self {
            settings: Mutex::new(normalize_settings(settings)),
            quitting: AtomicBool::new(false),
            pending_cursor: Mutex::new(None),
        }
    }

    pub fn set_pending_cursor(&self, cursor: Option<(f64, f64)>) {
        if let Ok(mut guard) = self.pending_cursor.lock() {
            *guard = cursor;
        }
    }

    pub fn take_pending_cursor(&self) -> Option<(f64, f64)> {
        self.pending_cursor
            .lock()
            .ok()
            .and_then(|mut guard| guard.take())
    }

    pub fn get(&self) -> TraySettings {
        self.settings
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    pub fn set(&self, next: TraySettings) {
        if let Ok(mut guard) = self.settings.lock() {
            *guard = normalize_settings(next);
        }
    }

    pub fn mark_quitting(&self) {
        self.quitting.store(true, Ordering::SeqCst);
    }

    pub fn is_quitting(&self) -> bool {
        self.quitting.load(Ordering::SeqCst)
    }
}

fn settings_file_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_local_data_dir()
        .ok()
        .map(|dir| dir.join("tray-settings.json"))
}

/// Загружает настройки трея с диска; при ошибке возвращает значения по умолчанию.
pub fn load_settings(app: &AppHandle) -> TraySettings {
    let Some(path) = settings_file_path(app) else {
        return TraySettings::default();
    };
    let loaded = std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<TraySettings>(&raw).ok())
        .unwrap_or_default();
    normalize_settings(loaded)
}

fn save_settings(app: &AppHandle, settings: &TraySettings) -> Result<(), String> {
    let Some(path) = settings_file_path(app) else {
        return Err("Не удалось определить папку настроек".into());
    };
    let body = serde_json::to_vec_pretty(settings).map_err(|e| e.to_string())?;
    crate::durable::write(&path, &body)
}

/// Показывает и поднимает на передний план главное окно приложения.
pub fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        // Временный always-on-top поднимает окно поверх остальных без потери фокуса
        let _ = window.set_always_on_top(true);
        let _ = window.set_always_on_top(false);
        let _ = window.set_focus();
    }
}

/// Переключает видимость главного окна (открывает или прячет в трей).
pub fn toggle_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let visible = window.is_visible().unwrap_or(false);
        let minimized = window.is_minimized().unwrap_or(false);
        let focused = window.is_focused().unwrap_or(false);
        if visible && !minimized && focused {
            let _ = window.hide();
        } else {
            show_main_window(app);
        }
    }
}

/// Закрытие окна сворачивает приложение в фон, если включён фоновый режим.
pub fn should_hide_on_close(app: &AppHandle) -> bool {
    let state = app.state::<TrayState>();
    if state.is_quitting() {
        return false;
    }
    let cfg = state.get();
    cfg.enabled && cfg.close_to_tray
}

/// Сворачивание окна прячет его в трей, если включена соответствующая опция.
pub fn should_hide_on_minimize(app: &AppHandle) -> bool {
    let state = app.state::<TrayState>();
    if state.is_quitting() {
        return false;
    }
    let cfg = state.get();
    cfg.enabled && cfg.minimize_to_tray
}

/// Полный выход из приложения по команде пользователя.
pub fn quit_app(app: &AppHandle) {
    let state = app.state::<TrayState>();
    state.mark_quitting();
    app.exit(0);
}

fn is_russian(app: &AppHandle) -> bool {
    crate::secure_state::get(app, "cgs-language")
        .ok()
        .flatten()
        .is_some_and(|lang| lang.eq_ignore_ascii_case("ru"))
}

fn item_label(id: &str, ru: bool) -> Option<&'static str> {
    let (ru_text, en_text) = match id {
        "show" => ("Открыть Eclipse Studio", "Open Eclipse Studio"),
        "home" => ("Главная", "Home"),
        "fix" => ("Online Fix", "Online Fix"),
        "saves" => ("Сохранения", "Saves"),
        "dlc" => ("DLC Unlocker", "DLC Unlocker"),
        "lua" => ("Eclipse Manifest", "Eclipse Manifest"),
        "hypervisor" => ("Гипервизор", "Hypervisor"),
        "files" => ("Кряки", "Cracks"),
        "utilities" => ("Утилиты", "Utilities"),
        "optiscaler" => ("OptiScaler", "OptiScaler"),
        "settings" => ("Настройки", "Settings"),
        "restartSteam" => ("Перезапустить Steam", "Restart Steam"),
        "closeSteam" => ("Закрыть Steam", "Close Steam"),
        "checkUpdates" => ("Проверить обновления", "Check for updates"),
        "openDataDir" => ("Открыть папку данных", "Open data folder"),
        "quit" => ("Выйти", "Exit"),
        _ => return None,
    };
    Some(if ru { ru_text } else { en_text })
}

/// Формирует текст всплывающей подсказки значка в трее.
pub fn format_tooltip(cfg: &TraySettings, version: &str) -> String {
    match cfg.tooltip_mode.as_str() {
        "version" => format!("Eclipse Studio v{version}"),
        "custom" if !cfg.tooltip_text.is_empty() => cfg.tooltip_text.clone(),
        _ => "Eclipse Studio".to_string(),
    }
}

/// Формирует последовательность видимых пунктов меню с разделителями между группами (`None`).
fn build_menu_layout(cfg: &TraySettings) -> Vec<Option<String>> {
    let mut layout = Vec::new();
    let mut prev_group: Option<u8> = None;
    for id in &cfg.menu_order {
        if !cfg.menu_items.get(id).copied().unwrap_or(false) {
            continue;
        }
        let group = item_group(id);
        if cfg.separators && prev_group.is_some_and(|prev| prev != group) {
            layout.push(None);
        }
        layout.push(Some(id.clone()));
        prev_group = Some(group);
    }
    layout
}

fn build_tray_menu(app: &AppHandle, cfg: &TraySettings) -> Result<Menu<Wry>, String> {
    let ru = is_russian(app);
    let mut builder = MenuBuilder::new(app);
    let layout = build_menu_layout(cfg);
    for entry in layout {
        match entry {
            None => {
                builder = builder.separator();
            }
            Some(id) => {
                let Some(label) = item_label(&id, ru) else {
                    continue;
                };
                let item = MenuItemBuilder::with_id(format!("tray_{id}"), label)
                    .build(app)
                    .map_err(|e| e.to_string())?;
                builder = builder.item(&item);
            }
        }
    }
    builder.build().map_err(|e| e.to_string())
}

fn open_data_dir(app: &AppHandle) {
    let Ok(dir) = app.path().app_local_data_dir() else {
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("explorer.exe")
            .arg(&dir)
            .creation_flags(0x08000000)
            .spawn();
    }
}

fn handle_menu_event(app: &AppHandle, event_id: &str) {
    match event_id {
        "tray_show" => show_main_window(app),
        "tray_restartSteam" => {
            let handle = app.clone();
            tauri::async_runtime::spawn(async move {
                let _ = crate::luatools::luatools_restart_steam(None).await;
                let _ = handle.emit("cgs-tray-action", "steam-restarted");
            });
        }
        "tray_closeSteam" => {
            let handle = app.clone();
            tauri::async_runtime::spawn(async move {
                let _ = crate::luatools::luatools_close_steam(None).await;
                let _ = handle.emit("cgs-tray-action", "steam-closed");
            });
        }
        "tray_checkUpdates" => {
            show_main_window(app);
            let _ = app.emit("cgs-tray-action", "check-updates");
        }
        "tray_openDataDir" => open_data_dir(app),
        "tray_quit" => {
            let cfg = app.state::<TrayState>().get();
            if cfg.confirm_quit {
                show_main_window(app);
                let _ = app.emit("cgs-tray-action", "confirm-quit");
            } else {
                quit_app(app);
            }
        }
        other => {
            if let Some(view) = other.strip_prefix("tray_") {
                show_main_window(app);
                let _ = app.emit("cgs-tray-action", format!("nav:{view}"));
            }
        }
    }
}

pub(crate) fn read_appearance(app: &AppHandle) -> (String, String, String, bool) {
    let map =
        crate::secure_state::get_many(app, &["cgs-theme", "accent", "cgs-language", "cgs-motion"])
            .unwrap_or_default();
    let theme = map
        .get("cgs-theme")
        .cloned()
        .unwrap_or_else(|| "graphite".into());
    let accent = map.get("accent").cloned().unwrap_or_else(|| "white".into());
    let language = map
        .get("cgs-language")
        .cloned()
        .unwrap_or_else(|| "ru".into());
    let motion = map.get("cgs-motion").map(|v| v != "0").unwrap_or(true);
    (theme, accent, language, motion)
}

fn appearance_json(app: &AppHandle) -> serde_json::Value {
    let (theme, accent, language, motion) = read_appearance(app);
    serde_json::json!({
        "theme": theme,
        "accent": accent,
        "language": language,
        "motion": motion,
    })
}

pub(crate) fn theme_bg_color(theme: &str) -> tauri::window::Color {
    let (r, g, b) = match theme {
        "oled" => (0, 0, 0),
        "graphite" => (9, 10, 13),
        "steel" => (17, 20, 26),
        "light" => (237, 241, 247),
        "ruby" | "wine" => (14, 5, 8),
        "amber" => (14, 8, 4),
        "gold" | "coffee" => (12, 10, 4),
        "forest" => (5, 12, 9),
        "cyan" => (4, 12, 16),
        "midnight" => (6, 10, 22),
        "cosmos" => (9, 6, 26),
        "rose" => (14, 5, 12),
        _ => (9, 10, 13),
    };
    tauri::window::Color(r, g, b, 255)
}

/// Показывает попап трея после применения темы и финальной высоты из JS.
pub fn show_tray_popup(app: &AppHandle, cursor_x: f64, cursor_y: f64) {
    let (theme, accent, language, motion) = read_appearance(app);
    app.state::<TrayState>()
        .set_pending_cursor(Some((cursor_x, cursor_y)));

    if let Some(existing) = app.get_webview_window(POPUP_LABEL) {
        let _ = existing.set_background_color(Some(theme_bg_color(&theme)));
        let _ = app.emit_to(
            POPUP_LABEL,
            "cgs-tray-popup-refresh",
            serde_json::json!({
                "show": true,
                "appearance": {
                    "theme": theme,
                    "accent": accent,
                    "language": language,
                    "motion": motion,
                },
            }),
        );
        return;
    }

    let url = format!(
        "tray-menu.html?theme={}&accent={}&lang={}&motion={}&show=1",
        theme,
        accent,
        language,
        if motion { "1" } else { "0" }
    );
    let _ = tauri::WebviewWindowBuilder::new(app, POPUP_LABEL, tauri::WebviewUrl::App(url.into()))
        .title("Eclipse Studio")
        .inner_size(POPUP_WIDTH, 320.0)
        .background_color(theme_bg_color(&theme))
        .resizable(false)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(true)
        .visible(false)
        .shadow(true)
        .build();
}

/// Размещает попап трея в пределах рабочей области монитора, обычно над значком.
fn position_popup_near(win: &tauri::WebviewWindow, cursor_x: f64, cursor_y: f64) {
    let size = win
        .outer_size()
        .unwrap_or(tauri::PhysicalSize::new(248, 320));
    let scale = win.scale_factor().unwrap_or(1.0);
    let width = size.width as f64;
    let height = size.height as f64;
    let gap = 10.0 * scale;

    if let Ok(monitors) = win.available_monitors() {
        let target = monitors.into_iter().find(|m| {
            let p = m.position();
            let s = m.size();
            cursor_x >= p.x as f64
                && cursor_x <= (p.x + s.width as i32) as f64
                && cursor_y >= p.y as f64
                && cursor_y <= (p.y + s.height as i32) as f64
        });
        if let Some(monitor) = target {
            let area = monitor.work_area();
            let min_x = area.position.x as f64 + gap;
            let max_x = (area.position.x + area.size.width as i32) as f64 - width - gap;
            let min_y = area.position.y as f64 + gap;
            let max_y = (area.position.y + area.size.height as i32) as f64 - height - gap;
            let x = (cursor_x - width / 2.0).clamp(min_x, max_x.max(min_x));
            let y = if cursor_y > (area.position.y as f64 + area.size.height as f64 * 0.5) {
                (cursor_y - height - gap).clamp(min_y, max_y.max(min_y))
            } else {
                (cursor_y + gap).clamp(min_y, max_y.max(min_y))
            };
            let _ = win.set_position(tauri::PhysicalPosition::new(x as i32, y as i32));
            return;
        }
    }
    let _ = win.set_position(tauri::PhysicalPosition::new(
        (cursor_x - width / 2.0).max(0.0) as i32,
        (cursor_y - height - gap).max(0.0) as i32,
    ));
}

/// Создаёт, обновляет или убирает значок трея без перезапуска приложения.
pub fn sync_tray_icon(app: &AppHandle, cfg: &TraySettings) -> Result<(), String> {
    let normalized = normalize_settings(cfg.clone());
    let show_icon = normalized.enabled && !normalized.hide_tray_icon;
    if !show_icon {
        let _ = app.remove_tray_by_id(TRAY_ID);
        if let Some(popup) = app.get_webview_window(POPUP_LABEL) {
            let _ = popup.hide();
        }
        return Ok(());
    }

    let use_custom = normalized.custom_menu;
    let tooltip = format_tooltip(&normalized, &app.package_info().version.to_string());
    let native_menu = if use_custom {
        None
    } else {
        Some(build_tray_menu(app, &normalized)?)
    };
    let menu_on_left = !use_custom && normalized.left_click_action == "menu";

    if let Some(existing) = app.tray_by_id(TRAY_ID) {
        existing.set_menu(native_menu).map_err(|e| e.to_string())?;
        existing
            .set_tooltip(Some(tooltip))
            .map_err(|e| e.to_string())?;
        existing
            .set_show_menu_on_left_click(menu_on_left)
            .map_err(|e| e.to_string())?;
        let appearance = appearance_json(app);
        if let Some(popup) = app.get_webview_window(POPUP_LABEL) {
            if let Some(theme) = appearance.get("theme").and_then(|v| v.as_str()) {
                let _ = popup.set_background_color(Some(theme_bg_color(theme)));
            }
        }
        let _ = app.emit_to(
            POPUP_LABEL,
            "cgs-tray-popup-refresh",
            serde_json::json!({ "show": false, "appearance": appearance }),
        );
        return Ok(());
    }

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip(&tooltip)
        .show_menu_on_left_click(menu_on_left)
        .on_menu_event(|app, event| handle_menu_event(app, event.id().as_ref()))
        .on_tray_icon_event(|tray, event| {
            let app = tray.app_handle();
            let cfg = app.state::<TrayState>().get();
            let action = cfg.left_click_action;
            match event {
                TrayIconEvent::Click {
                    button: MouseButton::Right,
                    button_state: MouseButtonState::Up,
                    position,
                    ..
                } if cfg.custom_menu => {
                    show_tray_popup(app, position.x, position.y);
                }
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    position,
                    ..
                } => match action.as_str() {
                    "toggle" => toggle_main_window(app),
                    "show" => show_main_window(app),
                    "menu" if cfg.custom_menu => {
                        show_tray_popup(app, position.x, position.y);
                    }
                    _ => {}
                },
                TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                } => {
                    if matches!(action.as_str(), "double" | "show") {
                        show_main_window(app);
                    }
                }
                _ => {}
            }
        });

    if let Some(menu) = native_menu {
        builder = builder.menu(&menu);
    }

    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }

    builder.build(app).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(target_os = "windows")]
mod single_instance {
    use super::show_main_window;
    use tauri::AppHandle;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
    use windows::Win32::System::Threading::{
        CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE,
        INFINITE,
    };

    const MUTEX_NAME: &str = "Local\\EclipseStudio_SingleInstance_Mutex";
    const WAKEUP_EVENT_NAME: &str = "Local\\EclipseStudio_SingleInstance_Wakeup";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Держит мьютекс и событие пробуждения, пока жив основной экземпляр.
    pub struct SingleInstanceGuard {
        mutex: isize,
        wakeup_event: isize,
    }

    // Дескрипторы Windows можно безопасно передавать в другой поток
    unsafe impl Send for SingleInstanceGuard {}

    /// Захватывает мьютекс единственного экземпляра. При повторном запуске
    /// сигнализирует уже работающему окну и возвращает None.
    pub fn acquire(wait_for_relaunch: bool) -> Option<SingleInstanceGuard> {
        let mutex_w = wide(MUTEX_NAME);
        let event_w = wide(WAKEUP_EVENT_NAME);
        // После перезапуска с правами администратора ждём освобождения мьютекса старым процессом
        let attempts = if wait_for_relaunch { 60 } else { 1 };

        for attempt in 0..attempts {
            unsafe {
                let handle = match CreateMutexW(None, false, PCWSTR(mutex_w.as_ptr())) {
                    Ok(h) => h,
                    Err(_) => {
                        return Some(SingleInstanceGuard {
                            mutex: 0,
                            wakeup_event: 0,
                        })
                    }
                };
                if GetLastError() == ERROR_ALREADY_EXISTS {
                    let _ = CloseHandle(handle);
                    if attempt + 1 < attempts {
                        std::thread::sleep(std::time::Duration::from_millis(50));
                        continue;
                    }
                    if let Ok(ev) = OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(event_w.as_ptr()))
                    {
                        let _ = SetEvent(ev);
                        let _ = CloseHandle(ev);
                    }
                    return None;
                }

                let ev = CreateEventW(None, false, false, PCWSTR(event_w.as_ptr()))
                    .map(|h| h.0 as isize)
                    .unwrap_or(0);
                return Some(SingleInstanceGuard {
                    mutex: handle.0 as isize,
                    wakeup_event: ev,
                });
            }
        }
        None
    }

    /// Поток ожидания события пробуждения: повторный запуск ярлыка показывает окно.
    pub fn spawn_wakeup_listener(guard: SingleInstanceGuard, app: AppHandle) {
        if guard.wakeup_event == 0 {
            // Мьютекс должен жить всё время работы процесса
            let _ = Box::leak(Box::new(guard));
            return;
        }
        std::thread::spawn(move || {
            let _keep_mutex = guard.mutex;
            let ev = HANDLE(guard.wakeup_event as *mut core::ffi::c_void);
            loop {
                let waited = unsafe { WaitForSingleObject(ev, INFINITE) };
                if waited.0 == 0 {
                    show_main_window(&app);
                } else {
                    break;
                }
            }
        });
    }
}

#[cfg(not(target_os = "windows"))]
mod single_instance {
    use tauri::AppHandle;
    pub struct SingleInstanceGuard;
    pub fn acquire(_wait_for_relaunch: bool) -> Option<SingleInstanceGuard> {
        Some(SingleInstanceGuard)
    }
    pub fn spawn_wakeup_listener(_guard: SingleInstanceGuard, _app: AppHandle) {}
}

pub use single_instance::{acquire as acquire_single_instance, spawn_wakeup_listener};

#[tauri::command]
pub fn tray_get_settings(app: AppHandle) -> TraySettings {
    app.state::<TrayState>().get()
}

#[tauri::command]
pub async fn tray_set_settings(
    app: AppHandle,
    settings: TraySettings,
) -> Result<TraySettings, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let normalized = normalize_settings(settings);
        sync_tray_icon(&app, &normalized)?;
        save_settings(&app, &normalized)?;
        app.state::<TrayState>().set(normalized.clone());
        Ok(normalized)
    })
    .await
    .map_err(|error| format!("Сохранение настроек трея прервано: {error}"))?
}

#[tauri::command]
pub async fn tray_refresh(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let cfg = app.state::<TrayState>().get();
        sync_tray_icon(&app, &cfg)
    })
    .await
    .map_err(|error| format!("Обновление трея прервано: {error}"))?
}

#[tauri::command]
pub async fn tray_popup_info(app: AppHandle) -> serde_json::Value {
    tauri::async_runtime::spawn_blocking(move || {
        let settings = app.state::<TrayState>().get();
        let steam_running = crate::luatools::process_is_running("steam.exe");
        let is_admin = crate::elevation::is_elevated().unwrap_or(false);
        serde_json::json!({
            "version": app.package_info().version.to_string(),
            "settings": settings,
            "steamRunning": steam_running,
            "isAdmin": is_admin,
            "appearance": appearance_json(&app),
        })
    })
    .await
    .unwrap_or_else(|_| serde_json::json!({}))
}

#[tauri::command]
pub fn tray_popup_action(app: AppHandle, id: String) {
    if let Some(popup) = app.get_webview_window(POPUP_LABEL) {
        let _ = popup.hide();
    }
    handle_menu_event(&app, &format!("tray_{id}"));
}

#[tauri::command]
pub fn tray_popup_hide(app: AppHandle) {
    if let Some(popup) = app.get_webview_window(POPUP_LABEL) {
        let _ = popup.hide();
    }
}

#[tauri::command]
pub fn tray_popup_height(app: AppHandle, height: u32, show: Option<bool>) {
    let Some(win) = app.get_webview_window(POPUP_LABEL) else {
        return;
    };
    let clamped = height.clamp(120, 680) as f64;
    let should_show = show.unwrap_or(false);
    let old_pos = win.outer_position().ok();
    let old_size = win.outer_size().ok();
    let _ = win.set_size(tauri::LogicalSize::new(POPUP_WIDTH, clamped));
    if should_show {
        if let Some((cx, cy)) = app.state::<TrayState>().take_pending_cursor() {
            position_popup_near(&win, cx, cy);
        }
        let _ = win.show();
        let _ = win.set_focus();
        return;
    }
    if let (Some(pos), Some(old), Ok(new_size)) = (old_pos, old_size, win.outer_size()) {
        // Держим нижний край окна на месте над панелью задач
        let delta_y = old.height as i32 - new_size.height as i32;
        if delta_y != 0 {
            let _ = win.set_position(tauri::PhysicalPosition::new(
                pos.x,
                (pos.y + delta_y).max(0),
            ));
        }
    }
}

#[tauri::command]
pub fn exit_app(app: AppHandle) {
    quit_app(&app);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_fills_missing_defaults_and_rejects_invalid_values() {
        let raw = TraySettings {
            left_click_action: "invalid".into(),
            tooltip_mode: "bogus".into(),
            tooltip_text: "  ".to_string() + &"x".repeat(200),
            menu_order: vec!["quit".into(), "unknown".into(), "quit".into()],
            menu_items: BTreeMap::from([("quit".into(), false)]),
            ..Default::default()
        };
        let norm = normalize_settings(raw);
        assert_eq!(norm.left_click_action, "show");
        assert_eq!(norm.tooltip_mode, "default");
        assert_eq!(norm.tooltip_text.chars().count(), 120);
        assert_eq!(norm.menu_order[0], "quit");
        assert_eq!(norm.menu_order.len(), DEFAULT_MENU_ORDER.len());
        assert_eq!(norm.menu_items.get("quit"), Some(&false));
        assert_eq!(norm.menu_items.get("show"), Some(&true));
    }

    #[test]
    fn format_tooltip_handles_all_modes() {
        let mut cfg = TraySettings::default();
        assert_eq!(format_tooltip(&cfg, "12.0.0"), "Eclipse Studio");
        cfg.tooltip_mode = "version".into();
        assert_eq!(format_tooltip(&cfg, "12.0.0"), "Eclipse Studio v12.0.0");
        cfg.tooltip_mode = "custom".into();
        assert_eq!(format_tooltip(&cfg, "12.0.0"), "Eclipse Studio");
        cfg.tooltip_text = "Моя студия".into();
        assert_eq!(format_tooltip(&cfg, "12.0.0"), "Моя студия");
    }

    #[test]
    fn menu_layout_places_separators_only_between_non_empty_groups() {
        let mut cfg = TraySettings::default();
        let layout = build_menu_layout(&cfg);
        assert!(layout.first().and_then(|v| v.as_deref()) == Some("show"));
        assert!(layout.last().and_then(|v| v.as_deref()) == Some("quit"));
        assert!(!layout.windows(2).any(|w| w[0].is_none() && w[1].is_none()));
        cfg.separators = false;
        assert!(build_menu_layout(&cfg).iter().all(Option::is_some));
    }
}
